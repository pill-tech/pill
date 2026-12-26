//! "Use existing sign-in" on a Connect sheet: a built-in's own CLI or app
//! already signed in on the machine chosen, looked for as the sheet opens
//! ([`DETECT`]) and, on the owner's one click, used for a profile
//! ([`ADOPT`]), which the owner may cancel while it is checked ([`CANCEL`]).
//!
//! All are the owner's alone, offered only where the hub says
//! `feat:local_signin_adopt`, and never kept for a replay. The source is
//! the hub's own word for the integration ([`LocalSigninSource::of_integration`]):
//! a client names the integration and never a source it does not have, nor
//! a path. The machine reads, copies and checks; what it answers is closed
//! ([`LocalSigninFault`]), and the words shown are written here.
//!
//! A profile is kept as signed in only on the machine's word that the
//! integration's live check passed with the copy, and whose sign-in it is
//! now is kept in that same write: never by the sheet, which may be closed
//! by then.

use std::time::Duration;

use pill_proto::integrations_exec::{local_signin_account, local_signin_attempt_ok, IntegrationOp, IntegrationResult, IntegrationRunSpec, LocalSigninFault, LocalSigninSource, LOCAL_SIGNIN_ADOPT_PRODUCT_FEATURE as FEATURE};
use pill_proto::{Actor, Applied, Output, ProfileAuthState, Rejected};
use serde_json::Value;

use super::{checked, checked_as, checked_ok, health, kind, opt_text, owner_only, plan_probe, probe, signed_in_again, target_of, Entry, Target, ANSWER_GRACE, EXEC_TIMEOUT_DEFAULT_MS, LOCAL_SIGNIN_CANCEL_COMMAND as CANCEL, LOCAL_SIGNIN_DETECT_COMMAND as DETECT, PAIR_STEP_MS};
use crate::way_in::WayIn;

#[cfg(doc)]
use super::LOCAL_SIGNIN_ADOPT_COMMAND as ADOPT;

/// Said where the hub does not offer it.
pub const NOT_OFFERED: &str = "using a sign-in already on a machine is not turned on in this hub";

/// The source of `entry`'s sign-in, held to the one a client names, if any:
/// a built-in's alone.
fn source_of(entry: &Entry, named: Option<&Value>) -> Result<LocalSigninSource, String> {
    let own = (entry.manifest.built_in && entry.package_dir.is_none()).then(|| LocalSigninSource::of_integration(&entry.id)).flatten();
    let source = own.ok_or_else(|| format!("{} has no sign-in of its own to look for on a machine", entry.name()))?;
    match named {
        None | Some(Value::Null) => Ok(source),
        Some(said) if serde_json::from_value::<LocalSigninSource>(said.clone()).is_ok_and(|said| said == source) => Ok(source),
        Some(_) => Err(format!("that is not {}'s own sign-in", entry.name())),
    }
}

/// The way in an adopted profile signs in with: the source's own, else,
/// where the integration has several, the one a pasted token goes in
/// (`auth.legacy_provider`), which is what a copied one is sealed as. None
/// where it has one alone.
fn way_of(entry: &Entry, source: LocalSigninSource) -> Option<&str> {
    let auth = &entry.manifest.auth;
    source.provider().or_else(|| auth.legacy_provider.as_deref().filter(|_| auth.providers.len() > 1))
}

/// An access key adopted with its ID sealed beside it: a run of a profile
/// that keeps no typed ID is given the sealed one. Nothing where the
/// profile types its own, or signs in another way.
pub(super) fn plan_sealed_fields(entry: &Entry, provider: Option<&str>, run: &mut IntegrationRunSpec) {
    let Ok(source) = source_of(entry, None) else { return };
    if source.provider() != provider {
        return;
    }
    for name in source.sealed_envs().iter().filter(|name| source.typed_envs().contains(name)) {
        if !run.profile_env.contains_key(*name) && !run.env_defaults.contains_key(*name) && !run.secret_envs.iter().any(|kept| kept == name) {
            run.secret_envs.push((*name).to_owned());
        }
    }
}

