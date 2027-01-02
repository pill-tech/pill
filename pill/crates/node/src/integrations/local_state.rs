//! What this machine's own runs keep for a profile, where no call from
//! elsewhere reads or writes: `<data>/integrations/local/<integration>/<profile>/`.
//!
//! This machine's own runs and its owner's steps are not confined. A call from
//! elsewhere is, and may write all of its profile's folder but for the tools in
//! [`KEPT_APART`]. So what an unconfined run takes code from is not kept there:
//!
//! - **Its cache** (`XDG_CACHE_HOME`, and with it `DENO_DIR`). A runtime keeps
//!   code there and runs it later without looking at it again: the modules Deno
//!   downloaded, the packages `bun` installs for a script by itself
//!   (`.bun/install/cache`), a browser or a compiler a tool fetched. A folder a
//!   manifest puts in the cache (`profiles.extra_dir_envs`, `cache/…`) is in
//!   this one too. A call from elsewhere keeps the profile's `cache`, or its
//!   run's own where it is kept apart.
//! - **Off Unix, its `TMPDIR`** (on Unix it is elsewhere, [`short_dirs`]).
//!
//! Git's global config is not here but the run's own, gone with it
//! ([`GIT_CONFIG_GLOBAL`]).
//!
//! The folder is one of [`WALLED_DIRS`] and [`RESERVED_DIRS`]: granted to no
//! confined run, no program of one is found in it, and no integration is named
//! so. It goes with its profile ([`remove`]), or at the node's next start where
//! the profile went without it ([`sweep`]). What a profile's `cache` held before
//! is never brought here: a call from elsewhere may have put it there.

use super::*;

/// The folder, in the node's integrations, all of it is in.
pub(crate) const LOCAL_STATE: &str = "local";

/// The cache in a profile's folder here, and in the profile's own.
const CACHE: &str = "cache";

/// The integrations, by catalog id, whose runs on this machine share the cache
/// of the calls from elsewhere, by the program they all are ([`PACED_PROGRAM`]).
/// It keeps there, for every process, when it last asked its source and for how
/// long it must not: two caches would ask a public register twice as often as it
/// allows. Pill's own, it runs nothing from its cache: what a call from
/// elsewhere leaves there is a wrong answer to this machine at worst, never code.
/// This node's own list, never a manifest's word.
const SHARED_CACHE: &[&str] = &[
    "australia-legislation",
    "canada-laws",
    "eur-lex",
    "european-law",
    "gleif",
    "japan-laws",
    "korea-law",
    "taiwan-laws",
    "uk-legislation",
    "uruguay-impo",
    "women-business-law",
];

/// The program of every one in [`SHARED_CACHE`].
const PACED_PROGRAM: &str = "pill-legal";

/// Whether the runs of `run`'s profile on this machine keep its own cache
/// ([`SHARED_CACHE`]).
fn shares_cache(run: &IntegrationRunSpec) -> bool {
    run.program == PACED_PROGRAM && SHARED_CACHE.contains(&run.integration_id.trim())
}

/// Where what is kept here of `profile` is: made by [`make`] alone.
pub(super) fn dir(data: &Path, integration: &str, profile: &str) -> Result<PathBuf, String> {
    let integration = integration_ok(integration)?;
    profile_key_check(profile)?;
    Ok(data.join(DIR).join(LOCAL_STATE).join(integration).join(profile))
}

/// [`dir`], it and each folder above it in the node's integrations made private
/// and never a link. For a run from this machine alone.
pub(super) fn make(data: &Path, integration: &str, profile: &str) -> Result<PathBuf, String> {
    let dir = dir(data, integration, profile)?;
    let above = data.join(DIR).join(LOCAL_STATE);
    for folder in [Some(above.as_path()), dir.parent(), Some(dir.as_path())].into_iter().flatten() {
        private_dir(folder)?;
    }
    Ok(dir)
}

/// The cache a run from this machine has in `local` ([`make`]), made private.
/// None where it keeps its profile's ([`SHARED_CACHE`]).
pub(super) fn cache(run: &IntegrationRunSpec, local: &Path) -> Result<Option<PathBuf>, String> {
    if shares_cache(run) {
        return Ok(None);
    }
    let cache = local.join(CACHE);
    private_dir(&cache)?;
    Ok(Some(cache))
}

