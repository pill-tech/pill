//! AWS IAM Identity Center sign-in, run by the node itself
//! (`auth.aws_sso`, wiki `architecture/integrations/aws-sso`).
//!
//! The AWS CLI keeps its SSO token cache under `$HOME/.aws/sso/cache`, and
//! no variable moves it. Pill never moves `HOME` on macOS (`rules` §3), so
//! the CLI's own `aws sso login` would write the person's own `~/.aws`.
//! Instead this machine:
//!
//! - **signs in** with the OIDC device flow: it registers a public client,
//!   starts a device authorization against the profile's access portal,
//!   hands the owner's screen the code and page through the live sign-in
//!   session store ([`super::owner_step`]), then polls for the token,
//!   honoring `interval` and `slow_down`;
//! - **keeps the session** in the profile's own secrets on this machine
//!   alone (`<data>/integrations/secrets/<integration>/<profile>.json`,
//!   `0600`), as one value ([`SESSION_KEY`]), never in `~/.aws` and never
//!   sent to the hub;
//! - **mints the role's short-lived credentials** before each run, while
//!   they would not outlast it ([`mint_headroom`]), into the three variables the
//!   hub names ([`AWS_SSO_CREDENTIAL_ENVS`]), kept beside the session, so
//!   the program reads them from its environment as any profile's secrets;
//!   an access token past its time is refreshed while the client lasts;
//! - **says plainly when the session has ended** ([`EXPIRED`]): the run is
//!   refused and the profile's check fails, so its screen offers to sign
//!   in again, its fields and grants untouched;
//! - **signs out** by telling the portal (best effort) and forgetting the
//!   session and its credentials.
//!
//! Every value kept is scrubbed from what any run gives back, and the
//! session's own tokens and client secret on their own too
//! ([`secret_parts`]). What AWS answers is never echoed: only its error's
//! code.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pill_proto::integrations_exec::{aws_sso_run_check, AwsSsoRun, IntegrationResult, IntegrationRunOutput, IntegrationRunSpec, OwnerStepParsed, OwnerStepSessionState, AWS_SSO_CREDENTIAL_ENVS};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::local_import::wipes_of;
use super::owner_step::{NativeSession, PROFILE_REMOVED};
use super::{read_secrets, refused, Runner};

/// The kept secret the session is held under: never a variable a program
/// is given.
pub(super) const SESSION_KEY: &str = "AWS_SSO_SESSION";
/// What a run or a check says once the session has ended.
pub(super) const EXPIRED: &str = "AWS sign-in expired for this profile: sign in again (Settings, Integrations, AWS)";
/// Credentials that last less than this are minted again before any run,
/// however short (botocore's own refresh window is 10 to 15 minutes).
const MINT_HEADROOM_LEAST: i64 = 11 * 60;
/// What a run's credentials must outlast it by.
const MINT_MARGIN: i64 = 60;
/// An access token that lasts less than this is refreshed first.
const TOKEN_HEADROOM: i64 = 60;
/// A client registration that lasts less than this is made again at a
/// sign-in.
const CLIENT_HEADROOM: i64 = 60 * 60;
/// How long one call to AWS may take.
const HTTP_TIMEOUT: Duration = Duration::from_secs(20);
/// The most of an answer read.
const BODY_MOST: usize = 64 * 1024;
/// The name the client registers under: Pill's own, nothing of the person's.
const CLIENT_NAME: &str = "pill";
/// The device grant, as OIDC names it.
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// The longest wait between two polls for the token.
const INTERVAL_MOST: u64 = 60;
/// The longest a device code is waited on: the live sign-in's own limit.
const DEVICE_EXPIRES_MOST: u64 = pill_proto::integrations_exec::OWNER_STEP_SESSION_MAX_MS / 1000;
/// The longest an access token or a role's credentials are taken to last
/// (12 hours is a permission set's longest session; a day bounds a
/// garbled answer).
const LASTS_MOST: i64 = 24 * 60 * 60;

/// What the node keeps of one sign-in, as one secret value.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Session {
    /// What it was made for: the start URL, region and scopes
    /// ([`fingerprint`]). A run for any other is told to sign in again.
    pub fingerprint: String,
    pub client_id: String,
    pub client_secret: String,
    /// Unix seconds; 0 for never said.
    #[serde(default)]
    pub client_expires_at: i64,
    pub access_token: String,
    pub access_expires_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    /// `<account>/<role>` the kept credentials are for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default)]
    pub role_expires_at: i64,
}

