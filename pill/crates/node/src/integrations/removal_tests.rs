//! A profile removed ([`IntegrationOp::ProfileWipe`]) while an agent's run,
//! a check or another program of it is under way: nothing of it is written
//! back.

use std::path::Path;
use std::time::Instant;

use super::*;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-removal-{name}-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap()
}

fn runner(dir: &Path, script: &str) -> Runner {
    let runner = Runner { data: dir.join("data"), path: "/usr/bin:/bin".into(), clipboard: Clipboard::Unavailable, mcp: None };
    std::fs::create_dir_all(runner.bin()).unwrap();
    crate::test_files::write_executable(&runner.bin().join("ex-tool"), script);
    runner
}

fn spec(argv: &[&str]) -> IntegrationRunSpec {
    IntegrationRunSpec { integration_id: "example".into(), profile: "work".into(), program: "ex-tool".into(), argv: argv.iter().map(|word| (*word).to_owned()).collect(), ..IntegrationRunSpec::default() }
}

fn exec(run: IntegrationRunSpec) -> IntegrationOp {
    IntegrationOp::Exec { run, timeout_ms: 60_000, max_output_bytes: 4_096, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None }
}

fn probe(run: IntegrationRunSpec) -> IntegrationOp {
    IntegrationOp::Probe { run, timeout_ms: 60_000, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: Default::default() }
}

fn wipe() -> IntegrationOp {
    IntegrationOp::ProfileWipe { integration_id: "example".into(), profile: "work".into() }
}

fn asked(runner: &Runner, op: IntegrationOp) -> tokio::task::JoinHandle<IntegrationResult> {
    let runner = runner.clone();
    tokio::spawn(async move { runner.answer(op).await })
}

/// Says its pid in `<dir>/pid`, and renews its login once `<dir>/go` is
/// there, its folders made again first, as a CLI makes its own.
fn renews_its_login(dir: &Path) -> String {
    let dir = dir.display();
    format!("#!/bin/sh\ntrap '' TERM\necho $$ > '{dir}/pid.new'\nmv '{dir}/pid.new' '{dir}/pid'\nwhile [ ! -e '{dir}/go' ]; do sleep 0.05; done\nmkdir -p \"$XDG_CONFIG_HOME\"\necho token > \"$XDG_CONFIG_HOME/login\"\n")
}

