//! The `User-Agent` the `pill-hub` program sends the release mirror: its
//! release when `PILL_BUILD_VERSION` stamped the build, and
//! `pill-hub/0.1.0`, which `releases.pill.dev` and `pill.link` leave out of
//! their counts, when built from source or started with
//! `PILL_HUB_DEMO_SEATS=1`.
//!
//! Built from source both hubs here send the same, so CI builds this
//! stamped (ci.yml's hub-stamped):
//! `PILL_BUILD_VERSION=1.0.1 cargo test -p pill-hub --test fleet outbound_user_agent::`.

use crate::common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use pill_hub::release::{outbound_user_agent, DEV_USER_AGENT};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// The `User-Agent` of every request a `pill-hub` program started with `env`
/// has sent a mirror of its own by its first look for a release.
async fn sent(name: &str, env: &[(&str, &str)]) -> Vec<String> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let agents = Arc::new(Mutex::new(Vec::new()));
    let kept = agents.clone();
    let serving = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { return };
            let kept = kept.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut buf = [0u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => head.extend_from_slice(&buf[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let agent = head.lines().filter_map(|line| line.split_once(':')).find(|(name, _)| name.eq_ignore_ascii_case("user-agent")).map_or("(none)", |(_, agent)| agent.trim());
                kept.lock().unwrap().push(agent.to_owned());
                let _ = socket.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").await;
            });
        }
    });
    let scratch = Scratch::new(name);
    // A blank interval is the program's own default: it looks at start.
    let mut all = vec![("PILL_RELEASE_URL", base.as_str()), ("PILL_RELEASE_ALLOW_HTTP", "1"), ("PILL_RELEASE_GITHUB", "off"), ("PILL_HUB_LOCAL_NODE", "off"), ("PILL_HUB_RELEASE_CHECK_MS", "")];
    all.extend_from_slice(env);
    let program = tokio::task::block_in_place(|| HubProcess::start(&scratch.dir, &all));
    let until = tokio::time::Instant::now() + Duration::from_secs(30);
    while agents.lock().unwrap().is_empty() && tokio::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::task::block_in_place(|| drop(program));
    serving.abort();
    let agents = agents.lock().unwrap().clone();
    assert!(!agents.is_empty(), "{name}: the hub never asked the mirror");
    agents
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stamped_hub_names_its_release_unless_run_with_demo_seats() {
    let stamped = !env!("PILL_BUILD_VERSION_SET").is_empty();
    if let Some(asked) = std::env::var("PILL_BUILD_VERSION").ok().filter(|version| !version.is_empty()) {
        assert!(stamped, "PILL_BUILD_VERSION={asked} did not stamp this build");
        assert_eq!(pill_hub::config::VERSION, asked.strip_prefix('v').unwrap_or(&asked));
    }
    let release = if stamped { format!("pill-hub/{}", pill_hub::config::VERSION) } else { DEV_USER_AGENT.to_owned() };

    let agents = sent("outbound-user-agent", &[]).await;
    assert!(agents.iter().all(|agent| *agent == release), "expected {release}: {agents:?}");
    let agents = sent("outbound-user-agent-demo-seats", &[("PILL_HUB_DEMO_SEATS", "1")]).await;
    assert!(agents.iter().all(|agent| agent == DEV_USER_AGENT), "with demo seats, expected {DEV_USER_AGENT}: {agents:?}");

    // A push to the relay sends the same.
    assert_eq!(pill_hub::notifications::push_user_agent(), outbound_user_agent());
}
