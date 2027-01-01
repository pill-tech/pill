//! `channel.check`: what was pasted for a channel tried before any of it is
//! kept. The hub runs the plugin on its own ([`pill_plugin::host::Host::probe`]),
//! in a throwaway folder, with the secrets in memory only, and says how the
//! channel would be. Nothing is written to the record or the key store,
//! whatever the answer.
//!
//! Before anything is started, what the hub can tell itself is told: a
//! required field left blank (`missing_fields`), or keys or a line another
//! channel of the workspace already runs on (`conflict_in_use`): checking
//! those would start a second poller on a live channel's keys and could cut
//! it off. `ok` holds exactly when there is no `error_kind`.

use std::collections::BTreeMap;

use pill_plugin::host::ProbeError;
use pill_plugin::manifest::{AuthKind, Manifest};
use pill_plugin::protocol::{code, Health, HealthState, RpcError, ERROR_KINDS};
use pill_proto::{AccountLine, Channel, ChannelAddress, ChannelConflict, ChannelSettings, Output};
use serde_json::Value;

/// The longest `reason` is, in characters.
pub const REASON_MOST: usize = 240;
/// The longest `detail` is, in characters.
pub const DETAIL_MOST: usize = 2000;

/// What a check found, before it is said ([`Checked::output`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Checked {
    pub state: String,
    pub error_kind: Option<String>,
    pub reason: Option<String>,
    pub detail: Option<String>,
    pub missing: Vec<String>,
    pub invalid: Vec<String>,
    pub conflict: Option<ChannelConflict>,
    pub retry_after_ms: Option<u64>,
    pub account_label: Option<String>,
    pub own_address: Option<ChannelAddress>,
    pub tier: Option<pill_proto::tier::PluginTier>,
    pub lines: Vec<AccountLine>,
    pub chat_url: Option<String>,
}

impl Checked {
    /// A check that failed for `error_kind`, in `state`, for `reason`.
    pub fn failed(state: &str, error_kind: &str, reason: impl Into<String>) -> Checked {
        Checked { state: state.to_owned(), error_kind: Some(error_kind.to_owned()), reason: Some(reason.into()), ..Checked::default() }
    }

    /// As it is said: `ok` exactly when there is no `error_kind`, every
    /// `error_kind` one of the closed set, the reason plain and short.
    pub fn output(self) -> Output {
        let error_kind = self.error_kind.map(|kind| if ERROR_KINDS.contains(&kind.as_str()) { kind } else { "provider_error".to_owned() });
        // A state that is not working always names its trouble.
        let error_kind = match (error_kind, self.state.as_str()) {
            (None, "needs_setup") => Some("auth_failed".to_owned()),
            (None, "failing") => Some("provider_error".to_owned()),
            (None, "invalid") => Some("invalid_settings".to_owned()),
            (kind, _) => kind,
        };
        Output::ChannelChecked(Box::new(pill_proto::ChannelChecked {
            ok: error_kind.is_none(),
            state: self.state,
            error_kind,
            reason: self.reason.map(|reason| plain(&reason, REASON_MOST)).filter(|reason| !reason.is_empty()),
            detail: self.detail.map(|detail| plain(&detail, DETAIL_MOST)).filter(|detail| !detail.is_empty()),
            missing: self.missing,
            invalid: self.invalid,
            conflict: self.conflict,
            retry_after_ms: self.retry_after_ms,
            account_label: self.account_label.map(|label| plain(&label, 200)).filter(|label| !label.is_empty()),
            own_address: self.own_address,
            tier: self.tier,
            lines: self.lines,
            chat_url: self.chat_url.filter(|url| pill_proto::places::check_setup_url(url).is_ok()),
        }))
    }
}

