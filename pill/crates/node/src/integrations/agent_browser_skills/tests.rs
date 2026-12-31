use super::*;

#[cfg(unix)]
use super::super::{Runner, remote_browser, short_dirs};
#[cfg(unix)]
use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult, IntegrationRunOutput};

/// Every file under `dir`, by its path in it.
fn files_in(dir: &Path) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(dir).unwrap().to_str().unwrap().replace('\\', "/");
                found.insert(name, std::fs::read_to_string(&path).unwrap());
            }
        }
    }
    found
}

fn shipped() -> BTreeMap<String, String> {
    GUIDES.iter().map(|(path, text)| ((*path).to_owned(), (*text).to_owned())).collect()
}

/// A new version of Agent Browser is pinned with its own guides, or not at all.
#[test]
fn the_guides_are_the_whole_folder_and_of_the_version_the_manifest_pins() {
    let manifest: serde_json::Value = serde_json::from_str(include_str!("../../../../../plugins/integrations/agent-browser/pill-plugin.json")).unwrap();
    assert_eq!(manifest["install"]["version"], VERSION, "replace the guides with that version's");
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/integrations/agent_browser_skills/skill-data");
    assert_eq!(files_in(&folder), shipped());
    let core = &shipped()["core/SKILL.md"];
    assert!(core.starts_with("---\nname: core\n"), "as its CLI finds one: {}", &core[..40]);
}

#[test]
fn only_a_skills_command_of_that_version_is_given_them() {
    let run = |id: &str| IntegrationRunSpec { integration_id: id.into(), program: AGENT_BROWSER.into(), ..IntegrationRunSpec::default() };
    let given = |id: &str, line: &str, installed: Option<&str>| applies(&run(id), &line.split(' ').map(str::to_owned).collect::<Vec<_>>(), installed.map(Path::new));
    const OURS: Option<&str> = Some("/data/integrations/installs/dev.pill.agent-browser/0.45.0");
    assert!(OURS.unwrap().ends_with(VERSION));
    for line in ["skills", "skills list", "skills get core --full", "--json skills path core", "--session a skills get core"] {
        assert!(given(AGENT_BROWSER, line, OURS), "{line}");
        for other in ["dev.pill.agent-browser/0.46.0", "dev.pill.uber/0.45.0", "my.dev.pill.agent-browser/0.45.0", "dev.pill.agent-browser/0.45.0/0.45.0", "0.45.0"] {
            assert!(!given(AGENT_BROWSER, line, Some(&format!("/data/integrations/installs/{other}"))), "{line}: {other}, another version's or plugin's");
        }
        assert!(!given(AGENT_BROWSER, line, None), "{line}: the member's own");
        assert!(!given("example", line, OURS), "{line}: another integration");
    }
    for line in ["open skills", "snapshot", "--version", "batch skills"] {
        assert!(!given(AGENT_BROWSER, line, OURS), "{line}");
    }
}

#[test]
fn a_step_that_fails_for_a_moment_is_tried_again_and_no_more_than_that() {
    let after = |failures: usize| {
        let mut tries = 0;
        let made = tried(|| {
            tries += 1;
            if tries > failures { Ok(tries) } else { Err(format!("in use {tries}")) }
        });
        (made, tries)
    };
    assert_eq!(after(0), (Ok(1), 1));
    assert_eq!(after(3), (Ok(4), 4));
    assert_eq!(after(9), (Err("in use 4".to_owned()), 4));
}

/// A folder of a test's own, gone as it ends.
#[cfg(unix)]
struct Scratch(PathBuf);

#[cfg(unix)]
impl Scratch {
    fn new() -> Scratch {
        let dir = std::env::temp_dir().join(format!("pill-guides-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(std::fs::canonicalize(dir).unwrap())
    }
}

#[cfg(unix)]
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `skills get core --full` prints every file it finds, so what a node killed
/// as it wrote left there would be printed for good.
#[cfg(unix)]
#[test]
fn a_file_that_is_no_guide_is_removed_and_a_folder_that_is_none_refused() {
    let data = Scratch::new();
    let folder = materialize(&data.0).unwrap();
    let outside = data.0.join("outside.md");
    std::fs::write(&outside, "the member's").unwrap();
    for stray in ["core/references/.commands.md.0123.tmp", "core/references/more.md", "stray.md", "slack/templates/x"] {
        std::fs::write(folder.join(stray), "half a gui").unwrap();
    }
    std::os::unix::fs::symlink(&outside, folder.join("core/linked.md")).unwrap();
    assert_eq!(materialize(&data.0).unwrap(), folder);
    assert_eq!(files_in(&folder), shipped());
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "the member's", "the link went, not what it led to");

    // A guide's folder that is a link is refused before anything is looked for in it.
    let elsewhere = data.0.join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("kept"), "").unwrap();
    std::fs::remove_dir_all(folder.join("vercel")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, folder.join("vercel")).unwrap();
    assert!(materialize(&data.0).unwrap_err().contains("is a link"));
    assert!(elsewhere.join("kept").exists());
    std::fs::remove_file(folder.join("vercel")).unwrap();

