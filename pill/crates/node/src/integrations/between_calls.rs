//! What a tool in [`KEPT_APART`] keeps between its calls from elsewhere, and
//! from no one but them: one folder in its profile's own, which each such call
//! is granted beside the run's own folders ([`KEEPS`]).
//!
//! An empty folder at every call would break these tools, or have them download
//! the same again each time: Trivy's database of vulnerabilities is over a
//! gigabyte, MLflow's experiments are files in the folder it starts in, and
//! ComfyUI's later calls ask after a job an earlier one started.
//!
//! - **No run of this machine's own is pointed at it.** Theirs are in other
//!   folders: their cache in [`LOCAL_STATE`], all else beside this one in the
//!   profile's. A manifest that would name this one to them is refused
//!   ([`check_this_machines`]).
//! - **Nothing in it is run.** A confined call starts no program from a folder
//!   it may write.
//! - **The calls from elsewhere share it.** One can leave another a wrong answer
//!   (a database emptied, a job that is none); each is confined alike.
//!
//! The folder's own parents are granted to no call, so on Linux and Windows none
//! can put a link in its place. On macOS one can: what Seatbelt lets a call write
//! is the folder itself too, and not only what is in it. So Pill, which nothing
//! confines, takes no folder of it by its path: each is opened in the one before
//! it, and a link is refused, never followed ([`OwnFolder`]).

use pill_proto::integrations_exec::{PROFILE_DIR, PROFILE_ELSEWHERE, PROFILE_RUN_FOLDER};

use super::*;

/// What one tool keeps between its calls from elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Keeps {
    /// Its cache alone (`XDG_CACHE_HOME`).
    Cache,
    /// The same, when it last asked its source among it: that is carried between
    /// this cache and the one of this machine's own runs ([`pacing`]).
    PacedCache,
    /// The folder it starts in ([`pill_proto::integrations_exec::RunFolder::Profile`]), which is where it
    /// keeps its store.
    Work,
    /// All its folders but the temporary one, laid out as a profile's: what an
    /// earlier call left is in its settings and its home too.
    Everything,
}

impl Keeps {
    /// The folder it is, in the profile's.
    pub(super) fn folder(self) -> &'static str {
        match self {
            Keeps::Cache | Keeps::PacedCache => local_state::CACHE,
            Keeps::Work => PROFILE_RUN_FOLDER,
            Keeps::Everything => PROFILE_ELSEWHERE,
        }
    }

    /// Whether it is the run's cache and no more.
    pub(super) fn is_cache(self) -> bool {
        matches!(self, Keeps::Cache | Keeps::PacedCache)
    }
}

/// The tools of [`KEPT_APART`] that keep something between their calls from
/// elsewhere, by catalog id. Every other's start with nothing but what
/// [`BROUGHT_IN`] gives them. This node's own list, never a manifest's word.
pub(super) const KEEPS: &[(&str, Keeps)] = &[
    // The builds it is told of, each with the key that changes it, and the
    // account it made for them.
    ("appdrop", Keeps::Everything),
    ("australia-legislation", Keeps::PacedCache),
    // What it downloaded of each source.
    ("biomcp", Keeps::Cache),
    ("canada-laws", Keeps::PacedCache),
    // The jobs it started, which its later calls ask after, and its server.
    ("comfyui", Keeps::Everything),
    ("eur-lex", Keeps::PacedCache),
    ("european-law", Keeps::PacedCache),
    ("gleif", Keeps::PacedCache),
    ("japan-laws", Keeps::PacedCache),
    ("korea-law", Keeps::PacedCache),
    // Its experiments, runs and models.
    ("mlflow", Keeps::Work),
    // Its database of vulnerabilities.
    ("osv-scanner", Keeps::Cache),
    // That of the Trivy it runs.
    ("prowler", Keeps::Cache),
    ("taiwan-laws", Keeps::PacedCache),
    // The TeX packages it downloaded.
    ("tectonic", Keeps::Cache),
    // Its database of vulnerabilities, and its checks.
    ("trivy", Keeps::Cache),
    // The packages it downloaded.
    ("typst", Keeps::Cache),
    ("uk-legislation", Keeps::PacedCache),
    ("uruguay-impo", Keeps::PacedCache),
    ("women-business-law", Keeps::PacedCache),
];

