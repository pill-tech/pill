//! The homes of each mode on Windows, made as an ordinary person makes them:
//! no administrator, no Developer Mode, so no symbolic link (error 1314).
//! Built on Linux (`cargo xwin test --no-run`), run on a real machine.
//!
//! Windows' redirection guard, which `sshd` turns on for all it starts,
//! forbids following a junction an ordinary person made (error 448). Under
//! it these tests fail, and say so: run them from the signed-in desktop or a
//! scheduled task, never over SSH alone. The one test for the guard itself
//! (`under_the_guard_…`) checks the refusal's words there.
#![cfg(windows)]

use std::os::windows::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use pill_node::grants::{self, RunAuth};
use pill_node::harness_tools::Paths;
use pill_node::settings::{prepare_home, prepare_mode_home};
use pill_platform::sealed_root::FileIdentity;
use pill_platform::storage::{OsStorage, PrivateStorage};
use pill_proto::wire::{GrantFile, GrantWrite, HarnessGrant, HarnessSettings, Settings, SettingsFile, TurnAuth};

const CODEX: &str = include_str!("../../../harnesses/codex.json");
const SECURITY: &str = include_str!("../../../harnesses/codex-security.json");
const ANTIGRAVITY: &str = include_str!("../../../harnesses/antigravity.json");
const OPENCODE: &str = include_str!("../../../harnesses/opencode.json");
const MUSE: &str = include_str!("../../../harnesses/muse.json");
const MUSE_AUTH: &str = "xdg/config/muse/auth.json";

