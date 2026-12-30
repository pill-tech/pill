//! The conformance test: a package run against a stand-in hub, every
//! capability it declares tried, and each check named with what it found.
//! `pill plugin test <path>` runs it.
//!
//! What it checks: the manifest is sound; its name is plain text on one
//! line, as the hub holds a channel plugin's to; the plugin starts and takes
//! `configure`; it says how it is; it resolves an address of each kind it
//! uses; it sends each part it declares (from spec 2, a file by `path` and
//! the others by `data`, as the hub sends both); where 1:1 conversations
//! have them, it sends buttons and edits and deletes a message; it lists
//! its voices and refuses one it does not have; each webhook sample in `tests/webhook.json`
//! becomes a message once verified, and one with a wrong proof never
//! reaches it; it answers a call it does not know as not supported; it
//! tried no host it may not reach; and it stops when asked.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};

use crate::book::{Book, ChannelSpec, Fut, Source};
use crate::host::{HookRefused, Host, Options as HostOptions};
use crate::manifest::{Address, Audience, AuthKind, ConversationKind, Feature, Inbound, Manifest, Package, PartKind, Permissions, VerifyScheme};
use crate::protocol::{Button, Delete, Edit, Health, HealthState, Part, Received, Send, Target};

const CHANNEL: &str = "conformance";

#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Settings by name, beside each setting's default.
    pub settings: serde_json::Map<String, Value>,
    /// Secret values by the manifest's auth names; each missing one is a
    /// made-up value.
    pub secrets: BTreeMap<String, String>,
    /// Hosts it may reach beside the ones it declares (a stand-in of its
    /// provider).
    pub allow: Vec<String>,
    /// Treat the package as shipped with pill.dev.
    pub built_in: bool,
    /// Where built-in programs are, beside the host's own folder.
    pub built_in_programs: Vec<PathBuf>,
    /// Its name was checked by the caller: the hub, as it attaches one,
    /// which may be under another name than its own.
    pub name_checked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub plugin: String,
    pub checks: Vec<Check>,
}

impl Report {
    pub fn passed(&self) -> bool {
        !self.checks.is_empty() && self.checks.iter().all(|check| check.ok)
    }

    pub fn failed(&self) -> Vec<&str> {
        self.checks.iter().filter(|check| !check.ok).map(|check| check.name.as_str()).collect()
    }

    fn check(&mut self, name: impl Into<String>, ok: bool, detail: impl Into<String>) {
        self.checks.push(Check { name: name.into(), ok, detail: detail.into() });
    }

    /// One line a check, then the verdict.
    pub fn text(&self) -> String {
        let mut text = format!("{}\n", self.plugin);
        for check in &self.checks {
            text.push_str(&format!("  {} {}{}\n", if check.ok { "pass" } else { "FAIL" }, check.name, if check.detail.is_empty() { String::new() } else { format!(": {}", check.detail) }));
        }
        let failed = self.failed();
        text.push_str(&if failed.is_empty() { format!("passed: {} checks\n", self.checks.len()) } else { format!("failed: {} of {} checks\n", failed.len(), self.checks.len()) });
        text
    }
}

/// The stand-in hub's record.
struct StandIn {
    secrets: BTreeMap<String, String>,
    received: Mutex<Vec<Received>>,
    health: Mutex<Vec<Health>>,
}

impl Book for StandIn {
    fn channels(&self) -> Fut<'_, Result<Vec<ChannelSpec>, String>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn secret(&self, name: &str) -> Option<String> {
        self.secrets.get(name).cloned()
    }

    fn received(&self, _channel: &str, received: Received) -> Fut<'_, Result<(), String>> {
        self.received.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(received);
        Box::pin(async { Ok(()) })
    }

    fn health(&self, _channel: &str, health: Health, _next: Option<Duration>) -> Fut<'_, ()> {
        self.health.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(health);
        Box::pin(async {})
    }

    fn webhook_url(&self, channel: &str) -> Option<String> {
        Some(format!("https://hub.invalid/hooks/{channel}"))
    }
}