/// Words on one line, without control characters, at most `most`
/// characters (cut on a character, with `…`).
pub fn plain(words: &str, most: usize) -> String {
    let one: String = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let one: String = one.chars().filter(|c| !c.is_control()).collect();
    if one.chars().count() <= most {
        return one;
    }
    let mut cut: String = one.chars().take(most.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// The auth fields a member pastes a value for: never a pairing step or a
/// webhook's secret.
fn pasted_field(kind: AuthKind) -> bool {
    matches!(kind, AuthKind::Secret | AuthKind::Oauth)
}

/// The required fields left blank: auth fields with no value (pasted, or
/// kept for the channel), then settings with no value and no default.
pub fn missing_fields(manifest: &Manifest, settings: &ChannelSettings, secrets: &BTreeMap<String, String>) -> Vec<String> {
    let mut missing = Vec::new();
    for field in manifest.auth.iter().filter(|field| field.required && pasted_field(field.kind)) {
        if secrets.get(&field.name).is_none_or(|value| value.trim().is_empty()) {
            missing.push(field.name.clone());
        }
    }
    for setting in manifest.settings.iter().filter(|setting| setting.required) {
        let set = settings.adapter.get(&setting.name).is_some_and(given);
        if !set && setting.default.as_ref().is_none_or(|default| !given(default)) {
            missing.push(setting.name.clone());
        }
    }
    missing
}

/// Whether a check's settings are the ones a running channel runs on: each
/// as the plugin would take it (left blank, its manifest's default), text
/// trimmed and an address without its trailing `/`. A setting the manifest
/// does not name counts as given. Anything else, a changed `base_url` say,
/// is not the live channel's to answer for.
pub fn same_settings(manifest: &Manifest, check: &ChannelSettings, live: &ChannelSettings) -> bool {
    let url = |name: &str| manifest.settings.iter().any(|setting| setting.name == name && setting.kind == "url");
    let taken = |settings: &ChannelSettings, name: &str| -> Option<Value> {
        let value = settings.adapter.get(name).filter(|value| given(value)).cloned().or_else(|| manifest.settings.iter().find(|setting| setting.name == name).and_then(|setting| setting.default.clone()).filter(given))?;
        Some(match value {
            Value::String(text) if url(name) => Value::String(text.trim().trim_end_matches('/').to_owned()),
            Value::String(text) => Value::String(text.trim().to_owned()),
            other => other,
        })
    };
    let mut names: Vec<&str> = manifest.settings.iter().map(|setting| setting.name.as_str()).collect();
    names.extend(check.adapter.keys().map(String::as_str));
    names.extend(live.adapter.keys().map(String::as_str));
    names.into_iter().all(|name| taken(check, name) == taken(live, name))
}

/// Whether a setting's value says something.
fn given(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::String(text) => !text.trim().is_empty(),
        _ => true,
    }
}

/// The words a missing field is named by, for the member: its label, else
/// its name.
pub fn missing_words(manifest: &Manifest, missing: &[String]) -> String {
    let label = |name: &String| {
        let auth = manifest.auth.iter().find(|field| &field.name == name).map(|field| field.label.clone());
        let setting = manifest.settings.iter().find(|setting| &setting.name == name).map(|setting| setting.label.clone());
        auth.or(setting).filter(|label| !label.trim().is_empty()).unwrap_or_else(|| name.clone())
    };
    let labels: Vec<String> = missing.iter().map(label).collect();
    format!("Fill in {}.", labels.join(", "))
}

/// A line as it is compared: digits and a leading `+` for a phone, else
/// lowercase and trimmed.
pub fn line_key(address: &str) -> String {
    let address = address.trim();
    let digits: String = address.chars().filter(|c| c.is_ascii_digit()).collect();
    let phone_like = !digits.is_empty() && address.chars().all(|c| c.is_ascii_digit() || " +-().".contains(c));
    if phone_like {
        format!("+{}", digits.trim_start_matches('0'))
    } else {
        address.to_lowercase()
    }
}

/// The line a channel sends from, as it is compared: its own address, else
/// the setting that picks it (`line_setting`).
pub fn line_of(channel: &Channel, line_setting: Option<&str>) -> Option<String> {
    let set = line_setting.and_then(|name| channel.settings.adapter.get(name)).and_then(Value::as_str).filter(|text| !text.trim().is_empty());
    channel.own_address.as_ref().map(|own| own.address.as_str()).or(set).map(line_key)
}

/// Another channel of the workspace on the same plugin that runs on these
/// keys or this line already, by name: `secrets` are the values to check,
/// by auth name, and `kept` gives another channel's kept value for one of
/// its auth names. The values are compared in memory and never said.
pub fn workspace_conflict<'a>(
    manifest: &Manifest,
    plugin: &str,
    except: Option<&str>,
    channels: &'a [Channel],
    settings: &ChannelSettings,
    secrets: &BTreeMap<String, String>,
    kept: impl Fn(&Channel, &str) -> Option<String>,
) -> Option<&'a Channel> {
    let line_setting = manifest.capabilities.line_setting.as_deref();
    let line = line_setting.and_then(|name| settings.adapter.get(name)).and_then(Value::as_str).filter(|text| !text.trim().is_empty()).map(line_key);
    let keyed: Vec<&str> = manifest.auth.iter().filter(|field| field.kind == AuthKind::Secret).map(|field| field.name.as_str()).collect();
    channels.iter().filter(|other| other.plugin.as_deref() == Some(plugin) && Some(other.name.as_str()) != except).find(|other| {
        let same_line = line.as_ref().is_some_and(|line| line_of(other, line_setting).as_ref() == Some(line));
        let same_keys = keyed.iter().any(|name| {
            let Some(mine) = secrets.get(*name).map(|value| value.trim()).filter(|value| !value.is_empty()) else { return false };
            kept(other, name).is_some_and(|theirs| pill_plugin::same(theirs.trim().as_bytes(), mine.as_bytes()))
        });
        same_line || same_keys
    })
}

