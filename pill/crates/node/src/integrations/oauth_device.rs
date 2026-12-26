//! An OAuth device sign-in (RFC 8628) run by the node itself (`auth.oauth`
//! with a `device_url` and a `token_env`, [`OauthDeviceRun`]).
//!
//! Some CLIs keep their own sign-in where no profile can have one of its
//! own: PlanetScale's `pscale auth login` writes the person's login
//! Keychain, one entry for every profile, synced through iCloud, with no
//! switch to turn it off. Each takes a token from its environment too, so
//! this machine:
//!
//! - **signs in** with the device grant: it asks the service for a code,
//!   hands the owner's screen the code and its page through the live
//!   sign-in session store ([`super::owner_step`]), then polls for the
//!   token, honoring `interval` and `slow_down`;
//! - **keeps the access token** in the profile's own secrets on this
//!   machine alone (`0600`), under the variable the manifest names
//!   (`token_env`), so every run reads it as any profile's secret. It is
//!   never sent to the hub, said to a screen or logged;
//! - **signs out** by telling the service (best effort) and forgetting the
//!   token.
//!
//! No program runs for either. What the service answers is never echoed:
//! only its error's code. Its addresses are the manifest's, each `https`
//! on a public host its `permissions.network` names, checked here again
//! ([`oauth_device_run_check`]), and no redirect is followed.

use std::sync::Arc;
use std::time::Duration;

use pill_proto::integrations_exec::{
    oauth_device_run_check, verification_uri_check, IntegrationResult, IntegrationRunOutput, IntegrationRunSpec, OauthDeviceRun, OwnerStepParsed, OwnerStepSessionState, MIN_SECRET_LEN, OWNER_STEP_SESSION_MAX_MS,
};
use serde_json::Value;

use super::aws_sso::{clean_code, number, Ending};
use super::local_import::wipes_of;
use super::owner_step::{NativeSession, PROFILE_REMOVED};
use super::{read_secrets, refused, Runner};

/// How long one call to the service may take.
const HTTP_TIMEOUT: Duration = Duration::from_secs(20);
/// The most of an answer read.
const BODY_MOST: usize = 64 * 1024;
/// The longest token or code taken.
const VALUE_MOST: usize = 16 * 1024;
/// The device grant, as RFC 8628 names it.
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// The shortest and the longest wait between two polls, in seconds: RFC
/// 8628's own default is the least, whatever the service says.
const INTERVAL_LEAST: u64 = 5;
const INTERVAL_MOST: u64 = 60;
/// What `slow_down` adds to it (RFC 8628 §3.5).
const SLOW_DOWN: u64 = 5;
/// One second of an interval; a test's is shorter, its polls counted in it.
const INTERVAL_UNIT: Duration = if cfg!(test) { Duration::from_millis(20) } else { Duration::from_secs(1) };
/// How long a code works where the service does not say.
const EXPIRES_IN_DEFAULT: u64 = 600;

/// Why a call to the service did not give what was asked.
#[derive(Debug, PartialEq, Eq)]
enum Failure {
    /// The service's own error code (`authorization_pending`), or its
    /// status (`http_503`).
    Said(String),
    /// It could not be reached, or answered nothing that can be read.
    Unread(&'static str),
}

impl Failure {
    /// For the owner: never what the service answered beyond its code.
    fn say(&self) -> String {
        match self {
            Failure::Said(code) => format!("the service said {code}"),
            Failure::Unread(why) => (*why).to_owned(),
        }
    }

    /// Whether it may pass if asked again: unreached, or busy.
    fn transient(&self) -> bool {
        match self {
            Failure::Unread(_) => true,
            Failure::Said(code) => code.starts_with("http_5") || code == "http_429" || code == "temporarily_unavailable" || code == "server_error",
        }
    }
}

/// The client every call is made with: no redirect followed (a token is
/// never sent on to another address), `https` only (a test's mock is plain
/// HTTP on loopback).
fn client() -> Result<reqwest::Client, Failure> {
    reqwest::Client::builder().timeout(HTTP_TIMEOUT).redirect(reqwest::redirect::Policy::none()).https_only(!cfg!(test)).user_agent("pill").build().map_err(|_| Failure::Unread("an HTTPS client could not be made"))
}

/// In a test, the mock that stands in for each host.
#[cfg(test)]
static TEST_HOSTS: std::sync::Mutex<std::collections::BTreeMap<String, String>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// `url` as it is called: itself; in a test, its host's mock.
fn endpoint(url: &str) -> String {
    #[cfg(test)]
    {
        let rest = url.strip_prefix("https://").unwrap_or(url);
        let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
        if let Some(base) = TEST_HOSTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(host) {
            return format!("{base}/{path}");
        }
    }
    url.to_owned()
}

/// Posts `form` to `url`: its status, and its answer's JSON (null where it
/// is none), at most [`BODY_MOST`] of it read.
async fn post(http: &reqwest::Client, url: &str, form: &[(&str, &str)]) -> Result<(u16, Value), Failure> {
    // The node's HTTP client has no `form` feature: a URL's own query is
    // written the same way.
    let body = reqwest::Url::parse_with_params("https://form.invalid/", form).ok().and_then(|url| url.query().map(str::to_owned)).ok_or(Failure::Unread("the sign-in's request could not be made"))?;
    let request = http.post(endpoint(url)).header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded").header(reqwest::header::ACCEPT, "application/json").body(body);
    let mut response = request.send().await.map_err(|err| Failure::Unread(if err.is_timeout() { "the service did not answer in time" } else { "the service could not be reached" }))?;
    let status = response.status().as_u16();
    let mut read = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Failure::Unread("the service's answer could not be read"))? {
        if read.len() + chunk.len() > BODY_MOST {
            return Err(Failure::Unread("the service's answer is too long"));
        }
        read.extend_from_slice(&chunk);
    }
    let json = serde_json::from_slice(&read).unwrap_or(Value::Null);
    read.iter_mut().for_each(|byte| *byte = 0);
    Ok((status, json))
}