/// A webhook sample in a package's `tests/webhook.json`.
#[derive(Deserialize)]
struct Sample {
    #[serde(default)]
    headers: Vec<(String, String)>,
    /// JSON, or text as it is posted.
    body: Value,
    expect: Expect,
}

#[derive(Deserialize)]
struct Expect {
    /// None, with no parts: nothing is to come of it.
    #[serde(default)]
    from: Option<Target>,
    parts: Vec<PartKind>,
}

/// Runs the test on the package in `dir`.
pub async fn run(dir: &Path, options: Options) -> Report {
    let mut report = Report { plugin: dir.display().to_string(), checks: Vec::new() };
    let package = match Package::open(dir) {
        Ok(package) => package,
        Err(why) => {
            report.check("manifest reads", false, why);
            return report;
        }
    };
    let manifest = package.manifest.clone();
    report.plugin = format!("{} {} ({})", manifest.id, manifest.version, dir.display());
    let wrong = manifest.check(Some(dir));
    report.check("manifest is sound", wrong.is_empty(), wrong.join("; "));
    if !wrong.is_empty() {
        return report;
    }

    // Its name is held to what the hub attaches one under. The rest is
    // checked all the same, as it can still be attached under another.
    if !options.name_checked {
        let plain = pill_proto::places::check_plain_name("the plugin's name", manifest.name.trim());
        report.check("its name is plain text", plain.is_ok(), plain.err().map(|why| format!("{}: {why}", pill_proto::places::shown_name(&manifest.name))).unwrap_or_default());
    }

    // Secret values: the ones given, else made up.
    let mut values = BTreeMap::new();
    let mut names = Vec::new();
    for field in &manifest.auth {
        let value = options.secrets.get(&field.name).cloned().unwrap_or_else(|| format!("conformance-{}", field.name.replace('_', "-")));
        let kept = format!("conformance/{}", field.name);
        values.insert(kept.clone(), value);
        names.push((field.name.clone(), kept));
    }
    let book = Arc::new(StandIn { secrets: values.clone(), received: Mutex::default(), health: Mutex::default() });
    let mut built_in_programs = options.built_in_programs.clone();
    built_in_programs.extend(HostOptions::default().built_in_programs);
    let host = Host::new(book.clone(), HostOptions { built_in_programs, call_wait: Duration::from_secs(15), configure_wait: Duration::from_secs(15), restart: false, restarts_most: 0, ..HostOptions::default() });
    let mut settings = serde_json::Map::new();
    for setting in &manifest.settings {
        if let Some(default) = &setting.default {
            settings.insert(setting.name.clone(), default.clone());
        }
    }
    settings.extend(options.settings.clone());
    let mut approved = manifest.permissions.clone();
    approved.network.extend(options.allow.iter().cloned());
    let own = own_address(&manifest);
    // Its own folder each run: two runs of one plugin at once (tests in one
    // process) never clear each other's files.
    static RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let data = std::env::temp_dir().join(format!("pill-conformance-{}-{run}-{}", std::process::id(), manifest.id));
    let spec = ChannelSpec {
        id: CHANNEL.into(),
        package: package.dir.clone(),
        source: if options.built_in { Source::BuiltIn } else { Source::File },
        approved,
        settings: Value::Object(settings),
        secrets: names,
        own_address: Some(own.clone()),
        data_dir: data.clone(),
    };
    let health = match host.start(spec).await {
        Ok(health) => {
            report.check("starts and takes configure", true, "");
            health
        }
        Err(why) => {
            report.check("starts and takes configure", false, why);
            let _ = std::fs::remove_dir_all(&data);
            return report;
        }
    };
    let process = host.process(CHANNEL);
    let healthy = matches!(health.state, HealthState::Ok | HealthState::NeedsSetup | HealthState::Degraded) && !health.reason.as_deref().unwrap_or_default().starts_with("it did not say");
    report.check("says how it is (health)", healthy && health.state != HealthState::Failing, format!("{}{}", health.state.as_str(), health.reason.map(|why| format!(", {why}")).unwrap_or_default()));

    // Each address kind it uses.
    for address in &manifest.capabilities.addresses {
        let target = Target { kind: address.kind, address: address.example.clone() };
        let target = if manifest.capabilities.reaches() == Audience::SelfOnly { own.clone() } else { target };
        if manifest.capabilities.reaches() == Audience::SelfOnly && target.kind != address.kind {
            continue;
        }
        match host.resolve(CHANNEL, target.clone()).await {
            Ok(resolved) => report.check(format!("resolves a {} address", address.kind.as_str()), true, if resolved.reachable { "reachable".to_owned() } else { format!("not reachable: {}", resolved.reason.unwrap_or_default()) }),
            Err(err) => report.check(format!("resolves a {} address", address.kind.as_str()), false, err.to_string()),
        }
    }

    // From spec 2, files go for the plugin to upload: a file by `path` (as
    // the hub sends one), the rest as bytes in `data`.
    let version = host.version(CHANNEL).unwrap_or(1);

    // Voices first: speech is sent in one.
    let mut voice = None;
    if manifest.capabilities.voices {
        match host.list_voices(CHANNEL).await {
            Ok(voices) if !voices.is_empty() => {
                report.check("lists its voices", true, voices.iter().map(|voice| voice.name.clone()).collect::<Vec<_>>().join(", "));
                voice = Some(voices[0].id.clone());
                for each in voices.iter().skip(1) {
                    let send = Send { voice: Some(each.id.clone()), ..Send::to(target_for(&manifest, &own), vec![sample(PartKind::Speech)]) };
                    let sent = host.send(CHANNEL, send).await;
                    report.check(format!("speaks in the voice {}", each.name), sent.is_ok(), sent.err().map(|err| err.to_string()).unwrap_or_default());
                }
                let send = Send { voice: Some("conformance-no-such-voice".into()), ..Send::to(target_for(&manifest, &own), vec![sample(PartKind::Speech)]) };
                let refused = host.send(CHANNEL, send).await;
                report.check("refuses a voice it does not have", refused.is_err(), if refused.is_ok() { "it took a voice it never listed".to_owned() } else { String::new() });
            }
            Ok(_) => report.check("lists its voices", false, "it declared voices and listed none"),
            Err(err) => report.check("lists its voices", false, err.to_string()),
        }
    }

    // Each part it sends.
    for kind in &manifest.capabilities.send {
        let part = if version >= 2 && *kind == PartKind::File {
            match sample_file(&data) {
                Ok(part) => part,
                Err(why) => {
                    report.check("sends file", false, why);
                    continue;
                }
            }
        } else {
            sample_for(*kind, version)
        };
        let send = Send { voice: if *kind == PartKind::Speech { voice.clone() } else { None }, ..Send::to(target_for(&manifest, &own), vec![part]) };
        match host.send(CHANNEL, send).await {
            Ok(id) => report.check(format!("sends {}", kind.as_str()), true, if id.is_empty() { String::new() } else { format!("id {id}") }),
            // A card goes natively only once the line has a card app set;
            // until then the plugin says so and the hub sends its link.
            Err(err) if *kind == PartKind::Card && err.code == crate::protocol::code::NOT_SUPPORTED => report.check("sends card", true, format!("not set up on this line, so cards go as links: {}", err.message)),
            Err(err) => report.check(format!("sends {}", kind.as_str()), false, err.to_string()),
        }
    }

    // Buttons, edits and deletes, where 1:1 conversations have them.
    let caps = &manifest.capabilities;
    let has = |feature| caps.has(ConversationKind::Direct, feature);
    if caps.send.contains(&PartKind::Text) {
        let to = target_for(&manifest, &own);
        if has(Feature::Buttons) {
            let buttons = vec![Button { id: "conformance-yes".into(), label: "Yes".into() }, Button { id: "conformance-no".into(), label: "No".into() }];
            let send = Send { buttons, ..Send::to(to.clone(), vec![Part::text("Yes or no?")]) };
            match host.send(CHANNEL, send).await {
                Ok(id) => report.check("sends buttons", true, if id.is_empty() { String::new() } else { format!("id {id}") }),
                Err(err) => report.check("sends buttons", false, err.to_string()),
            }
        }
        if has(Feature::Edit) || has(Feature::Delete) {
            match host.send(CHANNEL, Send::to(to.clone(), vec![Part::text("To edit, then delete.")])).await {
                Ok(id) if !id.is_empty() => {
                    if has(Feature::Edit) {
                        let edited = host.edit(CHANNEL, Edit { to: to.clone(), conversation: None, id: id.clone(), text: "Edited.".into(), buttons: Vec::new() }).await;
                        report.check("edits a message", edited.is_ok(), edited.err().map(|err| err.to_string()).unwrap_or_default());
                    }
                    if has(Feature::Delete) {
                        let deleted = host.delete(CHANNEL, Delete { to: to.clone(), conversation: None, id }).await;
                        report.check("deletes a message", deleted.is_ok(), deleted.err().map(|err| err.to_string()).unwrap_or_default());
                    }
                }
                Ok(_) => report.check("answers a send with the id to edit or delete it by", false, "its send answered no id"),
                Err(err) => report.check("answers a send with the id to edit or delete it by", false, err.to_string()),
            }
        }
    }

    // Webhooks: verified ones become messages; a wrong proof never reaches it.
    if manifest.capabilities.inbound == Some(Inbound::Webhook) {
        let samples_path = dir.join("tests/webhook.json");
        let samples: Result<Vec<Sample>, String> =
            std::fs::read_to_string(&samples_path).map_err(|err| format!("{}: {err}", samples_path.display())).and_then(|text| serde_json::from_str(&text).map_err(|err| format!("{}: {err}", samples_path.display())));
        match samples {
            Ok(samples) if !samples.is_empty() => {
                let field = manifest.webhook_secret().cloned();
                let secret = field.as_ref().and_then(|field| values.get(&format!("conformance/{}", field.name))).cloned().unwrap_or_default();
                for (n, sample) in samples.iter().enumerate() {
                    let body = match &sample.body {
                        Value::String(text) => text.clone().into_bytes(),
                        other => other.to_string().into_bytes(),
                    };
                    let mut headers = sample.headers.clone();
                    if let Some(verify) = field.as_ref().and_then(|field| field.verify.as_ref()) {
                        let proof = match verify.scheme {
                            VerifyScheme::Equals => secret.clone(),
                            VerifyScheme::HmacSha256 => crate::hex(&crate::hooks::hmac_sha256(secret.as_bytes(), &body)),
                        };
                        headers.push((verify.header.clone(), format!("{}{proof}", verify.prefix)));
                    }
                    let before = book.received.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
                    let quiet = sample.expect.parts.is_empty();
                    let name = if quiet { format!("webhook sample {} is taken and becomes no message", n + 1) } else { format!("webhook sample {} becomes a message", n + 1) };
                    match host.webhook(CHANNEL, headers, &body).await {
                        Ok(_) if quiet => {
                            tokio::time::sleep(Duration::from_millis(500)).await;
                            let got = book.received.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(before).cloned();
                            report.check(name, got.is_none(), got.map(|got| format!("it made a message of it: {got:?}")).unwrap_or_default());
                        }
                        Ok(_) => {
                            let got = wait_for(|| book.received.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(before).cloned()).await;
                            match got {
                                Some(got) => {
                                    let kinds: Vec<PartKind> = got.parts.iter().map(|part| part.kind).collect();
                                    let ok = sample.expect.from.as_ref().is_none_or(|from| &got.from == from) && kinds == sample.expect.parts;
                                    report.check(name, ok, if ok { String::new() } else { format!("expected {:?} from {:?}, got {:?} from {:?}", sample.expect.parts, sample.expect.from, kinds, got.from) });
                                }
                                None => report.check(name, false, "no `received` came of it"),
                            }
                        }
                        Err(why) => report.check(name, false, format!("{why:?}")),
                    }
                }
                // A wrong proof: refused by the host, and nothing comes of it.
                let first = &samples[0];
                let body = match &first.body {
                    Value::String(text) => text.clone().into_bytes(),
                    other => other.to_string().into_bytes(),
                };
                let mut headers = first.headers.clone();
                if let Some(verify) = field.as_ref().and_then(|field| field.verify.as_ref()) {
                    headers.push((verify.header.clone(), format!("{}not-the-proof", verify.prefix)));
                }
                let before = book.received.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
                let refused = host.webhook(CHANNEL, headers, &body).await;
                tokio::time::sleep(Duration::from_millis(300)).await;
                let after = book.received.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
                report.check("a webhook with a wrong proof never reaches it", refused == Err(HookRefused::Unverified) && after == before, format!("{refused:?}"));
            }
            Ok(_) => report.check("ships webhook samples (tests/webhook.json)", false, "the file holds none"),
            Err(why) => report.check("ships webhook samples (tests/webhook.json)", false, why),
        }
    } else if let Some(inbound) = manifest.capabilities.inbound {
        report.check(format!("inbound by {}", inbound.as_str()), true, "not exercised: the plugin reaches its provider itself");
    }

    // Pairing.
    if manifest.auth.iter().any(|field| field.kind == AuthKind::Pairing) {
        match host.pair_start(CHANNEL).await {
            Ok(pairing) => report.check(
                "starts pairing",
                ["qr", "code", "link"].contains(&pairing.kind.as_str()) && !pairing.value.is_empty(),
                format!("{} to show{}", pairing.kind, if pairing.code.is_some() { ", with a code beside it" } else { "" }),
            ),
            Err(err) => report.check("starts pairing", false, err.to_string()),
        }
    }

    // A call it does not know.
    if let Some(process) = &process {
        let unknown = process.call("conformance_no_such_call", json!({}), Duration::from_secs(10)).await;
        let ok = matches!(&unknown, Err(err) if err.code == crate::protocol::code::NOT_SUPPORTED);
        report.check("answers a call it does not know as not supported (-32601)", ok, format!("{unknown:?}"));
    }

    // What it tried to reach.
    let refused = host.refused(CHANNEL);
    report.check("reached only the hosts it declared", refused.is_empty(), if refused.is_empty() { String::new() } else { format!("it tried {}", refused.join(", ")) });
    let failing = book.health.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().any(|health| health.state == HealthState::Failing);
    if failing {
        let last = host.last_health(CHANNEL).unwrap_or_default();
        report.check("stays up", false, last.reason.unwrap_or_default());
    }

    // It stops.
    let by_itself = host.stop(CHANNEL).await.unwrap_or(false);
    if let Some(process) = process {
        report.check("stops when asked", by_itself, match (by_itself, process.exited()) {
            (true, Some(code)) => format!("exit {code}"),
            (true, None) => String::new(),
            (false, _) => "it was still running 5 s after `stop`, and was ended".into(),
        });
    }
    let _ = std::fs::remove_dir_all(&data);
    report
}

