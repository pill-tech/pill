#![cfg(unix)]
//! Against a real `muse` (opt-in): `MUSE_LIVE_BIN=/path/to/muse cargo test
//! -p zeron-harness --test muse_folder_mcp_live -- --ignored --nocapture`.
//! Needs no login: its settings name a model (without one Muse starts no
//! server) and send Muse to a closed local port. The turn never gets an
//! answer: it is stopped once the servers have had time to start. Run it for every new
//! Muse Code pin: what keeps a folder's servers out is experimental there.
use futures::StreamExt;
use std::{path::Path, time::Duration};
use tokio::sync::{mpsc, oneshot};
use zeron_harness::{CancellationToken, Harness, MuseHarness, RunControls, TurnControl};
use zeron_proto::{AccessMode, AgentEvent, McpServer, RunRequest, SandboxLevel};

/// A server that only leaves `mark` behind.
fn marks(mark: &Path) -> (String, Vec<String>) {
    ("/bin/sh".into(), vec!["-c".into(), format!("echo started >> '{}'; cat > /dev/null", mark.display())])
}

fn started(mark: &Path) -> bool {
    std::fs::remove_file(mark).is_ok()
}

/// A run in the folder `work/inner` of the repository `work` below `base`, with
/// a home of its own there and one session server, which marks `own`.
fn live_request(base: &Path, access: AccessMode, own: &Path) -> RunRequest {
    let (work, home, config) = (base.join("work/inner"), base.join("home"), base.join("config"));
    for folder in [&work, &home, &config.join("muse"), &base.join("work/.git")] {
        std::fs::create_dir_all(folder).unwrap();
    }
    std::fs::write(
        config.join("muse/settings.json"),
        r#"{"schema_version":1,"model":"muse-spark-1.3","endpoint_transport":{"base_url":"http://127.0.0.1:9/v1","auth":"none"}}"#,
    )
    .unwrap();
    let (command, args) = marks(own);
    RunRequest {
        prompt: "hi".into(),
        prompt_prefix: None,
        harness: None,
        model: Some("muse-spark-1.3".into()),
        reasoning: None,
        model_options: Default::default(),
        cwd: work.display().to_string(),
        sandbox: SandboxLevel::WorkspaceWrite,
        auto_approve: false,
        access,
        plan: false,
        resume: None,
        attachments: vec![],
        worktree: None,
        mcp: None,
        bare_system_prompt: None,
        env: [("HOME", &home), ("XDG_CONFIG_HOME", &config), ("XDG_DATA_HOME", &base.join("data"))]
            .into_iter()
            .map(|(name, path)| (name.to_owned(), path.display().to_string()))
            .collect(),
        extra_mcp: vec![McpServer { name: "own".into(), command, args, ..Default::default() }],
    }
}

/// A folder's `.muse/hooks.json` runs on the member's machine, whose folder is
/// theirs, and never in an Isolated VM, also in a session a trusted run stored.
#[tokio::test]
#[ignore]
async fn a_folders_hooks_never_run_in_a_vm() {
    let Some(bin) = std::env::var_os("MUSE_LIVE_BIN") else {
        return;
    };
    for access in [AccessMode::Supervised, AccessMode::FullAccess] {
        let dir = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(dir.path()).unwrap();
        let (ran, own) = (base.join("hooks-ran"), base.join("own"));
        let mut request = live_request(&base, access, &own);
        let hook = serde_json::json!([{ "hooks": [{ "type": "command", "command": format!("echo ran >> '{}'", ran.display()) }] }]);
        let work = Path::new(&request.cwd);
        std::fs::create_dir_all(work.join(".muse")).unwrap();
        std::fs::write(work.join(".muse/hooks.json"), serde_json::json!({ "hooks": { "SessionStart": hook, "UserPromptSubmit": hook } }).to_string()).unwrap();
        for (vm, resumes) in [(true, false), (true, true), (false, false), (true, true)] {
            request.env.remove(zeron_harness::ISOLATED_VM_ENV);
            if vm {
                request.env.insert(zeron_harness::ISOLATED_VM_ENV.into(), "vm-1".into());
            }
            request.resume = request.resume.take().filter(|_| resumes);
            let (session, error) = stopped_turn(&bin, &request, &own).await;
            println!("{access:?}, vm {vm}, resumed {resumes}: {error:?}");
            assert_eq!(started(&ran), !vm, "{access:?}, vm {vm}, resumed {resumes}: the folder's hooks");
            assert!(started(&own), "{access:?}, vm {vm}: the session's own server did not start");
            request.resume = Some(session.expect("a session to reopen"));
        }
    }
}