/// [`post`], its answer's JSON on success, else the service's error code.
async fn ask(http: &reqwest::Client, url: &str, form: &[(&str, &str)]) -> Result<Value, Failure> {
    let (status, json) = post(http, url, form).await?;
    // Some services say `authorization_pending` with a 200.
    if let Some(code) = json.get("error").and_then(Value::as_str).filter(|code| !code.is_empty()) {
        return Err(Failure::Said(clean_code(code)));
    }
    if !(200..300).contains(&status) {
        return Err(Failure::Said(format!("http_{status}")));
    }
    if json.is_object() { Ok(json) } else { Err(Failure::Unread("the service answered something that is no sign-in's")) }
}

/// A value of an answer: present, one line, never too long.
fn text(json: &Value, key: &str) -> Option<String> {
    json.get(key).and_then(Value::as_str).filter(|value| !value.is_empty() && value.len() <= VALUE_MOST && !value.chars().any(char::is_control)).map(str::to_owned)
}

/// What a device sign-in starts with (RFC 8628 §3.2).
struct Device {
    device_code: String,
    user_code: String,
    /// The page to approve on: the complete one (the code already in it)
    /// over the plain one, `https` alone.
    page: String,
    expires_in: u64,
    interval: u64,
}

async fn start_device(http: &reqwest::Client, oauth: &OauthDeviceRun) -> Result<Device, Failure> {
    let scope = oauth.scopes.join(" ");
    let mut form = vec![("client_id", oauth.client_id.as_str())];
    if !scope.is_empty() {
        form.push(("scope", &scope));
    }
    let said = ask(http, &oauth.device_url, &form).await?;
    let page = ["verification_uri_complete", "verification_uri"].iter().find_map(|key| text(&said, key).and_then(|url| verification_uri_check(&url)));
    let seconds = |key: &str| number(&said, key).and_then(|n| u64::try_from(n).ok()).filter(|n| *n > 0);
    let (Some(device_code), Some(user_code), Some(page)) = (text(&said, "device_code"), text(&said, "user_code"), page) else {
        return Err(Failure::Unread("the service gave no code, or no page to enter it on"));
    };
    Ok(Device {
        device_code,
        user_code,
        page,
        // A garbled answer never runs past the live sign-in's own limit.
        expires_in: seconds("expires_in").unwrap_or(EXPIRES_IN_DEFAULT).min(OWNER_STEP_SESSION_MAX_MS / 1000),
        interval: seconds("interval").unwrap_or(INTERVAL_LEAST).clamp(INTERVAL_LEAST, INTERVAL_MOST),
    })
}

/// One poll for the token (RFC 8628 §3.4): a bearer token alone, since a
/// program is given nothing but it.
async fn poll_token(http: &reqwest::Client, oauth: &OauthDeviceRun, device_code: &str) -> Result<String, Failure> {
    let said = ask(http, &oauth.token_url, &[("grant_type", DEVICE_GRANT), ("device_code", device_code), ("client_id", &oauth.client_id)]).await?;
    if said.get("token_type").is_some_and(|kind| !kind.as_str().is_some_and(|kind| kind.eq_ignore_ascii_case("bearer"))) {
        return Err(Failure::Said("unsupported_token_type".into()));
    }
    // One too short to scrub from what a run prints is never kept.
    text(&said, "access_token").filter(|token| token.len() >= MIN_SECRET_LEN).ok_or_else(|| Failure::Said("no_access_token".into()))
}