/// What the tool `id` keeps between its calls from elsewhere, spaces around it
/// or not, as [`is_kept_apart`] has it.
pub(super) fn keeps(id: &str) -> Option<Keeps> {
    KEEPS.iter().find(|(tool, _)| *tool == id.trim()).map(|(_, keeps)| *keeps)
}

/// What ends a path in a word: what a list, a flag, a quote or an address puts
/// after one. Each may be in a folder's name too, so [`climbs`] reads on past it.
const ENDS: &[char] = &[':', ';', ',', '=', '"', '\'', '`', '?', '#', '&', '|', '(', ')', '[', ']', '{', '}', '<', '>'];

/// A word as [`after`] looks through it: in one case and with one separator, as
/// some disks and Windows have them.
fn plain(word: &str) -> String {
    word.to_ascii_lowercase().replace('\\', "/")
}

/// What follows each place `word` names `folder` at, up to the next one. Both
/// [`plain`].
fn after<'a>(word: &'a str, folder: &'a str) -> impl Iterator<Item = &'a str> {
    word.split(folder).skip(1)
}

/// The name Windows takes `part` of a path for: it drops the dots and spaces a
/// name ends in, so `cache.` is `cache`.
fn as_windows_has_it(part: &str) -> &str {
    part.trim_end_matches(|c: char| c == '.' || c.is_whitespace())
}

/// Whether `c` is a quote, which may close or open anywhere in a path:
/// `'/a/'/b` is `/a//b`.
fn is_quote(c: char) -> bool {
    matches!(c, '"' | '\'' | '`')
}

/// The first folder `rest`, what follows a folder's path ([`after`]), leads to
/// in it: none where it ends there, or is another folder's name going on. Up to a
/// space alone, where a word may hold another after the path.
fn first_folder(rest: &str) -> Option<&str> {
    let path = rest.trim_start_matches(|c: char| is_quote(c) || c == '.' || c.is_whitespace()).strip_prefix('/')?;
    for part in path.split('/') {
        let part = part.trim_matches(|c: char| is_quote(c) || c.is_whitespace());
        let name = as_windows_has_it(part.split(ENDS).next().unwrap_or_default());
        if let Some(first) = name.split_whitespace().next() {
            return Some(as_windows_has_it(first));
        }
        // The path ended with no name: what comes next is another's.
        if part.contains(ENDS) {
            return None;
        }
    }
    None
}

/// Whether `rest`, what follows a folder's path ([`after`]), has a part that is
/// `..`, or that is dots alone, which not every system has for a name. All of it
/// is looked at, whatever a path could end at: a folder's name may hold that.
fn climbs_from(rest: &str) -> bool {
    rest.split(|c: char| c == '/' || ENDS.contains(&c) || c.is_whitespace()).any(|part| part.len() > 1 && part.bytes().all(|byte| byte == b'.'))
}

/// Whether a path in `word` climbs (`..`) from `{profile_dir}`: to a folder above
/// it, or past what a check of its first folder saw.
pub(super) fn climbs(word: &str) -> bool {
    after(&plain(word), PROFILE_DIR).any(climbs_from)
}

