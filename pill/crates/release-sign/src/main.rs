//! ```text
//! pill-release-sign [--bind 127.0.0.1:7440] [--rp-id release-sign.pill.dev] [--repo pill-tech/pill]
//!     [--work <dir>] [--releases-url https://releases.pill.dev] [--root <root.json>]
//!     [--pill-release <program>] [--gh <program>] [--curl <program>]
//! ```
//!
//! A program is a path, taken from the folder this is started in, or a name
//! looked up in the absolute folders on PATH alone (`pill-release`, `gh` and
//! `curl` when not given). One that is in none of them stops it here.
//!
//! `gh` must be signed in to the repository (GH_TOKEN), and publishing needs
//! what `pill-release publish` does (R2_ENDPOINT and `aws`'s keys):
//! pill/packaging/release-sign holds a service and a proxy to run it with.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use pill_release::root::Root;
use pill_release_sign::tools::find;
use pill_release_sign::{check_bind, check_releases_url, router, App, Config};

fn config() -> Result<(SocketAddr, Config), String> {
    let mut bind = "127.0.0.1:7440".to_owned();
    let mut root_file = None;
    let mut config = Config {
        rp_id: "release-sign.pill.dev".into(),
        repo: "pill-tech/pill".into(),
        root: pill_release::keys::pinned_root(),
        root_file: None,
        releases_url: "https://releases.pill.dev".into(),
        work: std::env::temp_dir(),
        gh: "gh".into(),
        curl: "curl".into(),
        pill_release: "pill-release".into(),
        can_publish: std::env::var_os("R2_ENDPOINT").is_some_and(|v| !v.is_empty()),
        retry_pause: std::time::Duration::from_secs(1),
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--bind" => bind = value()?,
            "--rp-id" => config.rp_id = value()?,
            "--repo" => config.repo = value()?,
            "--work" => config.work = value()?.into(),
            "--releases-url" => config.releases_url = value()?.trim_end_matches('/').to_owned(),
            "--root" => root_file = Some(PathBuf::from(value()?)),
            "--pill-release" => config.pill_release = value()?.into(),
            "--gh" => config.gh = value()?.into(),
            "--curl" => config.curl = value()?.into(),
            _ => return Err(format!("{arg} is not an option (see the source's header)")),
        }
    }
    let addr: SocketAddr = bind.parse().map_err(|_| format!("--bind {bind} is not an address and port"))?;
    check_bind(addr)?;
    check_releases_url(&config.releases_url).map_err(|err| format!("--releases-url {err}"))?;
    if !pill_release::webauthn::valid_rp_id(&config.rp_id) {
        return Err(format!("--rp-id {} is not a lowercase host name", config.rp_id));
    }
    let slug = |s: &str| !s.is_empty() && !s.starts_with(['-', '.']) && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if !config.repo.split_once('/').is_some_and(|(owner, name)| slug(owner) && slug(name)) {
        return Err(format!("--repo {} is not <owner>/<name>", config.repo));
    }
    if let Some(path) = root_file {
        let path = std::fs::canonicalize(&path).map_err(|err| format!("{}: {err}", path.display()))?;
        config.root = Root::parse(&std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?).map_err(|err| err.to_string())?;
        config.root_file = Some(path);
    }
    config.work = std::fs::canonicalize(&config.work).map_err(|err| format!("--work {}: {err}", config.work.display()))?;
    for (option, program) in [("--pill-release", &mut config.pill_release), ("--gh", &mut config.gh), ("--curl", &mut config.curl)] {
        *program = find(program).map_err(|err| format!("{option}: {err}"))?;
    }
    Ok((addr, config))
}

async fn stopped() {
    #[cfg(unix)]
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        tokio::select! { _ = term.recv() => {}, _ = tokio::signal::ctrl_c() => {} }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}

async fn serve() -> Result<(), String> {
    let (addr, config) = config()?;
    let listener = tokio::net::TcpListener::bind(addr).await.map_err(|err| format!("{addr}: {err}"))?;
    let at = listener.local_addr().map_err(|err| err.to_string())?;
    check_bind(at)?;
    eprintln!("pill-release-sign: https://{} on {at}", config.rp_id);
    let app = App::new(config);
    axum::serve(listener, router(app.clone())).with_graceful_shutdown(stopped()).await.map_err(|err| err.to_string())?;
    // A publication half made is worse than a slow stop.
    while app.is_publishing() {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    match serve().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("pill-release-sign: {err}");
            ExitCode::FAILURE
        }
    }
}