/// The token revoked at the service (RFC 7009), where it names an address
/// for it: whether it was.
async fn revoke(http: &reqwest::Client, oauth: &OauthDeviceRun, token: &str) -> bool {
    let Some(url) = &oauth.revoke_url else { return true };
    matches!(post(http, url, &[("client_id", oauth.client_id.as_str()), ("token", token)]).await, Ok((status, _)) if (200..300).contains(&status))
}

/// The run's sign-in, checked again here: its addresses on hosts the
/// manifest's network names, and its token's variable one of the profile's
/// secrets, given to the program in its environment.
fn checked(run: &IntegrationRunSpec) -> Result<&OauthDeviceRun, String> {
    let oauth = run.oauth_device.as_ref().ok_or("this run does not sign in with a device code")?;
    oauth_device_run_check(oauth, &run.allowed_hosts)?;
    if !run.secret_envs.contains(&oauth.token_env) || run.file_secret_envs.contains(&oauth.token_env) {
        return Err(format!("{} is not one of the profile's secrets", oauth.token_env));
    }
    Ok(oauth)
}

impl Runner {
    /// A live OAuth device sign-in for the owner
    /// ([`pill_proto::integrations_exec::IntegrationOp::OwnerStepStart`] of
    /// a run with `oauth_device`): no program is started. The flow runs in
    /// a task of its own under the hub's session id, its code and page read
    /// by the owner's screen as any live sign-in's.
    pub(super) async fn oauth_device_sign_in_start(&self, session_id: &str, run: &IntegrationRunSpec, timeout_ms: u64) -> IntegrationResult {
        let oauth = match checked(run) {
            Ok(oauth) => oauth.clone(),
            Err(why) => return refused(&why),
        };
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
        let forms: Vec<String> = kept.into_values().collect();
        let native = match self.owner_step_native(session_id, run, &forms) {
            Ok(native) => native,
            Err(refusal) => return *refusal,
        };
        let wait = Duration::from_millis(timeout_ms.clamp(1_000, OWNER_STEP_SESSION_MAX_MS));
        let runner = self.clone();
        let run = run.clone();
        tokio::spawn(async move {
            // Ended however the task ends: a panic or a drop leaves no
            // session running that counts toward the cap.
            let native = Ending(Arc::new(native));
            match runner.oauth_device_sign_in(&native.0, &run, &oauth, wait, wipes).await {
                Ok(()) => native.0.end(OwnerStepSessionState::Done, Some(0), None),
                Err((state, why)) => native.0.end(state, (state == OwnerStepSessionState::Failed).then_some(1), why),
            }
        });
        IntegrationResult::OwnerStepStarted { session_id: session_id.to_owned() }
    }

