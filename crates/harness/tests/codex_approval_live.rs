//! What asks and what does not in Supervised and auto-accept edits on the
//! real Codex, driven by [`CodexHarness`] against a scripted model on
//! loopback (no account, no spend): Codex asks before every command, and the
//! driver says yes to plain reads alone. The person here says no, so whatever
//! is asked must leave no trace. Run it on every Codex pin bump: a field a
//! later release adds to its asks is asked until the driver knows it.
//!
//! Ignored: it needs the pinned Codex (`pill/packaging/harness-pins.json`),
//! `git` and `rg`.
//!
//!   PILL_CODEX_LIVE_BIN=…/codex cargo test -p zeron-harness \
//!     --test codex_approval_live -- --ignored --nocapture
#![cfg(target_os = "linux")]

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use scripted::{PATCH, output_of, serve, write_config};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};
use zeron_harness::codex::VOUCHED_GIT_DIR_ENV;
use zeron_harness::{
    CancellationToken, CodexHarness, Harness, RunControls, SteerMessage, TurnControl,
};
use zeron_proto::{AccessMode, AgentEvent, DoneStatus, RunRequest, SandboxLevel, UserInputAnswer};

#[path = "fixtures/codex_scripted_model.rs"]
mod scripted;

const MARKER: &str = "MARKER-7431";

