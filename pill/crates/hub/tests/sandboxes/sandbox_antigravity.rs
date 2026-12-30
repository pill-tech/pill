//! Antigravity in cloud sandboxes, from the hub's side:
//!
//! - **A sandbox's link leases like a node.** A thread's sandbox is reached
//!   by a link with a node id of its own (`sandbox_links`), and the grant
//!   broker leases Antigravity's account for it exactly as for a paired
//!   node: asked for under that link's own session, handed to the turn as a
//!   grant whose `acp_token.json` holds the leased access token and no
//!   refresh token, with Google's sign-in in `settings.json`. Two sandboxes
//!   hold two leases, never one another's.
//! - **The warm base fetches Antigravity, at best.** The hub's staging runs
//!   `pill-node install-harness antigravity` into the adapters folder a
//!   sandbox server reads, then every shipped CLI harness into the managed
//!   harnesses folder; one that fails (offline) is said, the rest still
//!   tried, and the base is still made, with nothing half-installed left in
//!   it; and nothing of a node's or a secret is ever written.
//!
//! Run with `cargo test -p pill-hub --test sandboxes sandbox_antigravity::`.

#[cfg(unix)]
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use pill_hub::grant_broker::{Broker, BrokerSettings};
use pill_hub::grants::{Grants, TurnOf};
use pill_proto::wire::{GrantWrite, TurnAuth};
use pill_proto::{IdGen, NodeId, Routing};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// A request the stand-in router took: its path, `Authorization` and body.
#[derive(Clone, Debug)]
struct Took {
    path: String,
    authorization: String,
    body: Value,
}