/// The member's own address on the channel, from the first address kind.
fn own_address(manifest: &Manifest) -> Target {
    let first = &manifest.capabilities.addresses[0];
    Target { kind: first.kind, address: first.example.clone() }
}

/// Whom sends go to: the member's own line on a self-only channel, else
/// the first address kind that is not a group.
fn target_for(manifest: &Manifest, own: &Target) -> Target {
    if manifest.capabilities.reaches() == Audience::SelfOnly {
        return own.clone();
    }
    manifest
        .capabilities
        .addresses
        .iter()
        .find(|address| address.kind != Address::GroupId)
        .map(|address| Target { kind: address.kind, address: address.example.clone() })
        .unwrap_or_else(|| own.clone())
}

/// A part of each kind as a test sends it to a plugin speaking `version`.
/// From spec 2 a file goes as its bytes (`data`), named and typed, for the
/// plugin to upload, as a reply's files do: a provider that takes uploads
/// only is tried as it is used. Spec 1 gets [`sample`].
pub fn sample_for(kind: PartKind, version: u32) -> Part {
    if version < 2 {
        return sample(kind);
    }
    let bytes = |data: &str, mime: &str, name: &str| Part { data: Some(data.into()), mime: Some(mime.into()), name: Some(name.into()), ..Part::of(kind) };
    match kind {
        PartKind::Image => bytes(SAMPLE_PNG, "image/png", "conformance.png"),
        PartKind::File => bytes(SAMPLE_PDF, "application/pdf", "conformance.pdf"),
        PartKind::VoiceNote => bytes(SAMPLE_OGG, "audio/ogg", "conformance.ogg"),
        _ => sample(kind),
    }
}