/// One role's short-lived credentials.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RoleCredentials {
    access_key_id: String,
    secret_access_key: String,
    session_token: String,
    /// Unix seconds.
    expires_at: i64,
}

/// The two services a sign-in talks to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Endpoints {
    oidc: String,
    portal: String,
}

#[cfg(test)]
pub(super) static TEST_ENDPOINTS: std::sync::Mutex<BTreeMap<String, (String, String)>> = std::sync::Mutex::new(BTreeMap::new());

impl Endpoints {
    /// AWS's own, in `region`; in a test, a mock's, by region.
    fn of(region: &str) -> Endpoints {
        #[cfg(test)]
        if let Some((oidc, portal)) = TEST_ENDPOINTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(region) {
            return Endpoints { oidc: oidc.clone(), portal: portal.clone() };
        }
        Endpoints { oidc: format!("https://oidc.{region}.amazonaws.com"), portal: format!("https://portal.sso.{region}.amazonaws.com") }
    }
}

/// Why a call to AWS did not give what was asked.
#[derive(Debug, PartialEq, Eq)]
enum Failure {
    /// AWS's own error code, as OIDC names it (`authorization_pending`,
    /// `slow_down`, `invalid_grant`, `unauthorized`).
    Said(String),
    /// It could not be reached, or answered nothing it reads.
    Unreached(String),
}

impl Failure {
    fn code(&self) -> Option<&str> {
        match self {
            Failure::Said(code) => Some(code),
            Failure::Unreached(_) => None,
        }
    }

    /// For the owner: never what AWS answered beyond its code.
    fn say(&self) -> String {
        match self {
            Failure::Said(code) => format!("AWS said {code}"),
            Failure::Unreached(why) => why.clone(),
        }
    }

    /// Whether it means the session (or its client) is over: a sign-in
    /// again is the only way on.
    fn ended(&self) -> bool {
        matches!(self.code(), Some("invalid_grant" | "invalid_client" | "expired_token" | "unauthorized" | "access_denied" | "invalid_request"))
    }

    /// Whether it may pass if asked again: AWS unreached, or busy (a 5xx,
    /// a 429, its own internal, unavailable or throttling error).
    fn transient(&self) -> bool {
        match self {
            Failure::Unreached(_) => true,
            Failure::Said(code) => code.starts_with("http_5") || code == "http_429" || ["InternalServer", "ServiceUnavailable", "Throttling", "TooManyRequests"].iter().any(|kind| code.contains(kind)),
        }
    }
}

