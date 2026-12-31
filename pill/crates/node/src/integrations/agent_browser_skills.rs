//! Agent Browser's own guides (`skills list`, `skills get core`): what its npm
//! package carries beside the program, and the release binary Pill installs
//! does not. Without them every `skills` command ends with "Skills directory
//! not found".
//!
//! - **Its own words.** `agent_browser_skills/skill-data/` is that folder of
//!   `agent-browser` [`VERSION`] as published, unchanged (Apache-2.0,
//!   `THIRD_PARTY_NOTICES.md`): the npm package's and the tag's are the same.
//!   To move to another version, replace the folder, [`VERSION`] and
//!   [`GUIDES`] with the manifest's pin; the tests hold the three together.
//! - **For that version alone.** They tell of one version's commands, so only
//!   a run of Pill's own install of it is given them. A member's own Agent
//!   Browser, or a version pinned since, looks for its own as it always did.
//! - **Not in a `HOME`.** Its CLI looks in `~/.agent-browser`, which a call
//!   from elsewhere never has: an empty folder, or on macOS the person's own,
//!   denied to it. So they are written once to
//!   `<data>/integrations/runtime/agent-browser-skills-<version>-<sha>/`, as
//!   the node's other runtime files are ([`materialize_source_in`]), named in
//!   [`SKILLS_ENV`] over whatever else says it, and that one folder is read,
//!   never written, in a confined run's sandbox. Its CLI prints every file it
//!   finds there, so one that is no guide is removed before each use.
//! - **For `skills` alone.** No other command reads them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

use pill_proto::agent_browser::{AGENT_BROWSER, AgentBrowserCall};
use pill_proto::integrations_exec::IntegrationRunSpec;
use sha2::{Digest, Sha256};

use super::Confine;
use super::uber_guard::{RUNTIME, materialize_source_in, remove_strays};

/// The built-in plugin whose install the guides are for.
const PLUGIN: &str = "dev.pill.agent-browser";
/// The version of Agent Browser the guides are of.
const VERSION: &str = "0.45.0";
/// The variable its CLI is told of their folder by.
const SKILLS_ENV: &str = "AGENT_BROWSER_SKILLS_DIR";

/// One guide's file: where it goes in the folder, and what it holds.
macro_rules! guide {
    ($path:literal) => {
        ($path, include_str!(concat!("agent_browser_skills/skill-data/", $path)))
    };
}

/// Every file of the folder.
const GUIDES: &[(&str, &str)] = &[
    guide!("agentcore/SKILL.md"),
    guide!("core/SKILL.md"),
    guide!("core/references/authentication.md"),
    guide!("core/references/commands.md"),
    guide!("core/references/profiling.md"),
    guide!("core/references/proxy-support.md"),
    guide!("core/references/session-management.md"),
    guide!("core/references/snapshot-refs.md"),
    guide!("core/references/streaming.md"),
    guide!("core/references/trust-boundaries.md"),
    guide!("core/references/video-recording.md"),
    guide!("core/references/webgpu.md"),
    guide!("core/templates/authenticated-session.sh"),
    guide!("core/templates/capture-workflow.sh"),
    guide!("core/templates/form-automation.sh"),
    guide!("derive-client/SKILL.md"),
    guide!("dogfood/SKILL.md"),
    guide!("dogfood/references/issue-taxonomy.md"),
    guide!("dogfood/templates/dogfood-report-template.md"),
    guide!("electron/SKILL.md"),
    guide!("modern-web-guidance/SKILL.md"),
    guide!("slack/SKILL.md"),
    guide!("slack/references/slack-tasks.md"),
    guide!("slack/templates/slack-report-template.md"),
    guide!("vercel-sandbox/SKILL.md"),
    guide!("vercel/SKILL.md"),
    guide!("webmcp-gen/SKILL.md"),
];

/// The folder's name, by the version and what it holds.
static FOLDER: LazyLock<String> = LazyLock::new(|| {
    let mut hash = Sha256::new();
    for (path, text) in GUIDES {
        for part in [path, text] {
            hash.update((part.len() as u64).to_le_bytes());
            hash.update(part.as_bytes());
        }
    }
    let hex: String = hash.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("agent-browser-skills-{VERSION}-{hex}")
});

/// Whether a run is one that prints the guides: a `skills` command of Pill's
/// own install of the version they are of (`installed`, the folder of the
/// install its program is in: `<installs>/<plugin>/<version>`).
fn applies(run: &IntegrationRunSpec, argv: &[String], installed: Option<&Path>) -> bool {
    let theirs = || installed.is_some_and(|dir| dir.ends_with(Path::new(PLUGIN).join(VERSION)));
    run.integration_id == AGENT_BROWSER && run.program == AGENT_BROWSER && theirs() && AgentBrowserCall::read(argv).command == Some("skills")
}

/// How long before a step that failed is tried again ([`tried`]).
const AGAIN: Duration = Duration::from_millis(20);

/// `step`, tried up to four times. On Windows a file that another first run
/// has open, or is replacing, can for a moment be neither read nor replaced;
/// each try takes what the other made if it is as shipped.
fn tried<T>(mut step: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    for _ in 0..3 {
        if let Ok(done) = step() {
            return Ok(done);
        }
        std::thread::sleep(AGAIN);
    }
    step()
}

/// The guides on disk, made or checked, and nothing beside them: their folder.
fn materialize(data: &Path) -> Result<PathBuf, String> {
    const WHAT: &str = "Agent Browser's guides";
    let root = data.join(super::DIR).join(RUNTIME).join(FOLDER.as_str());
    // What each folder holds, by name.
    let mut held: BTreeMap<PathBuf, Vec<&str>> = BTreeMap::new();
    for (path, text) in GUIDES {
        let mut folders: Vec<&str> = std::iter::once(FOLDER.as_str()).chain(path.split('/')).collect();
        let name = folders.pop().unwrap_or_default();
        tried(|| materialize_source_in(data, &folders, name, text, WHAT))?;
        let mut folder = root.clone();
        for name in path.split('/') {
            held.entry(folder.clone()).or_default().push(name);
            folder.push(name);
        }
    }
    // Only now: each of these folders was made, or checked to be no link.
    for (folder, names) in &held {
        tried(|| remove_strays(folder, names, WHAT))?;
    }
    Ok(root)
}

/// Points a run that prints the guides ([`applies`]) at them, and lets a
/// confined one read them. Any other run is left as it is.
pub(super) fn offer(data: &Path, run: &IntegrationRunSpec, argv: &[String], installed: Option<&Path>, env: &mut BTreeMap<String, String>, confine: Option<&mut Confine>) -> Result<(), String> {
    if !applies(run, argv, installed) {
        return Ok(());
    }
    let folder = materialize(data)?;
    env.insert(SKILLS_ENV.to_owned(), folder.to_str().ok_or("the path of Agent Browser's guides is not UTF-8")?.to_owned());
    if let Some(confine) = confine {
        confine.read.push(folder);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