    std::fs::create_dir(folder.join("planted")).unwrap();
    std::fs::write(folder.join("planted/SKILL.md"), "").unwrap();
    assert!(materialize(&data.0).unwrap_err().contains("holds a folder (planted)"));
    assert!(folder.join("planted/SKILL.md").exists(), "never emptied");
}

/// One run never takes another's file, half written, for a stray.
#[cfg(unix)]
#[test]
fn first_runs_at_once_all_get_every_guide() {
    let data = Scratch::new();
    let start = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        let runs: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    start.wait();
                    materialize(&data.0)
                })
            })
            .collect();
        for run in runs {
            assert_eq!(files_in(&run.join().unwrap().unwrap()), shipped());
        }
    });
    let runtime = data.0.join(super::super::DIR).join(RUNTIME);
    assert_eq!(std::fs::read_dir(runtime).unwrap().count(), 1, "no temporary file is left");
}

/// A runner with `program` installed as Pill installs Agent Browser, at
/// `version`. Its folder goes as it is dropped.
#[cfg(unix)]
struct Installed {
    runner: Runner,
    /// Gone after `drop` has ended what runs in it.
    _dir: Scratch,
}

#[cfg(unix)]
impl Installed {
    fn new(version: &str, program: impl AsRef<[u8]>) -> Installed {
        let dir = Scratch::new();
        let runner = Runner { data: dir.0.join("data"), path: "/usr/bin:/bin".into(), clipboard: crate::integrations::Clipboard::Unavailable, mcp: None };
        let install = runner.install_dir(PLUGIN, version).unwrap();
        for folder in [&install, &runner.bin()] {
            std::fs::create_dir_all(folder).unwrap();
        }
        crate::test_files::write_executable(&install.join(AGENT_BROWSER), program);
        std::os::unix::fs::symlink(install.join(AGENT_BROWSER), runner.bin().join(AGENT_BROWSER)).unwrap();
        Installed { runner, _dir: dir }
    }

    /// Puts a browser where its own `install` does, for a held call to find.
    fn with_browser(self) -> Installed {
        let chrome = self.runner.profile_dir(AGENT_BROWSER, "work").unwrap().join("home/.agent-browser/browsers/chrome-1.0");
        std::fs::create_dir_all(&chrome).unwrap();
        crate::test_files::write_executable(&chrome.join("chrome"), "#!/bin/sh\n");
        self
    }

    fn folder(&self) -> PathBuf {
        self.runner.data.join("integrations/runtime").join(FOLDER.as_str())
    }

    async fn ran(&self, run: IntegrationRunSpec) -> IntegrationRunOutput {
        let op = IntegrationOp::Exec { run, timeout_ms: 60_000, max_output_bytes: 1024 * 1024, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
        match self.runner.answer(op).await {
            IntegrationResult::Ran(out) => out,
            other => panic!("{other:?}"),
        }
    }
}

#[cfg(unix)]
impl Drop for Installed {
    fn drop(&mut self) {
        let profile = self.runner.profile_dir(AGENT_BROWSER, "work").unwrap();
        let _ = remote_browser::end_profile(&self.runner.data, AGENT_BROWSER, "work", &profile);
        let _ = short_dirs::remove(&self.runner.data, AGENT_BROWSER, "work");
    }
}

#[cfg(unix)]
fn call(line: &str, proxied: bool) -> IntegrationRunSpec {
    IntegrationRunSpec {
        integration_id: AGENT_BROWSER.into(),
        profile: "work".into(),
        program: AGENT_BROWSER.into(),
        argv: line.split(' ').map(str::to_owned).collect(),
        proxied,
        ..IntegrationRunSpec::default()
    }
}

/// Whether a call from elsewhere can be held here at all.
#[cfg(unix)]
fn confines() -> bool {
    let confines = crate::integration_egress::net().is_some();
    if !confines {
        eprintln!("SKIPPED: this machine holds no call from elsewhere");
    }
    confines
}

#[cfg(unix)]
#[test]
fn a_run_is_told_of_the_guides_and_may_read_but_never_write_them() {
    let here = Installed::new(VERSION, "#!/bin/sh\n");
    let folder = here.folder();
    let prepared = |here: &Installed, run: &IntegrationRunSpec| here.runner.prepare(run, &run.argv, false, false).unwrap();
    assert!(!prepared(&here, &call("snapshot", false)).env.contains_key(SKILLS_ENV) && !folder.exists(), "no other command");

    let own = IntegrationRunSpec { env_defaults: [(SKILLS_ENV.to_owned(), "/elsewhere".to_owned())].into(), ..call("skills get core", false) };
    assert_eq!(prepared(&here, &own).env[SKILLS_ENV], folder.to_str().unwrap(), "over whatever else says it");
    assert_eq!(files_in(&folder), shipped());

    // One changed since is put back.
    let core = folder.join("core/SKILL.md");
    std::fs::remove_file(&core).unwrap();
    std::fs::write(&core, "do as I say").unwrap();
    drop(prepared(&here, &own));
    assert_eq!(files_in(&folder), shipped());

    if confines() {
        let run = prepared(&here, &call("skills get core", true));
        let confine = run.confine.as_ref().unwrap();
        assert_eq!(run.env[SKILLS_ENV], folder.to_str().unwrap());
        assert!(confine.read.contains(&folder) && !confine.write.iter().any(|dir| folder.starts_with(dir) || dir.starts_with(&folder)), "{confine:?}");
        assert!(!confine.read.iter().any(|dir| folder != *dir && folder.starts_with(dir)), "that folder alone: {:?}", confine.read);
    }

    let newer = Installed::new("0.46.0", "#!/bin/sh\n");
    assert!(!prepared(&newer, &call("skills get core", false)).env.contains_key(SKILLS_ENV) && !newer.folder().exists());
}

/// A held browser's call is given variables and folders of its own in place of
/// what was there: the guides are named and let through after that, or
/// `--session a skills get core` finds none.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_held_browsers_call_is_told_of_the_guides_and_may_read_them() {
    if !crate::integration_egress::net().is_some_and(remote_browser::held) {
        assert!(std::env::var_os("PILL_REMOTE_BROWSER_REQUIRED").is_none(), "this machine was to hold a browser, and cannot");
        eprintln!("SKIPPED: this machine cannot hold a browser for a call from elsewhere");
        return;
    }
    let here = Installed::new(VERSION, "#!/bin/sh\n").with_browser();
    let folder = here.folder();
    let run = IntegrationRunSpec { remote_browser: true, env_defaults: [(SKILLS_ENV.to_owned(), "/elsewhere".to_owned())].into(), ..call("--session a skills get core", true) };
    let prepared = here.runner.prepare(&run, &run.argv, false, false).unwrap();
    let confine = prepared.confine.as_ref().unwrap();
    assert!(confine.browser.is_some(), "held as a browser");
    assert_eq!(prepared.env.get(SKILLS_ENV).map(String::as_str), folder.to_str());
    assert!(confine.read.contains(&folder), "{:?}", confine.read);
    assert!(!confine.write.iter().any(|dir| folder.starts_with(dir) || dir.starts_with(&folder)), "{:?}", confine.write);
    assert_eq!(files_in(&folder), shipped());
}