async fn pid_in(dir: &Path) -> i32 {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(pid) = std::fs::read_to_string(dir.join("pid")).ok().and_then(|pid| pid.trim().parse().ok()) {
            return pid;
        }
        assert!(Instant::now() < deadline, "it never started");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Its program renews its login as its profile is removed: it is ended before
/// the folder goes, and writes nothing back.
async fn never_writes_its_login_back(name: &str, op: IntegrationOp) {
    let dir = scratch(name);
    let runner = runner(&dir, &renews_its_login(&dir));
    let running = asked(&runner, op);
    let pid = pid_in(&dir).await;
    let wiped = runner.answer(wipe()).await;
    assert!(matches!(wiped, IntegrationResult::ProfileWiped { removed_profile_dir: true, .. }), "{name}: {wiped:?}");
    std::fs::write(dir.join("go"), "").unwrap();
    let answered = running.await.unwrap();
    // As long again as a login takes to be written.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let folder = runner.profile_dir("example", "work").unwrap();
    assert!(!folder.exists(), "{name}: the removed profile's login came back: {:?}", std::fs::read_to_string(folder.join("config/login")));
    // SAFETY: signal 0 only asks whether the process is there.
    assert!(unsafe { libc::kill(pid, 0) } != 0, "{name}: still running");
    let IntegrationResult::Refused { reason } = answered else { panic!("{name}: {answered:?}") };
    assert!(reason.contains("removed"), "{name}: {reason}");
    if name == "exec" {
        assert!(pill_proto::integrations_exec::refused_after_start(&reason), "{reason}");
    }
    // Added again under the same name: runs as any does.
    assert!(!matches!(asked(&runner, exec(spec(&["list"]))).await.unwrap(), IntegrationResult::Refused { .. }), "{name}");
    assert!(folder.join("config/login").is_file(), "{name}");
    let _ = std::fs::remove_dir_all(dir);
}

/// An agent's run. The hub reads from the refusal that it had started.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_under_way_never_writes_its_login_back_to_a_removed_profile() {
    never_writes_its_login_back("exec", exec(spec(&["list"]))).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_check_under_way_never_writes_its_login_back_to_a_removed_profile() {
    never_writes_its_login_back("probe", probe(spec(&["status"]))).await;
}

const WRITES: &str = "#!/bin/sh\nmkdir -p \"$XDG_CONFIG_HOME\"\necho token > \"$XDG_CONFIG_HOME/login\"\n";

/// A run or a check whose order came before its profile's removal, and which
/// gets to start only after it: refused, no folder made. An MCP server's
/// check, which waits its turn, likewise.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_or_a_check_that_comes_to_start_after_the_removal_never_does() {
    let dir = scratch("overtaken");
    let runner = runner(&dir, WRITES);
    let before = local_import::wipes_over(&runner, "example", "work");
    drop(local_import::note_wipe(&runner, "example", "work"));
    let run = spec(&["list"]);
    let said = runner.exec(&run, 10_000, 1_024, None, false, &BTreeMap::new(), input_spool::Given::Nothing, before).await;
    assert_eq!(said, IntegrationResult::Refused { reason: owner_step::REMOVED_BEFORE.into() });
    let folder = runner.profile_dir("example", "work").unwrap();
    assert!(!folder.exists());

    let lock = runner.profile_lock("example", "work");
    let turn = lock.clone().lock_owned().await;
    let held = Arc::strong_count(&lock);
    let mut mcp = probe(spec(&[]));
    if let IntegrationOp::Probe { mcp, .. } = &mut mcp {
        *mcp = Some(McpProbe::default());
    }
    let checking = asked(&runner, mcp);
    in_line(&lock, held).await;
    drop(local_import::note_wipe(&runner, "example", "work"));
    drop(turn);
    assert_eq!(checking.await.unwrap(), IntegrationResult::Refused { reason: owner_step::REMOVED_BEFORE.into() });
    assert!(!folder.exists());
    let _ = std::fs::remove_dir_all(dir);
}

/// What comes while a removal is under way is of the profile being removed:
/// refused there and then, waiting for nothing, and nothing of it prepared. So
/// is one that only gets to start once the removal is over; one that comes
/// after it, of a profile added again, runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_comes_during_a_removal_is_refused_and_makes_no_folder() {
    let dir = scratch("during");
    let runner = runner(&dir, WRITES);
    crate::test_files::write_executable(&runner.bin().join("glab"), WRITES);
    let folder = runner.profile_dir("example", "work").unwrap();
    // As the removal holds it.
    let turn = runner.profile_lock("example", "work").lock_owned().await;
    let removing = ["example", "gitlab"].map(|integration| local_import::note_wipe(&runner, integration, "work"));
    let polled = IntegrationOp::ExtensionPairPoll { pair: ExtensionPairSpec { run: spec(&[]), verify_args: vec!["doctor".into()], ..ExtensionPairSpec::default() } };
    for (name, op) in [("exec", exec(spec(&["list"]))), ("probe", probe(spec(&["status"]))), ("Git token", git_token()), ("pairing", polled)] {
        let said = tokio::time::timeout(Duration::from_secs(10), runner.answer(op)).await.unwrap_or_else(|_| panic!("{name}: it waited"));
        assert_eq!(said, IntegrationResult::Refused { reason: owner_step::REMOVED_BEFORE.into() }, "{name}");
    }
    assert_eq!(runner.prepare_async(&spec(&["list"]), &[], false, true).await.err().as_deref(), Some(owner_step::REMOVED_BEFORE));
    assert_eq!(runner.mcp_preparing(&spec(&[])).err().as_deref(), Some(owner_step::REMOVED_BEFORE));
    let came = local_import::wipes_over(&runner, "example", "work");
    drop(removing);
    drop(turn);
    let late = runner.exec(&spec(&["list"]), 10_000, 1_024, None, false, &BTreeMap::new(), input_spool::Given::Nothing, came).await;
    assert_eq!(late, IntegrationResult::Refused { reason: owner_step::REMOVED_BEFORE.into() });
    assert!(!folder.exists() && !runner.profile_dir("gitlab", "work").unwrap().exists());
    assert!(!matches!(runner.answer(exec(spec(&["list"]))).await, IntegrationResult::Refused { .. }));
    assert!(folder.join("config/login").is_file());
    let _ = std::fs::remove_dir_all(dir);
}