struct World {
    dir: PathBuf,
    paths: Paths,
    settings: Settings,
    table: HarnessSettings,
    /// The sign-in's path in the harness's home.
    sign_in: &'static str,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Whether this process may follow a junction it made: one made by the
/// system's own `mklink`, so nothing here rests on the code it tests.
fn guarded() -> bool {
    let dir = std::env::temp_dir().join(format!("pill-guard-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("to")).unwrap();
    let made = std::process::Command::new("cmd").args(["/d", "/c", "mklink", "/J"]).arg(dir.join("link")).arg(dir.join("to")).output().unwrap();
    assert!(made.status.success(), "mklink /J: {}", String::from_utf8_lossy(&made.stderr));
    let followed = std::fs::metadata(dir.join("link"));
    let _ = std::fs::remove_dir_all(&dir);
    match followed {
        Ok(_) => false,
        Err(err) if err.raw_os_error() == Some(448) => true,
        Err(err) => panic!("a junction could not be followed: {err}"),
    }
}

fn unguarded_world(table: &str, sign_in: &'static str) -> World {
    assert!(!guarded(), "Windows' redirection guard is on for this process (error 448): run this from the desktop or a scheduled task, not over SSH");
    world(table, sign_in)
}

fn world(table: &str, sign_in: &'static str) -> World {
    let dir = std::env::temp_dir().join(format!("pill-modes-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    // Said, not required: with the right to make them, these pass too but
    // show less.
    if std::os::windows::fs::symlink_file(dir.join("x"), dir.join("symlink")).is_ok() {
        eprintln!("NOTE: this account may make symbolic links; these tests show more where it may not");
        std::fs::remove_file(dir.join("symlink")).unwrap();
    }
    let table: HarnessSettings = serde_json::from_str(table).unwrap();
    let settings = Settings { address: Some("http://hub:1".into()), harnesses: vec![table.clone()], ..Settings::default() };
    let paths = Paths::with_home(&dir.join("node"), dir.join("person"));
    prepare_home(&table, &paths).unwrap();
    World { dir, paths, settings, table, sign_in }
}

impl World {
    fn home(&self) -> PathBuf {
        self.paths.harness_home(&self.table.harness).unwrap()
    }

    fn shared(&self) -> PathBuf {
        self.home().join(self.sign_in)
    }

    fn prepare(&self, mode: RunAuth) -> PathBuf {
        prepare_mode_home(&self.settings, &self.table, mode, &self.paths).unwrap_or_else(|why| panic!("{mode:?}: {why}"))
    }

    /// The sign-in's name in the account's mode home.
    fn at(&self) -> PathBuf {
        self.home().join(".modes").join("account").join(self.sign_in)
    }

    fn grant(&self, body: &str, version: u64, revoked: bool) -> HarnessGrant {
        let files = if revoked { Vec::new() } else { vec![GrantFile { path: format!("{{home}}/{}", self.sign_in), write: GrantWrite::Whole { body: body.into() } }] };
        HarnessGrant { harness: self.table.harness.clone(), account: "acc-1".into(), version, expires_at: None, files, revoked }
    }

    fn granted(&self, body: &str, version: u64) {
        grants::take_turn(&self.paths, &self.settings, &self.table.harness, Some(&TurnAuth::Account { grant: Some(self.grant(body, version, false)) })).unwrap();
    }

    fn assert_linked(&self) {
        assert_eq!(FileIdentity::of_path_unless_link(&self.at()).unwrap().unwrap(), FileIdentity::of_path(&self.shared()).unwrap(), "one file under both names");
        OsStorage.check_private(&self.at()).unwrap();
    }
}

fn is_junction(at: &Path) -> bool {
    std::fs::symlink_metadata(at).is_ok_and(|meta| meta.file_type().is_symlink_dir())
}

fn aged(at: &Path, by: u64) {
    std::fs::File::options().write(true).open(at).unwrap().set_modified(SystemTime::now() - Duration::from_secs(by)).unwrap();
}

/// As a harness renews its sign-in: written beside, moved onto the name.
fn put_over(at: &Path, body: &str, by: u64) {
    let beside = at.with_file_name(".renewed.tmp");
    std::fs::write(&beside, body).unwrap();
    aged(&beside, by);
    std::fs::rename(&beside, at).unwrap();
}

fn token(access: &str) -> String {
    // A refresh token of its own, and not the expiry a lease of the hub's is
    // written with: a sign-in its harness may renew.
    format!("{{\"access_token\":\"{access}\",\"refresh_token\":\"1//r\",\"expiry\":\"2098-02-03T04:05:06Z\"}}\n")
}

/// Codex's shared folders in both modes, and what each mode never has.
#[test]
fn a_codex_home_of_each_mode_shares_its_folders_with_no_privilege() {
    for (table, name) in [(CODEX, "codex"), (SECURITY, "codex-security")] {
        let world = unguarded_world(table, "auth.json");
        assert_eq!(world.table.harness, name);
        std::fs::write(world.shared(), token("own")).unwrap();
        std::fs::write(world.home().join("history.jsonl"), "one\n").unwrap();
        for mode in [RunAuth::Account, RunAuth::Api] {
            let home = world.prepare(mode);
            for folder in ["sessions", "archived_sessions", "skills", "thread-writer-locks", "rules", "shell_snapshots", "log"] {
                assert!(is_junction(&home.join(folder)), "{name} {mode:?} {folder}");
                let file = home.join(folder).join(format!("{}.txt", mode.as_str()));
                std::fs::write(&file, "kept").unwrap();
                assert_eq!(std::fs::read_to_string(world.home().join(folder).join(format!("{}.txt", mode.as_str()))).unwrap(), "kept");
            }
            std::fs::write(home.join("history.jsonl"), mode.as_str()).unwrap();
            assert_eq!(std::fs::read_to_string(world.home().join("history.jsonl")).unwrap(), mode.as_str());
            assert!(std::fs::symlink_metadata(home.join("config.toml")).unwrap().is_file());
            // The same again changes nothing.
            assert_eq!(world.prepare(mode), home);
        }
        world.assert_linked();
        let api = world.home().join(".modes").join("api");
        for sign_in in ["auth.json", "auth.lock"] {
            assert!(std::fs::symlink_metadata(api.join(sign_in)).is_err(), "{name}: no {sign_in} through the gateway");
        }
        // One left there goes.
        std::fs::hard_link(world.shared(), api.join("auth.json")).unwrap();
        world.prepare(RunAuth::Api);
        assert!(std::fs::symlink_metadata(api.join("auth.json")).is_err());
        assert_eq!(std::fs::read_to_string(world.shared()).unwrap(), token("own"));
        // The lock is one file for all of the account's runs.
        let lock = world.home().join("auth.lock");
        assert_eq!(FileIdentity::of_path(&lock).unwrap(), FileIdentity::of_path(&world.at().with_file_name("auth.lock")).unwrap());
    }
}

#[test]
fn an_antigravity_home_of_each_mode_shares_its_folders_with_no_privilege() {
    let world = unguarded_world(ANTIGRAVITY, ".gemini/antigravity-acp/acp_token.json");
    std::fs::create_dir_all(world.shared().parent().unwrap()).unwrap();
    std::fs::write(world.shared(), token("own")).unwrap();
    for mode in [RunAuth::Account, RunAuth::Api] {
        let gemini = world.prepare(mode).join(".gemini");
        for folder in ["config", "antigravity-cli", "antigravity-acp/conversations", "antigravity-acp/brain"] {
            assert!(is_junction(&gemini.join(folder)), "{mode:?} {folder}");
            std::fs::write(gemini.join(folder).join(mode.as_str()), "kept").unwrap();
            assert_eq!(std::fs::read_to_string(world.home().join(".gemini").join(folder).join(mode.as_str())).unwrap(), "kept");
        }
        assert!(std::fs::symlink_metadata(gemini.join("antigravity-acp/settings.json")).unwrap().is_file());
    }
    world.assert_linked();
    assert!(std::fs::symlink_metadata(world.home().join(".modes/api/.gemini/antigravity-acp/acp_token.json")).is_err());
}

/// Muse's configuration folder of each mode: its settings the mode's own, all
/// else the shared one's, the person's git settings beside it, and one lock for
/// every run of the account, none through the gateway.
#[test]
fn a_muse_home_of_each_mode_shares_its_folders_with_no_privilege() {
    let world = unguarded_world(MUSE, MUSE_AUTH);
    let git = world.dir.join("person").join(".config").join("git");
    std::fs::create_dir_all(&git).unwrap();
    std::fs::write(git.join("config"), "[user]\n").unwrap();
    prepare_home(&world.table, &world.paths).unwrap();
    let muse = world.shared().parent().unwrap().to_path_buf();
    // The shared home's git link in other letters is git's all the same.
    let config = muse.parent().unwrap();
    std::fs::rename(config.join("git"), config.join("GIT")).unwrap();
    std::fs::write(world.shared(), token("own")).unwrap();
    std::fs::write(muse.join("trust.json"), "{}").unwrap();
    let lock = muse.join(".auth.json.lock");
    for mode in [RunAuth::Api, RunAuth::Account] {
        // The same again changes nothing.
        for _ in 0..2 {
            let own = world.prepare(mode).join("xdg").join("config");
            assert!(is_junction(&own.join("git")), "{mode:?}");
            assert_eq!(std::fs::read_to_string(own.join("git").join("config")).unwrap(), "[user]\n");
            let own = own.join("muse");
            assert!(!is_junction(&own) && is_junction(&own.join("skills")), "{mode:?}");
            std::fs::write(own.join("skills").join(mode.as_str()), "kept").unwrap();
            assert_eq!(std::fs::read_to_string(muse.join("skills").join(mode.as_str())).unwrap(), "kept");
            assert_eq!(FileIdentity::of_path(&own.join("trust.json")).unwrap(), FileIdentity::of_path(&muse.join("trust.json")).unwrap());
            assert_eq!(std::fs::read_to_string(own.join("settings.json")).unwrap().contains("endpoint_transport"), mode == RunAuth::Api);
            for name in ["auth.json", ".auth.json.lock"] {
                assert_eq!(std::fs::symlink_metadata(own.join(name)).is_ok(), mode == RunAuth::Account, "{mode:?} {name}");
            }
            assert_eq!(lock.exists(), mode == RunAuth::Account, "made for its account's link alone");
        }
    }
    world.assert_linked();
    assert!(!muse.join("settings.json").exists());
    assert_eq!(FileIdentity::of_path(&lock).unwrap(), FileIdentity::of_path(&world.at().with_file_name(".auth.json.lock")).unwrap());
    // Ones left in the gateway's go, and the shared ones stay.
    let api = world.home().join(".modes").join("api").join("xdg").join("config").join("muse");
    std::fs::hard_link(world.shared(), api.join("auth.json")).unwrap();
    std::fs::hard_link(&lock, api.join(".auth.json.lock")).unwrap();
    world.prepare(RunAuth::Api);
    assert!(std::fs::symlink_metadata(api.join("auth.json")).is_err() && std::fs::symlink_metadata(api.join(".auth.json.lock")).is_err());
    assert_eq!(std::fs::read_to_string(world.shared()).unwrap(), token("own"));
    assert!(lock.is_file());
}

/// Windows drops the dots and spaces at a name's end: a file of one mode's
/// that would open as Muse's sign-in or its lock is refused in either mode,
/// with nothing made.
#[test]
fn a_muse_file_that_opens_as_its_sign_in_is_refused() {
    let world = world(MUSE, MUSE_AUTH);
    for name in ["auth.json.", ".auth.json.lock.", "AUTH.json. .", ".Auth.json.LOCK .."] {
        let mut table = world.table.clone();
        table.account.as_mut().unwrap().files.push(SettingsFile { path: format!("{{home}}/xdg/config/muse/{name}"), body: "{}".into() });
        for mode in [RunAuth::Account, RunAuth::Api] {
            let why = prepare_mode_home(&world.settings, &table, mode, &world.paths).unwrap_err();
            assert!(why.contains(name) && why.contains("never as its sign-in"), "{mode:?} {name:?}: {why}");
            assert!(!world.home().join(".modes").join(mode.as_str()).join("xdg").exists(), "{mode:?} {name:?}");
        }
        assert!(!world.shared().exists(), "{name:?}");
    }
}

/// The same of Codex's, and of one in a folder.
#[test]
fn a_codex_file_in_a_folder_or_that_opens_as_its_sign_in_is_refused() {
    for table in [CODEX, SECURITY] {
        let world = world(table, "auth.json");
        for name in ["themes/dark.json", "themes\\dark.json", "auth.json", "auth.json.", "AUTH.json. .", "auth.lock.", "Auth.LOCK .."] {
            let mut table = world.table.clone();
            table.account.as_mut().unwrap().files.push(SettingsFile { path: format!("{{home}}/{name}"), body: "{}".into() });
            for mode in [RunAuth::Account, RunAuth::Api] {
                let why = prepare_mode_home(&world.settings, &table, mode, &world.paths).unwrap_err();
                assert!(why.contains(name) && why.contains("straight in {home}") && why.contains("never as its sign-in"), "{} {mode:?} {name:?}: {why}", table.harness);
                assert_eq!(std::fs::read_dir(world.home().join(".modes").join(mode.as_str())).unwrap().count(), 0, "{} {mode:?} {name:?}", table.harness);
            }
            assert!(!world.shared().exists() && !world.home().join("themes").exists(), "{} {name:?}", table.harness);
        }
    }
}

/// One mode's own file named with a dot at its end is on the disk without
/// it, and still the mode's own on the next run: never moved into the shared
/// home, where the other mode would read it.
#[test]
fn a_muse_file_of_one_mode_with_a_dot_at_its_end_stays_its_own() {
    let world = unguarded_world(MUSE, MUSE_AUTH);
    let mut table = world.table.clone();
    table.account.as_mut().unwrap().files.push(SettingsFile { path: "{home}/xdg/config/muse/theme.json.".into(), body: "one mode's\n".into() });
    // By the folder's own list: a name asked for may be another on the disk.
    let themes = |muse: &Path| std::fs::read_dir(muse).unwrap().filter(|entry| entry.as_ref().unwrap().file_name().to_string_lossy().starts_with("theme.json")).count();
    for _ in 0..3 {
        let [account, api] = [RunAuth::Account, RunAuth::Api].map(|mode| prepare_mode_home(&world.settings, &table, mode, &world.paths).unwrap_or_else(|why| panic!("{mode:?}: {why}")).join("xdg").join("config").join("muse"));
        assert_eq!(std::fs::read_to_string(account.join("theme.json.")).unwrap(), "one mode's\n");
        assert_eq!((themes(&account), themes(&api), themes(world.shared().parent().unwrap())), (1, 0, 0));
    }
}

/// The same of Codex's, whose files are straight in its home.
#[test]
fn a_codex_file_of_one_mode_with_a_dot_at_its_end_stays_its_own() {
    for table in [CODEX, SECURITY] {
        let world = unguarded_world(table, "auth.json");
        let mut table = world.table.clone();
        table.account.as_mut().unwrap().files.push(SettingsFile { path: "{home}/theme.json.".into(), body: "one mode's\n".into() });
        // By the folder's own list: a name asked for may be another on the disk.
        let themes = |home: &Path| std::fs::read_dir(home).unwrap().filter(|entry| entry.as_ref().unwrap().file_name().to_string_lossy().starts_with("theme.json")).count();
        for _ in 0..3 {
            let [account, api] = [RunAuth::Account, RunAuth::Api].map(|mode| prepare_mode_home(&world.settings, &table, mode, &world.paths).unwrap_or_else(|why| panic!("{} {mode:?}: {why}", table.harness)));
            assert_eq!(std::fs::read_to_string(account.join("theme.json.")).unwrap(), "one mode's\n");
            assert_eq!((themes(&account), themes(&api), themes(&world.home())), (1, 0, 0), "{}", table.harness);
        }
    }
}

/// A sign-in renewed by the harness, by the hub, and taken back: what a
/// symbolic link does by itself.
#[test]
fn a_sign_in_is_renewed_and_taken_back_in_the_accounts_home_too() {
    for (table, sign_in) in [(CODEX, "auth.json"), (ANTIGRAVITY, ".gemini/antigravity-acp/acp_token.json"), (MUSE, MUSE_AUTH)] {
        let world = unguarded_world(table, sign_in);
        let read = |at: &Path| std::fs::read_to_string(at).unwrap();
        // No sign-in yet: none is made up.
        world.prepare(RunAuth::Account);
        assert!(!world.at().exists() && !world.shared().exists(), "{sign_in}");
        // The hub's reaches a home made before it, then a run's while it is on.
        world.granted(&token("one"), 1);
        world.assert_linked();
        world.granted(&token("two"), 2);
        world.assert_linked();
        assert_eq!(read(&world.at()), token("two"));
        // Named in other letters, it is the same file to Windows.
        let mut grant = world.grant(&token("three"), 3, false);
        grant.files[0].path = format!("{{home}}/{}", sign_in.replace("auth.json", "AUTH.json").replace("acp_token", "ACP_Token"));
        grants::apply(&world.paths, &world.settings, &grant).unwrap();
        world.assert_linked();
        assert_eq!(read(&world.at()), token("three"));
        // Written in place by the harness.
        std::fs::write(world.at(), token("in place")).unwrap();
        assert_eq!(read(&world.shared()), token("in place"));
        // Put over the link: a newer one is kept (never over Codex's or
        // Muse's, which only the hub renews), an older one let go.
        let kept = token(if sign_in.ends_with("auth.json") { "in place" } else { "renewed" });
        aged(&world.shared(), 60);
        put_over(&world.at(), &token("renewed"), 0);
        world.prepare(RunAuth::Account);
        world.assert_linked();
        assert_eq!(read(&world.shared()), kept);
        put_over(&world.at(), &token("stale"), 600);
        world.prepare(RunAuth::Account);
        world.assert_linked();
        assert_eq!(read(&world.at()), kept);
        // Taken back: gone under both names, and it stays gone.
        grants::apply(&world.paths, &world.settings, &world.grant("", 4, true)).unwrap();
        assert!(!world.shared().exists() && !world.at().exists(), "{sign_in}");
        world.prepare(RunAuth::Account);
        assert!(!world.shared().exists() && !world.at().exists(), "{sign_in}: it does not come back");
        // Signed out in the shared home by the harness itself: the same.
        std::fs::write(world.shared(), token("own")).unwrap();
        world.prepare(RunAuth::Account);
        world.assert_linked();
        std::fs::remove_file(world.shared()).unwrap();
        world.prepare(RunAuth::Account);
        assert!(!world.shared().exists() && !world.at().exists(), "{sign_in}: signed out");
        // A first sign-in the harness writes in its mode's home is kept.
        std::fs::write(world.at(), token("first")).unwrap();
        world.prepare(RunAuth::Account);
        world.assert_linked();
        assert_eq!(read(&world.shared()), token("first"));
    }
}

/// A sign-in the shared home has in other letters is the sign-in all the
/// same: linked for the account's runs, and never for the gateway's.
#[test]
fn a_sign_in_in_other_letters_is_never_in_the_gateways_home() {
    for (table, sign_in, written) in [(CODEX, "auth.json", "AUTH.json"), (ANTIGRAVITY, ".gemini/antigravity-acp/acp_token.json", ".gemini/antigravity-acp/ACP_Token.json"), (MUSE, MUSE_AUTH, "xdg/config/muse/AUTH.json")] {
        let world = unguarded_world(table, sign_in);
        std::fs::create_dir_all(world.shared().parent().unwrap()).unwrap();
        std::fs::write(world.home().join(written), token("own")).unwrap();
        for _ in 0..2 {
            world.prepare(RunAuth::Account);
            world.assert_linked();
            let api = world.prepare(RunAuth::Api);
            assert!(std::fs::symlink_metadata(api.join(sign_in)).is_err(), "{written}");
        }
    }
}

/// Pointing a junction again, or taking a home away, never touches what it
/// leads to; one leading out is pointed back.
#[test]
fn a_junction_goes_without_what_it_leads_to() {
    let world = unguarded_world(CODEX, "auth.json");
    let home = world.prepare(RunAuth::Api);
    let kept = world.home().join("sessions").join("kept.jsonl");
    std::fs::write(&kept, "kept").unwrap();
    let outside = world.dir.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("theirs.txt"), "theirs").unwrap();
    std::fs::remove_dir(home.join("sessions")).unwrap();
    assert!(kept.exists());
    let made = std::process::Command::new("cmd").args(["/d", "/c", "mklink", "/J"]).arg(home.join("sessions")).arg(&outside).output().unwrap();
    assert!(made.status.success());
    world.prepare(RunAuth::Api);
    assert_eq!(std::fs::read_to_string(home.join("sessions").join("kept.jsonl")).unwrap(), "kept", "pointed back");
    assert_eq!(std::fs::read_to_string(outside.join("theirs.txt")).unwrap(), "theirs");
    // A folder of the harness's own, with something in it, is moved to the
    // shared home where it is new there, and kept apart where it is not.
    std::fs::create_dir(home.join("new")).unwrap();
    std::fs::write(home.join("new").join("a"), "a").unwrap();
    std::fs::remove_dir(home.join("rules")).unwrap();
    std::fs::create_dir(home.join("rules")).unwrap();
    std::fs::write(home.join("rules").join("mine"), "mine").unwrap();
    world.prepare(RunAuth::Api);
    assert!(is_junction(&home.join("new")) && world.home().join("new").join("a").is_file());
    assert!(!is_junction(&home.join("rules")) && home.join("rules").join("mine").is_file());
    // A link in the shared home leads anywhere: it is not linked on.
    let made = std::process::Command::new("cmd").args(["/d", "/c", "mklink", "/J"]).arg(world.home().join("away")).arg(&outside).output().unwrap();
    assert!(made.status.success());
    world.prepare(RunAuth::Api);
    assert!(std::fs::symlink_metadata(home.join("away")).is_err());
    // Moved elsewhere, its junctions are made again.
    std::fs::rename(world.dir.join("node"), world.dir.join("moved")).unwrap();
    let moved = Paths::with_home(&world.dir.join("moved"), world.dir.join("person"));
    let there = prepare_mode_home(&world.settings, &world.table, RunAuth::Api, &moved).unwrap();
    assert_eq!(std::fs::read_to_string(there.join("sessions").join("kept.jsonl")).unwrap(), "kept");
    std::fs::remove_dir_all(there).unwrap();
    assert!(moved.harness_home("codex").unwrap().join("sessions").join("kept.jsonl").is_file());
}

/// The person's git settings are read through a junction, and left out where
/// Windows forbids it: they are never what a run is refused for.
#[test]
fn the_persons_git_settings_are_linked_or_left_out() {
    let world = world(OPENCODE, "none");
    let git = world.dir.join("person").join(".config").join("git");
    std::fs::create_dir_all(&git).unwrap();
    std::fs::write(git.join("config"), "[user]\n").unwrap();
    prepare_home(&world.table, &world.paths).unwrap();
    let link = world.home().join("xdg").join("config").join("git");
    if guarded() {
        assert!(std::fs::symlink_metadata(&link).is_err(), "no link git could not follow");
    } else {
        assert!(is_junction(&link));
        assert_eq!(std::fs::read_to_string(link.join("config")).unwrap(), "[user]\n");
    }
    prepare_home(&world.table, &world.paths).unwrap();
    assert!(git.join("config").is_file());
}

/// Over SSH, where Windows forbids it: refused in words that say what to do,
/// never left for the harness to fail on. Elsewhere there is nothing to see.
#[test]
fn under_the_guard_the_refusal_says_how_to_start_pill() {
    if !guarded() {
        eprintln!("SKIPPED: no redirection guard on this process");
        return;
    }
    let world = world(CODEX, "auth.json");
    let why = prepare_mode_home(&world.settings, &world.table, RunAuth::Api, &world.paths).unwrap_err();
    assert!(why.contains("Start menu") && why.contains("448"), "{why}");
}