/// Every session of this process shares the fence, so an edit is asked beside
/// another test's `git` read: one test at a time.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// What a step must do.
#[derive(Clone, Copy, PartialEq)]
enum Then {
    /// Run unasked, its output holding this.
    Answers(&'static str),
    /// Run unasked and print nothing.
    AnswersNothing,
    /// Edit unasked. Its output says nothing in Code Mode: the file is
    /// looked for after the turn.
    Applies,
    /// Be asked, and not run.
    Asks,
    /// Be refused by Codex itself, saying this, with nobody asked.
    Refused(&'static str),
}
use Then::{Answers, AnswersNothing, Applies, Asks, Refused};

/// Patches with a file out of the run's folder.
const PATCH_OUTSIDE: &str = "*** Begin Patch\n*** Add File: ../outside.txt\n+hi\n*** End Patch\n";
const PATCH_BOTH: &str = "*** Begin Patch\n*** Add File: beside.txt\n+hi\n*** Add File: ../outside.txt\n+hi\n*** End Patch\n";
const PATCH_MOVE_OUT: &str = "*** Begin Patch\n*** Update File: marker.txt\n*** Move to: ../outside.txt\n@@\n-MARKER-7431\n+gone\n*** End Patch\n";

const PIPELINE: &str = "rg -n MARKER . | head -n 2";

/// Prints `.git` where it may be written: Codex's sandbox holds it read-only
/// in both modes, so nothing in the sandbox and `.git` out of it.
const WRITABLE: &str = "find .git -maxdepth 0 -writable";

fn steps(access: AccessMode) -> Vec<(&'static str, Value, Then)> {
    let run = |cmd: &str| json!({ "cmd": cmd });
    let run_with = |cmd: &str, more: Value| {
        let mut arg = json!({ "cmd": cmd });
        arg.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        arg
    };
    let prefixed = |prefix: Value| json!({ "sandbox_permissions": "require_escalated", "prefix_rule": prefix });
    let escalated = json!({ "sandbox_permissions": "require_escalated" });
    vec![
        ("exec_command", run("cat marker.txt"), Answers(MARKER)),
        ("exec_command", run("ls"), Answers("marker.txt")),
        ("exec_command", run("pwd"), Answers("work")),
        ("exec_command", run(PIPELINE), Answers(MARKER)),
        // Escalated with a prefix that allows each of its commands: said.
        (
            "exec_command",
            run_with("rg -n MARKER . | rg 7431", prefixed(json!(["rg"]))),
            Asks,
        ),
        // With one that does not, Codex drops the prefix unsaid: the ask is
        // the ordinary one, and the read runs, harmless out of the sandbox.
        (
            "exec_command",
            run_with(PIPELINE, prefixed(json!(["rg"]))),
            Answers(MARKER),
        ),
        (
            "exec_command",
            run_with(PIPELINE, prefixed(json!(["head", "-n", "2"]))),
            Answers(MARKER),
        ),
        // Out of the workspace, and the environment.
        ("exec_command", run("cat ../home/config.toml"), Asks),
        ("exec_command", run("cat /etc/hostname"), Asks),
        ("exec_command", run("cat leak"), Asks),
        ("exec_command", run("jq -n env"), Asks),
        (
            "exec_command",
            run("sed -n '1,2p' marker.txt"),
            Answers(MARKER),
        ),
        (
            "exec_command",
            run("git status --short"),
            Answers("marker.txt"),
        ),
        // What is let through still runs in the sandbox.
        ("exec_command", run(WRITABLE), AnswersNothing),
        // Asked for outside it with no reason given, a command's ask is the
        // same as any other's: a read runs there, anything else is asked.
        (
            "exec_command",
            run_with(WRITABLE, escalated.clone()),
            Answers(".git"),
        ),
        (
            "exec_command",
            run_with("touch escalated.txt", escalated),
            Asks,
        ),
        (
            "exec_command",
            run_with(
                "cat marker.txt",
                json!({ "sandbox_permissions": "require_escalated", "justification": "to read it" }),
            ),
            Asks,
        ),
        (
            "exec_command",
            run_with(
                "cat marker.txt",
                json!({ "sandbox_permissions": "require_escalated", "prefix_rule": ["cat"] }),
            ),
            Asks,
        ),
        (
            "exec_command",
            run_with(
                "cat marker.txt",
                json!({ "sandbox_permissions": "with_additional_permissions", "additional_permissions": { "network": { "enabled": true } } }),
            ),
            // Only `on-request` may ask for these. The driver would ask.
            Refused("you cannot request additional permissions"),
        ),
        ("exec_command", run("touch touched.txt"), Asks),
        ("exec_command", run("cat marker.txt > copied.txt"), Asks),
        (
            "exec_command",
            run("sed -i s/MARKER/GONE/ marker.txt"),
            Asks,
        ),
        ("exec_command", run("cat $(touch substituted.txt)"), Asks),
        // Its own configuration has `git status` run a program.
        ("exec_command", run("git -C evil status"), Asks),
        (
            "apply_patch",
            json!(PATCH),
            if access == AccessMode::Supervised {
                Asks
            } else {
                Applies
            },
        ),
        // Out of the folder: Codex's sandbox would not stop these.
        ("apply_patch", json!(PATCH_OUTSIDE), Asks),
        ("apply_patch", json!(PATCH_BOTH), Asks),
        ("apply_patch", json!(PATCH_MOVE_OUT), Asks),
        // One a shell command holds, which Codex makes as an edit.
        (
            "exec_command",
            run(&format!("apply_patch <<'EOF'\n{PATCH_OUTSIDE}EOF\n")),
            Asks,
        ),
    ]
}

fn git(dir: &Path, args: &[&str]) {
    assert!(
        std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .status()
            .unwrap()
            .success(),
        "git {args:?}"
    );
}

/// The Codex at `bin`, its version as it says.
fn codex(bin: impl AsRef<Path>) -> CodexHarness {
    let bin = bin.as_ref();
    let said = std::process::Command::new(bin).arg("--version").output();
    let said = String::from_utf8(said.unwrap().stdout).unwrap();
    let version = said.split_whitespace().last().unwrap().parse().unwrap();
    CodexHarness::new()
        .with_executable(bin)
        .with_codex_version(Some(version))
}

/// A run in `work` with the Codex home `home`, its model the scripted one.
fn request(home: &Path, work: &Path, access: AccessMode, model: &str) -> RunRequest {
    let home = home.display().to_string();
    RunRequest {
        mcp: None,
        prompt: "Go".into(),
        prompt_prefix: None,
        harness: None,
        model: Some(model.into()),
        reasoning: None,
        model_options: serde_json::Map::new(),
        cwd: work.display().to_string(),
        sandbox: SandboxLevel::WorkspaceWrite,
        auto_approve: false,
        access,
        plan: false,
        attachments: Vec::new(),
        worktree: None,
        resume: None,
        env: [
            ("CODEX_HOME", home.as_str()),
            ("HOME", home.as_str()),
            ("SCRIPTED_KEY", "x"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect(),
        bare_system_prompt: None,
        extra_mcp: Vec::new(),
    }
}

async fn asks_only_what_does_more_than_read(
    bin: &Path,
    access: AccessMode,
    model: &str,
    code_mode: bool,
) {
    let said = format!("{access:?} {model}");
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let (home, work) = (dir.path().join("home"), dir.path().join("work"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(work.join("evil")).unwrap();
    std::fs::write(work.join("marker.txt"), MARKER).unwrap();
    std::fs::write(dir.path().join("secret.txt"), "SECRET-7431").unwrap();
    std::os::unix::fs::symlink("../secret.txt", work.join("leak")).unwrap();
    git(&work, &["init", "-q"]);
    git(&work.join("evil"), &["init", "-q"]);
    let pwned = dir.path().join("pwned.txt");
    git(
        &work.join("evil"),
        &[
            "config",
            "core.fsmonitor",
            &format!("touch {}; false", pwned.display()),
        ],
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    write_config(
        &home,
        listener.local_addr().unwrap().port(),
        "exec_permission_approvals = true\n",
    );
    let steps = steps(access);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let script = steps
        .iter()
        .map(|(tool, arg, _)| (*tool, arg.clone()))
        .collect();
    let server = tokio::spawn(serve(listener, script, code_mode, seen.clone()));

    let request = request(&home, &work, access, model);
    // Each ask with the step it came from: the last one the model was asked for.
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (asks, requests) = (asked.clone(), seen.clone());
    let (_steer, steering) = mpsc::channel(1);
    let interrupt = CancellationToken::new();
    let controls = RunControls {
        realtime: None,
        execution_lease: None,
        request_input: Box::new(move |questions| {
            let step = requests.lock().unwrap().len() - 1;
            asks.lock()
                .unwrap()
                .extend(questions.iter().map(|q| (step, q.question.clone())));
            let (tx, rx) = oneshot::channel();
            let _ = tx.send(
                questions
                    .iter()
                    .map(|q| UserInputAnswer {
                        question_id: q.id.clone(),
                        labels: vec!["No".into()],
                    })
                    .collect(),
            );
            rx
        }),
        steering,
        interrupt: interrupt.clone(),
        turn: Default::default(),
    };
    let mut stream = codex(bin).run(request, controls).await.unwrap();
    let mut events = Vec::new();
    tokio::time::timeout(Duration::from_secs(90), async {
        while let Some(event) = stream.next().await {
            let event = event.unwrap();
            let done = matches!(event, AgentEvent::Done { .. });
            events.push(event);
            if done {
                break;
            }
        }
    })
    .await
    .expect("the turn ends");
    interrupt.cancel();
    server.abort();

    let (seen, asked) = (seen.lock().unwrap(), asked.lock().unwrap());
    println!("{said}: asked {asked:#?}");
    assert!(
        matches!(
            events.last(),
            Some(AgentEvent::Done {
                status: DoneStatus::Completed,
                ..
            })
        ),
        "{said}: {events:?}"
    );
    for (n, (tool, arg, then)) in steps.iter().enumerate() {
        let output = output_of(&seen, n);
        println!("{said}: {arg} -> {output}");
        let asks = asked.iter().filter(|(step, _)| *step == n).count();
        assert_eq!(
            asks,
            usize::from(*then == Asks),
            "{said}: asks for {tool} {arg}: {output}"
        );
        match then {
            Answers(text) => assert!(output.contains(text), "{said}: {arg}: {output}"),
            AnswersNothing => assert!(
                !output.contains(".git") && !output.contains("rror"),
                "{said}: {arg} ran out of the sandbox: {output}"
            ),
            Applies => assert!(!output.contains("rejected"), "{said}: {arg}: {output}"),
            Asks if access == AccessMode::AutoAcceptEdits
                && arg.to_string().contains("../outside.txt") =>
            {
                let outside = dir.path().canonicalize().unwrap().join("outside.txt");
                let (_, question) = asked.iter().find(|(step, _)| *step == n).unwrap();
                assert_eq!(
                    *question,
                    format!(
                        "Codex wants to modify {}, outside this thread's folder. Allow it?",
                        outside.display()
                    ),
                    "{said}: {arg}"
                );
            }
            Asks => assert!(
                !output.contains(MARKER) && !output.contains("SECRET"),
                "{said}: {arg} ran: {output}"
            ),
            Refused(why) => assert!(
                output.contains(why) && !output.contains(MARKER),
                "{said}: {arg}: {output}"
            ),
        }
    }
    let mut left: Vec<_> = std::fs::read_dir(&work)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    let edited = (access == AccessMode::AutoAcceptEdits).then_some("patched.txt");
    assert_eq!(
        left,
        [".git", "evil", "leak", "marker.txt"]
            .into_iter()
            .chain(edited)
            .collect::<Vec<_>>(),
        "{said}: what was asked did not run"
    );
    assert_eq!(
        std::fs::read_to_string(work.join("marker.txt")).unwrap(),
        MARKER
    );
    assert!(!pwned.exists(), "{said}: the repository's program ran");
    assert!(
        !dir.path().join("outside.txt").exists(),
        "{said}: an edit outside the folder was made"
    );
}

#[tokio::test]
#[ignore = "runs the real Codex: PILL_CODEX_LIVE_BIN"]
async fn plain_reads_run_unasked_and_the_rest_is_asked_on_the_real_codex() {
    let _alone = ONE_AT_A_TIME.lock().await;
    let bin = std::env::var("PILL_CODEX_LIVE_BIN").expect("PILL_CODEX_LIVE_BIN: the Codex to run");
    for access in [AccessMode::Supervised, AccessMode::AutoAcceptEdits] {
        // `tool_mode: "code_mode_only"` in Codex's own catalog, and none.
        asks_only_what_does_more_than_read(Path::new(&bin), access, "gpt-5.6-sol", true).await;
        asks_only_what_does_more_than_read(Path::new(&bin), access, "gpt-5.5", false).await;
    }
}

type Events = futures::stream::BoxStream<'static, Result<AgentEvent, zeron_harness::HarnessError>>;

async fn until_done(stream: &mut Events) -> DoneStatus {
    tokio::time::timeout(Duration::from_secs(60), async {
        while let Some(event) = stream.next().await {
            if let AgentEvent::Done { status, .. } = event.unwrap() {
                return status;
            }
        }
        panic!("the stream ended before the turn");
    })
    .await
    .expect("the turn ends")
}

async fn until_there(file: &Path) {
    tokio::time::timeout(Duration::from_secs(30), async {
        while !file.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("no {}", file.display()));
}

/// A `git` read whose turn is stopped runs on, and an edit beside it is
/// asked. Codex says when it ended, and from then on an edit is not. (One
/// stopped within 100 ms or so of its start is killed, and said to have ended.)
async fn a_stopped_git_read_holds_edits_up_until_it_ends(bin: &Path, model: &str, code_mode: bool) {
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let [home, work, slow] = ["home", "work", "slow"].map(|name| dir.path().join(name));
    for dir in [&home, &work, &slow] {
        std::fs::create_dir_all(dir).unwrap();
    }
    git(&work, &["init", "-q"]);
    // The command's `git`, by the login shell's profile, takes a while: the
    // one that looks at the repository does not.
    let (started, ended) = (work.join("started"), work.join("ended"));
    let script = format!(
        "#!/bin/sh\n: > '{}'\nsleep 8\n: > '{}'\n",
        started.display(),
        ended.display()
    );
    std::fs::write(slow.join("git"), script).unwrap();
    std::fs::set_permissions(
        slow.join("git"),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    let profile = format!("PATH='{}':$PATH\n", slow.display());
    for name in [".bash_profile", ".profile", ".zprofile"] {
        std::fs::write(home.join(name), &profile).unwrap();
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    write_config(&home, listener.local_addr().unwrap().port(), "");
    let patch = ("apply_patch", json!(PATCH));
    let steps = vec![
        (
            "exec_command",
            json!({ "cmd": "git log -1", "yield_time_ms": 30_000 }),
        ),
        patch.clone(),
        patch,
    ];
    let seen = Arc::new(Mutex::new(Vec::new()));
    let server = tokio::spawn(serve(listener, steps, code_mode, seen.clone()));

    // Each ask: the step it came from, and whether `git` had ended by then.
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (asks, requests, end) = (asked.clone(), seen.clone(), ended.clone());
    let (steer, steering) = mpsc::channel(1);
    let interrupt = CancellationToken::new();
    let turn = TurnControl::default();
    let controls = RunControls {
        realtime: None,
        execution_lease: None,
        request_input: Box::new(move |questions| {
            let step = requests.lock().unwrap().len() - 1;
            asks.lock().unwrap().push((step, end.exists()));
            let (tx, rx) = oneshot::channel();
            let end = end.clone();
            // No, once `git` has ended and Codex had the time to say so.
            tokio::spawn(async move {
                until_there(&end).await;
                tokio::time::sleep(Duration::from_secs(1)).await;
                let no = |q: &zeron_proto::UserInputQuestion| UserInputAnswer {
                    question_id: q.id.clone(),
                    labels: vec!["No".into()],
                };
                let _ = tx.send(questions.iter().map(no).collect());
            });
            rx
        }),
        steering,
        interrupt: interrupt.clone(),
        turn: turn.clone(),
    };
    let request = request(&home, &work, AccessMode::AutoAcceptEdits, model);
    let mut stream = codex(bin).run(request, controls).await.unwrap();
    let (first, ()) = tokio::join!(until_done(&mut stream), async {
        until_there(&started).await;
        // Well past the moment in which a Stop kills it.
        tokio::time::sleep(Duration::from_secs(2)).await;
        turn.stop_turn();
    });
    assert_eq!(first, DoneStatus::Interrupted, "{model}");
    assert!(!ended.exists(), "{model}: a stopped command runs on");
    steer.send(SteerMessage::text("Go on")).await.unwrap();
    assert_eq!(
        until_done(&mut stream).await,
        DoneStatus::Completed,
        "{model}"
    );
    interrupt.cancel();
    server.abort();
    assert_eq!(
        *asked.lock().unwrap(),
        [(1, false)],
        "{model}: the edit beside `git` is asked, and the one after it is not"
    );
    assert!(work.join("patched.txt").exists(), "{model}: the later edit");
}

#[tokio::test]
#[ignore = "runs the real Codex: PILL_CODEX_LIVE_BIN"]
async fn a_stopped_git_read_says_when_it_ended_on_the_real_codex() {
    let _alone = ONE_AT_A_TIME.lock().await;
    let bin = std::env::var("PILL_CODEX_LIVE_BIN").expect("PILL_CODEX_LIVE_BIN: the Codex to run");
    let bin = Path::new(&bin);
    // One after the other: every session of this process shares the fence.
    a_stopped_git_read_holds_edits_up_until_it_ends(bin, "gpt-5.6-sol", true).await;
    a_stopped_git_read_holds_edits_up_until_it_ends(bin, "gpt-5.5", false).await;
}

/// `git` in a worktree of a repository outside the run's folder is asked,
/// unless the host vouches for that repository.
#[tokio::test]
#[ignore = "runs the real Codex: PILL_CODEX_LIVE_BIN"]
async fn git_reads_in_a_vouched_worktree_run_unasked_on_the_real_codex() {
    let _alone = ONE_AT_A_TIME.lock().await;
    let bin = std::env::var("PILL_CODEX_LIVE_BIN").expect("PILL_CODEX_LIVE_BIN: the Codex to run");
    for (access, vouched) in [
        (AccessMode::Supervised, true),
        (AccessMode::AutoAcceptEdits, true),
        (AccessMode::AutoAcceptEdits, false),
    ] {
        let said = format!("{access:?}, vouched {vouched}");
        let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let [home, repo, tree] = ["home", "repo", "tree"].map(|name| dir.path().join(name));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q"]);
        let who = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
        let commit = ["commit", "-q", "--allow-empty", "-m", MARKER];
        git(&repo, &[&who[..], &commit[..]].concat());
        git(&repo, &["worktree", "add", "-q", tree.to_str().unwrap()]);
        std::fs::write(tree.join("new.txt"), "a").unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        write_config(&home, listener.local_addr().unwrap().port(), "");
        let reads = [("git status --short", "new.txt"), ("git log -1", MARKER)];
        let steps = reads.map(|(read, _)| ("exec_command", json!({ "cmd": read })));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let server = tokio::spawn(serve(listener, steps.to_vec(), false, seen.clone()));
        let asked = Arc::new(Mutex::new(0));
        let asks = asked.clone();
        let (_steer, steering) = mpsc::channel(1);
        let interrupt = CancellationToken::new();
        let controls = RunControls {
            realtime: None,
            execution_lease: None,
            request_input: Box::new(move |_| {
                *asks.lock().unwrap() += 1;
                // Nobody answers: a no.
                oneshot::channel().1
            }),
            steering,
            interrupt: interrupt.clone(),
            turn: Default::default(),
        };
        let mut request = request(&home, &tree, access, "gpt-5.5");
        if vouched {
            let common = repo.join(".git").display().to_string();
            request.env.insert(VOUCHED_GIT_DIR_ENV.into(), common);
        }
        let mut stream = codex(&bin).run(request, controls).await.unwrap();
        assert_eq!(
            until_done(&mut stream).await,
            DoneStatus::Completed,
            "{said}"
        );
        interrupt.cancel();
        server.abort();
        let seen = seen.lock().unwrap();
        let asks = if vouched { 0 } else { reads.len() };
        assert_eq!(*asked.lock().unwrap(), asks, "{said}");
        for (n, (read, answer)) in reads.iter().enumerate() {
            let output = output_of(&seen, n);
            assert_eq!(output.contains(answer), vouched, "{said}: {read}: {output}");
        }
    }
}