/// What the machine is asked for an adoption: the profile's own live check,
/// to be run with the copy.
fn plan_adopt(target: &Target, source: LocalSigninSource, attempt: String) -> Result<IntegrationOp, String> {
    let entry = &target.entry;
    if !source.adopts() {
        return Err(format!("{} signs in by its own permission on this machine, not by a copy", entry.name()));
    }
    let row = target.row.as_ref().ok_or("name the `profile_id`")?;
    let way = way_of(entry, source);
    if way.is_some() && entry.provider_of(Some(row)) != way {
        return Err(format!("that profile signs in another way: add a new {} profile to use the sign-in on its machine", entry.name()));
    }
    let IntegrationOp::Probe { run, timeout_ms, expect_json, .. } = plan_probe(entry, Some(row), EXEC_TIMEOUT_DEFAULT_MS)? else { return Err("it has no check to run".into()) };
    if source.typed_envs().iter().any(|name| run.profile_env.contains_key(*name)) {
        return Err(format!("that profile keeps values of its own: add a new {} profile to use the sign-in on its machine", entry.name()));
    }
    Ok(IntegrationOp::ProfileLocalSigninAdopt { run, source, timeout_ms, expect_json, attempt })
}

/// Why a sign-in was not used, and what to do about it on the sheet.
struct Said {
    /// What happened: said on the profile's own page too.
    what: String,
    /// What to do next, of the sheet it is read on alone ("below" is nowhere
    /// else).
    next: String,
}

impl Said {
    fn whole(&self) -> String {
        [self.what.as_str(), self.next.as_str()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
    }
}

/// `machine` is where the sign-in is, by name: the sheet may be open on a
/// phone.
fn fault_words(name: &str, machine: &str, source: LocalSigninSource, fault: LocalSigninFault) -> Said {
    let label = source.label();
    let below = format!("Sign in to {name} below.");
    let (what, next) = match fault {
        LocalSigninFault::Rejected => (format!("The {label} sign-in on {machine} has expired or was revoked."), "Renew it there, or sign in below.".to_owned()),
        LocalSigninFault::Unreachable => (format!("Pill couldn't reach {name} to check that sign-in."), "Check again, or sign in below.".to_owned()),
        LocalSigninFault::CheckFailed => (format!("Pill couldn't check the {label} sign-in on {machine}."), "Check again, or sign in below.".to_owned()),
        LocalSigninFault::NotFound => (format!("The {label} sign-in is no longer on {machine}."), below),
        LocalSigninFault::Unreadable => (format!("Pill couldn't safely read the {label} sign-in on {machine}."), below),
        LocalSigninFault::NotInstalled => (format!("{name} is not installed on {machine}."), "Check again to add it, or sign in below.".to_owned()),
        LocalSigninFault::NotKept => (format!("That sign-in works, but Pill couldn't keep it on {machine}."), "Check again, or sign in below.".to_owned()),
        LocalSigninFault::Removed => ("That profile was removed before its sign-in finished.".to_owned(), String::new()),
        LocalSigninFault::Cancelled => ("Sign-in was canceled before it finished.".to_owned(), String::new()),
        LocalSigninFault::Unsupported | LocalSigninFault::Unknown => (format!("{machine} can't use its {label} sign-in."), below),
    };
    Said { what, next }
}

/// The press named, if any ([`local_signin_attempt_ok`]).
fn attempt_of(args: &Value) -> Result<Option<String>, Rejected> {
    match opt_text(args, "attempt")? {
        Some(attempt) if !local_signin_attempt_ok(&attempt) => Err(Rejected::invalid("`attempt` is 8 to 64 letters, digits and hyphens")),
        attempt => Ok(attempt),
    }
}

/// [`CANCEL`]: the machine is told, and says whether it was in time. The
/// record is left alone: a press stopped changed nothing, and one that was
/// not is kept by its own answer ([`adopt`]).
async fn cancel(way: &WayIn, args: &Value) -> Result<Output, Rejected> {
    let attempt = attempt_of(args)?.ok_or_else(|| Rejected::invalid("name the `attempt` to cancel"))?;
    let target = target_of(way, args, true).await?;
    source_of(&target.entry, None).map_err(Rejected::invalid)?;
    let profile = target.row.as_ref().map(|row| row.slug.clone()).ok_or_else(|| Rejected::invalid("name the `profile_id`"))?;
    match ask(way, &target.node, IntegrationOp::ProfileLocalSigninCancel { integration_id: target.entry.id.clone(), profile, attempt }, PAIR_STEP_MS).await? {
        IntegrationResult::LocalSigninCancelled { stopped } => Ok(Output::IntegrationLocalSigninCancelled { stopped }),
        IntegrationResult::Refused { reason } => Err(Rejected::Failed { error: reason }),
        other => Err(Rejected::Failed { error: format!("the machine answered something else: {}", kind(&other)) }),
    }
}

/// [`DETECT`], [`ADOPT`] and [`CANCEL`].
pub(super) async fn command(way: &WayIn, actor: &Actor, name: &str, args: &Value) -> Result<Applied, Rejected> {
    owner_only(way, actor, name).await?;
    if !way.offers_feature(FEATURE) {
        return Err(Rejected::invalid(NOT_OFFERED));
    }
    let output = match name {
        DETECT => detect(way, args).await?,
        CANCEL => cancel(way, args).await?,
        _ => adopt(way, actor, args).await?,
    };
    Ok(Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false })
}