/// A pairing that waited for its profile's turn behind its removal starts
/// nothing: the folder is not made again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pairing_that_waited_behind_a_removal_never_starts() {
    let dir = scratch("pairing");
    let runner = runner(&dir, WRITES);
    let folder = runner.profile_dir("example", "work").unwrap();
    renew_host_proof(&runner.data).unwrap();
    let proof = HostProof(read_host_proof(&runner.data).unwrap());
    let start = IntegrationOp::ExtensionPairStart { pair: ExtensionPairSpec { run: spec(&[]), ..ExtensionPairSpec::default() }, replace_browser_id: None, host_proof: Some(proof) };
    let lock = runner.profile_lock("example", "work");
    let turn = lock.clone().lock_owned().await;
    let held = std::sync::Arc::strong_count(&lock);
    let starting = asked(&runner, start);
    let deadline = Instant::now() + Duration::from_secs(10);
    while std::sync::Arc::strong_count(&lock) == held {
        assert!(Instant::now() < deadline, "it never came to wait for its turn");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    drop(local_import::note_wipe(&runner, "example", "work"));
    drop(turn);
    assert_eq!(starting.await.unwrap(), IntegrationResult::Refused { reason: owner_step::REMOVED_BEFORE.into() });
    assert!(!folder.exists());
    let _ = std::fs::remove_dir_all(dir);
}

fn git_token() -> IntegrationOp {
    IntegrationOp::ProfileGitToken { integration_id: "gitlab".into(), profile: "work".into(), host: None, checked: None }
}

/// A forge's CLI asked for its profile's Git token writes its config, token
/// and all, as it ends (`glab` does, once it has looked for an update): ended
/// before its profile's folder goes, it writes nothing back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_git_token_being_read_never_writes_its_config_back_to_a_removed_profile() {
    let dir = scratch("git-token");
    let runner = runner(&dir, WRITES);
    let at = dir.display();
    let glab = format!("#!/bin/sh\ntrap '' TERM\necho $$ > '{at}/pid.new'\nmv '{at}/pid.new' '{at}/pid'\nwhile [ ! -e '{at}/go' ]; do sleep 0.05; done\nmkdir -p \"$GLAB_CONFIG_DIR\"\necho 'token: glpat-late0001' > \"$GLAB_CONFIG_DIR/config.yml\"\necho glpat-late0001\n");
    crate::test_files::write_executable(&runner.bin().join("glab"), &glab);
    let reading = asked(&runner, git_token());
    let pid = pid_in(&dir).await;
    let wiped = runner.answer(IntegrationOp::ProfileWipe { integration_id: "gitlab".into(), profile: "work".into() }).await;
    assert!(matches!(wiped, IntegrationResult::ProfileWiped { removed_profile_dir: true, .. }), "{wiped:?}");
    // SAFETY: signal 0 only asks whether the process is there.
    assert!(unsafe { libc::kill(pid, 0) } != 0, "still running");
    std::fs::write(dir.join("go"), "").unwrap();
    let IntegrationResult::Refused { reason } = reading.await.unwrap() else { panic!("a token of a removed profile") };
    assert!(reason.contains("removed while it ran"), "{reason}");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!runner.profile_dir("gitlab", "work").unwrap().exists(), "the removed profile's token came back");
    // Added again under the same name: read as any is.
    assert!(matches!(runner.answer(git_token()).await, IntegrationResult::GitToken { token } if token.expose() == "glpat-late0001"));
    let _ = std::fs::remove_dir_all(dir);
}