/// A stand-in pill-router that leases a new token for each request
/// (`ya29.lease-<n>`, account `ag-<n>`), noting each.
async fn router() -> (String, Arc<Mutex<Vec<Took>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let took = Arc::new(Mutex::new(Vec::<Took>::new()));
    let noted = took.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { return };
            let noted = noted.clone();
            tokio::spawn(async move {
                let mut read = Vec::new();
                let mut chunk = [0u8; 4096];
                let head_end = loop {
                    let Ok(n) = stream.read(&mut chunk).await else { return };
                    if n == 0 {
                        return;
                    }
                    read.extend_from_slice(&chunk[..n]);
                    if let Some(at) = read.windows(4).position(|w| w == b"\r\n\r\n") {
                        break at + 4;
                    }
                };
                let head = String::from_utf8_lossy(&read[..head_end]).to_string();
                let header = |name: &str| head.lines().find_map(|l| l.to_ascii_lowercase().starts_with(name).then(|| l[name.len()..].trim().to_owned())).unwrap_or_default();
                let length: usize = header("content-length:").parse().unwrap_or(0);
                while read.len() < head_end + length {
                    let Ok(n) = stream.read(&mut chunk).await else { return };
                    if n == 0 {
                        break;
                    }
                    read.extend_from_slice(&chunk[..n]);
                }
                let path = head.split_whitespace().nth(1).unwrap_or_default().to_owned();
                let body = serde_json::from_slice(&read[head_end..]).unwrap_or(Value::Null);
                let n = {
                    let mut took = noted.lock().unwrap();
                    took.push(Took { path, authorization: header("authorization:"), body });
                    took.len()
                };
                let answer = json!({ "account_id": format!("ag-{n}"), "access_token": format!("ya29.lease-{n}"), "token_type": "Bearer", "expires_at_ms": pill_hub::now_ms() + 3_600_000, "project_id": "proj-1" }).to_string();
                let reply = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len());
                let _ = stream.write_all(reply.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    (url, took)
}

/// The leased grant's account, `acp_token.json` and `settings.json` auth.
fn granted(auth: &Result<TurnAuth, String>) -> (String, Value, Value) {
    let Ok(TurnAuth::Account { grant: Some(grant) }) = auth else { panic!("a leased grant: {auth:?}") };
    assert_eq!(grant.harness, "antigravity");
    assert!(!grant.revoked);
    let file = |end: &str| grant.files.iter().find(|f| f.path.ends_with(end)).unwrap_or_else(|| panic!("{end} in {:?}", grant.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>()));
    let token_file = file("acp_token.json");
    assert_eq!(token_file.path, "{home}/.gemini/antigravity-acp/acp_token.json", "in the thread's Antigravity home on its machine");
    let GrantWrite::Whole { body } = &token_file.write else { panic!("acp_token.json is written whole") };
    let settings = file("settings.json");
    let GrantWrite::Key { key, value } = &settings.write else { panic!("settings.json's auth key alone") };
    assert_eq!(key, "auth");
    (grant.account.clone(), serde_json::from_str(body).unwrap(), value.clone())
}

/// A thread's sandbox is reached by a link with a node id of its own; the
/// broker leases it Antigravity's account under that link's own session,
/// with no refresh token, and two sandboxes hold two leases.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sandboxs_link_is_leased_antigravitys_account_as_a_node_is() {
    let (url, took) = router().await;
    let broker = Broker::new(BrokerSettings { url, key: Some("broker-key".into()) }, None);
    let grants = Grants::with_antigravity_broker(Some(Arc::new(broker)));
    let now = pill_hub::now_ms();
    // As `sandbox_links` names a thread's sandbox's link.
    let (one, two): (NodeId, NodeId) = (IdGen::new().id(now), IdGen::new().id(now + 1));
    let routing = Routing::default();
    assert!(grants.runs_on_lease("antigravity", &routing, &[]));

    let turn = |thread: &'static str| TurnOf { thread: Some(thread), message: Some("msg-1"), turn: Some("1"), model: Some("gemini-4-neon"), keeps_grant: false };
    let (auth, back) = grants.for_turn(None, &one, "antigravity", &routing, &[], turn("thr-in-sandbox-1"), now).await;
    assert_eq!(back, None);
    let (account, token, auth_key) = granted(&auth);
    assert_eq!(account, "pill-router:ag-1");
    assert_eq!((token["token"].as_str(), token["access_token"].as_str()), (Some("ya29.lease-1"), Some("ya29.lease-1")));
    assert_eq!(token["refresh_token"], "", "the broker keeps the refresh token: never in a sandbox");
    assert_eq!(auth_key, json!({ "type": "oauth-personal" }));
    {
        let took = took.lock().unwrap();
        assert_eq!(took.len(), 1);
        assert_eq!(took[0].path, "/v1/grants/antigravity");
        assert_eq!(took[0].authorization, "Bearer broker-key");
        assert_eq!(took[0].body["session"], format!("node:{one}"), "asked for under the sandbox link's own session: {}", took[0].body);
        assert!(!took[0].body.to_string().contains("refresh"), "{}", took[0].body);
    }

    // Its next turn: the lease it holds, not another.
    let (auth, _) = grants.for_turn(None, &one, "antigravity", &routing, &[], TurnOf { message: Some("msg-2"), turn: Some("2"), ..turn("thr-in-sandbox-1") }, now + 1_000).await;
    assert_eq!(granted(&auth).1["token"], "ya29.lease-1");
    assert_eq!(took.lock().unwrap().len(), 1);

    // Another thread's sandbox: a lease of its own, under its own session.
    let (auth, _) = grants.for_turn(None, &two, "antigravity", &routing, &[], turn("thr-in-sandbox-2"), now + 2_000).await;
    let (account, token, _) = granted(&auth);
    assert_eq!((account.as_str(), token["token"].as_str()), ("pill-router:ag-2", Some("ya29.lease-2")));
    assert_eq!(took.lock().unwrap()[1].body["session"], format!("node:{two}"));
}

/// The programs staging may use, and nothing else (no `systemctl`): links
/// to this machine's own, in `tools`.
#[cfg(unix)]
fn tools(dir: &Path) -> PathBuf {
    let tools = dir.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    let path = std::env::var_os("PATH").unwrap_or_default();
    for name in ["sh", "mkdir", "id", "cat", "rm", "timeout", "date"] {
        if let Some(found) = std::env::split_paths(&path).map(|d| d.join(name)).find(|p| p.is_file()) {
            std::os::unix::fs::symlink(found, tools.join(name)).unwrap();
        }
    }
    tools
}

/// A stand-in `pill-node` of `version` that notes what `install-harness`
/// is asked; with `offline` beside it, it leaves a half-made install and
/// fails as a fetch with no network does.
#[cfg(unix)]
fn stand_in(dir: &Path, version: &str) {
    use std::os::unix::fs::PermissionsExt;
    let bin = dir.join("home/.pill/bin");
    std::fs::create_dir_all(&bin).unwrap();
    let script = format!(
        "#!{sh}\ncase \"$1\" in\n--version) echo \"pill-node {version}\" ;;\ninstall-harness)\n  echo \"$@\" >> {log}\n  echo \"$2 ${{PILL_INSTALL_VERIFY_ISOLATED_HOME:-unset}}\" >> {log}-isolated\n  if [ -f {offline} ]; then mkdir -p \"$4/.tmp-$2-1\" \"$4/$2/.link-1\"; [ \"$2\" = antigravity ] || {{ mkdir -p \"$4/bin/.tmp-$2-1\" \"$4/$2/.tmp-1\"; printf '#!/bin/sh\\n' > \"$4/bin/.verify-$2-1\"; }}; echo 'error sending request for url (https://dl.google.com/...)' >&2; exit 1; fi\n  if [ \"$2\" = antigravity ]; then mkdir -p \"$4/antigravity-acp/1.3.0\"; else mkdir -p \"$4/$2/1.0.0\"; fi; echo $2 installed ;;\nesac\nexit 0\n",
        sh = dir.join("tools/sh").display(),
        log = dir.join("asked").display(),
        offline = dir.join("offline").display(),
    );
    std::fs::write(bin.join("pill-node"), script).unwrap();
    std::fs::set_permissions(bin.join("pill-node"), std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
fn staging(dir: &Path, tools: &Path, version: &str, system: &Path) -> (Option<i32>, String) {
    staging_with(dir, tools, version, system, &[])
}

#[cfg(unix)]
fn staging_with(dir: &Path, tools: &Path, version: &str, system: &Path, env: &[(&str, &str)]) -> (Option<i32>, String) {
    let out = std::process::Command::new(tools.join("sh"))
        .args(["-c", pill_hub::sandbox_warm::STAGING, "pill", "41932", version])
        .env_clear()
        .env("PATH", tools)
        .env("HOME", dir.join("home"))
        .env("PILL_SYSTEM_ADAPTERS_DIR", system)
        .env("PILL_SYSTEM_HARNESSES_DIR", system.with_file_name("managed"))
        .envs(env.iter().copied())
        .output()
        .unwrap();
    (out.status.code(), String::from_utf8_lossy(&out.stderr).into_owned())
}

/// The CLI harnesses a warm base pre-installs after Antigravity, in order.
#[cfg(unix)]
const CLI_HARNESSES: &[&str] = &["claude-code", "codex", "codex-security", "opencode", "pi", "muse"];

/// What staging asks the stand-in, line by line: Antigravity into
/// `adapters`, then every CLI harness into `harnesses`.
#[cfg(unix)]
fn asked(adapters: &Path, harnesses: &Path) -> String {
    let mut out = format!("install-harness antigravity --dir {}\n", adapters.display());
    for harness in CLI_HARNESSES {
        out.push_str(&format!("install-harness {harness} --dir {}\n", harnesses.display()));
    }
    out
}

/// The lines of `text`, sorted: staging's installs run several at once, so
/// what they note comes in no one order.
#[cfg(unix)]
fn sorted(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text.lines().collect();
    lines.sort_unstable();
    lines
}

/// Every file and folder under `dir`, relative to it.
#[cfg(unix)]
fn everything(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(at) = stack.pop() {
        for entry in std::fs::read_dir(&at).into_iter().flatten().flatten() {
            let path = entry.path();
            out.push(path.strip_prefix(dir).unwrap().to_string_lossy().into_owned());
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                stack.push(path);
            }
        }
    }
    out.sort();
    out
}

#[cfg(unix)]
#[test]
fn the_warm_base_fetches_antigravity_at_best_and_holds_nothing_of_a_node() {
    let dir = std::env::temp_dir().join(format!("pill-hub-staging-agy-{}-{}", std::process::id(), pill_hub::now_ms()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let tools = tools(&dir);
    let version = pill_hub::config::VERSION;
    stand_in(&dir, version);
    let adapters = dir.join("home/.pill/node/engine/adapters");
    let harnesses = dir.join("home/.pill/node/engine/harnesses");
    // An image that keeps no `/opt/pill-harnesses` (here: its parent is a file).
    std::fs::write(dir.join("not-a-folder"), "").unwrap();
    let no_image = dir.join("not-a-folder/adapters");

    // The image keeps its adapters folder: installed there, where an
    // isolated boot leaves it and the sandbox server links it in.
    // Made where it may be, before any image keeps `/opt/pill-harnesses`.
    let image = dir.join("opt/pill-harnesses/adapters");
    std::fs::create_dir_all(dir.join("opt")).unwrap();
    let managed = dir.join("opt/pill-harnesses/managed");
    let (code, said) = staging(&dir, &tools, version, &image);
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(sorted(&std::fs::read_to_string(dir.join("asked")).unwrap()), sorted(&asked(&image, &managed)));
    // Each CLI harness's install checks its new build in a throwaway home
    // (nothing of a first run baked into the image's home); Antigravity's
    // adapter install is the harness crate's, never asked.
    let mut isolated = String::from("antigravity unset\n");
    for harness in CLI_HARNESSES {
        isolated.push_str(&format!("{harness} 1\n"));
    }
    assert_eq!(sorted(&std::fs::read_to_string(dir.join("asked-isolated")).unwrap()), sorted(&isolated));
    assert!(image.join("antigravity-acp/1.3.0").is_dir());
    for harness in CLI_HARNESSES {
        assert!(managed.join(harness).join("1.0.0").is_dir(), "{harness} pre-installed in the image's managed folder");
    }
    assert!(!adapters.exists() && !harnesses.exists(), "nothing in the node's folder");
    std::fs::remove_file(dir.join("asked")).unwrap();

    // Online, no image folder: installed where a sandbox server on its default folder reads.
    let (code, said) = staging(&dir, &tools, version, &no_image);
    assert_eq!(code, Some(0), "{said}");
    assert!(!said.contains("warning"), "{said}");
    assert_eq!(sorted(&std::fs::read_to_string(dir.join("asked")).unwrap()), sorted(&asked(&adapters, &harnesses)));
    assert!(adapters.join("antigravity-acp/1.3.0").is_dir());
    assert!(harnesses.join("pi/1.0.0").is_dir());

    // Offline: said, the base still made, nothing half-made left in it.
    std::fs::remove_dir_all(&adapters).unwrap();
    std::fs::remove_dir_all(&harnesses).unwrap();
    std::fs::remove_file(dir.join("asked")).unwrap();
    std::fs::write(dir.join("offline"), "").unwrap();
    let (code, said) = staging(&dir, &tools, version, &no_image);
    assert_eq!(code, Some(0), "a base is made without Antigravity: {said}");
    assert!(said.contains("warning: Antigravity is not in this warm base") && said.contains("error sending request"), "{said}");
    let left = everything(&adapters);
    assert!(left.iter().all(|path| !path.contains(".tmp-")), "a half-made install is not saved in the base: {left:?}");
    // Each CLI harness is tried (one failing never stops the next), said, and cleaned.
    assert_eq!(sorted(&std::fs::read_to_string(dir.join("asked")).unwrap()), sorted(&asked(&adapters, &harnesses)));
    for harness in CLI_HARNESSES {
        assert!(said.contains(&format!("warning: {harness} is not in this warm base")), "{harness}: {said}");
    }
    let left = everything(&harnesses);
    assert!(left.iter().all(|path| !path.contains(".tmp-") && !path.contains(".link-")), "a half-made install is not saved in the base: {left:?}");
    // Nor a verify wrapper a killed `--version` check left in `bin`.
    assert!(left.iter().all(|path| !path.contains(".verify-")), "no stray verify wrapper is saved in the base: {left:?}");

    // Out of time: Antigravity still tried, every CLI harness skipped and
    // said, and staging still ends well (its unit enabled, the base saved).
    std::fs::remove_file(dir.join("offline")).unwrap();
    std::fs::remove_file(dir.join("asked")).unwrap();
    let (code, said) = staging_with(&dir, &tools, version, &no_image, &[("PILL_WARM_STAGING_BUDGET_S", "29")]);
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(std::fs::read_to_string(dir.join("asked")).unwrap(), format!("install-harness antigravity --dir {}\n", adapters.display()));
    for harness in CLI_HARNESSES {
        assert!(said.contains(&format!("warning: {harness} is not in this warm base (staging ran out of time")), "{harness}: {said}");
    }

    // Nothing of a node's, nor any secret, in what is saved.
    let saved = everything(&dir.join("home"));
    for never in ["sandbox-secret", "device-id", "ipc-token", "node.sqlite3"] {
        assert!(!saved.iter().any(|path| path.ends_with(never)), "{never} in the base: {saved:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}