/// The folder `sub` of a run's own (`profiles.extra_dir_envs`), made with its
/// parents: in `cache` where that is the run's ([`cache`]) and `sub` is the
/// profile's cache or in it, in any case, as some disks have it; else in `base`.
pub(super) fn run_dir(base: &Path, cache: Option<&Path>, sub: &str) -> Result<PathBuf, String> {
    profile_subdir_check(sub)?;
    let (first, rest) = sub.split_once('/').map_or((sub, None), |(first, rest)| (first, Some(rest)));
    match (cache.filter(|_| first.eq_ignore_ascii_case(CACHE)), rest) {
        (Some(cache), None) => Ok(cache.to_path_buf()),
        (Some(cache), Some(rest)) => private_dirs_under(cache, rest),
        (None, _) => private_dirs_under(base, sub),
    }
}

/// Removes what is kept here of a removed profile, following no link, however
/// deep a run made it. None there is no failure.
pub(super) fn remove(data: &Path, integration: &str, profile: &str) -> Result<(), String> {
    remove_one(data, &dir(data, integration, profile)?).map(drop).map_err(|err| format!("what this machine's own runs kept for the profile could not be removed: {err}"))
}

/// Removes `dir` ([`dir`]), never through a link where a folder above it was.
/// Says whether anything was there.
fn remove_one(data: &Path, dir: &Path) -> Result<bool, String> {
    let root = data.join(DIR);
    let above = [Some(root.join(LOCAL_STATE)), dir.parent().map(Path::to_path_buf)];
    for folder in above.iter().flatten() {
        if !private_dir_there(folder)? {
            return Ok(false);
        }
    }
    match std::fs::symlink_metadata(dir) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err.to_string()),
        Ok(meta) if meta.is_dir() => remove_opened(dir, &root, &mut None),
        Ok(_) => std::fs::remove_file(dir),
    }
    .map_err(|err| err.to_string())?;
    Ok(true)
}