/// Refuses a run of this machine's own, which nothing confines, whose manifest
/// would name it the folder the calls from elsewhere keep ([`KEEPS`]): a file, a
/// folder or a first file of it there, or a path to it, from `{profile_dir}` or
/// from the profile's folder by its own path (`dir_text`). A folder in the cache is
/// let through: it is in this machine's own ([`local_state::run_dir`]). Any case,
/// as some disks have it.
pub(super) fn check_this_machines(run: &IntegrationRunSpec, dir_text: &str) -> Result<(), String> {
    let Some(keeps) = keeps(&run.integration_id) else { return Ok(()) };
    let dir_text = plain(dir_text);
    let profile = dir_text.trim_end_matches('/');
    let there = |rel: &str| first_folder(&format!("/{}", plain(rel))) == Some(keeps.folder());
    // As `run_dir` tells it: `cache.`, which Windows has for the same folder, is
    // the profile's there.
    let in_own_cache = |sub: &str| keeps.is_cache() && sub.split('/').next().is_some_and(|first| first.eq_ignore_ascii_case(local_state::CACHE));
    let named = |word: &String| {
        let word = plain(word);
        after(&word, PROFILE_DIR).chain(after(&word, profile)).any(|rest| climbs_from(rest) || first_folder(rest) == Some(keeps.folder()))
    };
    let led = run.profile_files.values().any(|rel| there(rel))
        || run.profile_dirs.values().any(|sub| !in_own_cache(sub) && there(sub))
        || run.seed_files.iter().any(|seed| there(&seed.path))
        || run.profile_env.values().chain(&run.prefix_args).any(named);
    if led {
        return Err(format!("{} cannot run on this machine: it would use the folder `{}` of its profile, where calls from other machines and sandboxes write", run.integration_id.trim(), keeps.folder()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where a profile's folder is.
    const DIR_TEXT: &str = "/srv/Pill data/integrations/profiles/ex/main";

    /// Each is a tool kept apart, once, and its folder one no manifest may name
    /// as its own.
    #[test]
    fn what_is_kept_between_calls_is_of_tools_kept_apart_alone() {
        assert!(KEEPS.is_sorted_by(|(one, _), (next, _)| one < next), "in order, each once");
        for (tool, keeps) in KEEPS {
            assert!(is_kept_apart(tool), "{tool}");
            assert!(!BROUGHT_IN.iter().any(|(id, _)| id == tool), "{tool}: nothing is brought in where it keeps its own");
            assert!(pill_proto::integrations_exec::PROFILE_OWN_NAMES.contains(&keeps.folder()), "{tool}");
        }
        assert_eq!((keeps(" trivy "), keeps("trivy2"), keeps("blender")), (Some(Keeps::Cache), None, None));
    }

    /// No run of this machine's own is led where the calls from elsewhere write,
    /// whatever its manifest names it by.
    #[test]
    fn a_run_of_this_machines_is_never_led_to_what_calls_from_elsewhere_keep() {
        let run = |tool: &str| IntegrationRunSpec { integration_id: tool.into(), profile: "work".into(), program: "ex-tool".into(), ..IntegrationRunSpec::default() };
        let env = |tool: &str, value: &str| IntegrationRunSpec { profile_env: [("EX_AT".to_owned(), value.to_owned())].into(), ..run(tool) };
        for (tool, keeps) in KEEPS {
            let kept = keeps.folder();
            assert!(check_this_machines(&run(tool), DIR_TEXT).is_ok(), "{tool}");
            let led = [
                // The folder itself, however it is written.
                format!("{{profile_dir}}/{kept}"),
                format!("{{profile_dir}}/./{}/x", kept.to_uppercase()),
                format!("x:{{profile_dir}}//{kept}:y"),
                format!("{{profile_dir}}\\{kept}\\x"),
                format!("--at='{{profile_dir}}'/{kept}"),
                format!("--at='{{profile_dir}}/'/{kept}"),
                format!("'{{profile_dir}}/.'/{kept}"),
                format!("{{profile_dir}}/\"{kept}\"/x"),
                // What comes after it in a word.
                format!("{{profile_dir}}/{kept} --flag"),
                format!("({{profile_dir}}/{kept})"),
                format!("[{{profile_dir}}/{kept}]"),
                format!("{{profile_dir}}/config {{profile_dir}}/{kept}"),
                // As Windows has a name.
                format!("{{profile_dir}}/{kept}."),
                format!("{{profile_dir}}/{kept} "),
                format!("{{profile_dir}}/{kept} . /x"),
                format!("{{profile_dir}}/. /{kept}"),
                format!("{{profile_dir}}. /{kept}"),
                format!("{{profile_dir}}/{kept}. --flag"),
                // A climb, wherever it is.
                "{profile_dir}/config/../x".into(),
                "{profile_dir}/a=b/../../x".into(),
                "{profile_dir}/a:b/../../x".into(),
                "{profile_dir}/a,b?c/../../x".into(),
                "{profile_dir}/a b/../../x".into(),
                "{profile_dir}/.. --flag".into(),
                "({profile_dir}/..)".into(),
                "{profile_dir}/.. /x".into(),
                "{profile_dir}/.../x".into(),
            ];
            // By its own path too, in any case and with either separator.
            let by_path = led.iter().flat_map(|value| [DIR_TEXT.to_owned(), format!("{DIR_TEXT}/"), DIR_TEXT.to_uppercase(), DIR_TEXT.replace('/', "\\")].map(|dir| value.replace(PROFILE_DIR, &dir)));
            for value in led.iter().cloned().chain(by_path) {
                assert!(check_this_machines(&env(tool, &value), DIR_TEXT).unwrap_err().contains(kept), "{tool} {value}");
                assert!(check_this_machines(&IntegrationRunSpec { prefix_args: vec![value.clone()], ..run(tool) }, DIR_TEXT).is_err(), "{tool} {value}");
            }
            for value in ["{profile_dir}", "{profile_dir}/", "{profile_dir}/config/x", "{profile_dir}/caches", "{profile_dir}/elsewhere2", "{profile_dir}/my-work", "{profile_dir}/x..y", "{profile_dir} cache work elsewhere", "{profile_dir}/config:/cache", "{profile_dir}/:/cache", "{profile_dir}/.cache", "{profile_dir}/.work", "/elsewhere/work/cache", "../work"] {
                for value in [value.to_owned(), value.replace(PROFILE_DIR, DIR_TEXT)] {
                    assert_eq!(check_this_machines(&env(tool, &value), DIR_TEXT), Ok(()), "{tool} {value}");
                }
            }
            assert!(check_this_machines(&env(tool, &format!("{DIR_TEXT}2/{kept}")), DIR_TEXT).is_ok(), "{tool}: another profile's");
            // `cache.` is no folder of this machine's own cache, and Windows has it
            // for the profile's.
            for dotted in [format!("{kept}./x"), format!("{kept}..")] {
                assert!(check_this_machines(&IntegrationRunSpec { profile_dirs: [("EX_DIR".to_owned(), dotted.clone())].into(), ..run(tool) }, DIR_TEXT).is_err(), "{tool} {dotted}");
                assert!(check_this_machines(&IntegrationRunSpec { profile_files: [("EX_FILE".to_owned(), dotted.clone())].into(), ..run(tool) }, DIR_TEXT).is_err(), "{tool} {dotted}");
            }
            assert!(check_this_machines(&IntegrationRunSpec { profile_files: [("EX_FILE".to_owned(), format!("{kept}/x"))].into(), ..run(tool) }, DIR_TEXT).is_err(), "{tool}");
            assert!(check_this_machines(&IntegrationRunSpec { profile_files: [("EX_FILE".to_owned(), "other/x".to_owned())].into(), ..run(tool) }, DIR_TEXT).is_ok(), "{tool}");
            let dirs = IntegrationRunSpec { profile_dirs: [("EX_DIR".to_owned(), format!("{kept}/x"))].into(), ..run(tool) };
            assert_eq!(check_this_machines(&dirs, DIR_TEXT).is_ok(), keeps.is_cache(), "{tool}: in the cache, it is this machine's own");
        }
        assert!(check_this_machines(&env("example", "{profile_dir}/cache/../.."), DIR_TEXT).is_ok(), "a tool that keeps nothing so");
    }
}
