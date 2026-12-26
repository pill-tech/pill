//! What setup offers, against a stand-in hub: the harnesses on the node's
//! machine with their versions and their folders of sessions counted, and a
//! harness installed by the command its settings give, or its installer's
//! error in its own words.

mod common;

use std::path::Path;
use std::time::Duration;

use common::*;
use pill_proto::wire::{
    FoundFrame, HubFrame, InstallCommand, InstallState, LookAround, HarnessOrder, HarnessSettings, HarnessSetup, SessionShape, Settings,
};
use serde_json::json;

const SOON: Duration = Duration::from_secs(60);

async fn look(hub: &Hub, id: &str) -> FoundFrame {
    assert!(hub.send(&HubFrame::LookAround(LookAround { id: id.into(), ..LookAround::default() })));
    hub.wait(&format!("found for {id}"), SOON, |seen| seen.found.get(id).cloned()).await
}

/// An installer that writes a harness into `bin`, drawing its progress the
/// way installers do: lines redrawn with carriage returns, in colour.
fn installer(bin: &Path, name: &str) -> String {
    let harness = bin.join(name);
    format!(
        "mkdir -p '{bin}' && printf 'Fetching the release\\n' && printf '10%%\\r50%%\\r\\033[32m100%%\\033[0m\\n' && \
         printf '#!/bin/sh\\necho \"{name} 1.2.3 (stand-in)\"\\n' > '{harness}' && chmod +x '{harness}' && echo 'Installed to {bin}' >&2",
        bin = bin.display(),
        harness = harness.display(),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn setup_finds_the_harnesses_counts_their_sessions_and_installs_one_by_its_own_command() {
    let scratch = Scratch::new("setup");
    let bin = scratch.dir.join("home/.a-harness/bin");
    let name = format!("a-harness-{}", std::process::id());
    let kept = scratch.dir.join("home/.a-harness/sessions");
    for (n, day) in ["2026-01-02", "2026-02-03", "2026-03-04"].iter().enumerate() {
        let path = kept.join(day).join(format!("s-{n}.jsonl"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("{}\n", json!({ "id": format!("s-{n}") }))).unwrap();
    }
    std::fs::write(kept.join("not-a-session.txt"), "x").unwrap();

    let a = HarnessSettings {
        harness: "a-harness".into(),
        sessions: Some(SessionShape { folder: "~/.a-harness/sessions".into(), files: "*/{id}.jsonl".into(), ..SessionShape::default() }),
        setup: Some(HarnessSetup {
            command: name.clone(),
            places: vec!["~/.a-harness/bin".into()],
            version: vec!["--version".into()],
            install: Some(InstallCommand {
                run: installer(&bin, &name),
                run_version: None,
                env: Default::default(),
                timeout_s: Some(60),
            }),
            signed_in: None,
            unsupported: None,
        }),
        ..HarnessSettings::default()
    };
    let b = HarnessSettings {
        harness: "b-harness".into(),
        setup: Some(HarnessSetup {
            command: format!("b-harness-{}", std::process::id()),
            places: vec![],
            version: vec!["--version".into()],
            install: Some(InstallCommand {
                run: "echo 'Looking for a release' && echo 'error: the download server could not be reached (tried 3 times)' >&2 && exit 7".into(),
                run_version: Some("exit 9 # {version}".into()),
                env: Default::default(),
                timeout_s: Some(60),
            }),
            signed_in: None,
            unsupported: None,
        }),
        ..HarnessSettings::default()
    };

    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    // A harness the settings list with no way to find it in them: what the
    // engine says of it (its built-in test harness is always installed).
    let engine_said = HarnessSettings { harness: "mock".into(), ..HarnessSettings::default() };
    let settings = Settings { id: "settings-1".into(), harnesses: vec![a, b, engine_said], ..Settings::default() };
    assert!(hub.order("settings-1", &HubFrame::Settings(settings)).await.ok);

    // Before: neither is installed, both can be. The first's sessions are
    // counted by their names, and nothing is indexed.
    let found = look(&hub, "look-1").await;
    let harness = |found: &FoundFrame, name: &str| found.harnesses.iter().find(|harness| harness.harness == name).cloned().unwrap();
    let before = harness(&found, "a-harness");
    assert!(!before.installed && before.can_install && before.version.is_none(), "{before:?}");
    let sessions = before.sessions.clone().expect("its folder of sessions");
    assert!(sessions.exists && sessions.count == 3 && sessions.bytes > 0 && sessions.newest.is_some(), "{sessions:?}");
    assert!(harness(&found, "b-harness").sessions.is_none());
    // Only the harnesses the settings list: none the engine knows besides
    // (harnesses pill does not ship), installed here or not.
    let names: Vec<&str> = found.harnesses.iter().map(|harness| harness.harness.as_str()).collect();
    assert_eq!(names, ["a-harness", "b-harness", "mock"], "{found:?}");
    for unlisted in ["cursor", "devin", "grok", "hermes", "fx", "claude-code", "codex"] {
        assert!(!names.contains(&unlisted), "{unlisted} is not in the settings: {found:?}");
    }
    // A listed harness whose settings say no way to find it: as the engine says.
    let said = harness(&found, "mock");
    assert!(said.installed && !said.can_install && said.path.is_none(), "{said:?}");
    // Its version is the one the node carries for it, as last told the hub.
    let carried = hub
        .seen(|seen| seen.carries.last().cloned().or_else(|| seen.hellos.last().map(|hello| hello.carries.clone())))
        .and_then(|carries| carries.harnesses.into_iter().find(|harness| harness.name == "mock"))
        .expect("the node carries the engine's test harness");
    assert!(carried.installed, "{carried:?}");
    assert_eq!(said.version, carried.version, "the version the node carries: {said:?} {carried:?}");
    assert!(hub.seen(|seen| seen.sources.is_empty() && seen.sessions.is_empty()), "nothing was indexed");

    // Installed by its own command: the lines as a person would see them,
    // then the version.
    let order = HarnessOrder { id: "install-a".into(), harness: "a-harness".into(), version: None, source: None };
    let applied = hub.order("install-a", &HubFrame::Harness(order)).await;
    assert!(applied.ok, "{:?}", applied.error);
    let frames = hub.seen(|seen| seen.installing.iter().filter(|frame| frame.id == "install-a").cloned().collect::<Vec<_>>());
    let lines: Vec<String> = frames.iter().flat_map(|frame| frame.lines.clone()).collect();
    assert!(lines.iter().any(|line| line == "Fetching the release"), "{lines:?}");
    assert!(lines.iter().any(|line| line == "100%"), "a redrawn line is its last drawing, without colours: {lines:?}");
    assert!(lines.iter().any(|line| line.starts_with("Installed to")), "what it wrote to stderr too: {lines:?}");
    let last = frames.last().unwrap();
    assert_eq!(last.state, InstallState::Installed, "{frames:?}");
    assert_eq!(last.version.as_deref(), Some(format!("{name} 1.2.3 (stand-in)").as_str()));
    assert_eq!(last.path.as_deref(), Some(bin.join(&name).to_string_lossy().as_ref()));
    let after = harness(&hub.seen(|seen| seen.found.get("install-a").cloned()).expect("found again after the install"), "a-harness");
    assert!(after.installed && after.version.is_some(), "{after:?}");
    let again = harness(&look(&hub, "look-2").await, "a-harness");
    assert_eq!((again.installed, again.path.clone()), (true, last.path.clone()));

    // An installer that fails: its own words, and the order refused.
    let order = HarnessOrder { id: "install-b".into(), harness: "b-harness".into(), version: None, source: None };
    let refused = hub.order("install-b", &HubFrame::Harness(order)).await;
    let error = refused.error.clone().unwrap_or_default();
    assert!(!refused.ok && error.contains("exited with 7") && error.contains("the download server could not be reached"), "{refused:?}");
    let last = hub.seen(|seen| seen.installing.iter().rev().find(|frame| frame.id == "install-b").cloned()).unwrap();
    assert_eq!(last.state, InstallState::Failed);
    // A version that is not a version never reaches a shell.
    let order = HarnessOrder { id: "install-c".into(), harness: "b-harness".into(), version: Some("1; rm -rf /".into()), source: None };
    let refused = hub.order("install-c", &HubFrame::Harness(order)).await;
    assert!(!refused.ok && refused.error.as_deref().unwrap_or_default().contains("is not a version"), "{refused:?}");
    hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
    node.stop();
}

/// The real harnesses of the fixed list installed on a machine that has none
/// of them: a home folder of its own and a `PATH` of the system's folders
/// only. The harnesses' settings, with their published install commands, are
/// in a file given by `PILL_INSTALL`: `{"harnesses": [harness settings]}`.
/// Nothing is signed in to; each stops once its version is said.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "downloads the real harnesses: set PILL_INSTALL and ask for it"]
async fn the_real_harnesses_are_installed_by_their_own_commands() {
    let Ok(plan) = std::env::var("PILL_INSTALL") else {
        return;
    };
    let plan: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(plan).unwrap()).unwrap();
    let harnesses: Vec<HarnessSettings> = serde_json::from_value(plan["harnesses"].clone()).unwrap();
    let scratch = Scratch::new("install-real");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("PATH", "/usr/bin:/bin")]);
    hub.hellos(1, SOON).await;
    let settings = Settings { id: "settings-1".into(), harnesses: harnesses.clone(), ..Settings::default() };
    assert!(hub.order("settings-1", &HubFrame::Settings(settings)).await.ok);
    let show = |found: &FoundFrame| {
        for harness in &found.harnesses {
            eprintln!(
                "INSTALL found {}: installed {}, version {:?}, at {:?}, can install {}, sessions {:?}{}",
                harness.harness,
                harness.installed,
                harness.version,
                harness.path,
                harness.can_install,
                harness.sessions.as_ref().map(|folder| (folder.folder.clone(), folder.exists, folder.count)),
                harness.error.as_deref().map(|error| format!(", error {error:?}")).unwrap_or_default()
            );
        }
    };
    let started = std::time::Instant::now();
    let before = look(&hub, "look-before").await;
    eprintln!("INSTALL looked around in {} ms", started.elapsed().as_millis());
    show(&before);
    let mut wrong = Vec::new();
    for harness in &harnesses {
        let name = &harness.harness;
        if before.harnesses.iter().any(|found| &found.harness == name && found.installed) {
            wrong.push(format!("{name} was there before the install"));
        }
        let id = format!("install-{name}");
        let order = HarnessOrder { id: id.clone(), harness: name.clone(), version: None, source: None };
        let began = std::time::Instant::now();
        assert!(hub.send(&HubFrame::Harness(order)));
        let applied = hub.wait(&format!("{name} installed"), Duration::from_secs(900), |seen| seen.applied.get(&id).cloned()).await;
        let frames = hub.seen(|seen| seen.installing.iter().filter(|frame| frame.id == id).cloned().collect::<Vec<_>>());
        let lines: Vec<String> = frames.iter().flat_map(|frame| frame.lines.clone()).collect();
        eprintln!("INSTALL {name}: {} frames, {} lines in {:.1} s; applied ok={} error={:?}", frames.len(), lines.len(), began.elapsed().as_secs_f64(), applied.ok, applied.error);
        for line in lines.iter().take(6) {
            eprintln!("INSTALL {name} | {line}");
        }
        if lines.len() > 12 {
            eprintln!("INSTALL {name} | ...");
        }
        for line in lines.iter().skip(6.max(lines.len().saturating_sub(6))) {
            eprintln!("INSTALL {name} | {line}");
        }
        let last = frames.last().cloned().unwrap_or_default();
        eprintln!("INSTALL {name}: {:?}, version {:?}, at {:?}", last.state, last.version, last.path);
        if !applied.ok || last.state != InstallState::Installed || last.version.is_none() {
            wrong.push(format!("{name} was not installed: {:?}", applied.error));
        }
    }
    let after = look(&hub, "look-after").await;
    show(&after);
    let carried = hub.seen(|seen| seen.carries.last().cloned()).unwrap_or_default();
    eprintln!("INSTALL the engine says: {:?}", carried.harnesses);
    node.stop();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Asked for no more than before, a node touches none of the harnesses' other
/// folders and says nothing of them; asked for more, it says them and the
/// apps, beside what it always said.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn other_folders_of_sessions_are_looked_for_only_when_asked() {
    let scratch = Scratch::new("setup-more");
    let home = scratch.dir.join("home");
    let id = |n: usize| format!("0199a213-81a0-7800-8aa0-{n:012}");
    for (at, n) in [(".claude", 0), (".claude-work", 1)] {
        let path = home.join(at).join("projects/-work").join(format!("{}.jsonl", id(n)));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{}\n").unwrap();
    }
    let settings = home.join(".t3/userdata/settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(&settings, "{}").unwrap();
    // Older than its last write, so any read of it moves it.
    let read_at = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
    std::fs::File::options().write(true).open(&settings).unwrap().set_times(std::fs::FileTimes::new().set_accessed(read_at)).unwrap();
    let last_read = || std::fs::metadata(&settings).unwrap().accessed().unwrap();

    let hub = Hub::start().await;
    let node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    let claude = HarnessSettings {
        harness: "claude-code".into(),
        sessions: Some(SessionShape { folder: "~/.claude/projects".into(), files: "*/{id}.jsonl".into(), ..SessionShape::default() }),
        setup: Some(HarnessSetup { command: format!("no-such-{}", std::process::id()), ..HarnessSetup::default() }),
        ..HarnessSettings::default()
    };
    assert!(hub.order("settings-1", &HubFrame::Settings(Settings { id: "settings-1".into(), harnesses: vec![claude], ..Settings::default() })).await.ok);

    let before = look(&hub, "look-1").await;
    assert_eq!(before.harnesses[0].sessions.as_ref().unwrap().count, 1);
    assert!(before.harnesses[0].sessions_extra.is_empty() && before.apps.is_empty(), "{before:?}");
    assert_eq!(last_read(), read_at, "T3 Code's settings were not read");

    assert!(hub.send(&HubFrame::LookAround(LookAround { id: "look-2".into(), more_sessions: true, ..LookAround::default() })));
    let after = hub.wait("found for look-2", SOON, |seen| seen.found.get("look-2").cloned()).await;
    assert_eq!(after.harnesses[0].sessions, before.harnesses[0].sessions, "its own folder is said as it was");
    let extra = &after.harnesses[0].sessions_extra;
    assert_eq!(extra.len(), 1, "{after:?}");
    assert_eq!((extra[0].folder.as_str(), extra[0].via.as_deref(), extra[0].count), ("~/.claude-work/projects", Some("~/.claude-work"), 1));
    assert_eq!(after.apps, ["T3 Code"]);
    drop(node);
}