/// Spec 2's sample file by `path`, as the hub sends a file: the tiny PDF
/// written into the channel's own `data_dir/tmp`, where its plugin reads.
fn sample_file(data_dir: &Path) -> Result<Part, String> {
    let bytes = crate::base64_decode(SAMPLE_PDF)?;
    let path = data_dir.join("tmp").join("conformance.pdf");
    std::fs::write(&path, bytes).map_err(|err| format!("{}: {err}", path.display()))?;
    Ok(Part { path: Some(path.to_string_lossy().into_owned()), mime: Some("application/pdf".into()), name: Some("conformance.pdf".into()), ..Part::of(PartKind::File) })
}

/// A 1x1 PNG, in base64.
const SAMPLE_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
/// `%PDF-1.4` and `%%EOF`, in base64.
const SAMPLE_PDF: &str = "JVBERi0xLjQKJSVFT0YK";
/// One silent 20 ms Opus frame in Ogg (mono, 48 kHz), in base64.
const SAMPLE_OGG: &str = "T2dnUwACAAAAAAAAAABsbGlwAAAAAHKZzS0BE09wdXNIZWFkAQE4AYC7AAAAAABPZ2dTAAAAAAAAAAAAAGxsaXABAAAANFkUsAEUT3B1c1RhZ3MEAAAAcGlsbAAAAABPZ2dTAAT4BAAAAAAAAGxsaXACAAAAwEh2bAEB+A==";