async fn detect(way: &WayIn, args: &Value) -> Result<Output, Rejected> {
    if opt_text(args, "node_id")?.is_none() {
        return Err(Rejected::invalid("name the `node_id` to look on"));
    }
    let Target { entry, node, .. } = target_of(way, args, false).await?;
    let source = source_of(&entry, args.get("source")).map_err(Rejected::invalid)?;
    match ask(way, &node, IntegrationOp::LocalSigninDetect { integration_id: entry.id.clone(), source }, PAIR_STEP_MS).await? {
        IntegrationResult::LocalSigninDetected { found, account_hint, detail } => Ok(Output::IntegrationLocalSigninDetected {
            found,
            source_label: found.then(|| source.label().to_owned()),
            // Held to the same again, whatever an odd machine says.
            account_hint: account_hint.filter(|_| found).as_deref().and_then(local_signin_account),
            provider_hint: way_of(&entry, source).filter(|_| found).map(str::to_owned),
            detail: detail.filter(|_| found),
        }),
        IntegrationResult::Refused { reason } => Err(Rejected::Failed { error: reason }),
        other => Err(Rejected::Failed { error: format!("the machine answered something else: {}", kind(&other)) }),
    }
}

async fn ask(way: &WayIn, node: &pill_proto::NodeId, op: IntegrationOp, wait_ms: u64) -> Result<IntegrationResult, Rejected> {
    let files = way.files().ok_or_else(|| Rejected::Failed { error: "the hub is still starting: retry".into() })?;
    files.integration(node, op, Duration::from_millis(wait_ms) + ANSWER_GRACE).await.map_err(|error| Rejected::Failed { error })
}

async fn adopt(way: &WayIn, actor: &Actor, args: &Value) -> Result<Output, Rejected> {
    let target = target_of(way, args, true).await?;
    let source = source_of(&target.entry, args.get("source")).map_err(Rejected::invalid)?;
    let op = plan_adopt(&target, source, attempt_of(args)?.unwrap_or_default()).map_err(Rejected::invalid)?;
    // The read, then the check, each bounded on the machine.
    let (saved, account_label, fault) = match ask(way, &target.node, op, EXEC_TIMEOUT_DEFAULT_MS + PAIR_STEP_MS).await? {
        IntegrationResult::LocalSigninAdopted { adopted: true, saved, account_label, .. } => (saved, account_label, None),
        IntegrationResult::LocalSigninAdopted { fault, .. } => (Vec::new(), None, Some(fault.unwrap_or(LocalSigninFault::Unknown))),
        IntegrationResult::Refused { reason } => return Err(Rejected::Failed { error: reason }),
        other => return Err(Rejected::Failed { error: format!("the machine answered something else: {}", kind(&other)) }),
    };
    let Some(fault) = fault else {
        let account_label = account_label.as_deref().and_then(local_signin_account);
        signed_in_again(way, &target.entry, target.row.as_ref());
        // One that does not say whose it is clears the name of the one before.
        checked_as(way, &target, health::Found::Ok, Some(account_label.clone().unwrap_or_default())).await;
        checked_ok(way, &target.entry, target.row.as_ref());
        let saved_keys = saved.into_iter().filter(|name| source.sealed_envs().contains(&name.as_str())).collect();
        return Ok(Output::IntegrationLocalSigninAdopted { ok: true, saved_keys, account_label, error: None });
    };
    let machine = way.files().map_or_else(|| "that machine".to_owned(), |files| files.node_name(&target.node));
    let said = fault_words(target.entry.name(), &machine, source, fault);
    not_adopted(way, actor, &target, fault, &said.what).await;
    let error = said.whole();
    Ok(Output::IntegrationLocalSigninAdopted { ok: false, saved_keys: Vec::new(), account_label: None, error: Some(error) })
}