/// A check whose test was ended by its profile's removal runs no cleanup, the
/// removal over by then or not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_check_ended_by_a_removal_runs_no_cleanup() {
    let dir = scratch("cleanup");
    let at = dir.display();
    let script = format!("#!/bin/sh\n[ \"$1\" = cleanup ] && {{ touch '{at}/cleaned'; exit 0; }}\necho $$ > '{at}/pid.new'\nmv '{at}/pid.new' '{at}/pid'\nwhile [ ! -e '{at}/go' ]; do sleep 0.05; done\n");
    let runner = runner(&dir, &script);
    let mut check = probe(spec(&["status"]));
    if let IntegrationOp::Probe { cleanup_args, .. } = &mut check {
        *cleanup_args = vec!["cleanup".into()];
    }
    let checking = asked(&runner, check.clone());
    pid_in(&dir).await;
    // As a removal that gave up waiting has it: nothing is under way any more.
    assert_eq!(owner_step::end_removed(&runner, "example", "work").await, 0);
    assert_eq!(checking.await.unwrap(), IntegrationResult::Refused { reason: owner_step::REMOVED_WHILE.into() });
    assert!(!dir.join("cleaned").exists(), "its cleanup ran on the removed profile");
    // Any other runs it.
    std::fs::write(dir.join("go"), "").unwrap();
    assert!(matches!(runner.answer(check).await, IntegrationResult::Probed { ok: true, .. }));
    assert!(dir.join("cleaned").exists());
    let _ = std::fs::remove_dir_all(dir);
}

/// What was still being prepared as its profile was removed, its caller gone
/// or not, makes no folder; prepared already, its program never starts.
#[tokio::test]
async fn what_is_prepared_as_its_profile_is_removed_makes_no_folder_and_starts_nothing() {
    let dir = scratch("prepared");
    let runner = runner(&dir, WRITES);
    let run = spec(&["list"]);
    let folder = runner.profile_dir("example", "work").unwrap();
    let under_way = owner_step::UnderWay::new(&runner, &run);
    let (left, ()) = tokio::join!(owner_step::end_removed(&runner, "example", "work"), async {
        under_way.until_called_off().await;
        let held = runner.prepare_given(&run, &run.argv, false, true, None, &input_spool::Given::Nothing, Some(&under_way));
        assert_eq!(held.err().as_deref(), Some(owner_step::REMOVED_BEFORE));
        drop(under_way);
    });
    assert_eq!(left, 0);
    assert!(!folder.exists());

    // An MCP server's, known to the removal before its thread comes to it.
    let preparing = runner.mcp_preparing(&spec(&[])).unwrap();
    let (left, ()) = tokio::join!(owner_step::end_removed(&runner, "example", "work"), async {
        assert_eq!(preparing().err().as_deref(), Some(owner_step::REMOVED_BEFORE));
    });
    assert_eq!(left, 0);
    assert!(!folder.exists());

    let prepared = runner.prepare_async(&run, &run.argv, false, true).await.unwrap();
    let (left, ()) = tokio::join!(owner_step::end_removed(&runner, "example", "work"), async {
        prepared.until_called_off().await;
        let why = bounded(&prepared, Duration::from_secs(10), 1_024, false).await.err();
        assert_eq!(why.as_deref(), Some(owner_step::REMOVED_BEFORE));
        drop(prepared);
    });
    assert_eq!(left, 0);
    assert!(!folder.join("config/login").exists(), "it never ran");
    let _ = std::fs::remove_dir_all(dir);
}
