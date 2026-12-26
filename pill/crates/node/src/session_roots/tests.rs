use super::*;
use pill_proto::wire::SourceFormat;
use std::sync::{Mutex, OnceLock};

/// A made-up machine: a home, the node's folder in it, and what it is asked.
struct World {
    dir: PathBuf,
    home: PathBuf,
    machine: Machine,
    sessions: Sessions,
}

impl Drop for World {
    fn drop(&mut self) {
        crate::harness_tools::TEST_REAL_HOME.with(|home| *home.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A session id of its own for each `n`.
fn id(n: usize) -> String {
    format!("0199a213-81a0-7800-8aa0-{n:012}")
}

fn rollout(n: usize) -> String {
    format!("rollout-2026-11-18T10-00-00-{}.jsonl", id(n))
}

/// Where Codex keeps it among its sessions.
fn by_its_day(n: usize) -> String {
    format!("2026/11/18/{}", rollout(n))
}

fn shape(harness: &str) -> SessionShape {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../harnesses/{harness}.json"));
    let table: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    serde_json::from_value(table["sessions"].clone()).unwrap()
}

const ASKED: [&str; 5] = ["antigravity", "claude-code", "codex", "opencode", "pi"];

impl World {
    fn new(name: &str) -> World {
        World::on(name, Os::Linux, &[])
    }

    fn on(name: &str, os: Os, vars: &[(&'static str, &str)]) -> World {
        let dir = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("pill-roots-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (home, data) = (dir.join("home"), dir.join("home/.pill/node"));
        std::fs::create_dir_all(&data).unwrap();
        crate::harness_tools::TEST_REAL_HOME.with(|at| *at.borrow_mut() = Some(home.clone()));
        let sessions = Sessions::open(&data).unwrap();
        let tables: Vec<pill_proto::wire::HarnessSettings> =
            ASKED.iter().map(|name| pill_proto::wire::HarnessSettings { harness: (*name).into(), sessions: Some(shape(name)), ..Default::default() }).collect();
        sessions.set_shapes(&tables);
        let vars: HashMap<&'static str, OsString> = vars.iter().map(|(name, value)| (*name, value.replace("{home}", home.to_str().unwrap()).into())).collect();
        let mut machine = Machine::here(&data);
        machine.os = os;
        machine.var = Box::new(move |name| vars.get(name).cloned());
        World { dir, home, machine, sessions }
    }

    fn put(&self, path: &str, text: &str) -> PathBuf {
        let at = self.home.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, text).unwrap();
        at
    }

    /// A session of Codex's in `path` that says something.
    fn codex(&self, path: &str, n: usize) -> PathBuf {
        let text = format!(
            "{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"{0}\",\"cwd\":\"{1}\"}}}}\n{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"user_message\",\"message\":\"question {n}\"}}}}\n",
            id(n),
            self.home.display()
        );
        self.put(path, &text)
    }

    /// `n` sessions of Claude Code's in the home `path`.
    fn claude(&self, path: &str, ids: std::ops::Range<usize>) {
        for n in ids {
            self.put(&format!("{path}/projects/-work/{}.jsonl", id(n)), &format!("{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"question {n}\"}}}}\n"));
        }
    }

    #[cfg(unix)]
    fn link(&self, target: impl AsRef<Path>, link: &str) {
        let at = self.home.join(link);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(target, at).unwrap();
    }

    fn look(&self) -> Found {
        let asked: Vec<(String, SessionShape)> = ASKED.iter().map(|name| ((*name).to_owned(), shape(name))).collect();
        look(&self.sessions, &self.machine, &asked)
    }

    /// What a look says of a harness: each folder, whose, which, how many.
    fn said(&self, harness: &str) -> Vec<String> {
        said(&self.look(), harness)
    }

    /// Reads a folder as a source, as the node does once it is one.
    fn import(&self, harness: &str, folder: &str) -> Vec<String> {
        self.sessions.index_now(folder, &SourceFormat::Harness { harness: harness.into() }).unwrap();
        self.imported(folder)
    }

    fn imported(&self, folder: &str) -> Vec<String> {
        let mut ids: Vec<String> = self.sessions.rows_after(folder, 0, 1_000).unwrap().into_iter().filter(|row| !row.removed).map(|row| row.id).collect();
        ids.sort();
        ids
    }
}

fn said(found: &Found, harness: &str) -> Vec<String> {
    let folders = found.sessions.get(harness).into_iter().flatten();
    folders.map(|f| format!("{} [{}] [{}] {}", f.folder, f.via.as_deref().unwrap_or("-"), f.label.as_deref().unwrap_or("-"), f.count)).collect()
}

// --- each rule ----------------------------------------------------------------

#[test]
fn claude_codes_other_homes_are_found_each_by_its_rule() {
    let w = World::on("claude", Os::Linux, &[("CLAUDE_CONFIG_DIR", "{home}/elsewhere/claude")]);
    w.claude(".claude", 0..1);
    w.claude(".config/claude", 10..12);
    w.claude(".config/orca/claude-profiles/a/home", 20..23);
    w.claude(".local/share/orca/claude-accounts/b/auth", 30..31);
    w.claude(".claude-work", 40..44);
    w.claude(".claude2", 50..51);
    w.claude("t3/claude", 60..61);
    w.claude("t3/by-variable", 70..71);
    w.claude("elsewhere/claude", 80..82);
    // None of these is a home: another name, a file, one with no session.
    w.claude(".claudette", 90..91);
    w.put(".claude.json", "{}");
    std::fs::create_dir_all(w.home.join(".claude-empty/projects")).unwrap();
    w.put(
        ".t3/userdata/settings.json",
        r#"{"providers":{"claudeAgent":{"homePath":"~/t3/claude"}},"providerInstances":{"x":{"driver":"claudeAgent","enabled":false,"environment":[{"name":"CLAUDE_CONFIG_DIR","value":"~/t3/by-variable","sensitive":false}]}}}"#,
    );
    assert_eq!(
        w.said("claude-code"),
        [
            "~/.config/claude/projects [-] [-] 2",
            "~/.config/orca/claude-profiles/a/home/projects [Orca] [-] 3",
            "~/.local/share/orca/claude-accounts/b/auth/projects [Orca] [-] 1",
            "~/.claude-work/projects [~/.claude-work] [-] 4",
            "~/.claude2/projects [~/.claude2] [-] 1",
            "~/t3/claude/projects [T3 Code] [-] 1",
            "~/t3/by-variable/projects [T3 Code] [-] 1",
            "~/elsewhere/claude/projects [~/elsewhere/claude] [-] 2",
        ]
    );
}

#[test]
fn codexs_archive_and_other_homes_are_found_each_by_its_rule() {
    let w = World::on("codex", Os::Linux, &[("CODEX_HOME", "{home}/elsewhere/codex")]);
    w.codex(&format!(".codex/sessions/{}", by_its_day(0)), 0);
    // Said with nothing in it: importing Codex follows it from then on.
    std::fs::create_dir_all(w.home.join(".codex/archived_sessions")).unwrap();
    w.codex(&format!(".codex-work/sessions/{}", by_its_day(1)), 1);
    w.codex(&format!(".codex-work/archived_sessions/{}", rollout(2)), 2);
    w.codex(&format!(".config/orca/codex-runtime-home/home/sessions/{}", by_its_day(3)), 3);
    w.codex(&format!(".local/share/orca/codex-accounts/b/home/sessions/{}", by_its_day(4)), 4);
    w.codex(&format!("t3/sessions/{}", by_its_day(5)), 5);
    w.codex(&format!("elsewhere/codex/sessions/{}", by_its_day(6)), 6);
    w.put(".t3/userdata/settings.json", r#"{"providerInstances":{"x":{"driver":"codex","config":{"homePath":"~/t3","shadowHomePath":"~/shadow"}}}}"#);
    assert_eq!(
        w.said("codex"),
        [
            "~/.codex/archived_sessions [-] [archive] 0",
            "~/.config/orca/codex-runtime-home/home/sessions [Orca] [-] 1",
            "~/.local/share/orca/codex-accounts/b/home/sessions [Orca] [-] 1",
            "~/.codex-work/sessions [~/.codex-work] [-] 1",
            "~/.codex-work/archived_sessions [~/.codex-work] [archive] 1",
            "~/t3/sessions [T3 Code] [-] 1",
            "~/elsewhere/codex/sessions [~/elsewhere/codex] [-] 1",
        ]
    );
}

#[test]
fn antigravitys_other_folder_and_a_pi_home_are_found_and_opencode_has_none() {
    let w = World::on("agy-pi", Os::Linux, &[("PI_CODING_AGENT_DIR", "~/a/very/long/way/down/to/the/agents/pi-home")]);
    w.put(".gemini/antigravity-cli/conversations/a.db", "x");
    std::fs::create_dir_all(w.home.join(".gemini/antigravity-acp/conversations")).unwrap();
    w.put("a/very/long/way/down/to/the/agents/pi-home/sessions/-work/2026_one.jsonl", "{}\n");
    let found = w.look();
    assert_eq!(said(&found, "antigravity"), ["~/.gemini/antigravity-acp/conversations [-] [ACP] 0"], "there, with nothing in it yet");
    assert_eq!(said(&found, "pi"), ["~/a/very/long/way/down/to/the/agents/pi-home/sessions […/pi-home] [-] 1"], "a long path is said by its end");
    assert!(!found.sessions.contains_key("opencode"));
    // With only the other here, it is the harness's own.
    std::fs::remove_dir_all(w.home.join(".gemini/antigravity-cli")).unwrap();
    assert!(w.said("antigravity").is_empty());
}

#[test]
fn orcas_folders_are_where_each_system_keeps_them() {
    let mac = World::on("orca-mac", Os::Mac, &[]);
    mac.claude("Library/Application Support/orca/claude-profiles/a/home", 0..1);
    mac.claude(".config/orca/claude-profiles/b/home", 1..2);
    std::fs::create_dir_all(mac.home.join("Library/Application Support/com.conductor.app")).unwrap();
    // Not named yet: no real install of it was looked at.
    std::fs::create_dir_all(mac.home.join("Library/Application Support/emdash")).unwrap();
    std::fs::create_dir_all(mac.home.join(".t3/userdata")).unwrap();
    std::fs::create_dir_all(mac.home.join(".superset")).unwrap();
    let found = mac.look();
    assert_eq!(said(&found, "claude-code"), ["~/Library/Application Support/orca/claude-profiles/a/home/projects [Orca] [-] 1"]);
    assert_eq!(found.apps, ["T3 Code", "Orca", "Paradev", "Conductor"]);
    drop(mac);

    let linux = World::on("orca-xdg", Os::Linux, &[("XDG_CONFIG_HOME", "{home}/xdg")]);
    linux.claude("xdg/orca/claude-profiles/a/home", 0..1);
    linux.claude(".config/orca/claude-profiles/b/home", 1..2);
    // Conductor is a Mac's alone.
    std::fs::create_dir_all(linux.home.join("Library/Application Support/com.conductor.app")).unwrap();
    let found = linux.look();
    assert_eq!(said(&found, "claude-code"), ["~/xdg/orca/claude-profiles/a/home/projects [Orca] [-] 1"]);
    assert_eq!(found.apps, ["Orca"]);
    drop(linux);

    // Windows' rules on this machine's disk, so said from `~/`: a drive's
    // letter names nothing here.
    let windows = World::on("orca-windows", Os::Windows, &[("APPDATA", "~/AppData/Roaming")]);
    windows.claude("AppData/Roaming/orca/claude-profiles/a/home", 0..1);
    windows.codex(&format!("AppData/Roaming/orca/codex-accounts/b/home/sessions/{}", by_its_day(1)), 1);
    windows.claude(".config/orca/claude-profiles/c/home", 2..3);
    let found = windows.look();
    assert_eq!(said(&found, "claude-code"), ["~/AppData/Roaming/orca/claude-profiles/a/home/projects [Orca] [-] 1"]);
    assert_eq!(said(&found, "codex"), ["~/AppData/Roaming/orca/codex-accounts/b/home/sessions [Orca] [-] 1"]);
    assert_eq!(found.apps, ["Orca"]);
    drop(windows);
    let network = World::on("orca-network", Os::Windows, &[("APPDATA", r"\\server\share")]);
    assert!(network.machine.orca().is_empty() && network.look().apps.is_empty());
}

// --- a folder once ------------------------------------------------------------

#[cfg(unix)]
#[test]
fn a_folder_is_offered_once_whatever_leads_to_it() {
    let w = World::on("links", Os::Linux, &[("CLAUDE_CONFIG_DIR", "{home}/.claude-work")]);
    w.claude(".claude", 0..3);
    // An account of Orca's whose sessions are the harness's own, by a link.
    w.link(w.home.join(".claude/projects"), ".config/orca/claude-profiles/a/home/projects");
    // A link to a link to them, relative.
    w.link("../.claude/projects", ".claude-once/projects");
    w.link("../.claude-once/projects", ".claude-twice/projects");
    // A home that is a link to the harness's own.
    w.link(".claude", ".claude.old");
    // One folder, named by its place, by T3 Code and by the variable.
    w.claude(".claude-work", 10..12);
    w.put(".t3/userdata/settings.json", r#"{"providers":{"claudeAgent":{"homePath":"~/.claude-work/"}}}"#);
    // A link that goes round is no folder.
    w.link("projects", ".claude-round/projects");
    assert_eq!(w.said("claude-code"), ["~/.claude-work/projects [~/.claude-work] [-] 2"]);
}

#[test]
fn a_home_in_orcas_folder_is_orcas_whoever_names_it() {
    let w = World::new("whose");
    w.claude(".config/orca/kept/apart", 0..1);
    w.put(".t3/userdata/settings.json", r#"{"providers":{"claudeAgent":{"homePath":"~/.config/orca/kept/apart"}}}"#);
    assert_eq!(w.said("claude-code"), ["~/.config/orca/kept/apart/projects [Orca] [-] 1"]);
}

#[test]
fn sessions_the_harness_has_too_are_neither_counted_nor_imported_twice() {
    let w = World::new("orca-twins");
    let orca = ".config/orca/codex-runtime-home/home/sessions";
    for n in 0..10 {
        w.codex(&format!("{orca}/{}", by_its_day(n)), n);
        if n < 8 {
            let own = w.home.join(".codex/sessions").join(by_its_day(n));
            std::fs::create_dir_all(own.parent().unwrap()).unwrap();
            // As Orca does it: the one file under both names.
            std::fs::hard_link(w.home.join(orca).join(by_its_day(n)), own).unwrap();
        }
    }
    // Named as no session of Codex's is.
    w.codex(&format!("{orca}/2026/11/18/rollout-2026-11-18T10-00-00-notes.jsonl"), 99);
    let folder = format!("~/{orca}");
    assert_eq!(w.said("codex"), [format!("{folder} [Orca] [-] 2")]);
    assert_eq!(w.import("codex", &folder), [id(8), id(9)], "what was counted is what is imported");
    assert_eq!(w.import("codex", "~/.codex/sessions").len(), 8, "the harness's own are its own");
    // One the harness gets later is its own from then on.
    let own = w.home.join(".codex/sessions").join(by_its_day(9));
    std::fs::copy(w.home.join(orca).join(by_its_day(9)), &own).unwrap();
    assert_eq!(w.import("codex", &folder), [id(8)]);
    assert_eq!(w.said("codex"), [format!("{folder} [Orca] [-] 1")]);
}

#[test]
fn a_folder_that_was_a_source_already_is_read_and_counted_as_before() {
    let w = World::new("before");
    w.claude(".claude", 0..2);
    w.claude(".claude-work", 0..3);
    w.put(".claude-work/projects/-work/agent-1.jsonl", "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"hello\"}}\n");
    let had = w.import("claude-code", "~/.claude-work/projects");
    assert_eq!(had.len(), 4);
    let count = |w: &World| w.look().sessions["claude-code"][0].count;
    assert_eq!(count(&w), 4, "counted as it is read");
    assert_eq!(w.import("claude-code", "~/.claude-work/projects"), had, "a look takes nothing out of Memory");
    assert_eq!(count(&w), 4, "nor does the next");
    assert_eq!(w.import("claude-code", "~/.claude-work/projects"), had);
}

/// Whether a folder is a source already is not known: it is not offered, and
/// not noted as new, which would hold one the person had to the new rules.
#[test]
fn an_index_that_cannot_be_read_offers_nothing_and_notes_nothing() {
    let w = World::new("index-fails");
    w.claude(".claude", 0..2);
    w.claude(".claude-work", 0..3);
    let source = "~/.claude-work/projects";
    let had = w.import("claude-code", source);
    assert_eq!(had.len(), 3);
    w.sessions.db().execute_batch("ALTER TABLE sources RENAME TO sources_away").unwrap();
    assert!(w.said("claude-code").is_empty());
    w.sessions.db().execute_batch("ALTER TABLE sources_away RENAME TO sources").unwrap();
    assert_eq!(w.import("claude-code", source), had, "read as ever");
    // Nor is a source read by the other rules when which are its is not known.
    w.sessions.db().execute_batch("ALTER TABLE extra_folders RENAME TO extra_away").unwrap();
    assert!(w.said("claude-code").is_empty());
    assert!(w.sessions.index_now(source, &SourceFormat::Harness { harness: "claude-code".into() }).is_err());
    w.sessions.db().execute_batch("ALTER TABLE extra_away RENAME TO extra_folders").unwrap();
    assert_eq!(w.imported(source), had);
}

// --- the archive --------------------------------------------------------------

#[test]
fn an_archive_is_flat_and_archiving_a_chat_leaves_it_in_memory() {
    let w = World::new("archive");
    let (sessions, archive) = ("~/.codex/sessions", "~/.codex/archived_sessions");
    for n in 0..3 {
        w.codex(&format!(".codex/sessions/{}", by_its_day(n)), n);
    }
    w.codex(&format!(".codex/archived_sessions/{}", rollout(5)), 5);
    // By day, as the sessions are: not how an archive holds them.
    w.codex(&format!(".codex/archived_sessions/{}", by_its_day(6)), 6);
    assert_eq!(w.said("codex"), [format!("{archive} [-] [archive] 1")]);
    assert_eq!(w.import("codex", sessions), [id(0), id(1), id(2)]);
    assert_eq!(w.import("codex", archive), [id(5)]);
    assert_eq!(w.sessions.read(archive, &id(5), 0, None).unwrap().0[0].text.as_deref(), Some("question 5"));
    // Codex moves the file.
    std::fs::rename(w.home.join(".codex/sessions").join(by_its_day(1)), w.home.join(".codex/archived_sessions").join(rollout(1))).unwrap();
    assert_eq!(w.import("codex", sessions), [id(0), id(2)]);
    assert_eq!(w.import("codex", archive), [id(1), id(5)]);
}

#[test]
fn an_archived_session_goes_on_from_under_its_day() {
    let w = World::new("resume");
    let archive = "~/.codex/archived_sessions";
    w.codex(&format!(".codex/archived_sessions/{}", rollout(1)), 1);
    w.codex(&format!(".codex/archived_sessions/rollout-20z6-11-18T10-00-00-{}.jsonl", id(2)), 2);
    w.look();
    assert_eq!(w.import("codex", archive), [id(1), id(2)]);
    let done = w.sessions.copy_for("thr-1", archive, &id(1), None, None).unwrap();
    assert_ne!(done.resume, id(1), "a copy under an id of its own");
    assert_eq!(done.placed, w.machine.data.join(format!("homes/codex/sessions/2026/11/18/rollout-2026-11-18T10-00-00-{}.jsonl", done.resume)));
    assert!(done.placed.is_file());
    let refused = w.sessions.copy_for("thr-2", archive, &id(2), None, None).unwrap_err().to_string();
    assert!(refused.contains("does not say its day"), "{refused}");
}

// --- T3 Code's settings ---------------------------------------------------------

/// What is logged meanwhile, every field of every event.
fn logged(run: impl FnOnce()) -> String {
    use tracing::field::{Field, Visit};
    struct Log(Arc<Mutex<String>>);
    struct Fields<'a>(&'a mut String);
    impl Visit for Fields<'_> {
        fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
            self.0.push_str(&format!("{field}={value:?} "));
        }
    }
    impl tracing::Subscriber for Log {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            event.record(&mut Fields(&mut self.0.lock().unwrap()));
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }
    // `tracing` keeps, for each place that logs, whether anyone listens. With
    // one listener in the process, it asks only the thread that first comes to
    // the place: another test's, where nobody listens, and what is logged
    // there is then heard nowhere. With a second one it asks them all.
    static SECOND: OnceLock<tracing::Dispatch> = OnceLock::new();
    SECOND.get_or_init(|| tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default()));
    let log = Arc::new(Mutex::new(String::new()));
    // And on the threads the disk is read on ([`bounded`]).
    tracing::subscriber::with_default(Log(log.clone()), run);
    log.lock().unwrap().clone()
}

const KEY: &str = "sk-planted-0123456789";

/// The check below hears a read's own thread: a key logged there is caught.
#[test]
fn what_a_read_logs_on_its_own_thread_is_heard() {
    let here = std::thread::current().id();
    let log = logged(|| {
        let there = bounded(Path::new("/heard"), Instant::now() + Duration::from_secs(20), Duration::from_secs(20), || {
            tracing::info!(planted = KEY, "from the read");
            std::thread::current().id()
        });
        assert_ne!(there, Some(here), "on a thread of its own");
    });
    assert!(log.contains(KEY), "{log}");
}

/// Nor is what another test logged first, from a thread nobody listens on,
/// lost here.
#[test]
fn what_another_thread_logged_first_is_still_heard() {
    let say = || tracing::info!(planted = KEY, "from a place another thread came to first");
    let log = logged(|| {
        std::thread::spawn(say).join().unwrap();
        say();
    });
    assert_eq!(log.matches(KEY).count(), 1, "{log}");
}

#[test]
fn t3_codes_settings_are_read_for_the_homes_alone_and_never_said() {
    let w = World::new("t3");
    w.claude("t3-home", 0..2);
    let settings = ".t3/userdata/settings.json";
    let good = format!(r#"{{"openaiApiKey":"{KEY}","providers":{{"claudeAgent":{{"homePath":" ~/t3-home ","apiKey":"{KEY}"}}}}}}"#);
    let whole = ["~/t3-home/projects [T3 Code] [-] 2"];
    let none: [&str; 0] = [];
    let named = |home: &str| format!(r#"{{"apiKey":"{KEY}","providers":{{"claudeAgent":{{"homePath":{}}}}}}}"#, serde_json::to_string(home).unwrap());
    let instance = |entry: &str| format!(r#"{{"providerInstances":{{"a":{{"driver":"claudeAgent","environment":[{entry},{{"name":"ANTHROPIC_API_KEY","value":"{KEY}","sensitive":true}}]}}}}}}"#);
    let outside = w.dir.join("t3-home").display().to_string();
    let cases: Vec<(&str, String, &[&str])> = vec![
        ("whole", good.clone(), &whole),
        ("a byte order mark", format!("\u{feff}{good}"), &whole),
        ("empty", String::new(), &none),
        ("cut short", good[..good.len() - 2].to_owned(), &none),
        ("a key where none may be", format!("{{{KEY}: 1}}"), &none),
        ("another shape", r#"{"providers":[],"providerInstances":{"a":7,"b":{"driver":"claudeAgent","environment":{},"config":[]}}}"#.to_owned(), &none),
        ("2 MiB", format!("{good}{}", " ".repeat(2 << 20)), &none),
        ("relative", named("t3-home"), &none),
        ("up", named("~/x/../t3-home"), &none),
        ("the home itself", named("~"), &none),
        ("a network path", named(r"\\server\share"), &none),
        ("a network path, slashes", named("//server/share"), &none),
        ("not there", named(&outside), &none),
        ("by its variable", instance(r#"{"name":"CLAUDE_CONFIG_DIR","value":"~/t3-home"}"#), &whole),
        ("a sensitive one", instance(r#"{"name":"CLAUDE_CONFIG_DIR","value":"~/t3-home","sensitive":true}"#), &none),
        ("another harness's variable", instance(r#"{"name":"CODEX_HOME","value":"~/t3-home"}"#), &none),
        ("more homes than are looked at", format!(r#"{{"providerInstances":{{{}"z":{{"driver":"claudeAgent","config":{{"homePath":"~/t3-home"}}}}}}}}"#, (0..HOMES_MOST).map(|n| format!(r#""a{n:03}":{{"driver":"claudeAgent","config":{{"homePath":"~/none/{n}"}}}},"#)).collect::<String>()), &none),
        ("another driver", r#"{"providerInstances":{"a":{"driver":"other","config":{"homePath":"~/t3-home"}}}}"#.to_owned(), &none),
    ];
    for (name, text, expect) in cases {
        w.put(settings, &text);
        let log = logged(|| {
            let found = w.look();
            assert_eq!(said(&found, "claude-code"), expect, "{name}");
            assert!(!format!("{found:?}").contains(KEY), "{name}: in the frame");
        });
        assert!(!log.contains("sk-") && !log.contains("t3-home") && !log.contains("server"), "{name}: {log}");
    }
    // Why one is not read is said by its place.
    w.put(settings, "{\n  nope");
    let log = logged(|| drop(w.look()));
    assert!(log.contains("line=2"), "{log}");
}

#[test]
fn t3_codes_settings_are_looked_for_in_its_own_folder_first() {
    let w = World::on("t3-home", Os::Linux, &[("T3CODE_HOME", "~/kept/t3")]);
    w.claude("one", 0..1);
    w.claude("two", 1..2);
    w.put("kept/t3/userdata/settings.json", r#"{"providers":{"claudeAgent":{"homePath":"~/two"}}}"#);
    assert_eq!(w.said("claude-code"), ["~/two/projects [T3 Code] [-] 1"]);
    w.put(".t3/userdata/settings.json", r#"{"providers":{"claudeAgent":{"homePath":"~/one"}}}"#);
    assert_eq!(w.said("claude-code"), ["~/one/projects [T3 Code] [-] 1"]);
}

// --- what is never touched ------------------------------------------------------

#[test]
fn only_a_whole_path_on_this_machine_names_a_folder() {
    let home = Path::new("/home/me");
    let at = |text: &str, windows: bool| named(text, home, windows).map(|path| path.to_string_lossy().into_owned());
    assert_eq!(at("~/.codex", false).as_deref(), Some("/home/me/.codex"));
    assert_eq!(at(" /srv/codex ", false).as_deref(), Some("/srv/codex"));
    for not in ["", "~", "~/", "~me/x", "~//etc", "codex", "./codex", "/a/../b", "~/..", "//server/share", r"\\server\share", r"C:\codex", "/a\n/b", "/a\0"] {
        assert_eq!(at(not, false), None, "{not:?}");
    }
    for drive in [r"C:\Users\me\.codex", "d:/codex"] {
        assert_eq!(at(drive, true).as_deref(), Some(drive));
    }
    assert!(at(r"~\.codex", true).is_some());
    for not in [
        r"\\server\share", "//server/share", r"\\?\UNC\server\share", r"\\?\C:\x", r"\\.\pipe\x", r"/\server\share", r"\codex", "/codex", "C:codex", "C:", r"C:\\server", r"C:\a\..\b", r"C:\a\.. \b",
        r"C:\a\...\b", r"C:\a:stream", r"~\\server\share", r"~/\server\share", r"~\C:\x", r"~\..\x", "1:/x",
    ] {
        assert_eq!(at(not, true), None, "{not:?}");
    }
}

#[test]
fn what_macos_guards_is_closed_in_any_case_and_library_but_for_orca() {
    let home = Path::new("/Users/me");
    let orca = home.join("Library/Application Support/orca");
    let guard = Guard { homes: vec![home.to_owned()], library: vec![orca.clone()] };
    for closed in ["/Volumes/Disk/x", "/volumes/disk", "/System/Volumes/Data/Volumes/Disk", "/System/Volumes/Data/Users/me/Documents/x",
        "/system/volumes/data/Users/me/Documents/claude", "/system/volumes/data/Volumes/Disk/claude", "/system/volumes/data/Users/me/Library/Mail", "/SYSTEM/Volumes/data/users/ME/documents/x"] {
        assert!(guard.closed(Path::new(closed), false) && guard.closed(Path::new(closed), true), "{closed}");
    }
    for closed in ["Documents", "Desktop/x", "Downloads/x/y", "documents/x", "Library", "Library/Mail", "Library/Application Support/other", "Library/Application Support/orca-2"] {
        assert!(guard.closed(&home.join(closed), false), "{closed}");
    }
    for open in ["/system/volumes/data/Users/me/.codex", "/system/volumes/data/Users/me/Library/Application Support/orca", "/System/Volumes/Database/Users/me/Documents"] {
        assert!(!guard.closed(Path::new(open), false), "{open}");
    }
    for open in ["", ".codex", "Documents.old", "x/Documents", "Library/Application Support/orca", "Library/Application Support/Orca/codex-accounts"] {
        assert!(!guard.closed(&home.join(open), false), "{open}");
    }
    // Passed through on the way to Orca's, and stopped at nowhere before it.
    for way in ["Library", "Library/Application Support"] {
        assert!(!guard.closed(&home.join(way), true) && guard.closed(&home.join(way), false), "{way}");
    }
    assert!(guard.closed(&home.join("Library/Mail"), true));
}

#[cfg(unix)]
#[test]
fn a_guarded_folder_is_left_alone_by_name_and_through_any_link() {
    let w = World::on("guarded", Os::Mac, &[("CLAUDE_CONFIG_DIR", "/Volumes/Disk/claude")]);
    for guarded in ["Documents", "Desktop", "Downloads", "Library"] {
        w.claude(&format!("{guarded}/claude"), 0..2);
        w.link(w.home.join(format!("{guarded}/claude")), &format!(".claude-{guarded}"));
    }
    // By a link to a link, and by one half way down.
    w.link(".claude-Documents", ".claude-again");
    w.link("../Documents/claude/projects", ".claude-inside/projects");
    // Orca's folder is in Library: what it links out to in Library is not.
    w.link(w.home.join("Library/claude"), "Library/Application Support/orca/claude-profiles/a/home");
    w.put(".t3/userdata/settings.json", r#"{"providers":{"claudeAgent":{"homePath":"~/Documents/claude"}}}"#);
    let found = w.look();
    assert!(said(&found, "claude-code").is_empty(), "{found:?}");
    // T3 Code's settings themselves, linked there.
    w.claude("t3-home", 5..6);
    std::fs::remove_file(w.home.join(".t3/userdata/settings.json")).unwrap();
    w.put("Documents/settings.json", r#"{"providers":{"claudeAgent":{"homePath":"~/t3-home"}}}"#);
    w.link(w.home.join("Documents/settings.json"), ".t3/userdata/settings.json");
    assert!(w.said("claude-code").is_empty());
    // A session that is a link into one: neither counted nor imported.
    w.claude(".claude-work", 10..11);
    w.link(w.home.join(format!("Documents/claude/projects/-work/{}.jsonl", id(0))), &format!(".claude-work/projects/-work/{}.jsonl", id(20)));
    assert_eq!(w.look().sessions["claude-code"][0].count, 1);
    assert_eq!(w.import("claude-code", "~/.claude-work/projects"), [id(10)]);
}

/// The harness's own archive behind a guard is not looked into to tell which
/// sessions of another archive it has too.
#[cfg(unix)]
#[test]
fn an_own_archive_behind_a_guard_has_no_say_in_what_another_holds() {
    let w = World::on("own-archive", Os::Mac, &[]);
    w.codex(&format!("Documents/archive/{}", rollout(1)), 1);
    w.link(w.home.join("Documents/archive"), ".codex/archived_sessions");
    w.codex(&format!(".codex-work/archived_sessions/{}", rollout(1)), 1);
    let work = "~/.codex-work/archived_sessions";
    // Were the link followed, the one session would be the harness's own.
    assert_eq!(w.said("codex"), [format!("{work} [~/.codex-work] [archive] 1")]);
    assert_eq!(w.import("codex", work), [id(1)]);
    // Nor through a link in an archive that is open.
    std::fs::remove_file(w.home.join(".codex/archived_sessions")).unwrap();
    w.link(w.home.join("Documents/archive").join(rollout(1)), &format!(".codex/archived_sessions/{}", rollout(1)));
    assert_eq!(w.look().sessions["codex"][1].count, 1);
    // One it truly has is its own.
    std::fs::remove_file(w.home.join(".codex/archived_sessions").join(rollout(1))).unwrap();
    w.codex(&format!(".codex/archived_sessions/{}", rollout(1)), 1);
    assert_eq!(w.said("codex"), ["~/.codex/archived_sessions [-] [archive] 1", &format!("{work} [~/.codex-work] [archive] 0")]);
}

/// The harness's own walk goes through no link to a folder, so what is behind
/// one is not its own: left out of both, it would be in neither.
#[cfg(unix)]
#[test]
fn a_session_behind_a_link_in_the_harnesss_own_folder_is_still_imported_from_the_other() {
    let w = World::new("own-linked");
    w.codex(&format!("elsewhere/11/18/{}", rollout(1)), 1);
    w.link(w.home.join("elsewhere"), ".codex/sessions/2026");
    w.codex(&format!(".codex-work/sessions/{}", by_its_day(1)), 1);
    let work = "~/.codex-work/sessions";
    assert!(w.import("codex", "~/.codex/sessions").is_empty(), "not read there");
    assert_eq!(w.said("codex"), [format!("{work} [~/.codex-work] [-] 1")]);
    assert_eq!(w.import("codex", work), [id(1)]);
}

/// A name found to lead somewhere open, then made to lead into a guarded
/// folder before it is counted: what was found is counted, not what it leads
/// to since.
#[cfg(unix)]
#[test]
fn a_folder_swapped_after_it_was_judged_is_not_followed() {
    let mut w = World::on("swapped", Os::Mac, &[]);
    w.claude("kept", 0..1);
    w.claude("Documents/claude", 10..15);
    w.link(w.home.join("kept"), ".claude-work");
    let (link, guarded) = (w.home.join(".claude-work"), w.home.join("Documents/claude"));
    let to = guarded.clone();
    // It opens between the two.
    w.machine.open = Arc::new(move |_| {
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&to, &link)
    });
    assert_eq!(w.said("claude-code"), ["~/.claude-work/projects [~/.claude-work] [-] 1"]);
    // The folder itself swapped for a link: not counted at all.
    std::fs::remove_file(w.home.join(".claude-work")).unwrap();
    w.link(w.home.join("kept"), ".claude-work");
    let kept = w.home.join("kept");
    w.machine.open = Arc::new(move |_| {
        std::fs::rename(&kept, kept.with_extension("away"))?;
        std::os::unix::fs::symlink(&guarded, &kept)
    });
    assert!(w.said("claude-code").is_empty());
}

#[cfg(unix)]
#[test]
fn a_home_in_the_nodes_own_folder_is_pills_and_never_offered() {
    let w = World::on("own-data", Os::Linux, &[("CODEX_HOME", "{home}/.pill/node/homes/codex")]);
    w.codex(&format!(".pill/node/homes/codex/sessions/{}", by_its_day(0)), 0);
    w.link(w.home.join(".pill/node/homes/codex"), ".codex-linked");
    assert!(w.said("codex").is_empty());
}

#[test]
fn a_folder_that_never_opens_costs_its_wait_and_the_look_its_budget() {
    let mut w = World::new("held");
    for name in ["a", "b", "c", "d"] {
        w.claude(&format!(".claude-{name}"), 0..1);
    }
    let held = w.home.join(".claude-a");
    w.machine.open = Arc::new(move |folder| {
        if folder.starts_with(&held) {
            std::thread::sleep(Duration::from_secs(20));
        }
        Ok(())
    });
    w.machine.root_wait = Duration::from_millis(300);
    let began = Instant::now();
    let log = logged(|| assert_eq!(w.look().sessions["claude-code"].len(), 3, "the others are still found"));
    assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
    assert!(log.contains("claude-code") && log.contains(LATE) && !log.contains(".claude-a"), "why one is not offered is said, never which: {log}");
    // None opens: the budget ends the look.
    w.machine.open = Arc::new(|_| {
        std::thread::sleep(Duration::from_secs(20));
        Ok(())
    });
    for name in ["e", "f", "g", "h", "i", "j"] {
        w.claude(&format!(".claude-{name}"), 0..1);
    }
    w.machine.look_wait = Duration::from_millis(700);
    let began = Instant::now();
    assert!(w.said("claude-code").is_empty());
    assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
}

/// An app whose folder hangs is not named, and costs nothing else: not the
/// other apps, not the sessions.
#[test]
fn an_app_whose_folder_hangs_takes_nothing_from_the_rest() {
    let mut w = World::new("app-hangs");
    std::fs::create_dir_all(w.home.join(".t3/userdata")).unwrap();
    std::fs::create_dir_all(w.home.join(".paradev")).unwrap();
    w.codex(&format!(".codex/archived_sessions/{}", rollout(1)), 1);
    w.claude(".config/orca/claude-profiles/a/home", 0..1);
    w.machine.there = Arc::new(|folder| {
        if folder.ends_with(".t3/userdata") {
            std::thread::sleep(Duration::from_secs(20));
        }
        folder.is_dir()
    });
    w.machine.root_wait = Duration::from_millis(500);
    let began = Instant::now();
    let found = w.look();
    assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
    assert_eq!(found.apps, ["Orca", "Paradev"]);
    assert_eq!(said(&found, "codex"), ["~/.codex/archived_sessions [-] [archive] 1"]);
    assert_eq!(found.sessions["claude-code"].len(), 1);
}

#[test]
fn a_harness_is_given_sixteen_folders_at_most() {
    let w = World::new("most");
    for n in 0..20 {
        w.claude(&format!(".claude-{n:02}"), n..n + 1);
    }
    assert_eq!(w.said("claude-code").len(), 16);
}

/// Databases planted where the apps keep theirs are not opened: their last
/// read stays as it was, and SQLite leaves nothing beside them.
#[cfg(unix)]
#[test]
fn no_database_is_opened() {
    let w = World::new("databases");
    w.put(".t3/userdata/settings.json", "{}");
    w.codex(&format!(".config/orca/codex-runtime-home/home/sessions/{}", by_its_day(0)), 0);
    let planted = [
        ".t3/userdata/statev2.sqlite",
        ".config/orca/agent-session-domain.db",
        ".config/orca/codex-runtime-home/home/state_5.sqlite",
        ".gemini/antigravity-cli/conversations/a.db",
        ".gemini/antigravity-acp/conversations/b.db",
    ];
    // Older than its last write, so any read of it at all moves it.
    let read_at = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
    for path in planted {
        let at = w.put(path, "");
        let db = rusqlite::Connection::open(&at).unwrap();
        db.pragma_update(None, "journal_mode", "WAL").unwrap();
        db.execute_batch("CREATE TABLE t (a); INSERT INTO t VALUES (1);").unwrap();
        drop(db);
        std::fs::File::options().write(true).open(&at).unwrap().set_times(std::fs::FileTimes::new().set_accessed(read_at)).unwrap();
    }
    let found = w.look();
    assert_eq!(said(&found, "antigravity"), ["~/.gemini/antigravity-acp/conversations [-] [ACP] 1"], "counted by its name");
    assert_eq!(found.sessions["codex"].len(), 1);
    for path in planted {
        let at = w.home.join(path);
        assert_eq!(std::fs::metadata(&at).unwrap().accessed().unwrap(), read_at, "{path} was read");
        for beside in ["-shm", "-wal", "-journal"] {
            assert!(!Path::new(&format!("{}{beside}", at.display())).exists(), "{path}{beside}");
        }
    }
}