/// How long a run's credentials must still last for it to run with them:
/// its whole time plus [`MINT_MARGIN`], never less than
/// [`MINT_HEADROOM_LEAST`]. The CLI cannot refresh credentials it was given
/// in its environment, so a run that outlives them fails partway.
pub(super) fn mint_headroom(timeout_ms: u64) -> i64 {
    i64::try_from(timeout_ms.div_ceil(1000)).unwrap_or(i64::MAX).saturating_add(MINT_MARGIN).max(MINT_HEADROOM_LEAST)
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// What a session is for: its start URL, region and scopes.
pub(super) fn fingerprint(sso: &AwsSsoRun) -> String {
    let mut scopes = sso.registration_scopes.clone();
    scopes.sort();
    format!("{}|{}|{}", sso.start_url.trim_end_matches('/'), sso.sso_region, scopes.join(" "))
}

fn role_of(sso: &AwsSsoRun) -> String {
    format!("{}/{}", sso.account_id, sso.role_name)
}

/// The session's own secrets, to scrub on their own beside the whole
/// value it is kept as: its tokens and client secret.
pub(super) fn secret_parts(kept: &str) -> Vec<String> {
    let Ok(session) = serde_json::from_str::<Session>(kept) else { return Vec::new() };
    [Some(session.access_token), session.refresh_token, Some(session.client_secret)].into_iter().flatten().filter(|part| part.len() >= pill_proto::integrations_exec::MIN_SECRET_LEN).collect()
}

/// An AWS error's code, OIDC's way (`authorization_pending`): its body's
/// `error`, else its type (`AuthorizationPendingException`, in its body or
/// its `x-amzn-ErrorType` header), else its status.
fn error_code(status: u16, header: Option<&str>, body: &Value) -> String {
    if let Some(error) = body.get("error").and_then(Value::as_str).filter(|e| !e.is_empty()) {
        return clean_code(error);
    }
    let kind = body.get("__type").and_then(Value::as_str).or(header).map(|kind| kind.split([':', '#']).find(|part| part.ends_with("Exception")).unwrap_or(kind).to_owned());
    match kind.as_deref() {
        Some("AuthorizationPendingException") => "authorization_pending".into(),
        Some("SlowDownException") => "slow_down".into(),
        Some("ExpiredTokenException") => "expired_token".into(),
        Some("AccessDeniedException") => "access_denied".into(),
        Some("InvalidGrantException") => "invalid_grant".into(),
        Some("InvalidClientException") => "invalid_client".into(),
        Some("InvalidRequestException") => "invalid_request".into(),
        Some("UnauthorizedException" | "UnauthorizedClientException") => "unauthorized".into(),
        Some(other) if !other.is_empty() => clean_code(other),
        _ if status == 401 || status == 403 => "unauthorized".into(),
        _ => format!("http_{status}"),
    }
}

/// A code as it is said back: 1 to 64 of letters, digits and `_`.
pub(super) fn clean_code(code: &str) -> String {
    let kept: String = code.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(64).collect();
    if kept.is_empty() {
        "error".into()
    } else {
        kept
    }
}

/// The client every call is made with: no redirects followed, `https`
/// only (a test's mock is plain HTTP on loopback).
fn client() -> Result<reqwest::Client, Failure> {
    reqwest::Client::builder()
        .timeout(HTTP_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .https_only(!cfg!(test))
        .user_agent(CLIENT_NAME)
        .build()
        .map_err(|_| Failure::Unreached("an HTTPS client could not be made".into()))
}

/// Sends `request`, reads at most [`BODY_MOST`] of its answer as JSON:
/// the answer on success, else AWS's error code.
async fn call(request: reqwest::RequestBuilder, what: &str) -> Result<Value, Failure> {
    let mut response = request.send().await.map_err(|err| Failure::Unreached(format!("{what} could not be reached{}", if err.is_timeout() { " in time" } else { "" })))?;
    let status = response.status().as_u16();
    let header = response.headers().get("x-amzn-errortype").and_then(|value| value.to_str().ok()).map(str::to_owned);
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Failure::Unreached(format!("{what}'s answer could not be read")))? {
        if body.len() + chunk.len() > BODY_MOST {
            return Err(Failure::Unreached(format!("{what}'s answer is too long")));
        }
        body.extend_from_slice(&chunk);
    }
    let json: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    body.iter_mut().for_each(|byte| *byte = 0);
    if (200..300).contains(&status) {
        if json.is_object() {
            Ok(json)
        } else {
            Err(Failure::Unreached(format!("{what} answered something it does not read")))
        }
    } else {
        Err(Failure::Said(error_code(status, header.as_deref(), &json)))
    }
}

fn text(json: &Value, key: &str, what: &str) -> Result<String, Failure> {
    json.get(key).and_then(Value::as_str).filter(|value| !value.is_empty() && value.len() <= 16 * 1024 && !value.contains(['\0', '\n', '\r'])).map(str::to_owned).ok_or_else(|| Failure::Unreached(format!("{what} gave no {key}")))
}

pub(super) fn number(json: &Value, key: &str) -> Option<i64> {
    json.get(key).and_then(|value| value.as_i64().or_else(|| value.as_f64().map(|f| f as i64)))
}

/// A client of its own: `RegisterClient`.
async fn register(http: &reqwest::Client, at: &Endpoints, scopes: &[String]) -> Result<(String, String, i64), Failure> {
    let body = json!({ "clientName": CLIENT_NAME, "clientType": "public", "scopes": scopes });
    let said = call(http.post(format!("{}/client/register", at.oidc)).json_body(&body), "IAM Identity Center").await?;
    Ok((text(&said, "clientId", "IAM Identity Center")?, text(&said, "clientSecret", "IAM Identity Center")?, number(&said, "clientSecretExpiresAt").unwrap_or(0)))
}

/// What a device sign-in starts with: `StartDeviceAuthorization`.
struct Device {
    device_code: String,
    user_code: String,
    page: String,
    expires_in: u64,
    interval: u64,
}

async fn start_device(http: &reqwest::Client, at: &Endpoints, client_id: &str, client_secret: &str, start_url: &str) -> Result<Device, Failure> {
    let body = json!({ "clientId": client_id, "clientSecret": client_secret, "startUrl": start_url });
    let said = call(http.post(format!("{}/device_authorization", at.oidc)).json_body(&body), "IAM Identity Center").await?;
    let complete = said.get("verificationUriComplete").and_then(Value::as_str).and_then(pill_proto::integrations_exec::verification_uri_check);
    let page = match complete {
        Some(page) => page,
        None => text(&said, "verificationUri", "IAM Identity Center")?,
    };
    Ok(Device {
        device_code: text(&said, "deviceCode", "IAM Identity Center")?,
        user_code: text(&said, "userCode", "IAM Identity Center")?,
        page,
        // A garbled answer never runs past the live sign-in's own limit.
        expires_in: number(&said, "expiresIn").and_then(|n| u64::try_from(n).ok()).filter(|n| *n > 0).unwrap_or(600).min(DEVICE_EXPIRES_MOST),
        interval: number(&said, "interval").and_then(|n| u64::try_from(n).ok()).unwrap_or(5).clamp(1, INTERVAL_MOST),
    })
}

/// A token: `CreateToken`, for the device grant or a refresh.
async fn token(http: &reqwest::Client, at: &Endpoints, body: Value) -> Result<(String, i64, Option<String>), Failure> {
    let said = call(http.post(format!("{}/token", at.oidc)).json_body(&body), "IAM Identity Center").await?;
    let access = text(&said, "accessToken", "IAM Identity Center")?;
    let expires_in = number(&said, "expiresIn").filter(|n| *n > 0).unwrap_or(3600).min(LASTS_MOST);
    let refresh = said.get("refreshToken").and_then(Value::as_str).filter(|r| !r.is_empty()).map(str::to_owned);
    Ok((access, now().saturating_add(expires_in), refresh))
}

/// The role's credentials: `GetRoleCredentials`.
async fn role_credentials(http: &reqwest::Client, at: &Endpoints, access_token: &str, sso: &AwsSsoRun) -> Result<RoleCredentials, Failure> {
    let url = reqwest::Url::parse_with_params(&format!("{}/federation/credentials", at.portal), [("role_name", sso.role_name.as_str()), ("account_id", sso.account_id.as_str())]).map_err(|_| Failure::Unreached("the AWS access portal's address could not be made".into()))?;
    let said = call(http.get(url).header("x-amz-sso_bearer_token", access_token), "The AWS access portal").await?;
    let creds = said.get("roleCredentials").cloned().unwrap_or(Value::Null);
    let expires_ms = number(&creds, "expiration").ok_or_else(|| Failure::Unreached("The AWS access portal gave no expiration".into()))?;
    Ok(RoleCredentials {
        access_key_id: text(&creds, "accessKeyId", "The AWS access portal")?,
        secret_access_key: text(&creds, "secretAccessKey", "The AWS access portal")?,
        session_token: text(&creds, "sessionToken", "The AWS access portal")?,
        expires_at: (expires_ms / 1000).min(now().saturating_add(LASTS_MOST)),
    })
}

/// A JSON body, set by hand: the node's HTTP client has no `json` feature.
trait JsonBody {
    fn json_body(self, body: &Value) -> Self;
}

impl JsonBody for reqwest::RequestBuilder {
    fn json_body(self, body: &Value) -> Self {
        self.header(reqwest::header::CONTENT_TYPE, "application/json").body(serde_json::to_vec(body).unwrap_or_default())
    }
}

/// `kept` with the session and the role's credentials in it.
fn keep(kept: &mut BTreeMap<String, String>, session: &Session, creds: Option<&RoleCredentials>) -> Result<(), String> {
    kept.insert(SESSION_KEY.into(), serde_json::to_string(session).map_err(|_| "the AWS session could not be kept".to_owned())?);
    if let Some(creds) = creds {
        for (var, value) in AWS_SSO_CREDENTIAL_ENVS.iter().zip([&creds.access_key_id, &creds.secret_access_key, &creds.session_token]) {
            kept.insert((*var).to_owned(), value.clone());
        }
    }
    Ok(())
}

/// `kept` with no session and no minted credentials left.
fn forget(kept: &mut BTreeMap<String, String>) {
    kept.remove(SESSION_KEY);
    for var in AWS_SSO_CREDENTIAL_ENVS {
        kept.remove(var);
    }
}

impl Runner {
    /// Before a run of a profile that signs in to IAM Identity Center
    /// (`run.aws_sso`), one that may take `timeout_ms`: its role's
    /// credentials, kept and lasting at least [`mint_headroom`] more,
    /// minted again where not, its access token refreshed first where it
    /// is past its time. A refreshed session is kept at once, before
    /// minting: IAM Identity Center may have turned its refresh token over,
    /// and the old one would end the session. Refused with [`EXPIRED`] once
    /// the session is over, never run with what is left. Nothing for any
    /// other run.
    pub(super) async fn aws_sso_ready(&self, run: &IntegrationRunSpec, timeout_ms: u64) -> Result<(), String> {
        let Some(sso) = &run.aws_sso else { return Ok(()) };
        aws_sso_run_check(sso)?;
        let _turn = self.profile_lock(&run.integration_id, &run.profile).lock_owned().await;
        let file = self.secrets_file(&run.integration_id, &run.profile)?;
        let mut kept = read_secrets(&file)?;
        let Some(mut session) = kept.get(SESSION_KEY).and_then(|value| serde_json::from_str::<Session>(value).ok()) else { return Err(EXPIRED.into()) };
        if session.fingerprint != fingerprint(sso) {
            return Err(EXPIRED.into());
        }
        let role = role_of(sso);
        let held = AWS_SSO_CREDENTIAL_ENVS.iter().all(|var| kept.get(*var).is_some_and(|value| !value.is_empty()));
        if held && session.role.as_deref() == Some(role.as_str()) && session.role_expires_at > now().saturating_add(mint_headroom(timeout_ms)) {
            return Ok(());
        }
        let at = Endpoints::of(&sso.sso_region);
        let http = client().map_err(|failure| failure.say())?;
        let mut refreshed = false;
        if session.access_expires_at <= now() + TOKEN_HEADROOM {
            refresh(&http, &at, &mut session).await?;
            self.keep_refreshed(&file, &mut kept, &session)?;
            refreshed = true;
        }
        let creds = match role_credentials(&http, &at, &session.access_token, sso).await {
            Ok(creds) => creds,
            // A token the portal no longer takes, refreshed once.
            Err(failure) if failure.ended() && !refreshed => {
                refresh(&http, &at, &mut session).await?;
                self.keep_refreshed(&file, &mut kept, &session)?;
                role_credentials(&http, &at, &session.access_token, sso).await.map_err(|failure| if failure.ended() { EXPIRED.to_owned() } else { format!("AWS role credentials could not be made: {}", failure.say()) })?
            }
            Err(failure) if failure.ended() => return Err(EXPIRED.into()),
            Err(failure) => return Err(format!("AWS role credentials could not be made: {}", failure.say())),
        };
        session.role = Some(role);
        session.role_expires_at = creds.expires_at;
        keep(&mut kept, &session, Some(&creds))?;
        self.write_secrets(&file, &kept)
    }

    /// A session just refreshed, kept before anything else is asked of AWS
    /// (the profile's lock held): its credentials, minted with the old
    /// token, are left to be minted again ([`refresh`] set them past).
    fn keep_refreshed(&self, file: &std::path::Path, kept: &mut BTreeMap<String, String>, session: &Session) -> Result<(), String> {
        keep(kept, session, None)?;
        self.write_secrets(file, kept)
    }

    /// A live IAM Identity Center sign-in for the owner
    /// ([`pill_proto::integrations_exec::IntegrationOp::OwnerStepStart`] of
    /// a run with `aws_sso`): no program is started. The device flow runs
    /// in a task of its own under the hub's session id, its code and page
    /// read by the owner's screen as any live sign-in's.
    pub(super) async fn aws_sso_sign_in_start(&self, session_id: &str, run: &IntegrationRunSpec, timeout_ms: u64) -> IntegrationResult {
        let Some(sso) = run.aws_sso.clone() else { return refused("this run does not sign in to IAM Identity Center") };
        if let Err(why) = aws_sso_run_check(&sso) {
            return refused(&why);
        }
        // Started beside its profile's removal as a program's sign-in is
        // ([`Runner::owner_step_start`]).
        let wipes = wipes_of(self, &run.integration_id, &run.profile);
        let _turn = self.profile_lock(&run.integration_id, &run.profile).lock_owned().await;
        if wipes_of(self, &run.integration_id, &run.profile) != wipes {
            return refused(PROFILE_REMOVED);
        }
        if let Err(why) = super::local_signin::close_open(self, &run.integration_id, &run.profile) {
            return refused(&why);
        }
        // Its secrets folder and file are checked before anything starts.
        let kept = match self.secrets_file(&run.integration_id, &run.profile).and_then(|file| read_secrets(&file)) {
            Ok(kept) => kept,
            Err(why) => return refused(&why),
        };
        let mut forms: Vec<String> = kept.values().cloned().collect();
        if let Some(value) = kept.get(SESSION_KEY) {
            forms.extend(secret_parts(value));
        }
        let native = match self.owner_step_native(session_id, run, &forms) {
            Ok(native) => native,
            Err(refusal) => return *refusal,
        };
        let wait = Duration::from_millis(timeout_ms.clamp(1_000, pill_proto::integrations_exec::OWNER_STEP_SESSION_MAX_MS));
        let runner = self.clone();
        let run = run.clone();
        tokio::spawn(async move {
            // Ended however the task ends: a panic or a drop leaves no
            // session running that counts toward the cap.
            let native = Ending(Arc::new(native));
            let ended = runner.aws_sso_sign_in(&native.0, &run, &sso, wait, wipes).await;
            match ended {
                Ok(()) => native.0.end(OwnerStepSessionState::Done, Some(0), None),
                Err((state, why)) => native.0.end(state, (state == OwnerStepSessionState::Failed).then_some(1), why),
            }
        });
        IntegrationResult::OwnerStepStarted { session_id: session_id.to_owned() }
    }

    /// The device flow, to its end: the session kept and the role's
    /// credentials minted once (proving the account and role), or how it
    /// ended otherwise. `wipes`: how often its profile was wiped as it
    /// started ([`wipes_of`]); wiped since, AWS is asked nothing more,
    /// nothing is kept, and it ends as called off, whatever AWS said.
    async fn aws_sso_sign_in(&self, native: &NativeSession, run: &IntegrationRunSpec, sso: &AwsSsoRun, wait: Duration, wipes: u64) -> Result<(), (OwnerStepSessionState, Option<String>)> {
        let removed = || (wipes_of(self, &run.integration_id, &run.profile) != wipes).then(|| (OwnerStepSessionState::Cancelled, Some(PROFILE_REMOVED.to_owned())));
        let failed = |why: String| removed().unwrap_or((OwnerStepSessionState::Failed, Some(why)));
        let called_off = || removed().unwrap_or((OwnerStepSessionState::Cancelled, None));
        let expired = || removed().unwrap_or((OwnerStepSessionState::Expired, None));
        let mut cancel = native.cancelled();
        // Asked before each step at AWS and before anything is kept: its
        // profile gone, called off, or no screen waiting.
        let still_wanted = || match removed() {
            Some(ended) => Err(ended),
            None if native.called_off() => Err(called_off()),
            None if native.forgotten() => Err((OwnerStepSessionState::Cancelled, Some("no screen was waiting for it any more".into()))),
            None => Ok(()),
        };
        let deadline = tokio::time::Instant::now() + wait;
        let at = Endpoints::of(&sso.sso_region);
        let http = client().map_err(|failure| failed(failure.say()))?;
        let print = fingerprint(sso);
        // A client already registered for this portal is used again while
        // it lasts; else a new one.
        let file = self.secrets_file(&run.integration_id, &run.profile).map_err(failed)?;
        // One that never said how long it lasts is never used again.
        let earlier = read_secrets(&file).ok().and_then(|kept| kept.get(SESSION_KEY).and_then(|value| serde_json::from_str::<Session>(value).ok())).filter(|session| session.fingerprint == print && session.client_expires_at > now() + CLIENT_HEADROOM);
        let reused = earlier.is_some();
        still_wanted()?;
        let (mut client_id, mut client_secret, mut client_expires_at) = match earlier {
            Some(session) => (session.client_id, session.client_secret, session.client_expires_at),
            None => register(&http, &at, &sso.registration_scopes).await.map_err(|failure| failed(not_registered(&failure)))?,
        };
        native.hide(&client_secret);
        still_wanted()?;
        let device = match start_device(&http, &at, &client_id, &client_secret, &sso.start_url).await {
            Ok(device) => Ok(device),
            // A client kept from before that AWS no longer takes: a new
            // one, once.
            Err(failure) if reused && failure.code() == Some("invalid_client") => {
                still_wanted()?;
                (client_id, client_secret, client_expires_at) = register(&http, &at, &sso.registration_scopes).await.map_err(|failure| failed(not_registered(&failure)))?;
                native.hide(&client_secret);
                still_wanted()?;
                start_device(&http, &at, &client_id, &client_secret, &sso.start_url).await
            }
            Err(failure) => Err(failure),
        }
        .map_err(|failure| failed(format!("IAM Identity Center did not start a sign-in: {}", failure.say())))?;
        native.hide(&device.device_code);
        still_wanted()?;
        native.say(
            &format!("Open {} and confirm the code {}.\n", device.page, device.user_code),
            OwnerStepParsed { device_code: Some(device.user_code.clone()), verification_uri: Some(device.page.clone()), expires_in_secs: Some(device.expires_in), ..OwnerStepParsed::default() },
        );
        let deadline = deadline.min(tokio::time::Instant::now() + Duration::from_secs(device.expires_in));
        let mut interval = device.interval;
        let (access_token, access_expires_at, refresh_token) = loop {
            tokio::select! {
                biased;
                _ = cancel.changed() => return Err(called_off()),
                () = tokio::time::sleep_until(deadline) => return Err(expired()),
                () = tokio::time::sleep(Duration::from_secs(interval)) => {}
            }
            still_wanted()?;
            let body = json!({ "clientId": client_id, "clientSecret": client_secret, "grantType": DEVICE_GRANT, "deviceCode": device.device_code });
            // Called off while AWS is asked: never waited out.
            let said = tokio::select! {
                biased;
                _ = cancel.changed() => return Err(called_off()),
                said = token(&http, &at, body) => said,
            };
            match said {
                Ok(token) => break token,
                Err(failure) => match failure.code() {
                    Some("authorization_pending") => {}
                    Some("slow_down") => interval = (interval + 5).min(INTERVAL_MOST),
                    Some("expired_token") => return Err(expired()),
                    Some("access_denied") => return Err(failed("The sign-in was turned down in the AWS access portal".into())),
                    // AWS unreached or busy: asked again until the code runs out.
                    _ if failure.transient() => {}
                    _ => return Err(failed(format!("IAM Identity Center did not sign in: {}", failure.say()))),
                },
            }
        };
        native.hide(&access_token);
        if let Some(refresh) = &refresh_token {
            native.hide(refresh);
        }
        still_wanted()?;
        let creds = tokio::select! {
            biased;
            _ = cancel.changed() => return Err(called_off()),
            creds = role_credentials(&http, &at, &access_token, sso) => creds,
        }
        .map_err(|failure| failed(format!("Signed in, but the role {} in account {} could not be used: {}", sso.role_name, sso.account_id, failure.say())))?;
        let session = Session { fingerprint: print, client_id, client_secret, client_expires_at, access_token, access_expires_at, refresh_token, role: Some(role_of(sso)), role_expires_at: creds.expires_at };
        let _turn = self.profile_lock(&run.integration_id, &run.profile).lock_owned().await;
        // Called off, no screen waiting, or its profile wiped by the time it
        // is kept (a wipe counts under this same lock): nothing written, so
        // a wiped profile's file is never made again.
        still_wanted()?;
        // Again, in the turn it is kept in: it may have waited minutes on its
        // owner, and an adoption been left open since it started.
        super::local_signin::close_open(self, &run.integration_id, &run.profile).map_err(failed)?;
        let mut kept = read_secrets(&file).map_err(failed)?;
        keep(&mut kept, &session, Some(&creds)).map_err(failed)?;
        self.write_secrets(&file, &kept).map_err(failed)?;
        native.say("Signed in to AWS IAM Identity Center.\n", OwnerStepParsed::default());
        Ok(())
    }

    /// The owner's sign-out of an IAM Identity Center profile
    /// ([`pill_proto::integrations_exec::OwnerStep::Logout`] of a run with
    /// `aws_sso`): the portal told (best effort: a session already over is
    /// still forgotten here), then the session and its credentials gone
    /// from the profile's secrets. Its fields and folder stay.
    pub(super) async fn aws_sso_sign_out(&self, run: &IntegrationRunSpec) -> IntegrationResult {
        let Some(sso) = &run.aws_sso else { return refused("this run does not sign in to IAM Identity Center") };
        if let Err(why) = aws_sso_run_check(sso) {
            return refused(&why);
        }
        let _turn = match self.sign_in_turn(&run.integration_id, &run.profile).await {
            Ok(turn) => turn,
            Err(why) => return refused(&why),
        };
        let file = match self.secrets_file(&run.integration_id, &run.profile) {
            Ok(file) => file,
            Err(why) => return refused(&why),
        };
        let mut kept = match read_secrets(&file) {
            Ok(kept) => kept,
            Err(why) => return refused(&why),
        };
        let mut told = String::new();
        if let Some(session) = kept.get(SESSION_KEY).and_then(|value| serde_json::from_str::<Session>(value).ok()) {
            let at = Endpoints::of(&sso.sso_region);
            if let Ok(http) = client()
                && call(http.post(format!("{}/logout", at.portal)).header("x-amz-sso_bearer_token", &session.access_token), "The AWS access portal").await.is_err()
            {
                told = " The AWS access portal could not be told; the session was forgotten here.".into();
            }
        }
        forget(&mut kept);
        if let Err(why) = self.write_secrets(&file, &kept) {
            return refused(&why);
        }
        IntegrationResult::Ran(IntegrationRunOutput { exit_code: Some(0), stdout: format!("Signed out of AWS IAM Identity Center.{told}\n"), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: String::new(), truncated: false, duration_ms: 0, live_view_url: None })
    }
}

fn not_registered(failure: &Failure) -> String {
    format!("IAM Identity Center did not register Pill: {}", failure.say())
}

/// A live sign-in's session, ended as [`OwnerStepSessionState::Failed`]
/// when its task stops without saying how (a panic): ending one that has
/// ended already does nothing.
pub(super) struct Ending(pub(super) Arc<NativeSession>);

impl Drop for Ending {
    fn drop(&mut self) {
        self.0.end(OwnerStepSessionState::Failed, Some(1), Some("the sign-in stopped unexpectedly".into()));
    }
}

/// An access token refreshed (`CreateToken`, `refresh_token` grant), or
/// [`EXPIRED`] when there is no refresh token, the client is past its time
/// or IAM Identity Center refuses it.
async fn refresh(http: &reqwest::Client, at: &Endpoints, session: &mut Session) -> Result<(), String> {
    let Some(refresh_token) = session.refresh_token.clone() else { return Err(EXPIRED.into()) };
    if session.client_expires_at != 0 && session.client_expires_at <= now() {
        return Err(EXPIRED.into());
    }
    let body = json!({ "clientId": session.client_id, "clientSecret": session.client_secret, "grantType": "refresh_token", "refreshToken": refresh_token });
    match token(http, at, body).await {
        Ok((access, expires, refresh)) => {
            session.access_token = access;
            session.access_expires_at = expires;
            if refresh.is_some() {
                session.refresh_token = refresh;
            }
            // Credentials minted with the old token are minted again.
            session.role_expires_at = 0;
            Ok(())
        }
        Err(failure) if failure.ended() => Err(EXPIRED.into()),
        Err(failure) => Err(format!("the AWS sign-in could not be refreshed: {}", failure.say())),
    }
}

#[cfg(all(test, unix))]
mod tests;