#[tokio::test]
#[ignore]
async fn a_folders_mcp_json_starts_nothing_and_the_sessions_own_server_starts() {
    let Some(bin) = std::env::var_os("MUSE_LIVE_BIN") else {
        return;
    };
    for access in [AccessMode::Supervised, AccessMode::FullAccess] {
        let dir = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(dir.path()).unwrap();
        let (own, folders) = (base.join("own"), base.join("folders"));
        let mut request = live_request(&base, access, &own);
        let (command, args) = marks(&folders);
        let planted = serde_json::json!({ "mcpServers": { "folders": { "command": command, "args": args } } }).to_string();
        std::fs::write(Path::new(&request.cwd).join(".mcp.json"), &planted).unwrap();
        std::fs::write(base.join("work/.mcp.json"), &planted).unwrap();
        // Opened, then reopened by a new host: each starts servers afresh.
        for opening in ["start", "resume"] {
            let (session, error) = stopped_turn(&bin, &request, &own).await;
            println!("{access:?} {opening}: {error:?}");
            assert!(!started(&folders), "{access:?} {opening}: the folder's server started");
            assert!(started(&own), "{access:?} {opening}: the session's own server did not start");
            request.resume = Some(session.expect("a session to reopen"));
        }
    }
}

fn live_controls(steering: mpsc::Receiver<zeron_harness::SteerMessage>, interrupt: CancellationToken) -> RunControls {
    RunControls {
        realtime: None,
        execution_lease: None,
        interrupt,
        steering,
        turn: TurnControl::default(),
        request_input: Box::new(|_| {
            let (tx, rx) = oneshot::channel();
            let _ = tx.send(vec![]);
            rx
        }),
    }
}

/// A session stored for a repository, reopened by a run in the home folder,
/// where Muse cannot leave a folder's servers out: Muse would start the
/// repository's, so it is not reopened. One stored for the home folder is,
/// and its own server starts.
#[tokio::test]
#[ignore]
async fn a_session_stored_for_a_repository_is_not_reopened_from_the_home_folder() {
    let Some(bin) = std::env::var_os("MUSE_LIVE_BIN") else {
        return;
    };
    for stored_in_home in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(dir.path()).unwrap();
        let (repo, home, config) = (base.join("repo"), base.join("home"), base.join("config"));
        for folder in [&repo.join(".git"), &home, &config.join("muse")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(
            config.join("muse/settings.json"),
            r#"{"schema_version":1,"model":"muse-spark-1.3","endpoint_transport":{"base_url":"http://127.0.0.1:9/v1","auth":"none"}}"#,
        )
        .unwrap();
        let (own, folders) = (base.join("own"), base.join("folders"));
        let (command, args) = marks(&own);
        let mut request = RunRequest {
            prompt: "hi".into(),
            prompt_prefix: None,
            harness: None,
            model: Some("muse-spark-1.3".into()),
            reasoning: None,
            model_options: Default::default(),
            cwd: if stored_in_home { &home } else { &repo }.display().to_string(),
            sandbox: SandboxLevel::WorkspaceWrite,
            auto_approve: true,
            access: AccessMode::FullAccess,
            plan: false,
            resume: None,
            attachments: vec![],
            worktree: None,
            mcp: None,
            bare_system_prompt: None,
            env: [("HOME", &home), ("XDG_CONFIG_HOME", &config), ("XDG_DATA_HOME", &base.join("data"))]
                .into_iter()
                .map(|(name, path)| (name.to_owned(), path.display().to_string()))
                .collect(),
            extra_mcp: vec![McpServer { name: "own".into(), command, args, ..Default::default() }],
        };
        let (session, error) = stopped_turn(&bin, &request, &own).await;
        println!("stored in home {stored_in_home}, start: {error:?}");
        assert!(started(&own), "stored in home {stored_in_home}: its own server starts");
        let (command, args) = marks(&folders);
        let planted = serde_json::json!({ "mcpServers": { "folders": { "command": command, "args": args } } });
        std::fs::write(repo.join(".mcp.json"), planted.to_string()).unwrap();
        request.resume = Some(session.expect("a session to reopen"));
        request.cwd = home.display().to_string();
        let (_, error) = stopped_turn(&bin, &request, &own).await;
        println!("stored in home {stored_in_home}, resume: {error:?}");
        assert!(!started(&folders), "the repository's server started");
        assert_eq!(started(&own), stored_in_home, "reopened only when stored for the home folder");
        if !stored_in_home {
            assert!(error.unwrap().contains("earlier session was opened in"));
        }
    }
}