/// What a plugin's `health` said, as a check: its own `error_kind` where it
/// named one, else what its state means.
pub fn from_health(health: Health) -> Checked {
    let state = health.state.as_str().to_owned();
    // A plugin's words are its own: only a kind of the closed set is kept.
    let named = health.error_kind.clone().filter(|kind| ERROR_KINDS.contains(&kind.as_str()));
    let error_kind = match health.state {
        HealthState::Ok => named,
        // Working, with something to know: only trouble it names makes it
        // not ok (a poller already on the keys, a limit hit).
        HealthState::Degraded => named,
        HealthState::NeedsSetup => Some(named.unwrap_or_else(|| "auth_failed".to_owned())),
        HealthState::Failing => Some(named.unwrap_or_else(|| "provider_error".to_owned())),
    };
    let conflict = (error_kind.as_deref() == Some("conflict_in_use")).then(|| ChannelConflict { kind: "other_program".into(), channel: None });
    let reason = health.reason.clone().or_else(|| match error_kind.as_deref() {
        Some("auth_failed") => Some("The provider refused these keys.".to_owned()),
        Some("conflict_in_use") => Some("Another program is using these keys.".to_owned()),
        Some("rate_limited") => Some("The provider asked to slow down. Try again shortly.".to_owned()),
        Some("unreachable") => Some("The provider could not be reached.".to_owned()),
        Some(_) => Some("The provider answered with an error.".to_owned()),
        None => None,
    });
    Checked {
        state,
        error_kind,
        reason,
        detail: health.detail,
        missing: Vec::new(),
        invalid: health.invalid,
        conflict,
        retry_after_ms: health.retry_after_ms,
        account_label: health.account_label,
        own_address: health.own_address.map(|own| ChannelAddress { kind: own.kind.as_str().to_owned(), address: own.address }),
        tier: health.tier,
        lines: health
            .lines
            .into_iter()
            .map(|line| AccountLine { address: line.address, kind: line.kind.as_str().to_owned(), label: line.label, shared: line.shared, status: line.status.map(|status| pill_plugin::protocol::line_status(Some(&status))), in_use_by: None })
            .collect(),
        chat_url: health.chat_url,
    }
}

/// Why a probe said nothing of the provider, as a check. A plugin that
/// refused the settings names the fields where it can
/// (`error.data.invalid`).
pub fn from_probe_error(error: ProbeError) -> Checked {
    match error {
        ProbeError::Manifest(why) | ProbeError::Spawn(why) => Checked { detail: Some(why), ..Checked::failed("failing", "plugin_failed", "The channel's plugin could not be started.") },
        ProbeError::TimedOut => Checked::failed("failing", "plugin_failed", "The channel's plugin did not answer in time."),
        ProbeError::NotCheckable => Checked::failed("failing", "plugin_failed", "This plugin cannot check credentials before saving."),
        ProbeError::Health(err) => Checked { detail: Some(err.message), ..Checked::failed("failing", "plugin_failed", "The channel's plugin did not say how it is.") },
        ProbeError::Configure(err) => from_refusal(err),
    }
}