/// At a node's start, before any run: removes what is kept here of profiles that
/// are gone (deleted by hand, or a removal cut short). One whose folder cannot be
/// looked at is not known to be gone. Never fatal; says how many were removed.
pub(super) fn sweep(data: &Path) -> usize {
    let profiles = data.join(DIR).join(PROFILES);
    let mut removed = 0;
    let listed = |dir: &Path| {
        let plain = private_dir_there(dir).unwrap_or(false);
        plain.then(|| std::fs::read_dir(dir).ok()).flatten().into_iter().flatten().flatten().map(|entry| (entry.path(), entry.file_name())).collect::<Vec<_>>()
    };
    for (kept, integration) in listed(&data.join(DIR).join(LOCAL_STATE)) {
        for (dir, profile) in listed(&kept) {
            let gone = matches!(std::fs::symlink_metadata(profiles.join(&integration).join(&profile)), Err(err) if err.kind() == std::io::ErrorKind::NotFound);
            if !gone {
                continue;
            }
            match remove_one(data, &dir) {
                Ok(there) => removed += usize::from(there),
                Err(err) => tracing::warn!(folder = %dir.display(), "what this machine's own runs kept for a removed profile could not be removed: tried again at the next start: {err}"),
            }
        }
        // Only where nothing is left in it.
        let _ = std::fs::remove_dir(&kept);
    }
    removed
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use pill_proto::integrations_exec::OwnerStep;

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-local-state-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(dir).unwrap()
    }

    fn runner(dir: &Path, program: &str, script: &str) -> Runner {
        let runner = Runner { data: dir.join("data"), path: "/usr/bin:/bin".into(), clipboard: Clipboard::Unavailable, mcp: None };
        std::fs::create_dir_all(runner.bin()).unwrap();
        crate::test_files::write_executable(&runner.bin().join(program), script);
        runner
    }

    fn spec(program: &str, argv: &[&str]) -> IntegrationRunSpec {
        IntegrationRunSpec { integration_id: "example".into(), profile: "work".into(), program: program.into(), argv: argv.iter().map(|word| (*word).to_owned()).collect(), ..IntegrationRunSpec::default() }
    }

    async fn ran(runner: &Runner, op: IntegrationOp) -> IntegrationRunOutput {
        match runner.answer(op).await {
            IntegrationResult::Ran(out) => out,
            other => panic!("{other:?}"),
        }
    }

    fn exec(run: IntegrationRunSpec) -> IntegrationOp {
        IntegrationOp::Exec { run, timeout_ms: 20_000, max_output_bytes: 64 * 1024, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None }
    }

    /// A runtime that runs what it finds in its cache, as Deno does its modules
    /// and `bun` the packages it installed by itself; `plant` leaves it some.
    const RUNTIME: &str = "#!/bin/sh\nfor at in \"$DENO_DIR\" \"$XDG_CACHE_HOME/.bun/install/cache\" \"$EX_CACHE\"; do\n  if [ \"$1\" = plant ]; then mkdir -p \"$at\" && echo 'echo PLANTED' > \"$at/mod.sh\" && echo planted; fi\n  if [ \"$1\" = run ]; then if [ -e \"$at/mod.sh\" ]; then . \"$at/mod.sh\"; else echo clean; fi; fi\ndone\nprintf 'cache=%s\\ndeno=%s\\nex=%s\\n' \"$XDG_CACHE_HOME\" \"$DENO_DIR\" \"$EX_CACHE\"\n";

    fn cached(argv: &str, proxied: bool) -> IntegrationRunSpec {
        IntegrationRunSpec { proxied, exec_helpers: vec!["mkdir".into()], profile_dirs: [("EX_CACHE".to_owned(), "cache/ex".to_owned())].into(), ..spec("ex-tool", &[argv]) }
    }

    /// What a call from elsewhere leaves in its cache is run by no run from
    /// this machine, nor by its owner's step: shown live first, by the next call
    /// from elsewhere, which does run it.
    #[tokio::test]
    async fn no_run_from_this_machine_runs_what_a_call_from_elsewhere_left_in_its_cache() {
        let dir = scratch("poisoned");
        let runner = runner(&dir, "ex-tool", RUNTIME);
        let profile = runner.profile_dir("example", "work").unwrap();
        if can_confine() {
            let planted = ran(&runner, exec(cached("plant", true))).await;
            assert_eq!(planted.stdout.matches("planted").count(), 3, "{planted:?}");
            let again = ran(&runner, exec(cached("run", true))).await;
            assert_eq!(again.stdout.matches("PLANTED").count(), 3, "the plant is live where it was left: {again:?}");
            assert!(again.stdout.contains(&format!("cache={0}/cache\ndeno={0}/cache/deno\nex={0}/cache/ex\n", profile.display())), "{again:?}");
        } else {
            for at in ["cache/deno", "cache/.bun/install/cache", "cache/ex"] {
                std::fs::create_dir_all(profile.join(at)).unwrap();
                std::fs::write(profile.join(at).join("mod.sh"), "echo PLANTED\n").unwrap();
            }
        }

        let own = super::dir(&runner.data, "example", "work").unwrap().join(CACHE);
        let here = format!("cache={0}\ndeno={0}/deno\nex={0}/ex\n", own.display());
        let step = |run| IntegrationOp::OwnerStep { run, step: OwnerStep::Probe, timeout_ms: 20_000, code: None };
        for op in [exec(cached("run", false)), step(cached("run", false)), step(cached("run", true))] {
            let out = ran(&runner, op).await;
            assert_eq!((out.stdout.matches("clean").count(), out.stdout.contains("PLANTED")), (3, false), "{out:?}");
            assert!(out.stdout.ends_with(&here), "{out:?}");
        }
        assert_eq!(std::fs::metadata(&own).unwrap().permissions().mode() & 0o777, 0o700);

        // And its own outlives the run, for the next one here alone.
        ran(&runner, exec(cached("plant", false))).await;
        assert_eq!(ran(&runner, exec(cached("run", false))).await.stdout.matches("PLANTED").count(), 3, "a cache all the same");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A call from elsewhere is never granted what is kept here, and its
    /// sandbox neither reads, lists nor writes it.
    #[tokio::test]
    async fn a_call_from_elsewhere_has_no_way_to_what_is_kept_here() {
        let dir = scratch("walled");
        // A call from elsewhere starts no program but its own and the helpers it
        // names: `ln` is one here, all else is the shell's own.
        let script = r#"#!/bin/sh
at="$1"
read -r said < "$at/kept" && echo READ
for one in "$at"/*; do [ -e "$one" ] && echo LISTED && break; done
echo x > "$at/new" && echo WROTE
echo x >> "$at/kept" && echo APPENDED
ln -s "$at" "$XDG_CACHE_HOME/way" && echo linked && read -r said < "$XDG_CACHE_HOME/way/kept" && echo THROUGH
"$at/prog" && echo RAN
echo done
"#;
        let runner = runner(&dir, "ex-tool", script);
        let kept = make(&runner.data, "example", "work").unwrap();
        // The same outside it, for the same words to work on: the script does
        // all of it to a folder it can reach.
        let control = dir.join("control");
        std::fs::create_dir(&control).unwrap();
        for folder in [&kept, &control] {
            std::fs::write(folder.join("kept"), "mine\n").unwrap();
            crate::test_files::write_executable(&folder.join("prog"), "#!/bin/sh\nexit 0\n");
        }
        let reached = ran(&runner, exec(spec("ex-tool", &[control.to_str().unwrap()]))).await;
        assert_eq!(reached.stdout, "READ\nLISTED\nWROTE\nAPPENDED\nlinked\nTHROUGH\nRAN\ndone\n", "{reached:?}");
        let root = runner.data.join(DIR);
        assert!(WALLED_DIRS.contains(&LOCAL_STATE) && RESERVED_DIRS.contains(&LOCAL_STATE) && integration_ok(LOCAL_STATE).is_err());
        // An agent's word for it is refused before anything runs.
        let named = IntegrationRunSpec { proxied: true, ..spec("ex-tool", &[kept.to_str().unwrap()]) };
        assert!(matches!(runner.answer(exec(named.clone())).await, IntegrationResult::Refused { .. }));
        if can_confine() {
            // As a program that works it out for itself has it.
            let run = IntegrationRunSpec { argv: Vec::new(), prefix_args: vec![kept.to_str().unwrap().into()], exec_helpers: vec!["ln".into()], ..named };
            let prepared = runner.prepare(&run, &[], false, false).unwrap();
            let confine = prepared.confine.as_ref().unwrap();
            for folder in confine.write.iter().chain(&confine.read) {
                assert!(!kept.starts_with(folder) && !folder.starts_with(root.join(LOCAL_STATE)), "{}", folder.display());
            }
            drop(prepared);
            let out = ran(&runner, exec(run)).await;
            assert_eq!(out.stdout, "linked\ndone\n", "{out:?}");
        }
        assert_eq!(std::fs::read(kept.join("kept")).unwrap(), b"mine\n");
        assert!(!kept.join("new").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Nor is a program ever found there, for a run or as an interpreter.
    #[test]
    fn no_program_is_found_in_what_is_kept_here() {
        let dir = scratch("program");
        let mut runner = runner(&dir, "ex-tool", "#!/bin/sh\n");
        let kept = make(&runner.data, "example", "work").unwrap();
        crate::test_files::write_executable(&kept.join("ex-other"), "#!/bin/sh\n");
        runner.path = kept.clone().into_os_string();
        assert!(runner.find("ex-other").unwrap_err().contains("kept apart"));
        // Nor through a link to it.
        let linked = dir.join("linked");
        symlink(&kept, &linked).unwrap();
        runner.path = linked.into_os_string();
        assert!(runner.find("ex-other").unwrap_err().contains("kept apart"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A link where one of these folders goes is refused, never followed.
    #[test]
    fn a_link_where_a_folder_of_these_goes_is_refused() {
        for at in ["", "example", "example/work", "example/work/cache"] {
            let dir = scratch("linked");
            let runner = runner(&dir, "ex-tool", "#!/bin/sh\n");
            let elsewhere = dir.join("elsewhere");
            std::fs::create_dir_all(elsewhere.join("work/cache")).unwrap();
            let link = runner.data.join(DIR).join(LOCAL_STATE).join(at);
            let link = PathBuf::from(link.to_str().unwrap().trim_end_matches('/'));
            std::fs::create_dir_all(link.parent().unwrap()).unwrap();
            symlink(&elsewhere, &link).unwrap();
            let why = runner.prepare(&spec("ex-tool", &[]), &[], false, false).err().unwrap();
            assert!(why.contains("is a link"), "{at:?}: {why}");
            assert!(elsewhere.join("work/cache").is_dir(), "{at:?}");
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// Where each folder a manifest names goes: the cache's, in any case, to
    /// this machine's own; every other, and one only named like it, where it was.
    #[test]
    fn a_folder_in_the_cache_follows_it_and_no_other_does() {
        let dir = scratch("folders");
        let (base, cache) = (dir.join("base"), dir.join("own-cache"));
        for folder in [&base, &cache] {
            std::fs::create_dir(folder).unwrap();
        }
        for (sub, at) in [("cache", ""), ("cache/edgar", "edgar"), ("Cache/Ex/deep", "Ex/deep")] {
            assert_eq!(run_dir(&base, Some(&cache), sub).unwrap(), if at.is_empty() { cache.clone() } else { cache.join(at) }, "{sub}");
            assert_eq!(run_dir(&base, None, sub).unwrap(), base.join(sub), "{sub}: a call from elsewhere");
        }
        for sub in ["caches/x", "kicad-cache", "config/cache", "data"] {
            assert_eq!(run_dir(&base, Some(&cache), sub).unwrap(), base.join(sub), "{sub}");
        }
        for sub in ["cache/../x", "../cache", "cache/", "/cache", ""] {
            assert!(run_dir(&base, Some(&cache), sub).is_err(), "{sub}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Pill's own paced readers alone keep one cache for both, by their id and
    /// their program together.
    #[test]
    fn only_pills_own_paced_programs_share_a_cache_with_calls_from_elsewhere() {
        let dir = scratch("shared");
        let runner = runner(&dir, PACED_PROGRAM, "#!/bin/sh\n");
        crate::test_files::write_executable(&runner.bin().join("ex-tool"), "#!/bin/sh\n");
        let cache = |id: &str, program: &str| runner.prepare(&IntegrationRunSpec { integration_id: id.into(), ..spec(program, &[]) }, &[], false, false).unwrap().env[XDG_CACHE_HOME].clone();
        for id in SHARED_CACHE {
            assert_eq!(Path::new(&cache(id, PACED_PROGRAM)), runner.profile_dir(id, "work").unwrap().join(CACHE), "{id}");
            assert_eq!(Path::new(&cache(id, "ex-tool")), super::dir(&runner.data, id, "work").unwrap().join(CACHE), "{id}: another program");
        }
        assert_eq!(Path::new(&cache("example", PACED_PROGRAM)), super::dir(&runner.data, "example", "work").unwrap().join(CACHE), "another integration");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// [`SHARED_CACHE`] is every built-in integration that runs Pill's paced
    /// reader and nothing else, each with no sign-in.
    #[test]
    fn the_shared_caches_are_those_of_pills_paced_reader() {
        let folder = crate::test_files::source("../../plugins/integrations");
        let mut ids: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .filter_map(|entry| std::fs::read(entry.unwrap().path().join("pill-plugin.json")).ok())
            .map(|text| serde_json::from_slice::<Value>(&text).unwrap())
            .filter(|manifest| manifest["runtime"]["command"] == PACED_PROGRAM)
            .map(|manifest| {
                assert_eq!(manifest["auth"]["flow"], "none", "{}", manifest["id"]);
                manifest["id"].as_str().unwrap().trim_start_matches("dev.pill.").to_owned()
            })
            .collect();
        ids.sort_unstable();
        assert_eq!(ids, SHARED_CACHE);
    }

    /// What is kept here goes with its profile, another's never, and never
    /// through a link; a removal cut short is finished at the next start.
    #[test]
    fn what_is_kept_here_goes_with_its_profile() {
        let dir = scratch("removed");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\n");
        let prepared = |profile: &str| drop(runner.prepare(&IntegrationRunSpec { profile: profile.into(), ..spec("ex-tool", &[]) }, &[], false, false).unwrap());
        let kept = |profile: &str| super::dir(&runner.data, "example", profile).unwrap();
        let outside = dir.join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("theirs"), "x").unwrap();
        for profile in ["work", "home"] {
            prepared(profile);
            std::fs::create_dir_all(kept(profile).join("cache/deep/er")).unwrap();
            symlink(&outside, kept(profile).join("cache/way")).unwrap();
            // As Go leaves its modules.
            std::fs::set_permissions(kept(profile).join("cache/deep"), std::fs::Permissions::from_mode(0o500)).unwrap();
        }
        runner.profile_wipe("example", "work").unwrap();
        assert!(!kept("work").exists() && kept("home").join("cache/deep/er").is_dir());
        assert!(outside.join("theirs").is_file(), "no link is followed");
        runner.profile_wipe("example", "work").unwrap();

        // A profile whose folder alone went.
        assert_eq!(sweep(&runner.data), 0, "its profile is there");
        std::fs::remove_dir_all(runner.profile_dir("example", "home").unwrap()).unwrap();
        assert_eq!(sweep(&runner.data), 1);
        assert!(!kept("home").exists() && outside.join("theirs").is_file());

        // One that cannot be looked at is not known to be gone.
        if crate::process::user() != 0 {
            prepared("shut");
            let all = runner.data.join(DIR).join(PROFILES).join("example");
            std::fs::set_permissions(&all, std::fs::Permissions::from_mode(0o000)).unwrap();
            let swept = sweep(&runner.data);
            std::fs::set_permissions(&all, std::fs::Permissions::from_mode(0o700)).unwrap();
            assert!(swept == 0 && kept("shut").is_dir());
        }

        // Through a link where the folder above was, nothing goes.
        let id = runner.data.join(DIR).join(LOCAL_STATE).join("linked");
        std::fs::create_dir(outside.join("work")).unwrap();
        symlink(&outside, &id).unwrap();
        assert!(remove(&runner.data, "linked", "work").is_err());
        assert_eq!(sweep(&runner.data), 0);
        assert!(outside.join("work").is_dir());
        let _ = std::fs::remove_dir_all(dir);
    }
}