/// How a profile stands after a sign-in that was not used, `why` kept as
/// what its check said. One that read signed in keeps the sign-in it had,
/// and is checked with that, so it stays so only on a check of its own. Any
/// other is kept as what the check found; one not checked at all stays as it
/// was, and so does one whose press was canceled or that is gone.
async fn not_adopted(way: &WayIn, actor: &Actor, target: &Target, fault: LocalSigninFault, why: &str) {
    if matches!(fault, LocalSigninFault::Cancelled | LocalSigninFault::Removed) {
        return;
    }
    let usable = target.row.as_ref().is_some_and(|row| row.auth_state.usable());
    // A check that runs nothing (Tailscale's) proves nothing.
    let own = usable.then(|| plan_probe(&target.entry, target.row.as_ref(), EXEC_TIMEOUT_DEFAULT_MS).ok()).flatten().filter(|op| matches!(op, IntegrationOp::Probe { run, .. } if !run.argv.is_empty()));
    if let Some(op) = own {
        let found = probe(way, actor, &target.node, op).await.unwrap_or_else(|reason| IntegrationResult::Refused { reason });
        return checked(way, target, &found).await;
    }
    let broken = |state, transient| health::Found::Broken { state, transient, reason: why.to_owned() };
    let found = match fault {
        LocalSigninFault::NotInstalled => broken(ProfileAuthState::MissingBinary, false),
        // Said by the fault, never read back out of its words: it may pass.
        LocalSigninFault::Unreachable | LocalSigninFault::CheckFailed if usable => broken(ProfileAuthState::Unreachable, true),
        LocalSigninFault::Rejected if !usable => broken(ProfileAuthState::Expired, false),
        _ if usable => broken(ProfileAuthState::Unreachable, false),
        _ => return,
    };
    checked_as(way, target, found, None).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAULTS: [LocalSigninFault; 11] = [
        LocalSigninFault::NotFound,
        LocalSigninFault::Unreadable,
        LocalSigninFault::Rejected,
        LocalSigninFault::Unreachable,
        LocalSigninFault::CheckFailed,
        LocalSigninFault::NotInstalled,
        LocalSigninFault::NotKept,
        LocalSigninFault::Removed,
        LocalSigninFault::Cancelled,
        LocalSigninFault::Unsupported,
        LocalSigninFault::Unknown,
    ];

    /// The sheet may be open on a phone: the machine is said by its name,
    /// and what is kept for the profile's own page points nowhere "below".
    #[test]
    fn why_it_was_not_used_names_the_machine_and_stands_by_itself_on_the_profiles_page() {
        for fault in FAULTS {
            let said = fault_words("GitHub", "Abdullah\u{2019}s MacBook Pro", LocalSigninSource::GithubLocalConfig, fault);
            assert!(!said.whole().contains("this machine") && !said.whole().contains("  "), "{}", said.whole());
            assert!(said.what.ends_with('.') && !said.what.contains("below") && !said.what.contains("again"), "{}", said.what);
        }
        let said = |fault| fault_words("GitHub", "Studio", LocalSigninSource::GithubLocalConfig, fault).whole();
        assert_eq!(said(LocalSigninFault::Rejected), "The GitHub CLI sign-in on Studio has expired or was revoked. Renew it there, or sign in below.");
        assert_eq!(said(LocalSigninFault::CheckFailed), "Pill couldn't check the GitHub CLI sign-in on Studio. Check again, or sign in below.");
        assert_eq!(said(LocalSigninFault::Unreachable), "Pill couldn't reach GitHub to check that sign-in. Check again, or sign in below.");
        assert_eq!(said(LocalSigninFault::Cancelled), "Sign-in was canceled before it finished.");
    }
}