    /// The device flow, to its end: the token kept, or how it ended
    /// otherwise. `wipes`: how often its profile was wiped as it started
    /// ([`wipes_of`]); wiped since, the service is asked nothing more,
    /// nothing is kept, and it ends as called off, whatever was answered.
    async fn oauth_device_sign_in(&self, native: &NativeSession, run: &IntegrationRunSpec, oauth: &OauthDeviceRun, wait: Duration, wipes: u64) -> Result<(), (OwnerStepSessionState, Option<String>)> {
        let removed = || (wipes_of(self, &run.integration_id, &run.profile) != wipes).then(|| (OwnerStepSessionState::Cancelled, Some(PROFILE_REMOVED.to_owned())));
        let failed = |why: String| removed().unwrap_or((OwnerStepSessionState::Failed, Some(why)));
        let called_off = || removed().unwrap_or((OwnerStepSessionState::Cancelled, None));
        let expired = || removed().unwrap_or((OwnerStepSessionState::Expired, None));
        let mut cancel = native.cancelled();
        // Asked before each step at the service and before the token is
        // kept: its profile gone, called off, or no screen waiting.
        let still_wanted = || match removed() {
            Some(ended) => Err(ended),
            None if native.called_off() => Err(called_off()),
            None if native.forgotten() => Err((OwnerStepSessionState::Cancelled, Some("no screen was waiting for it any more".into()))),
            None => Ok(()),
        };
        let deadline = tokio::time::Instant::now() + wait;
        let http = client().map_err(|failure| failed(failure.say()))?;
        still_wanted()?;
        let device = tokio::select! {
            biased;
            _ = cancel.changed() => return Err(called_off()),
            device = start_device(&http, oauth) => device,
        }
        .map_err(|failure| failed(format!("The sign-in could not start: {}", failure.say())))?;
        native.hide(&device.device_code);
        still_wanted()?;
        native.say(
            &format!("Open {} and confirm the code {}.\n", device.page, device.user_code),
            OwnerStepParsed { device_code: Some(device.user_code.clone()), verification_uri: Some(device.page.clone()), expires_in_secs: Some(device.expires_in), ..OwnerStepParsed::default() },
        );
        let deadline = deadline.min(tokio::time::Instant::now() + Duration::from_secs(device.expires_in));
        let mut interval = device.interval;
        let token = loop {
            tokio::select! {
                biased;
                _ = cancel.changed() => return Err(called_off()),
                () = tokio::time::sleep_until(deadline) => return Err(expired()),
                () = tokio::time::sleep(INTERVAL_UNIT * u32::try_from(interval).unwrap_or(u32::MAX)) => {}
            }
            still_wanted()?;
            // Called off while the service is asked: never waited out.
            let said = tokio::select! {
                biased;
                _ = cancel.changed() => return Err(called_off()),
                said = poll_token(&http, oauth, &device.device_code) => said,
            };
            match said {
                Ok(token) => break token,
                Err(Failure::Said(code)) if code == "authorization_pending" => {}
                Err(Failure::Said(code)) if code == "slow_down" => interval = (interval + SLOW_DOWN).min(INTERVAL_MOST),
                Err(Failure::Said(code)) if code == "expired_token" => return Err(expired()),
                Err(Failure::Said(code)) if code == "access_denied" => return Err(failed("The sign-in was turned down on its page".into())),
                // Unreached or busy: asked again until the code runs out.
                Err(failure) if failure.transient() => {}
                Err(failure) => return Err(failed(format!("The sign-in did not finish: {}", failure.say()))),
            }
        };
        native.hide(&token);
        let kept = {
            let _turn = self.profile_lock(&run.integration_id, &run.profile).lock_owned().await;
            // A wipe counts under this same lock, so a wiped profile's file
            // is never made again.
            // Closed again, in the turn it is kept in: it may have waited
            // minutes on its owner, and an adoption been left open since.
            still_wanted()
                .and_then(|()| super::local_signin::close_open(self, &run.integration_id, &run.profile).map_err(failed))
                .and_then(|()| self.keep_token(run, &oauth.token_env, Some(&token)).map_err(failed))
        };
        if let Err(ended) = kept {
            // A token no profile keeps is not left working at the service;
            // its answer is not waited for.
            let oauth = oauth.clone();
            tokio::spawn(async move { revoke(&http, &oauth, &token).await });
            return Err(ended);
        }
        native.say("Signed in.\n", OwnerStepParsed::default());
        Ok(())
    }

    /// `token` kept under `token_env` with the profile's other secrets, or,
    /// with none, that one forgotten (the profile's lock held).
    fn keep_token(&self, run: &IntegrationRunSpec, token_env: &str, token: Option<&str>) -> Result<(), String> {
        let file = self.secrets_file(&run.integration_id, &run.profile)?;
        let mut kept = read_secrets(&file)?;
        match token {
            Some(token) => kept.insert(token_env.to_owned(), token.to_owned()),
            None => kept.remove(token_env),
        };
        self.write_secrets(&file, &kept)
    }

    /// The owner's sign-out of an OAuth device profile
    /// ([`pill_proto::integrations_exec::OwnerStep::Logout`] of a run with
    /// `oauth_device`): the token gone from the profile's secrets, then
    /// revoked at the service (best effort: it is forgotten here either
    /// way). The profile's lock is held for the first alone, so a service
    /// slow to answer holds up nothing else of the profile's. Its fields and
    /// folder stay.
    pub(super) async fn oauth_device_sign_out(&self, run: &IntegrationRunSpec) -> IntegrationResult {
        let oauth = match checked(run) {
            Ok(oauth) => oauth,
            Err(why) => return refused(&why),
        };
        let token = {
            let _turn = match self.sign_in_turn(&run.integration_id, &run.profile).await {
                Ok(turn) => turn,
                Err(why) => return refused(&why),
            };
            let kept = match self.secrets_file(&run.integration_id, &run.profile).and_then(|file| read_secrets(&file)) {
                Ok(kept) => kept,
                Err(why) => return refused(&why),
            };
            // With none kept nothing is written: a removed profile's file is
            // never made again.
            match kept.get(&oauth.token_env) {
                Some(token) => match self.keep_token(run, &oauth.token_env, None) {
                    Ok(()) => Some(token.clone()),
                    Err(why) => return refused(&why),
                },
                None => None,
            }
        };
        let mut told = "";
        if let Some(token) = token {
            let revoked = match client() {
                Ok(http) => revoke(&http, oauth, &token).await,
                Err(_) => false,
            };
            if !revoked {
                told = " The service could not be told; the sign-in was forgotten here.";
            }
        }
        IntegrationResult::Ran(IntegrationRunOutput { exit_code: Some(0), stdout: format!("Signed out.{told}\n"), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: String::new(), truncated: false, duration_ms: 0, live_view_url: None })
    }
}

#[cfg(all(test, unix))]
mod tests;