/// A part of each kind, as a test sends it to a spec-1 plugin: files by
/// address.
pub fn sample(kind: PartKind) -> Part {
    let file = |url: &str, mime: &str| Part { url: Some(url.into()), mime: Some(mime.into()), ..Part::of(kind) };
    match kind {
        PartKind::Text => Part::text("A conformance test message."),
        PartKind::Speech => Part { text: Some("A conformance test, spoken.".into()), ..Part::of(kind) },
        PartKind::VoiceNote => file("https://files.invalid/conformance.caf", "audio/x-caf"),
        PartKind::Image => file("https://files.invalid/conformance.png", "image/png"),
        PartKind::File => file("https://files.invalid/conformance.pdf", "application/pdf"),
        PartKind::Location => Part { lat: Some(25.2048), lon: Some(55.2708), ..Part::of(kind) },
        PartKind::Reaction => Part { to: Some("conformance-message".into()), emoji: Some("👍".into()), ..Part::of(kind) },
        PartKind::ReadReceipt => Part { to: Some("conformance-message".into()), ..Part::of(kind) },
        PartKind::Typing | PartKind::Call => Part::of(kind),
        PartKind::Card => Part::card(crate::protocol::CardPart {
            url: "https://pill.link/c/conformance/conformance-card-token".into(),
            layout: crate::protocol::CardLayout { caption: Some("A conformance card".into()), subcaption: Some("Tap to open".into()), ..Default::default() },
            live: true,
            ..Default::default()
        }),
    }
}

async fn wait_for<T>(mut look: impl FnMut() -> Option<T>) -> Option<T> {
    for _ in 0..50 {
        if let Some(found) = look() {
            return Some(found);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    None
}

/// The permissions a manifest asks for, as a member is shown them.
pub fn permissions_text(permissions: &Permissions) -> Vec<String> {
    let mut lines: Vec<String> = permissions.network.iter().map(|host| format!("reach {host}")).collect();
    if permissions.public_webhook {
        lines.push("take webhooks at the hub's public address".into());
    }
    lines.extend(permissions.files.iter().map(|file| format!("read {file}")));
    lines
}