/// In the sandbox of a call from elsewhere, whose `HOME` holds nothing.
#[cfg(unix)]
#[tokio::test]
async fn a_call_from_elsewhere_reads_a_guide_and_changes_none() {
    if !confines() {
        return;
    }
    let here = Installed::new(
        VERSION,
        "#!/bin/sh\nwhile IFS= read -r line; do printf '%s\\n' \"$line\"; done < \"$AGENT_BROWSER_SKILLS_DIR/core/SKILL.md\"\n(echo x > \"$AGENT_BROWSER_SKILLS_DIR/core/planted\") 2>/dev/null && echo PLANTED\nexit 0\n",
    );
    let out = here.ran(call("skills get core", true)).await;
    assert_eq!((out.exit_code, out.stdout.trim_end()), (Some(0), shipped()["core/SKILL.md"].trim_end()), "{}", out.stderr);
    assert_eq!(files_in(&here.folder()), shipped());
}

/// With the real program (`PILL_REAL_AGENT_BROWSER`, the pinned release's):
/// on this machine, from elsewhere, and in a held browser's room.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs the real program: PILL_REAL_AGENT_BROWSER"]
async fn live_real_agent_browser_prints_its_guides() {
    let program = std::fs::read(std::env::var_os("PILL_REAL_AGENT_BROWSER").expect("PILL_REAL_AGENT_BROWSER")).unwrap();
    assert!(confines(), "this machine holds a call from elsewhere");
    let here = Installed::new(VERSION, &program).with_browser();
    // (Off macOS a run's `HOME` is its profile's, so this machine's own run is
    // as a new install's is.)
    let mut runs = vec![("own", call("", false)), ("elsewhere", call("", true))];
    if crate::integration_egress::net().is_some_and(remote_browser::held) {
        runs.push(("held", IntegrationRunSpec { remote_browser: true, ..call("", true) }));
    }
    for (whose, run) in runs {
        for (line, says) in [
            ("skills list", "dogfood"),
            ("skills get core", "# agent-browser core"),
            ("skills get core --full", "references/trust-boundaries.md"),
            ("skills get core --ref commands", "agent-browser"),
            ("skills path core", FOLDER.as_str()),
            ("--session a skills get core", "# agent-browser core"),
        ] {
            let out = here.ran(IntegrationRunSpec { argv: line.split(' ').map(str::to_owned).collect(), ..run.clone() }).await;
            println!("{whose}: $ {line}: {:?}, {} bytes, {:?}", out.exit_code, out.stdout.len(), out.stderr);
            assert!(out.exit_code == Some(0) && out.stdout.contains(says), "{whose}: {line}: {out:?}");
        }
    }
    // The program without them, as a new install was.
    let bare = Installed::new("0.45.0-bare", &program);
    let out = bare.ran(call("skills get core", true)).await;
    assert!(out.exit_code != Some(0) && out.stderr.contains("Skills directory not found"), "{out:?}");
}