/// A `configure` the plugin refused.
fn from_refusal(err: RpcError) -> Checked {
    let data = err.data.clone().unwrap_or(Value::Null);
    let invalid: Vec<String> = data.get("invalid").and_then(Value::as_array).map(|names| names.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default();
    let retry_after_ms = data.get("retry_after_ms").and_then(Value::as_u64);
    let (state, kind, reason) = match err.code {
        code::INVALID_PARAMS => ("invalid", "invalid_settings", "Some settings are not right."),
        code::AUTH_FAILED => ("needs_setup", "auth_failed", "The provider refused these keys."),
        code::RATE_LIMITED => ("failing", "rate_limited", "The provider asked to slow down. Try again shortly."),
        code::PROVIDER => ("failing", "provider_error", "The provider answered with an error."),
        code::UNREACHABLE => ("failing", "unreachable", "The provider could not be reached."),
        _ => ("failing", "plugin_failed", "The channel's plugin stopped while checking."),
    };
    Checked { detail: Some(err.message), invalid, retry_after_ms, ..Checked::failed(state, kind, reason) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_plugin::protocol::{AccountLine as PluginLine, Target};

    fn checked(output: Output) -> serde_json::Value {
        serde_json::to_value(output).unwrap()
    }

    /// A built-in's folder, each path whole, for the merge train's guard of what tests read.
    fn folder_of(id: &str) -> std::path::PathBuf {
        match id {
            "linq" => std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/linq"),
            "photon" => std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/photon"),
            "telegram" => std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/telegram"),
            "whatsapp" => std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/whatsapp"),
            _ => panic!("{id}: give its folder a line here and in RUNTIME_READS"),
        }
    }

    fn manifest(dir: &str) -> Manifest {
        pill_plugin::manifest::Package::open(&folder_of(dir)).unwrap().manifest
    }

    #[test]
    fn ok_holds_exactly_when_there_is_no_error_kind() {
        let healths = [
            Health::of(HealthState::Ok, None),
            Health::of(HealthState::Degraded, Some("two lines: pick one".into())),
            Health { error_kind: Some("conflict_in_use".into()), ..Health::of(HealthState::Degraded, Some("409".into())) },
            Health::of(HealthState::NeedsSetup, None),
            Health::of(HealthState::Failing, None),
            Health { error_kind: Some("nonsense".into()), ..Health::of(HealthState::Failing, None) },
        ];
        for health in healths {
            let said = checked(from_health(health.clone()).output());
            assert_eq!(said["ok"].as_bool().unwrap(), said.get("error_kind").is_none(), "{said}");
            if let Some(kind) = said.get("error_kind") {
                assert!(ERROR_KINDS.contains(&kind.as_str().unwrap()), "{said}");
            }
            if matches!(health.state, HealthState::NeedsSetup | HealthState::Failing) {
                assert!(said.get("error_kind").is_some(), "{said}");
            }
        }
        // Degraded with good keys: ok, the warning in the reason.
        let said = checked(from_health(Health::of(HealthState::Degraded, Some("two lines: pick one".into()))).output());
        assert_eq!((said["ok"].clone(), said["state"].clone(), said["reason"].clone()), (json(true), json("degraded"), json("two lines: pick one")));
        // A poller on the keys already: another program.
        let said = checked(from_health(Health { error_kind: Some("conflict_in_use".into()), ..Health::of(HealthState::Degraded, Some("409".into())) }).output());
        assert_eq!(said["conflict"], serde_json::json!({ "kind": "other_program" }));
        // A hand-installed plugin's own words are never passed on: a line's
        // state is one of four, an unknown kind on a working health is none.
        let health = Health { lines: vec![PluginLine { address: "+15550000001".into(), kind: pill_plugin::manifest::Address::Phone, label: None, shared: false, status: Some("Super-Active!!".into()) }], error_kind: Some("weird".into()), ..Health::of(HealthState::Ok, None) };
        let said = checked(from_health(health).output());
        assert_eq!((said["ok"].clone(), said["lines"][0]["status"].clone()), (json(true), json("unknown")), "{said}");
        let said = checked(from_probe_error(ProbeError::NotCheckable).output());
        assert_eq!((said["error_kind"].clone(), said["reason"].clone()), (json("plugin_failed"), json("This plugin cannot check credentials before saving.")));
        // An unknown kind is a provider's error, never passed on raw.
        let said = checked(from_health(Health { error_kind: Some("nonsense".into()), ..Health::of(HealthState::Failing, None) }).output());
        assert_eq!(said["error_kind"], "provider_error");
        // Invalid always names one.
        let said = checked(Checked { state: "invalid".into(), ..Checked::default() }.output());
        assert_eq!((said["ok"].clone(), said["error_kind"].clone()), (json(false), json("invalid_settings")));
    }

    fn json<T: serde::Serialize>(value: T) -> serde_json::Value {
        serde_json::to_value(value).unwrap()
    }

    #[test]
    fn what_the_plugin_found_is_said_whole_and_the_reason_is_short_and_plain() {
        let health = Health {
            account_label: Some("@pill_bot".into()),
            own_address: Some(Target { kind: pill_plugin::manifest::Address::UserId, address: "100".into() }),
            chat_url: Some("https://t.me/pill_bot".into()),
            lines: vec![PluginLine { address: "+15550000001".into(), kind: pill_plugin::manifest::Address::Phone, label: None, shared: true, status: Some("active".into()) }],
            ..Health::of(HealthState::Ok, Some(format!("line one\nline two {}", "x".repeat(400))))
        };
        let said = checked(from_health(health).output());
        assert_eq!(said["account_label"], "@pill_bot");
        assert_eq!(said["own_address"], serde_json::json!({ "kind": "user_id", "address": "100" }));
        assert_eq!(said["chat_url"], "https://t.me/pill_bot");
        assert_eq!(said["lines"][0], serde_json::json!({ "address": "+15550000001", "kind": "phone", "shared": true, "status": "active" }));
        let reason = said["reason"].as_str().unwrap();
        assert!(reason.chars().count() <= REASON_MOST && !reason.contains('\n') && reason.starts_with("line one line two"), "{reason}");
        // A chat address that is not an https page is never passed on.
        let said = checked(from_health(Health { chat_url: Some("javascript:alert(1)".into()), ..Health::default() }).output());
        assert!(said.get("chat_url").is_none());
    }

    #[test]
    fn a_probe_that_said_nothing_of_the_provider_is_the_plugins_fault_or_its_refusal() {
        for (error, kind, state) in [
            (ProbeError::TimedOut, "plugin_failed", "failing"),
            (ProbeError::Spawn("pill-x is not on this machine".into()), "plugin_failed", "failing"),
            (ProbeError::Manifest("not sound".into()), "plugin_failed", "failing"),
            (ProbeError::Health(RpcError::new(-32000, "the plugin's process ended")), "plugin_failed", "failing"),
            (ProbeError::Configure(RpcError::new(code::AUTH_FAILED, "401")), "auth_failed", "needs_setup"),
            (ProbeError::Configure(RpcError::new(-32000, "the plugin's process ended")), "plugin_failed", "failing"),
        ] {
            let said = checked(from_probe_error(error).output());
            assert_eq!((said["ok"].clone(), said["error_kind"].clone(), said["state"].clone()), (json(false), json(kind), json(state)), "{said}");
        }
        let refused = RpcError { code: code::INVALID_PARAMS, message: "plan \"gold\" is not one".into(), data: Some(serde_json::json!({ "invalid": ["plan"] })) };
        let said = checked(from_probe_error(ProbeError::Configure(refused)).output());
        assert_eq!((said["error_kind"].clone(), said["state"].clone(), said["invalid"].clone()), (json("invalid_settings"), json("invalid"), serde_json::json!(["plan"])));
        assert_eq!(said["detail"], "plan \"gold\" is not one");
        let limited = RpcError { code: code::RATE_LIMITED, message: "429".into(), data: Some(serde_json::json!({ "retry_after_ms": 3000 })) };
        let said = checked(from_probe_error(ProbeError::Configure(limited)).output());
        assert_eq!((said["error_kind"].clone(), said["retry_after_ms"].clone()), (json("rate_limited"), json(3000)));
    }

    #[test]
    fn required_fields_left_blank_are_named_and_a_default_or_a_pairing_step_never_is() {
        let photon = manifest("photon");
        let mut secrets = BTreeMap::new();
        let settings = ChannelSettings::default();
        assert_eq!(missing_fields(&photon, &settings, &secrets), vec!["api_key".to_owned(), "project_id".to_owned()]);
        secrets.insert("api_key".to_owned(), "  ".to_owned());
        assert_eq!(missing_fields(&photon, &settings, &secrets), vec!["api_key".to_owned(), "project_id".to_owned()], "blank is missing");
        secrets.insert("api_key".to_owned(), "pho_sk_x".to_owned());
        let mut set = ChannelSettings::default();
        set.adapter.insert("project_id".into(), "pho_prj_x".into());
        assert!(missing_fields(&photon, &set, &secrets).is_empty());
        // Telegram's claim is a pairing step, never a pasted field.
        let telegram = manifest("telegram");
        let mut token = BTreeMap::new();
        token.insert("bot_token".to_owned(), "1:abc".to_owned());
        assert!(missing_fields(&telegram, &settings, &token).is_empty());
        assert!(missing_words(&photon, &["api_key".into(), "project_id".into()]).contains("Project ID"));
    }

    #[test]
    fn a_live_channel_answers_only_for_the_settings_it_runs_on() {
        let whatsapp = manifest("whatsapp");
        let settings = |pairs: &[(&str, Value)]| ChannelSettings { adapter: pairs.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect(), ..ChannelSettings::default() };
        let none = ChannelSettings::default();
        let default = settings(&[("base_url", "https://api.whatsapp.com/agent/v1".into())]);
        // Left blank is the manifest's default; spaces, a trailing `/` and a
        // blank value say nothing new.
        assert!(same_settings(&whatsapp, &none, &none));
        assert!(same_settings(&whatsapp, &none, &default) && same_settings(&whatsapp, &default, &none));
        assert!(same_settings(&whatsapp, &settings(&[("base_url", " https://api.whatsapp.com/agent/v1/ ".into())]), &none));
        assert!(same_settings(&whatsapp, &settings(&[("base_url", "".into())]), &default));
        assert!(same_settings(&whatsapp, &settings(&[("base_url", Value::Null)]), &default));
        // Another address is another channel.
        let other = settings(&[("base_url", "https://staging.whatsapp.example/agent/v1".into())]);
        assert!(!same_settings(&whatsapp, &other, &none) && !same_settings(&whatsapp, &none, &other));
        assert!(!same_settings(&whatsapp, &other, &default));
        // A setting the manifest does not name is compared as given.
        let extra = settings(&[("marks", "/tmp/a".into())]);
        assert!(same_settings(&whatsapp, &extra, &extra));
        assert!(!same_settings(&whatsapp, &extra, &none) && !same_settings(&whatsapp, &extra, &settings(&[("marks", "/tmp/b".into())])));
    }

    fn channel(name: &str, plugin: &str, from: Option<&str>, secret: &str) -> Channel {
        let mut settings = ChannelSettings::default();
        if let Some(from) = from {
            settings.adapter.insert("from_number".into(), from.into());
        }
        serde_json::from_value(serde_json::json!({
            "name": name, "kind": plugin, "plugin": plugin, "settings": settings,
            "secrets": [{ "name": "api_token", "secret_ref": secret }], "rev": 1, "created_rev": 1,
        }))
        .unwrap()
    }

    #[test]
    fn keys_or_a_line_another_channel_runs_on_are_a_conflict_without_saying_the_keys() {
        let linq = manifest("linq");
        let channels = vec![channel("Work", "dev.pill.linq", Some("+1 (555) 000-0001"), "kept-work"), channel("Other", "dev.pill.other", None, "kept-other")];
        let kept = |row: &Channel, name: &str| row.secrets.iter().find(|s| s.name == name).map(|s| format!("value-of-{}", s.secret_ref));
        let mut secrets = BTreeMap::new();
        secrets.insert("api_token".to_owned(), "value-of-kept-work".to_owned());
        let none = ChannelSettings::default();
        // The same keys as Work's.
        assert_eq!(workspace_conflict(&linq, "dev.pill.linq", None, &channels, &none, &secrets, kept).map(|c| c.name.as_str()), Some("Work"));
        // Work checking its own keys again is no conflict.
        assert!(workspace_conflict(&linq, "dev.pill.linq", Some("Work"), &channels, &none, &secrets, kept).is_none());
        // Other keys on Work's line, written another way.
        secrets.insert("api_token".to_owned(), "fresh".to_owned());
        let mut line = ChannelSettings::default();
        line.adapter.insert("from_number".into(), "+15550000001".into());
        assert_eq!(workspace_conflict(&linq, "dev.pill.linq", None, &channels, &line, &secrets, kept).map(|c| c.name.as_str()), Some("Work"));
        // Other keys, another line: none. Another plugin's channel never is.
        line.adapter.insert("from_number".into(), "+15550000002".into());
        assert!(workspace_conflict(&linq, "dev.pill.linq", None, &channels, &line, &secrets, kept).is_none());
        secrets.insert("api_token".to_owned(), "value-of-kept-other".to_owned());
        assert!(workspace_conflict(&linq, "dev.pill.linq", None, &channels, &none, &secrets, kept).is_none());
        assert_eq!(line_key(" +1 (555) 000-0001 "), "+15550000001");
        assert_eq!(line_key("Someone@Example.com"), "someone@example.com");
    }
}