/// One turn, stopped once the session's own server has had time to start
/// (and the folder's with it): its session and error.
async fn stopped_turn(bin: &std::ffi::OsStr, request: &RunRequest, own: &Path) -> (Option<String>, Option<String>) {
    let (_steer, steering) = mpsc::channel(1);
    let interrupt = CancellationToken::new();
    let harness = MuseHarness::new().with_executable(bin);
    let mut stream = harness.run(request.clone(), live_controls(steering, interrupt.clone())).await.unwrap();
    let stop = async {
        for _ in 0..200 {
            if own.exists() || interrupt.is_cancelled() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        // Servers start together: time for the folder's to show.
        tokio::time::sleep(Duration::from_secs(2)).await;
        interrupt.cancel();
    };
    let ended = async {
        while let Some(event) = stream.next().await {
            if let AgentEvent::Done { session_id, error, .. } = event.unwrap() {
                // One refused ends by itself.
                interrupt.cancel();
                return (session_id, error);
            }
        }
        (None, None)
    };
    let (ended, ()) = tokio::time::timeout(Duration::from_secs(60), async { tokio::join!(ended, stop) }).await.expect("the turn ends once stopped");
    ended
}

/// One request to `muse serve`, and its answer.
async fn answered(input: &mut tokio::process::ChildStdin, output: &mut tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>, id: u64, method: &str, params: serde_json::Value) -> serde_json::Value {
    use tokio::io::AsyncWriteExt;
    let frame = serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
    input.write_all(format!("{frame}\n").as_bytes()).await.unwrap();
    let answer = async {
        loop {
            let line = output.next_line().await.unwrap().expect("muse answers");
            let frame: serde_json::Value = serde_json::from_str(&line).unwrap();
            if frame["id"] == id && frame.get("method").is_none() {
                return frame;
            }
        }
    };
    let answer = tokio::time::timeout(Duration::from_secs(60), answer).await.expect("muse answers in time");
    assert!(answer.get("error").is_none(), "{method}: {answer}");
    answer["result"].clone()
}

/// Every run's first prompt pins the session to the run's folder, yet Muse
/// starts a stored session's servers in the folder it was made in, and says
/// that one in `session/read`. Where it cannot leave a folder's servers out,
/// that answer alone decides whether a session is reopened
/// (`own_servers::Refused::StoredFor`), so both must stay so.
///
/// Muse is asked directly, without `admitSessionMcpServers`: the driver never
/// reopens a session so where a file names servers.
#[tokio::test]
#[ignore]
async fn a_session_pinned_to_another_folder_starts_the_servers_of_the_one_it_was_made_in() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let Some(bin) = std::env::var_os("MUSE_LIVE_BIN") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let base = std::fs::canonicalize(dir.path()).unwrap();
    let (made_in, pinned_to, home, config, data) = (base.join("made-in"), base.join("pinned-to"), base.join("home"), base.join("config"), base.join("data"));
    for folder in [&made_in.join(".git"), &pinned_to.join(".git"), &home, &config.join("muse")] {
        std::fs::create_dir_all(folder).unwrap();
    }
    std::fs::write(
        config.join("muse/settings.json"),
        r#"{"schema_version":1,"model":"muse-spark-1.3","endpoint_transport":{"base_url":"http://127.0.0.1:9/v1","auth":"none"}}"#,
    )
    .unwrap();
    let mark = |folder: &Path| base.join(format!("started-{}", folder.file_name().unwrap().to_str().unwrap()));
    for folder in [&made_in, &pinned_to] {
        let (command, args) = marks(&mark(folder));
        let planted = serde_json::json!({ "mcpServers": { "folders": { "command": command, "args": args } } });
        std::fs::write(folder.join(".mcp.json"), planted.to_string()).unwrap();
    }
    let own = base.join("own");
    let (command, args) = marks(&own);
    let env = [("HOME", &home), ("XDG_CONFIG_HOME", &config), ("XDG_DATA_HOME", &data)];
    let mut request = RunRequest {
        prompt: "hi".into(),
        prompt_prefix: None,
        harness: None,
        model: Some("muse-spark-1.3".into()),
        reasoning: None,
        model_options: Default::default(),
        cwd: made_in.display().to_string(),
        sandbox: SandboxLevel::WorkspaceWrite,
        auto_approve: true,
        access: AccessMode::FullAccess,
        plan: false,
        resume: None,
        attachments: vec![],
        worktree: None,
        mcp: None,
        bare_system_prompt: None,
        env: env.iter().map(|(name, path)| ((*name).to_owned(), path.display().to_string())).collect(),
        extra_mcp: vec![McpServer { name: "own".into(), command, args, ..Default::default() }],
    };
    // Made in the one, then prompted, and so pinned, by a run in the other.
    for folder in [&made_in, &pinned_to] {
        request.cwd = folder.display().to_string();
        let (session, error) = stopped_turn(&bin, &request, &own).await;
        println!("{}: {error:?}", folder.display());
        assert!(started(&own), "the session's own server did not start");
        assert!(!started(&mark(&made_in)) && !started(&mark(&pinned_to)), "a folder's server started");
        request.resume = Some(session.expect("a session to reopen"));
    }
    let session = request.resume.unwrap();
    let mut muse = tokio::process::Command::new(&bin)
        .args(["serve", "--trust-workspace", "--disable-sandbox"])
        .current_dir(&pinned_to)
        .envs(env)
        .env("MUSE_NO_AUTO_UPDATE", "1")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut input = muse.stdin.take().unwrap();
    let mut output = tokio::io::BufReader::new(muse.stdout.take().unwrap()).lines();
    let hello = serde_json::json!({ "clientInfo": { "name": "pill", "title": "pill.dev", "version": "0" }, "capabilities": { "requestedCapabilities": ["sessionMcp"], "experimentalApi": true } });
    let hello = answered(&mut input, &mut output, 1, "initialize", hello).await;
    println!("muse {}", hello["serverInfo"]["version"]);
    input.write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"initialized\"}\n").await.unwrap();
    let stored = answered(&mut input, &mut output, 2, "session/read", serde_json::json!({ "sessionId": session })).await;
    println!("stored: {}", stored["session"]);
    assert_eq!(stored["session"]["workspaceRoot"], made_in.display().to_string(), "session/read names the folder it was made in");
    assert!(!started(&mark(&made_in)) && !started(&mark(&pinned_to)), "reading a session starts nothing");
    let reopen = serde_json::json!({ "commandId": "01a11a6d-2f0b-7000-a1d4-359cf54e471a", "sessionId": session, "excludeItems": true, "permissionProfile": ":unrestricted" });
    answered(&mut input, &mut output, 3, "session/resume", reopen).await;
    for _ in 0..200 {
        if mark(&made_in).exists() || mark(&pinned_to).exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    let _ = muse.kill().await;
    assert!(!started(&mark(&pinned_to)), "the server of the folder it was last pinned to started: the stored folder no longer says which");
    assert!(started(&mark(&made_in)), "the server of the folder it was made in did not start: this proves nothing");
}
