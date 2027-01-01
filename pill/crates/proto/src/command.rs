//! Every command, as data.
//!
//! One list names each command, its arguments, what it does and who may run
//! it. The MCP tools, the TypeScript client and the command line are made
//! from this list, so nothing can exist in one of them and not the others.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ask::{AnswerValue, AskSecretLeaseStatus, AskSpendStatus, AskUnlockKind, Attachment, NewPart};
use crate::event::CommandId;
use crate::ids::*;
use crate::rank::Rank;
use crate::places::*;
use crate::board::*;
use crate::rows::*;
use crate::wiki::*;
use crate::skills_mcp::*;
use crate::integrations::*;
use crate::node_files::ThreadAllowPaths;

// ------------------------------------------------------------- left out

// A tool caller working from a command's schema may send `null` for a field
// it leaves unset. A field with a default reads that `null` as left out: the
// default, never an error (B100). Each such field names one of these as its
// `deserialize_with`; its schema is unchanged. `Option` fields keep `null` as
// their own value, and `Value` fields already read `null` as their default.
//
// Never on a `#[serde(flatten)]` field. A flattened field has no key of its
// own, so it is never `null`; and serde reads an `Option` there as "this
// type, or `None` on any error", so the helper would turn every error in it
// into a silent default. Put the helper on the flattened type's own fields
// instead (as `ask::Brief` does). The test
// `every_defaulted_field_reads_null_and_no_flatten_field_does` holds both.

pub(crate) fn null_as_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// An optional id a harness fills with `""` (or only spaces) where it means
/// to leave it out: none, as a blank `path` is. Any other text is read as
/// the id it should be, and refused in that id's own words. The field's
/// schema is unchanged.
pub(crate) fn blank_as_none<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    let text = Option::<String>::deserialize(d)?.filter(|text| !text.trim().is_empty());
    text.map(|text| T::deserialize(serde::de::IntoDeserializer::into_deserializer(text))).transpose()
}

/// A switch left out of what is sent while it is off.
fn is_false(b: &bool) -> bool {
    !*b
}

/// As `null_as_default`, for a field whose default is a function of its own.
macro_rules! null_as {
    ($($name:ident: $ty:ty = $default:ident;)*) => {$(
        fn $name<'de, D: serde::Deserializer<'de>>(d: D) -> Result<$ty, D::Error> {
            Ok(Option::<$ty>::deserialize(d)?.unwrap_or_else($default))
        }
    )*};
}

/// Reads whatever is there, `null` or any other value, and keeps none of it:
/// for a field the hub alone sets, which a caller sends back as it read it.
fn null_as_discarded<'de, D: serde::Deserializer<'de>>(d: D) -> Result<(), D::Error> {
    serde::de::IgnoredAny::deserialize(d).map(|_| ())
}

null_as! {
    null_as_default_lease: Millis = default_lease;
    null_as_plain_rule: RuleKind = plain_rule;
    null_as_on: bool = on;
    null_as_yes: bool = yes;
    null_as_channel_kind: String = channel_kind;
    null_as_completed: HowEnded = completed;
}

// ------------------------------------------------------------------ project

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectCreate {
    /// Chosen only by a member or the hub; left out, the hub makes one.
    #[serde(default)]
    pub id: Option<ProjectId>,
    pub name: String,
    #[serde(default)]
    pub icon: Option<Icon>,
    // What the project is for, one line (`project.set_description`); no
    // doc comment, so `project_create` stays within its 2 KB as sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Left out, the project goes last.
    #[serde(default)]
    pub rank: Option<Rank>,
    /// What its Hive runs on: the member chooses it when the project is
    /// made. Left out, the role has no model until one is set.
    #[serde(default)]
    pub hive: Option<RoleModel>,
    /// What its workhorse runs on, chosen the same way.
    #[serde(default)]
    pub workhorse: Option<RoleModel>,
    /// All you learned, for its setup discussion (object or text).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Value>,
    /// Its setup discussion's id: a member's or the hub's choice only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_thread: Option<ThreadId>,
}

/// The most characters a proposed outcome's statement holds.
pub const PROPOSED_STATEMENT_MOST: usize = 4_000;

/// A whole new project an agent proposes to the member in one ask
/// (`project.propose`): its name, its icon and its team, and nothing else.
/// Accepted, the record makes it in one step and opens its "Project setup"
/// discussion, where its Hive settles the rest with the member; nothing is
/// made before. No id is chosen here: the record gives each row its own.
/// A row kept from when it held more sections still reads: they are left
/// out.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetup {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<Icon>,
    /// What its Hive (the thread the member talks to, which coordinates the
    /// rest) runs on. Left out, the workspace's default model, no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hive: Option<ProposedRoleModel>,
    /// What its workhorse (does the work) runs on. Left out, the
    /// workspace's default model, 3 at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workhorse: Option<ProposedRoleModel>,
    /// All you learned, for its setup discussion (object or text), as
    /// `project.create` takes it. Never from a sealed side.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Value>,
}

/// `project.propose`: the setup, and why it is asked, for the member.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectPropose {
    #[serde(flatten)]
    pub setup: ProjectSetup,
    /// Why you propose it, for someone not in the loop: what the member
    /// said they work on, and why this setup fits it.
    #[serde(default, deserialize_with = "null_as_default")]
    pub context: String,
}

/// A role's model as a proposal says it, with why and how many at once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProposedRoleModel {
    pub model: RoleModel,
    /// Why this model, in one short line.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// How many of its threads run at once. Left out: the role's usual.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_once: Option<u32>,
}

/// The most changes one `settings.propose` bundles.
pub const BUNDLED_CHANGES_MOST: usize = 32;

/// The feature (`crate::features`) under which agents are told a bundle may
/// span projects and the workspace, and its review groups them. The record
/// takes such a bundle either way.
pub const CROSS_PROJECT_SETTINGS_FEATURE: &str = "cross_project_settings_propose";

/// Several settings proposed to the member as one ask, a part each
/// (`settings.propose`): together (default), none is made until all are
/// answered, and the yeses are made at once or not at all.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SettingsPropose {
    pub title: String,
    /// Why, for someone not in the loop.
    #[serde(default, deserialize_with = "null_as_default")]
    pub context: String,
    /// True (default): the changes go together.
    #[serde(default = "yes", deserialize_with = "null_as_yes")]
    pub together: bool,
    /// 1 to 32 changes, in one or more projects, the workspace, or both.
    pub changes: Vec<BundledChange>,
}

/// One change in a bundle, with why.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BundledChange {
    pub change: ProposedChange,
    /// Why this one, in one short line.
    #[serde(default, deserialize_with = "null_as_default")]
    pub why: String,
}

/// An outcome proposed in a bundle, in its project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BundledOutcome {
    pub project: ProjectId,
    pub title: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub statement: String,
}

/// The settings one bundle may propose, and nothing else: none the hub
/// acts on or finishes, none minted once, no secret, job or removal.
// Read once per call and never kept as a row: boxing its larger variants
// would only change how it is built, never what is sent.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "name", content = "args")]
pub enum ProposedChange {
    #[serde(rename = "role.create")]
    RoleCreate(RoleCreate),
    #[serde(rename = "role.update")]
    RoleUpdate(RoleUpdate),
    #[serde(rename = "rule.add")]
    RuleAdd(RuleAdd),
    #[serde(rename = "rule.edit")]
    RuleEdit(RuleEdit),
    #[serde(rename = "project.rename")]
    ProjectRename(ProjectRename),
    #[serde(rename = "project.set_icon")]
    ProjectSetIcon(ProjectSetIcon),
    #[serde(rename = "project.set_gates")]
    ProjectSetGates(ProjectSetGates),
    #[serde(rename = "project.set_places")]
    ProjectSetPlaces(ProjectSetPlaces),
    #[serde(rename = "project.set_repos")]
    ProjectSetRepos(ProjectSetRepos),
    #[serde(rename = "project.set_sent")]
    ProjectSetSent(ProjectSetSent),
    #[serde(rename = "project.set_target")]
    ProjectSetTarget(ProjectSetTarget),
    #[serde(rename = "project.set_discussion_target")]
    ProjectSetDiscussionTarget(ProjectSetDiscussionTarget),
    #[serde(rename = "project.set_rule")]
    ProjectSetRule(ProjectSetRule),
    #[serde(rename = "project.set_memory")]
    ProjectSetMemory(ProjectSetMemory),
    #[serde(rename = "project.set_hive_heartbeat")]
    ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat),
    #[serde(rename = "project.set_stuck_if_silent")]
    ProjectSetStuckIfSilent(ProjectSetStuckIfSilent),
    /// A new routine, made on when said yes to (`routine.propose`).
    #[serde(rename = "routine.propose")]
    RoutinePropose(RoutineCreate),
    /// A new outcome (`outcome.propose`).
    #[serde(rename = "outcome.propose")]
    OutcomePropose(BundledOutcome),
}

impl ProposedChange {
    /// The command it is, as the record runs it: a routine proposed is
    /// `routine.create`, an outcome `outcome.create`.
    pub fn command(&self) -> Command {
        match self.clone() {
            ProposedChange::RoleCreate(a) => Command::RoleCreate(a),
            ProposedChange::RoleUpdate(a) => Command::RoleUpdate(a),
            ProposedChange::RuleAdd(a) => Command::RuleAdd(a),
            ProposedChange::RuleEdit(a) => Command::RuleEdit(a),
            ProposedChange::ProjectRename(a) => Command::ProjectRename(a),
            ProposedChange::ProjectSetIcon(a) => Command::ProjectSetIcon(a),
            ProposedChange::ProjectSetGates(a) => Command::ProjectSetGates(a),
            ProposedChange::ProjectSetPlaces(a) => Command::ProjectSetPlaces(a),
            ProposedChange::ProjectSetRepos(a) => Command::ProjectSetRepos(a),
            ProposedChange::ProjectSetSent(a) => Command::ProjectSetSent(a),
            ProposedChange::ProjectSetTarget(a) => Command::ProjectSetTarget(a),
            ProposedChange::ProjectSetDiscussionTarget(a) => Command::ProjectSetDiscussionTarget(a),
            ProposedChange::ProjectSetRule(a) => Command::ProjectSetRule(a),
            ProposedChange::ProjectSetMemory(a) => Command::ProjectSetMemory(a),
            ProposedChange::ProjectSetHiveHeartbeat(a) => Command::ProjectSetHiveHeartbeat(a),
            ProposedChange::ProjectSetStuckIfSilent(a) => Command::ProjectSetStuckIfSilent(a),
            ProposedChange::RoutinePropose(a) => Command::RoutineCreate(a),
            ProposedChange::OutcomePropose(a) => Command::OutcomeCreate(OutcomeCreate { id: None, project: a.project, parent: None, title: a.title, rank: None }),
        }
    }
}

/// The model a role starts with, and the harness and effort it runs at.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RoleModel {
    pub model: String,
    /// Needed when more than one harness has a name for the model.
    #[serde(default)]
    pub harness: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    /// The speed (service tier) it runs at: None, `standard`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
    // OpenCode or Pi's source, for `project.create` alone. Out of the tool's schema: a member's to choose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub source: Option<String>,
}

impl RoleModel {
    /// The workspace's default model, for what is made with none: the
    /// member's (`workspace.set_default_model`); else the one the earliest
    /// added harness names as its default (`models.default`), in that
    /// harness; else the earliest chat model that is up (never one that
    /// only makes images, embeddings or speech: [`crate::catalog::not_chat`]),
    /// in its harness where it has only one; else none. The hub gives it to
    /// a project's Hive and workhorse, the record to the assistant thread.
    /// Read off these rows alone it knows of no model last used:
    /// [`RoleModel::workspace_default_with`] takes those.
    pub fn workspace_default(
        workspace: Option<&Workspace>,
        harnesses: &[Harness],
        models: &[Model],
    ) -> Option<RoleModel> {
        Self::workspace_default_with(workspace, harnesses, models, &[], |_, _| true)
    }

    /// [`RoleModel::workspace_default`], of the models that `runs` says run
    /// now (by model, and the harness named for it, if any). The member's
    /// own choice is kept only where it runs, else there is none: a model
    /// the member did not choose is never put in its place. With none
    /// chosen, the model last used goes first (`last_used`: what the
    /// member's threads ran on, the newest first, with its harness and
    /// effort), the first of them that runs; then the hub's own pick, which
    /// passes over what does not run for the next that does.
    pub fn workspace_default_with(
        workspace: Option<&Workspace>,
        harnesses: &[Harness],
        models: &[Model],
        last_used: &[RoleModel],
        mut runs: impl FnMut(&str, Option<&str>) -> bool,
    ) -> Option<RoleModel> {
        if let Some(chosen) = workspace.and_then(|w| w.default_model.as_ref()) {
            return runs(&chosen.model, chosen.harness.as_deref()).then(|| RoleModel {
                model: chosen.model.clone(),
                harness: chosen.harness.clone(),
                effort: chosen.effort.clone(),
                speed: None,
                source: None,
            });
        }
        // A speed is picked for one thread, never carried to another.
        let used = last_used
            .iter()
            .find(|used| !crate::catalog::not_chat(&used.model) && runs(&used.model, used.harness.as_deref()));
        if let Some(used) = used {
            return Some(RoleModel { speed: None, ..used.clone() });
        }
        Self::picked_with(harnesses, models, runs)
    }

    /// The Assistant's model: the member's (`workspace.set_assistant_model`),
    /// else the workspace's default model ([`RoleModel::workspace_default`]).
    /// The record gives it to the assistant thread and every contact's
    /// conversation.
    pub fn assistant_default(
        workspace: Option<&Workspace>,
        harnesses: &[Harness],
        models: &[Model],
    ) -> Option<RoleModel> {
        Self::assistant_default_with(workspace, harnesses, models, &[], |_, _| true)
    }

    /// [`RoleModel::assistant_default`], of the models that `runs` says run
    /// now, as [`RoleModel::workspace_default_with`]: the member's choice
    /// for the Assistant, where it does not run, gives none, never the
    /// default model in its place.
    pub fn assistant_default_with(
        workspace: Option<&Workspace>,
        harnesses: &[Harness],
        models: &[Model],
        last_used: &[RoleModel],
        mut runs: impl FnMut(&str, Option<&str>) -> bool,
    ) -> Option<RoleModel> {
        if let Some(chosen) = workspace.and_then(|w| w.assistant_model.as_ref()) {
            return runs(&chosen.model, chosen.harness.as_deref()).then(|| RoleModel {
                model: chosen.model.clone(),
                harness: chosen.harness.clone(),
                effort: chosen.effort.clone(),
                speed: None,
                source: None,
            });
        }
        Self::workspace_default_with(workspace, harnesses, models, last_used, runs)
    }

    /// The hub's own pick, when the member chose none and has used none, of what `runs`
    /// says runs: the default an added harness names, the earliest added
    /// first; else the earliest chat model up, in its harness where it has
    /// only one.
    fn picked_with(
        harnesses: &[Harness],
        models: &[Model],
        mut runs: impl FnMut(&str, Option<&str>) -> bool,
    ) -> Option<RoleModel> {
        let mut added: Vec<&Harness> = harnesses
            .iter()
            .filter(|harness| harness.state != HarnessStatus::Available)
            .collect();
        added.sort_by_key(|harness| harness.created_rev);
        for harness in added {
            let Some(model) = harness.settings.get("models.default").filter(|model| !model.trim().is_empty()) else {
                continue;
            };
            if runs(model, Some(harness.name.as_str())) {
                return Some(RoleModel {
                    model: model.clone(),
                    harness: Some(harness.name.clone()),
                    effort: None,
                    speed: None,
                    source: None,
                });
            }
        }
        let mut up: Vec<&Model> = models
            .iter()
            .filter(|model| model.state == ModelState::Up && !crate::catalog::not_chat(&model.name))
            .collect();
        up.sort_by_key(|model| model.created_rev);
        up.into_iter().find_map(|model| {
            let mut could = model.harnesses();
            let harness = if could.len() == 1 { could.pop() } else { None };
            runs(&model.name, harness.as_deref()).then(|| RoleModel {
                model: model.name.clone(),
                harness,
                effort: None,
                speed: None,
                source: None,
            })
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnProject {
    pub project: ProjectId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectRename {
    pub project: ProjectId,
    pub name: String,
}

/// A picture, sent to the hub to keep. The hub keeps its bytes and gives
/// the record where they are, its type and its size.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PictureUpload {
    /// The picture, in base64.
    ///
    /// The hub takes it out before the record sees the command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
    /// Where the hub keeps it (`sha256:` and its hash). Filled by the hub.
    #[serde(default, deserialize_with = "null_as_default")]
    pub at: String,
    /// Its media type, as the hub found it. Filled by the hub.
    #[serde(default, deserialize_with = "null_as_default")]
    pub media_type: String,
    /// Its size in bytes. Filled by the hub.
    #[serde(default, deserialize_with = "null_as_default")]
    pub size: u64,
}

/// A file, sent to the hub to keep for a message to carry
/// (`thread.send_attached` names it by the id the hub gives, in
/// `attachments` or inline). The hub keeps its bytes, sniffs what it is,
/// makes a preview of a picture a model may not take as it is (HEIC, AVIF,
/// a very large one), and gives the record what it kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AttachmentUpload {
    /// The file, in base64, or one piece of it (`upload_id`). The hub takes
    /// it out before the record sees the command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
    /// The file, or one piece of it, as its own bytes in place of `data`:
    /// what came after the command's JSON in a binary message
    /// ([`crate::client::FLAG_BINARY`]). Never read from or written to JSON,
    /// so never recorded; the hub takes it out as it takes `data`.
    #[serde(skip)]
    #[schemars(skip)]
    pub raw: Option<crate::client::RawBytes>,
    /// Sends a file of any size in pieces: an id the client picks for the
    /// file (1 to 64 of letters, digits, `_` and `-`), the same on each
    /// piece. Left out: `data` is the whole file, in one piece.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upload_id: Option<String>,
    /// Where this piece begins in the file, in bytes: 0 for the first, and
    /// then the bytes the hub holds so far. Wanted with `upload_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u64>,
    /// With `upload_id`: `false` while more pieces follow (the hub answers
    /// `done` and keeps nothing yet), `true` or left out for the last (the
    /// hub keeps the whole file and answers with it, as for one piece).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<bool>,
    /// Its name, as the person's file was called.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Its type as the sender declared it; the hub sniffs its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    /// What the hub kept of it. Filled by the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<crate::assistant::AttachmentMeta>,
    /// What the file's `data` was, as `sha256:` and its digest, so the
    /// same command id told again with other bytes is refused as reused
    /// (`data` itself is taken out). Filled by the hub.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub digest: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetIcon {
    pub project: ProjectId,
    /// Left out, the icon is cleared.
    #[serde(default)]
    pub icon: Option<Icon>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetDescription {
    pub project: ProjectId,
    /// One line, at most 300 characters. Left out or empty, it is cleared.
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectRank {
    pub project: ProjectId,
    pub rank: Rank,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetPlaces {
    pub project: ProjectId,
    /// The ordered places for tasks (the threads that do the work), with
    /// a switch each. Sent as `tasks` or, as before, `threads`.
    #[serde(default, alias = "tasks")]
    pub threads: Option<Vec<PlaceSwitch>>,
    /// The ordered places for jobs, with a switch each.
    #[serde(default)]
    pub jobs: Option<Vec<PlaceSwitch>>,
    #[serde(default)]
    pub job_box: Option<JobBox>,
}

/// Where a project's new discussions with Hive start: a target, or none
/// for where its tasks run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetDiscussionTarget {
    pub project: ProjectId,
    /// None: where the project's tasks run (its target, else the
    /// workspace's).
    #[serde(default)]
    pub target: Option<crate::targets::ExecTarget>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetRule {
    pub project: ProjectId,
    /// The owner's placement rule, as text.
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetSent {
    pub project: ProjectId,
    pub sent: Sent,
}

/// What the project's threads' file tools reach on the workspace's
/// machines: on every one, or with `node` on that one alone, which wins
/// over every other word.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetFolderAccess {
    pub project: ProjectId,
    /// That machine alone. Left out: the project's own, on every machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// Left out: cleared, as the machine and the workspace say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<FolderAccessMode>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetGates {
    pub project: ProjectId,
    /// The whole list. The four built-in gates must be in it.
    pub gates: Vec<Gate>,
}

/// Stuck if silent for: the minutes a running thread of the project may make
/// no progress before it is nudged, and if still quiet, called stuck. A
/// role may set its own with `role.update`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetStuckIfSilent {
    pub project: ProjectId,
    /// Left out: the hub's own.
    #[serde(default)]
    pub minutes: Option<u32>,
}

/// Hive check-in: how many minutes apart the hub wakes the project's Hive,
/// to place ready items in free role room and look over running work.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetHiveHeartbeat {
    pub project: ProjectId,
    /// Left out: every 10 minutes. `0`: off (the schedule only: room in a
    /// role and a ready item nobody has still wake Hive). Else 5 to 10080.
    #[serde(default)]
    pub minutes: Option<u32>,
    /// Skip an inactive project. Given alone, `minutes` stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_when_inactive: Option<bool>,
}

/// What Hive carries from one check-in to the next.
// Its input types carry `//` comments, not doc comments: a type's words
// would be sent with the tool, which fits 2 KB (`tool_budgets`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectSetCheckInLedger {
    /// Left out by a thread: its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// Ready items held two check-ins, new or renewed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upsert_holds: Option<Vec<CheckInHoldInput>>,
    /// Items whose holds end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remove_holds: Option<Vec<ItemId>>,
    /// Each <=200 chars; whole list, `[]` clears.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commitments: Option<Vec<String>>,
    /// Till answered; whole list, `[]` clears.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_asks: Option<Vec<CheckInPendingAskInput>>,
    /// Upserted by `key`; `[]` clears (declined: member only). `applied`: fixed;
    /// `proposed`: owner ask waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub efficiency_marks: Option<Vec<CheckInEfficiencyMarkInput>>,
}

// The fields typed `()` in the three below are the hub's own, as the ledger
// is read back (`rows::CheckInEfficiencyMark`, `CheckInHold`,
// `CheckInPendingAsk`): a row read may be sent again as it is. Whatever they
// hold is dropped as it is read, never in the schema and never written on;
// any other unknown key is still refused.

// One bottleneck marked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct CheckInEfficiencyMarkInput {
    /// `[a-z0-9._/-]`, <=48.
    pub key: String,
    pub status: CheckInEfficiencyStatus,
    /// <=120.
    #[serde(default, deserialize_with = "null_as_default")]
    pub note: String,
    #[serde(default, skip_serializing, deserialize_with = "null_as_discarded")]
    #[schemars(skip)]
    pub expires_at: (),
    #[serde(default, skip_serializing, deserialize_with = "null_as_discarded")]
    #[schemars(skip)]
    pub updated_at: (),
}

// One ready item held back, with why and what releases it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct CheckInHoldInput {
    pub item: ItemId,
    /// Named why, not caution; <=240.
    pub reason: String,
    /// What releases it once true; <=240.
    pub recheck_condition: String,
    /// Its close ends the hold; left out on renewal: kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_item: Option<ItemId>,
    #[serde(default, skip_serializing, deserialize_with = "null_as_discarded")]
    #[schemars(skip)]
    pub remaining_check_ins: (),
    #[serde(default, skip_serializing, deserialize_with = "null_as_discarded")]
    #[schemars(skip)]
    pub updated_at: (),
}

// One ask to track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct CheckInPendingAskInput {
    pub ask: AskId,
    /// <=160.
    #[serde(default, deserialize_with = "null_as_default")]
    pub note: String,
    #[serde(default, skip_serializing, deserialize_with = "null_as_discarded")]
    #[schemars(skip)]
    pub recorded_at: (),
}

/// A project's check-in turn ended: what the hub counted of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CheckInScored {
    pub project: ProjectId,
    pub thread: ThreadId,
    /// When the turn started.
    pub started_at: Millis,
    /// The record's revision when it started: what the thread did after
    /// is counted.
    pub start_rev: u64,
    /// The record's revision its turn ended at (`turn.ended`): what the
    /// thread did after it is another turn's, never counted here. Left
    /// out, everything after `start_rev` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_rev: Option<u64>,
    pub tool_calls: u32,
    pub read_calls: u32,
    pub free_slots_before: u32,
    /// `completed`, `failed` or `interrupted`.
    pub outcome: String,
}

/// What an item's work is in and touches, for the hub's lane limits and
/// overlap checks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemSetScope {
    pub item: ItemId,
    /// Its lanes, the whole list (lower case `[a-z0-9._/-]`, at most 8);
    /// `[]` clears them. Left out: kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lanes: Option<Vec<String>>,
    /// Files or folders 5+ levels deep (max 32); replaces the list; `[]`
    /// clears; omitted keeps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub touches: Option<Vec<String>>,
}

/// What `item.batch` does to each item.
// `dispatch` starts a worker on each ready one, `reclaim` takes back idle
// claims, `close_stale` closes stale ones, `hold` keeps them from the hub.
// Its variants carry no doc comments: a plain `enum` in the schema, never
// a `oneOf` of described constants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum BatchAction {
    Dispatch,
    Reclaim,
    CloseStale,
    Hold,
}

impl BatchAction {
    pub fn as_str(self) -> &'static str {
        match self {
            BatchAction::Dispatch => "dispatch",
            BatchAction::Reclaim => "reclaim",
            BatchAction::CloseStale => "close_stale",
            BatchAction::Hold => "hold",
        }
    }
}

/// The most items one `item.batch` names.
pub const BATCH_ITEMS_MOST: usize = 32;

/// One action on up to 32 items of one project, each item on its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemBatch {
    /// Left out by a thread: its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// `dispatch`, `reclaim`, `close_stale` or `hold`.
    pub action: BatchAction,
    /// 1 to 32, each once.
    pub items: Vec<ItemId>,
    /// dispatch: the role to start them in (else each one's own); hold:
    /// the role to hold them for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<RoleId>,
    /// dispatch: each worker's claim lease, in ms (max 72 h).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease_ms: Option<Millis>,
    /// hold only: why they wait (with `recheck_condition`; for `reclaim`/`close_stale` use `note`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// hold only: what, once true, releases them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recheck_condition: Option<String>,
    /// hold, reclaim: whether the hub may start them again (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_dispatch: Option<bool>,
    /// Note carried by `reclaim`, `close_stale`, `dispatch`, or `hold` (use `note` on `reclaim`, not `reason`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// dispatch: added to each worker's first message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// dispatch: where its workers run, ahead of each item's own and its
    /// role's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<crate::targets::ExecTarget>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

/// What `item.decide_overlap` settles about two overlapping items.
// `parallel`: both run side by side; `queue`: `item` waits on `other`;
// `yield`: `item` is dropped in favour of `other`. No doc comments on the
// variants: a plain `enum` in the schema.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum OverlapResolution {
    Parallel,
    Queue,
    Yield,
}

impl OverlapResolution {
    pub fn as_str(self) -> &'static str {
        match self {
            OverlapResolution::Parallel => "parallel",
            OverlapResolution::Queue => "queue",
            OverlapResolution::Yield => "yield",
        }
    }
}

/// The most characters of an `item.decide_overlap` note.
pub const OVERLAP_NOTE_CHARS_MOST: usize = 500;

/// Hive's (or the member's) decision on two items recorded as overlapping
/// (an `undecided` overlap holds both from dispatch until it is decided).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemDecideOverlap {
    /// The item decided about: it runs beside `other` (`parallel`), waits
    /// on it (`queue`) or is dropped for it (`yield`).
    pub item: ItemId,
    /// The item it overlaps.
    pub other: ItemId,
    /// Only the overlap about this thing; left out: every overlap between
    /// the two.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thing: Option<ThingId>,
    /// `parallel`, `queue` or `yield`.
    pub decision: OverlapResolution,
    /// Why, in at most 500 characters; a `yield` keeps it as the drop note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// How the hub runs a project's check-ins and dispatch: only the fields
/// named change.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectSetCheckInPolicy {
    /// Left out by a thread: its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// Lane -> the most claimed items in it at once (1 or more), the whole
    /// map; `{}` clears it. Caps new starts: claims over it stay until they
    /// end or are reclaimed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane_limits: Option<BTreeMap<String, u32>>,
    /// Minutes idle before a claim is nudged (default 240; 0 off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nudge_idle_mins: Option<u32>,
    /// Minutes idle before a claim is reclaimed (default 1440; 0 off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reclaim_idle_mins: Option<u32>,
    /// Stalled periodic check-ins before a reclaim (default 2; 0 off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reclaim_after_check_ins: Option<u32>,
    /// Days untouched before an item is stale (default 30; 0 off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale_item_days: Option<u32>,
    /// Event-triggered micro check-ins (default on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub micro_check_ins: Option<bool>,
    /// Minutes after its thread's last turn failed before a claim whose
    /// thread runs nothing is reclaimed (default 30; 0 off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_reclaim_mins: Option<u32>,
    /// Reactive stale-work pushes on shared changes (default on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reactive_stale_work: Option<bool>,
    /// Roles exempt from path overlaps (at most 64; the whole list).
    ///
    /// `[]` clears it.
    ///
    /// A thread whose own role is listed (never a helper it starts, which
    /// may write) has its focus paths left out of path overlaps, and its
    /// claimed items' paths and touches too while no writing helper (not
    /// archived, not exempt) is at work under it; nor is an item about to
    /// start in one held back by paths. A helper is at work while running
    /// or queued, or while `warm` or `asleep` with background work held, a
    /// wait on a peer or on its own helpers, a queued turn (not one put back
    /// after a failed turn), a job queued or running, a pending wake, a
    /// blocking ask of its own open, a question of its own still open at a
    /// peer, a live board schedule of its own, or a board watch of its own.
    /// An idle, `parked` or archived helper holds nothing, though helpers
    /// under an idle or exempt one (not archived) are still looked at.
    /// Only one the project's work sees counts. Named overlaps and lane
    /// limits still are. A read-only role is always so, listed or not, and
    /// so are the helpers under its threads (`reads_only` holds down a
    /// helper chain).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_conflict_exempt_roles: Option<Vec<RoleId>>,
    /// Seconds between event check-ins (30-600, default 180; 0: 30).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_coalesce_secs: Option<u32>,
    /// Item events go to the item's live Hive owner (default on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route_item_events_to_owner: Option<bool>,
    /// Which stale work wakes idle threads (default `overlap_only`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale_work_idle_wakes: Option<crate::rows::StaleIdleWakeMode>,
    /// Minutes' pause after two empty event check-ins (5-60, default 15; 0
    /// off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_micro_backoff_mins: Option<u32>,
}

/// One of a project's sandbox jobs failed (the hub's job runner).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxJobFailed {
    pub project: ProjectId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<JobId>,
    /// The live sandbox queue in one line, as the hub counted it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue: Option<String>,
}

/// The repositories a project's work is in, the whole list, each with the
/// Git account that reaches it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetRepos {
    pub project: ProjectId,
    pub repos: Vec<RepoLink>,
}

/// Turns a project's memory off or on. Off goes through a change ask that
/// says how much would be forgotten; on is at once when the member asks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetMemory {
    pub project: ProjectId,
    pub on: bool,
    /// Turned on: index the project's past too, not only from now.
    #[serde(default, deserialize_with = "null_as_default")]
    pub from_start: bool,
}

/// A project's memory filters: soft defaults for where its sessions are
/// found and where its threads look, never a limit. Each left out stays as
/// it is. Memory stays on or off as it is: no ask.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetMemoryFilters {
    pub project: ProjectId,
    /// Filtered out by default: others find this project's sessions only when they name it (or
    /// `all`). Its own threads always do.
    ///
    /// Filtered out by default: other projects, threads outside any
    /// project, the Assistant and the member find this project's sessions
    /// only when they name it (or `all`). Its own threads always do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_excluded: Option<bool>,
    /// Where its threads look when they name no project: `{mode: all}`, `{mode: only, projects,
    /// projectless}` or `{mode: except, ...}`. Always itself too.
    ///
    /// What its threads look in when they name no project: `{"mode":
    /// "all"}`, `{"mode": "only", "projects": [...], "projectless": true}`
    /// or `{"mode": "except", ...}`. The project itself is always looked in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interests: Option<MemoryInterests>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectPause {
    pub project: ProjectId,
    pub reason: String,
    /// What keeps going.
    #[serde(default, deserialize_with = "null_as_default")]
    pub keep: Keep,
}

// ------------------------------------------------------------------ outcome

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OutcomeCreate {
    #[serde(default)]
    pub id: Option<OutcomeId>,
    pub project: ProjectId,
    /// Set to make it a part of another outcome.
    #[serde(default)]
    pub parent: Option<OutcomeId>,
    pub title: String,
    #[serde(default)]
    pub rank: Option<Rank>,
}

/// Hive proposes an outcome for work in a discussion that is large or has
/// stages. It raises a `change` ask in the discussion.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OutcomePropose {
    /// The ask's id, chosen only by a member or the hub. Else minted by the record.
    #[serde(default)]
    pub id: Option<AskId>,
    pub title: String,
    /// Its first statement: what being done looks like.
    #[serde(default, deserialize_with = "null_as_default")]
    pub statement: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnOutcome {
    pub outcome: OutcomeId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OutcomeRename {
    pub outcome: OutcomeId,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OutcomeRank {
    pub outcome: OutcomeId,
    pub rank: Rank,
}

/// Puts a project's outcomes in a new order, first first: the order the
/// sidebar shows, and the order its queued work is taken in. The outcomes
/// named share one parent (or are all top level). They keep the ranks they
/// had between them, handed out again in the new order, so a client can
/// draw the result before the hub answers; outcomes left out keep theirs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OutcomeReorder {
    pub project: ProjectId,
    pub order: Vec<OutcomeId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OutcomeMove {
    pub outcome: OutcomeId,
    /// The new parent. Left out, it moves to the top level.
    #[serde(default)]
    pub parent: Option<OutcomeId>,
    #[serde(default)]
    pub rank: Option<Rank>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OutcomePark {
    pub outcome: OutcomeId,
    /// When it comes back. Left out (or null), it stays parked until
    /// someone resumes it.
    #[serde(default)]
    pub wake: Option<Millis>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OutcomeStatement {
    pub outcome: OutcomeId,
    /// The statement: where the outcome stands, in words.
    pub text: String,
}

// --------------------------------------------------------------------- item

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NewWait {
    pub on: WaitOn,
    /// The time after which still waiting means stuck.
    #[serde(default)]
    pub stuck_after: Option<Millis>,
    /// On an item only: what its close must carry (`result_in` or
    /// `result_not_in` its result, `has_tags` or `lacks_tags` its tags);
    /// missed, this item is skipped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<WaitCondition>,
    /// On an item only: `cascade_skip` skips this item if that one is
    /// skipped; `satisfy` (default) counts the skip as done.
    #[serde(default, skip_serializing_if = "OnSkip::is_default", deserialize_with = "null_as_default")]
    pub on_skip: OnSkip,
}

/// A thing as an item names it when it is filed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThingName {
    /// The key. It is normalized before it is looked up.
    pub key: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub kind: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub source: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    /// How the item relates to the thing.
    #[serde(default, deserialize_with = "null_as_default")]
    pub relation: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NewClaim {
    /// Left out by a thread: itself, the only thread it claims for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// Milliseconds (max 72 h); default 30 min.
    #[serde(default = "default_lease", deserialize_with = "null_as_default_lease")]
    pub lease: Millis,
}

fn manual() -> ClosesOn {
    ClosesOn::Manual
}

/// A value sent as the object it is stored as, or said in words its type
/// reads (`FromStr`).
struct Said<T>(T);

impl<'de, T> Deserialize<'de> for Said<T>
where
    T: Deserialize<'de> + std::str::FromStr<Err = String>,
{
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        match Value::deserialize(d)? {
            Value::String(text) => text.parse().map(Said).map_err(D::Error::custom),
            other => T::deserialize(other).map(Said).map_err(D::Error::custom),
        }
    }
}

/// An item's `holder` as `item_file` reads it: a `Holder` object, `null`,
/// or in words (`agent`, a bare role ID, `none`...,
/// [`HOLDER_WORDS`](crate::rows::HOLDER_WORDS)). Its schema stays
/// `Holder`'s (a string the hub reads as a JSON object is still unwrapped
/// first), and `Holder` itself is written as ever.
fn holder_said<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Holder>, D::Error> {
    Ok(Option::<Said<Holder>>::deserialize(d)?.map(|said| said.0))
}

/// [`holder_said`], for `item_hold`, which must name one.
fn holder_named<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Holder, D::Error> {
    Ok(Said::<Holder>::deserialize(d)?.0)
}

/// What closes an item as `item_file` reads it: a `ClosesOn` object, in
/// words ([`CLOSES_ON_WORDS`](crate::rows::CLOSES_ON_WORDS)), or `null` for
/// the default, by hand.
fn null_as_manual<'de, D: serde::Deserializer<'de>>(d: D) -> Result<ClosesOn, D::Error> {
    Ok(Option::<Said<ClosesOn>>::deserialize(d)?.map_or_else(manual, |said| said.0))
}

impl ClosesOn {
    /// `closes_on` as `item_file` reads it ([`null_as_manual`]): for a guard
    /// that must hold what a call means, whichever way it is sent.
    pub fn said(value: &Value) -> Result<ClosesOn, String> {
        null_as_manual(value).map_err(|why| why.to_string())
    }
}

/// One of `item_file`'s waits: a [`NewWait`] object, or what it is on in
/// words ([`WAIT_ON_WORDS`](crate::rows::WAIT_ON_WORDS)).
struct WaitSaid(NewWait);

impl<'de> Deserialize<'de> for WaitSaid {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Reads;
        impl<'de> serde::de::Visitor<'de> for Reads {
            type Value = NewWait;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                write!(f, "a wait: {}, or an object with `on`", crate::rows::WAIT_ON_WORDS)
            }

            fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<NewWait, E> {
                let on = text.parse().map_err(E::custom)?;
                Ok(NewWait { on, stuck_after: None, when: None, on_skip: OnSkip::default() })
            }

            // Read in place, so an error in one still names its field.
            fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<NewWait, A::Error> {
                NewWait::deserialize(serde::de::value::MapAccessDeserializer::new(map))
            }
        }
        d.deserialize_any(Reads).map(WaitSaid)
    }
}

/// `item_file`'s `waits_on`: each wait ([`WaitSaid`]), a `null` among them
/// left out; `null` for the list, none.
fn null_as_no_waits<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<NewWait>, D::Error> {
    let said = Option::<Vec<Option<WaitSaid>>>::deserialize(d)?;
    Ok(said.unwrap_or_default().into_iter().flatten().map(|wait| wait.0).collect())
}

/// `item_file`'s `things`: each named, a `null` among them left out; `null`
/// for the list, none.
fn null_as_no_things<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<ThingName>, D::Error> {
    let said = Option::<Vec<Option<ThingName>>>::deserialize(d)?;
    Ok(said.unwrap_or_default().into_iter().flatten().collect())
}

/// The lease an item claim (or renewal, or a thread made with
/// `claim_item`) gets when none is named: 30 minutes.
pub const DEFAULT_ITEM_LEASE_MS: Millis = 30 * 60 * 1_000;

/// The longest lease an item claim (or renewal, or a thread made with
/// `claim_item`) gets: 72 hours. A longer one asked for is cut to it, so
/// no claim (a Home one, or one no check-in governs) is held for ever on
/// one lease: its holder renews it as its work goes on.
///
/// Under the default check-in policy (an idle claim reclaimed after
/// [`DEFAULT_RECLAIM_IDLE_MINS`](crate::rows::DEFAULT_RECLAIM_IDLE_MINS),
/// a day: well under 72 h) the project's check-in still takes back an idle
/// claim before its lease could lapse. The trade-off: a project whose
/// custom `reclaim_idle_mins` is 72 h or more, or a thread working on one
/// claim for over 72 h without renewing it, sees the lease lapse first
/// (`ItemLeaseLapsed`) instead of the check-in's reclaim.
pub const MAX_ITEM_LEASE_MS: Millis = 72 * 60 * 60 * 1_000;

fn default_lease() -> Millis {
    DEFAULT_ITEM_LEASE_MS
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemFile {
    #[serde(default)]
    pub id: Option<ItemId>,
    /// Left out: outcome's, owing or caller thread's.
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// Optional: omit if no open outcome fits (never stall direct work waiting
    /// for a new outcome).
    #[serde(default)]
    pub outcome: Option<OutcomeId>,
    /// With no outcome: the thread that owes it.
    ///
    /// One outside any project, or a discussion with no outcome.
    #[serde(default)]
    pub thread: Option<ThreadId>,
    pub title: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub body: String,
    #[serde(default)]
    pub rank: Option<Rank>,
    /// Who holds it; left out, nobody. Agent: its role (or a bare `rol_` ID),
    /// or none for any; taken by `claim`.
    #[serde(default, deserialize_with = "holder_said")]
    pub holder: Option<Holder>,
    #[serde(default = "manual", deserialize_with = "null_as_manual")]
    #[schemars(with = "Option<ClosesOn>")]
    pub closes_on: ClosesOn,
    #[serde(default, deserialize_with = "null_as_no_waits")]
    pub waits_on: Vec<NewWait>,
    /// The kinds of action it will take, from the project's gates.
    ///
    /// While any is on it, every new claim and start of it is refused: each
    /// comes off as its gate ask is approved, or all at once as it is
    /// claimed or started when active standing approvals cover them.
    #[serde(default, deserialize_with = "null_as_default")]
    pub gate: Vec<String>,
    /// The things it is about.
    #[serde(default, deserialize_with = "null_as_no_things")]
    pub things: Vec<ThingName>,
    /// Who or what reports it. Left out, it is the caller.
    #[serde(default)]
    pub source: Option<SourceOf>,
    /// File and claim in one step.
    ///
    /// With a `gate`, refused and nothing filed, unless active standing
    /// approvals cover every gate named: file it without `claim`, raise its
    /// gate ask, and claim it once approved.
    #[serde(default)]
    pub claim: Option<NewClaim>,
    /// The most times it may run (each round, and each helper run on it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_runs: Option<u32>,
    /// Where it must run: its claimer's thread starts there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PlaceId>,
    /// Absolute/`~/` host paths read via hub (<=32, none in `~/.pill`, so no
    /// thread's own folder); relative paths use `touches`.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// Its work's repository, one of its project's (`owner/name`).
    ///
    /// An outcome names none: each of its items says its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// False: Hive places it, not the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_dispatch: Option<bool>,
    /// Lanes, for the project's WIP limits.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub lanes: Vec<String>,
    /// Relative repo files or folders 5+ levels deep (never bare `src/` or
    /// `test/`), for overlaps; omit if not known yet.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub touches: Vec<String>,
    /// Where its thread runs, this task alone, ahead of its role's
    /// (`places_targets`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<crate::targets::ExecTarget>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemClaim {
    pub item: ItemId,
    /// Left out by a thread: itself, its only choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// In ms (max 72 h); default 30 minutes.
    #[serde(default = "default_lease", deserialize_with = "null_as_default_lease")]
    pub lease: Millis,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemRelease {
    pub item: ItemId,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemHold {
    pub item: ItemId,
    /// The new holder; for an agent, its role (none: any).
    ///
    /// For an agent, the role it is for, or none for any; a thread takes
    /// it by `item.claim`.
    #[serde(deserialize_with = "holder_named")]
    pub holder: Holder,
    #[serde(default)]
    pub note: Option<String>,
    /// Its `claim.epoch`.
    ///
    /// The claim the run holds (`claim.epoch`): one from an earlier run
    /// names an older claim and is refused.
    #[serde(default)]
    pub epoch: Option<u64>,
    /// False: only Hive starts it.
    ///
    /// True lets the hub start it again, which is Hive's or the member's to
    /// say: a worker's is ignored, and its answer says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_dispatch: Option<bool>,
    /// Next run's place (`places_targets`).
    ///
    /// Where its next thread runs, for this task alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<crate::targets::ExecTarget>,
    /// Drop its own target (its role's applies). Not with `target`.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub clear_target: bool,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
    // An inline `handoff@1` (<=6 KiB) told to its next worker; left out,
    // any earlier one is cleared. Said in the tool's own words: the field
    // is shown bare, to keep `item_hold` within its 800 B.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "crate::handoff::bare_object_schema")]
    pub handoff: Option<serde_json::Value>,
    // Or a board post's seq (not with `handoff`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "crate::handoff::bare_seq_schema")]
    pub handoff_post: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemWait {
    pub item: ItemId,
    pub on: Vec<NewWait>,
    /// Drop the waits it has that are not in `on`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub replace: bool,
}

/// What waits: an item, or a routine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Waiter {
    Item { item: ItemId },
    Routine { routine: RoutineId },
}

/// One wait, on anything: an item here or in another project, a place, a
/// connection or an account (and a time, an event, room or a hold).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WaitAdd {
    pub waiter: Waiter,
    pub on: WaitOn,
    /// Why, in words.
    #[serde(default, deserialize_with = "null_as_default")]
    pub why: String,
    #[serde(default)]
    pub stuck_after: Option<Millis>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WaitRemove {
    pub waiter: Waiter,
    pub on: WaitOn,
}

/// What the hub found of a place, an account or a connection it checks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HealthChecked {
    pub of: Needs,
    pub state: HealthState,
    #[serde(default, deserialize_with = "null_as_default")]
    pub reason: String,
    /// When the hub means to check it next.
    #[serde(default)]
    pub next_check_at: Option<Millis>,
    /// A plugin's plan with its provider and what it allows, where its
    /// `health` said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<crate::tier::PluginTier>,
    /// What kind of trouble it is, where a channel's plugin said
    /// (`auth_failed`, `rate_limited`, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_kind: Option<String>,
}

/// Several integrations of one kind could serve a thread, none scoped
/// closer: the record asks the member, on the thread, which it uses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationAsk {
    pub thread: ThreadId,
    pub kind: String,
    pub among: Vec<Integration>,
}

/// The member says which integration of a kind a thread uses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationChoose {
    pub thread: ThreadId,
    pub kind: String,
    pub integration: Integration,
}

/// A turn's answer is about to go out on its thread's channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ReplySent {
    pub thread: ThreadId,
    pub turn: TurnId,
}

/// A routine's run fell due while one of its waits was open.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RunHeldBack {
    pub routine: RoutineId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemStuck {
    pub item: ItemId,
    /// Why, in words a person reads as the cause.
    pub reason: String,
    /// The claim the run holds (`claim.epoch`): one from an earlier run
    /// names an older claim and is refused.
    #[serde(default)]
    pub epoch: Option<u64>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

/// An open item's title or body, edited in place: a spec written into the
/// item, or amended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemUpdate {
    pub item: ItemId,
    /// New title for the item (non-empty when given).
    #[serde(default)]
    pub title: Option<String>,
    /// New body/spec for the item (replaces the existing body; empty string clears it).
    #[serde(default)]
    pub body: Option<String>,
    /// The claim the run holds (`claim.epoch`): one from an earlier run
    /// names an older claim and is refused.
    #[serde(default)]
    pub epoch: Option<u64>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemRank {
    pub item: ItemId,
    pub rank: Rank,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnItem {
    pub item: ItemId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemPark {
    pub item: ItemId,
    /// When it comes back, in epoch milliseconds. At least this or `event`
    /// is required.
    #[serde(default)]
    pub until: Option<Millis>,
    /// The name of the event that brings it back. At least this or `until`
    /// is required.
    #[serde(default)]
    pub event: Option<String>,
    /// The claim the run holds (`claim.epoch`): one from an earlier run
    /// names an older claim and is refused.
    #[serde(default)]
    pub epoch: Option<u64>,
}

/// `item_close`'s `proof` as it reads it: a `ProofOf` object. A bare
/// string (a note where the object goes) is refused with the object it
/// takes named, not serde's word on an internally tagged enum. Its schema
/// stays `ProofOf`'s (a string the hub reads as a JSON object is still
/// unwrapped first).
fn proof_object<'de, D: serde::Deserializer<'de>>(d: D) -> Result<ProofOf, D::Error> {
    use serde::de::Error;
    match Value::deserialize(d)? {
        Value::String(_) => Err(D::Error::custom(
            "`proof` is an object, not a bare string: usually {\"kind\":\"manual\",\"note\":\"...\"}; `answer` only if the item closes on an answer",
        )),
        other => ProofOf::deserialize(other).map_err(D::Error::custom),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemClose {
    pub item: ItemId,
    /// Of its `closes_on` kind: usually `{"kind": "manual", "note": "..."}`;
    /// `answer` only if it closes on an answer.
    #[serde(deserialize_with = "proof_object")]
    pub proof: ProofOf,
    /// The version the proof is for.
    #[serde(default)]
    pub version: Option<String>,
    /// The closing run's `claim.epoch`; an older one is refused.
    #[serde(default)]
    pub epoch: Option<u64>,
    /// Token, e.g. `approve`; `tags`: up to 16.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    // Up to 16 tokens, as `result` (said there: it keeps `item_close`
    // inside a Hive's lazy opening, beside `board_post`).
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "null_as_default")]
    pub tags: Vec<String>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemNote {
    pub item: ItemId,
    pub note: String,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemMove {
    pub item: ItemId,
    /// The outcome to move it under.
    #[serde(default)]
    pub outcome: Option<OutcomeId>,
    /// The project to move it to. With no outcome it is unfiled there.
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub rank: Option<Rank>,
}

// ------------------------------------------------------------- playbook, hold

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlaybookCreate {
    #[serde(default)]
    pub id: Option<PlaybookId>,
    pub scope: Scope,
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub guidance: String,
    pub steps: Vec<PlaybookStep>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlaybookUpdate {
    pub playbook: PlaybookId,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub guidance: Option<String>,
    #[serde(default)]
    pub steps: Option<Vec<PlaybookStep>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnPlaybook {
    pub playbook: PlaybookId,
}

/// A copy of a playbook in another project of the workspace: a copy, not
/// a link.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlaybookCopy {
    #[serde(default)]
    pub id: Option<PlaybookId>,
    pub playbook: PlaybookId,
    pub to_project: ProjectId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlaybookFile {
    pub playbook: PlaybookId,
    /// The outcome its items are filed under.
    pub outcome: OutcomeId,
    /// What this piece of work is, put before each step's title.
    #[serde(default, deserialize_with = "null_as_default")]
    pub title: String,
    /// File another round of the same playbook's steps under an outcome
    /// started from it already.
    #[serde(default, skip_serializing_if = "std::ops::Not::not", deserialize_with = "null_as_default")]
    pub repeat: bool,
}

/// An outcome handed to another Hive thread of its project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OutcomeHandOver {
    pub outcome: OutcomeId,
    /// The next keeper's thread id.
    pub to: ThreadId,
    pub why: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HoldSet {
    #[serde(default)]
    pub id: Option<HoldId>,
    pub reason: String,
    pub releases: Releases,
    /// The items it parks.
    pub items: Vec<ItemId>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnHold {
    pub hold: HoldId,
}

// -------------------------------------------------------------------- thing

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThingUpsert {
    #[serde(default)]
    pub id: Option<ThingId>,
    /// The key. It is normalized; a thing with the same key is updated.
    pub key: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub kind: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub source: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    /// For a member: the project whose compartment's row this is. Left out:
    /// the open one. A thread or routine uses its own.
    #[serde(default)]
    pub project: Option<ProjectId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThingLink {
    pub item: ItemId,
    pub thing: ThingId,
    #[serde(default, deserialize_with = "null_as_default")]
    pub relation: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThingUnlink {
    pub item: ItemId,
    pub thing: ThingId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CheckReport {
    pub name: String,
    pub passed: bool,
    /// The version the check was made for. Left out, it is the version the
    /// thing is at once this report is in.
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThingReport {
    pub thing: ThingId,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    /// The name of an event that happened to the thing. Never `ask.answered`,
    /// `job.ended` or `item.closed`, alone or with an id: the hub fires them.
    #[serde(default)]
    pub event: Option<String>,
    /// The result of a named check on the thing, at the version reported.
    #[serde(default)]
    pub check: Option<CheckReport>,
}

// ---------------------------------------------------------- ask and notice

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskRaise {
    #[serde(default)]
    pub id: Option<AskId>,
    #[serde(default)]
    pub item: Option<ItemId>,
    // Left out, the calling thread (said by no description: AB-3A's
    // parts and pointer words in the tool's own take its bytes).
    #[serde(default)]
    pub thread: Option<ThreadId>,
    /// Only if that member alone decides; else Hive, if any.
    ///
    /// Set, the ask goes straight to that member's
    /// Inbox, even from a thread under a Hive thread, and only that
    /// member answers it; when `to` is the only reason it is the member's,
    /// Hive is not told of it (one that is also a draft, a spend, an ask for
    /// a gate the member decides or a reader's leave to act still reaches
    /// the member raised by Hive, which is told). Name one when only that
    /// person can decide and Hive could not answer for them. Left out, a
    /// thread under Hive asks Hive, which answers it or asks the member
    /// itself; a draft, a spend or an ask for a gate the member decides
    /// still reaches the member, raised by Hive. Any member may answer an
    /// ask that reaches the member with no one named.
    #[serde(default)]
    pub to: Option<MemberId>,
    pub title: String,
    #[serde(default, deserialize_with = "null_as_default")]
    #[schemars(schema_with = "crate::ask::attachments_tool_schema")]
    pub attachments: Vec<Attachment>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub blocking: bool,
    // Its gate. An active standing approval for it may answer the ask at
    // once: it comes back `withdrawn`, naming the rule, which is a yes to
    // go ahead on that rule's terms. No doc comment: `ask_raise` is held to
    // 4 KiB as sent, so `reply_formats`' `ask_parts` says it.
    #[serde(default)]
    pub gate: Option<String>,
    // Its gates, for an ask that covers several of its item's at once
    // (`gate`, if named too, is one of them). No doc comment, as above.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub gates: Vec<String>,
    // Said flat and small (`ask::parts_tool_schema`): each kind's whole
    // schema is `reply_formats`' `ask_parts`. A part nested as an ask's row
    // reads it (`{"id", "spec": {"kind", ...}}`) is taken too (B114), but
    // the schema offers the flat shape only.
    #[schemars(schema_with = "crate::ask::parts_tool_schema")]
    pub parts: Vec<NewPart>,
    /// None acts until all required are answered.
    #[serde(default, deserialize_with = "null_as_default")]
    pub together: bool,
    /// For a large ask: why it is asked and what was measured, the plan an
    /// approval sets going, and what was not measured yet.
    #[serde(default, flatten)]
    pub brief: crate::ask::Brief,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(schema_with = "crate::ask::blocks_tool_schema")]
    pub blocks: Vec<crate::blocks::ReviewBlock>,
    // Pinned on it as it is raised, in the same step (`deliverable.pin`
    // changes them later): none of it is kept when one may not be pinned.
    // No doc comment: it would be sent in place of its tool's own words.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(schema_with = "crate::ask::ask_deliverables_tool_schema")]
    pub deliverables: Vec<crate::deliverable::DeliverableRefBlock>,
    /// The files it names by a path where its thread runs, as the hub kept
    /// them with it ([`KeptAskMedia`]): filled by the hub, never by its
    /// caller (whatever a caller sends is dropped), and named as kept when
    /// the record takes it ([`AskRaise::with_kept_media`]).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub kept_media: Vec<KeptAskMedia>,
    /// The project an ask on no thread and no item is raised in: the hub's
    /// alone (a project View's gated write, `view_contract.prepare`), never
    /// a caller's (whatever one sends there is dropped on the way in, and
    /// the record refuses it from anyone but the hub). Kept there
    /// (`derive::ask_place`), the ask is that project's: in its Inbox, and
    /// never shown outside its walls (a sealed compartment's above all).
    /// Unlike `kept_media` it is the hub's same intent each try, so a
    /// command told again keeps it ([`Command::as_sent`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub project: Option<ProjectId>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

impl AskRaise {
    /// Every gate it names, each once: `gate` first, then `gates` in order.
    pub fn all_gates(&self) -> Vec<&str> {
        crate::ask::each_gate(self.gate.as_deref(), &self.gates)
    }

    /// Whether it names a gate at all, in `gate` or in `gates`.
    pub fn has_gate(&self) -> bool {
        self.gate.is_some() || !self.gates.is_empty()
    }
}

/// A file an ask names by a path where its thread runs, or a wiki's picture
/// it names (`pill-wiki-asset://`), as the hub kept it with the ask when it
/// was raised or updated: so the ask still shows it once it is gone from
/// there. The command keeps what its caller sent (a command told again is
/// the same command, [`Command::as_sent`]); the record names it by the
/// attachment it is kept as.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeptAskMedia {
    /// The path, or the wiki picture's link, as the ask names it, trimmed.
    pub path: String,
    /// Named as a small page's (`html_view`) `path`, read as text; else a
    /// piece of media or a file the ask brings.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub page: bool,
    pub attachment: AttachmentId,
    /// Its file's name.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Its type, as its bytes say.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub mime: String,
}

/// Every place an ask names a piece of media, a small page or a file it
/// brings: its own blocks, each part's and each option's of a choice, and a
/// comparison's items within any of them.
pub struct AskFilesMut<'a> {
    pub media: Vec<&'a mut crate::blocks::ReviewMedia>,
    pub pages: Vec<&'a mut crate::blocks::ReviewHtml>,
    pub attachments: Vec<&'a mut Attachment>,
}

/// What an ask names of what the hub keeps, as it names each (trimmed),
/// each once, in order ([`AskFilesMut::kept_refs`]): for the hub to check
/// that it keeps them, and that whoever sends the ask may show them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AskKeptRefs {
    /// `sha256:` pictures (`picture.upload`).
    pub pictures: Vec<String>,
    /// Kept files: `pill-att://`, or the bare `att_…` a picture or a file
    /// the ask brings may name one by ([`bare_kept_file`]).
    pub attachments: Vec<String>,
    /// Wikis' pictures, `pill-wiki-asset://was_…`.
    pub wiki_assets: Vec<String>,
}

impl AskKeptRefs {
    pub fn is_empty(&self) -> bool {
        self.pictures.is_empty() && self.attachments.is_empty() && self.wiki_assets.is_empty()
    }

    fn add(&mut self, at: &str) {
        let at = at.trim();
        let starts = |scheme: &str| at.get(..scheme.len()).is_some_and(|head| head.eq_ignore_ascii_case(scheme));
        let named = if starts("sha256:") {
            &mut self.pictures
        } else if starts("pill-att:") {
            &mut self.attachments
        } else if crate::wiki::wiki_asset_of_uri(at).is_some() {
            &mut self.wiki_assets
        } else {
            return;
        };
        if !named.iter().any(|known| known == at) {
            named.push(at.to_owned());
        }
    }

    /// As [`AskKeptRefs::add`], for a picture or a file the ask brings,
    /// which may name a kept file by its id alone.
    fn add_brought(&mut self, at: &str) {
        if !bare_kept_file(at) {
            return self.add(at);
        }
        let at = at.trim();
        if !self.attachments.iter().any(|known| known == at) {
            self.attachments.push(at.to_owned());
        }
    }
}

impl<'a> AskFilesMut<'a> {
    /// `parts`: each part's blocks, and its kind (a choice's options hold
    /// blocks too).
    fn of(blocks: impl IntoIterator<Item = &'a mut crate::blocks::ReviewBlock>, parts: impl IntoIterator<Item = (&'a mut Vec<crate::blocks::ReviewBlock>, &'a mut crate::ask::PartSpec)>, attachments: impl IntoIterator<Item = &'a mut Attachment>) -> AskFilesMut<'a> {
        let mut found = AskFilesMut { media: Vec::new(), pages: Vec::new(), attachments: attachments.into_iter().collect() };
        let mut all: Vec<&'a mut crate::blocks::ReviewBlock> = blocks.into_iter().collect();
        for (blocks, spec) in parts {
            all.extend(blocks.iter_mut());
            if let crate::ask::PartSpec::Choice { options, .. } = spec {
                for option in options {
                    all.extend(option.blocks.iter_mut());
                }
            }
        }
        for block in all {
            found.block(block);
        }
        found
    }

    fn block(&mut self, block: &'a mut crate::blocks::ReviewBlock) {
        use crate::blocks::ReviewBlock;
        match block {
            ReviewBlock::Media(media) => self.media.push(media),
            ReviewBlock::Gallery(gallery) => self.media.extend(gallery.items.iter_mut()),
            ReviewBlock::HtmlView(page) => self.pages.push(page),
            ReviewBlock::Compare(compare) => {
                for item in &mut compare.items {
                    self.block(&mut item.block);
                }
            }
            _ => {}
        }
    }

    /// Each place a path where its thread runs is named, as a [`KeptAskMedia`]
    /// would name it (`path`, `page`), with the type the ask said of it
    /// there (a block's `mime`, a file's `media_type`).
    pub fn named(&self) -> Vec<(String, bool, Option<String>)> {
        let mut named = Vec::new();
        let said = |s: &str| Some(s.trim()).filter(|s| !s.is_empty()).map(str::to_owned);
        for media in &self.media {
            if names_thread_file(&media.src) {
                named.push((media.src.trim().to_owned(), false, said(&media.mime)));
            }
        }
        for page in &self.pages {
            // Its `html` given too: the ask's own checks refuse it.
            if page.html.trim().is_empty() && names_thread_file(&page.path) {
                named.push((page.path.trim().to_owned(), true, None));
            }
        }
        for attachment in &self.attachments {
            match &**attachment {
                Attachment::Picture { at } if brings_thread_file(at) => named.push((at.trim().to_owned(), false, None)),
                Attachment::File { at, media_type, .. } if brings_thread_file(at) => named.push((at.trim().to_owned(), false, media_type.as_deref().and_then(said))),
                _ => {}
            }
        }
        named
    }

    /// What it names of what the hub keeps already, wherever an ask names a
    /// file ([`AskKeptRefs`]).
    pub fn kept_refs(&self) -> AskKeptRefs {
        let mut refs = AskKeptRefs::default();
        self.media.iter().for_each(|media| refs.add(&media.src));
        self.pages.iter().for_each(|page| refs.add(&page.path));
        for attachment in &self.attachments {
            if let Attachment::Picture { at } | Attachment::File { at, .. } = &**attachment {
                refs.add_brought(at);
            }
        }
        refs
    }

    /// Each path or wiki picture that was kept ([`KeptAskMedia`]), named as
    /// the attachment it is kept as. A piece of media: its kind told while its name still says
    /// it, its type filled from its bytes where it said none, and, with no
    /// title and no caption, its file's name as its title (so two untitled
    /// screenshots are never called the same). A picture it brings becomes
    /// the file it is, named and typed. A file it brings: its type and name
    /// where it said none. A small page: its `path`. Nothing else changes.
    pub fn name_kept(self, kept: &[KeptAskMedia]) {
        if kept.is_empty() {
            return;
        }
        let find = |at: &str, page: bool| kept.iter().find(|k| k.page == page && k.path == at.trim());
        let at_of = |k: &KeptAskMedia| format!("pill-att://{}", k.attachment);
        let line = |name: &str| name.chars().filter(|c| !c.is_control()).take(crate::ask::BRIEF_LINE_MOST).collect::<String>();
        for media in self.media {
            if !kept_anew(&media.src) {
                continue;
            }
            let Some(k) = find(&media.src, false) else { continue };
            let kind = media.kind_of().or_else(|| crate::blocks::media_kind_of_type(&k.mime));
            media.media_kind = media.media_kind.or(kind);
            if media.mime.trim().is_empty() {
                media.mime = k.mime.clone();
            }
            if media.title.trim().is_empty() && media.caption.trim().is_empty() && !k.name.trim().is_empty() {
                media.title = line(&k.name);
            }
            media.src = at_of(k);
        }
        for page in self.pages {
            if !page.html.trim().is_empty() || !names_thread_file(&page.path) {
                continue;
            }
            if let Some(k) = find(&page.path, true) {
                page.path = at_of(k);
            }
        }
        let typed = |mime: &str| Some(mime.to_owned()).filter(|m| !m.is_empty() && m.len() <= crate::ask::MEDIA_TYPE_MOST);
        for attachment in self.attachments {
            // A picture it brings: the file it is kept as, by its name.
            let picture = match &*attachment {
                Attachment::Picture { at } if brought_anew(at) => find(at, false),
                _ => None,
            };
            if let Some(k) = picture {
                *attachment = Attachment::File { at: at_of(k), title: line(&k.name), note: String::new(), media_type: typed(&k.mime) };
                continue;
            }
            match attachment {
                Attachment::File { at, title, media_type, .. } if brought_anew(at) => {
                    let Some(k) = find(at, false) else { continue };
                    if media_type.is_none() {
                        *media_type = typed(&k.mime);
                    }
                    if title.trim().is_empty() {
                        *title = line(&k.name);
                    }
                    *at = at_of(k);
                }
                _ => {}
            }
        }
    }
}

/// Whether what an ask's `src` or `at` names is kept anew with the ask, as
/// an attachment of its own: a file where its thread runs, or a wiki's
/// picture (which its wiki may let go of, and no ask reads by its link).
fn kept_anew(at: &str) -> bool {
    names_thread_file(at) || crate::wiki::wiki_asset_of_uri(at).is_some()
}

/// Whether the `at` of a picture or a file an ask brings is a kept file's
/// id alone (`att_…`, exactly as the hub writes it): the app shows it as
/// the kept file it is (`imageRef`), so it is checked as one, never read
/// as a path. A block's `src` or `path` written so is a path, to the app
/// too.
fn bare_kept_file(at: &str) -> bool {
    let at = at.trim();
    AttachmentId::parse(at).is_ok_and(|id| id.as_str() == at)
}

/// [`names_thread_file`], for a picture or a file an ask brings.
fn brings_thread_file(at: &str) -> bool {
    !bare_kept_file(at) && names_thread_file(at)
}

/// [`kept_anew`], for a picture or a file an ask brings.
fn brought_anew(at: &str) -> bool {
    !bare_kept_file(at) && kept_anew(at)
}

/// Whether an ask's `src` or `at` names a file where its thread runs: not a
/// picture or a file the hub keeps (`sha256:`, `pill-att://`, a wiki's
/// `pill-wiki-asset://was_…` or its bare `was_…`), and no web
/// address or other `scheme:` (`file://` included: shown as a card that
/// opens it where it is, never kept), which the ask's own checks refuse.
pub fn names_thread_file(at: &str) -> bool {
    let at = at.trim();
    if at.is_empty() || at.starts_with("sha256:") || at.starts_with("pill-att://") || at.starts_with("//") || crate::wiki::wiki_asset_of_uri(at).is_some() {
        return false;
    }
    !matches!(at.split_once(':'), Some((head, _)) if head.len() > 1 && head.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-')))
}

impl AskRaise {
    /// Every place it names a file ([`AskFilesMut`]).
    pub fn files_mut(&mut self) -> AskFilesMut<'_> {
        AskFilesMut::of(self.blocks.iter_mut(), self.parts.iter_mut().map(|part| (&mut part.blocks, &mut part.spec)), self.attachments.iter_mut())
    }

    /// As the record takes it: each path the hub kept named as the
    /// attachment it is kept as ([`AskFilesMut::name_kept`]).
    pub fn with_kept_media(&self) -> std::borrow::Cow<'_, AskRaise> {
        if self.kept_media.is_empty() {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut named = self.clone();
        let kept = std::mem::take(&mut named.kept_media);
        named.files_mut().name_kept(&kept);
        std::borrow::Cow::Owned(named)
    }
}

impl crate::ask::Ask {
    /// Every place it shows a file, as the record holds it
    /// ([`AskFilesMut`]): never its words (a title, a reason, a quote, a
    /// link), whatever they name.
    pub fn files_mut(&mut self) -> AskFilesMut<'_> {
        AskFilesMut::of(self.blocks.iter_mut(), self.parts.iter_mut().map(|part| (&mut part.blocks, &mut part.spec)), self.attachments.iter_mut())
    }
}

impl AskUpdate {
    /// Every place it names a file ([`AskFilesMut`]): its blocks, and the
    /// parts it adds or rewrites.
    pub fn files_mut(&mut self) -> AskFilesMut<'_> {
        AskFilesMut::of(self.blocks.iter_mut().flatten(), self.add_parts.iter_mut().chain(self.replace_parts.iter_mut()).map(|part| (&mut part.blocks, &mut part.spec)), std::iter::empty())
    }

    /// As the record takes it, as [`AskRaise::with_kept_media`].
    pub fn with_kept_media(&self) -> std::borrow::Cow<'_, AskUpdate> {
        if self.kept_media.is_empty() {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut named = self.clone();
        let kept = std::mem::take(&mut named.kept_media);
        named.files_mut().name_kept(&kept);
        std::borrow::Cow::Owned(named)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskAnswer {
    pub ask: AskId,
    /// The part's id within the ask.
    pub part: String,
    pub value: AnswerValue,
    /// Words given with the answer, kept on it: why that option, what to
    /// keep to. Not for a private value.
    #[serde(default, deserialize_with = "null_as_default")]
    pub note: String,
    /// Through which client or channel.
    #[serde(default, deserialize_with = "null_as_default")]
    pub through: String,
    /// The ask's revision as it was read: refused if the part was rewritten since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_rev: Option<Revision>,
    /// The hub's whole record of each file the asker is handed with this
    /// answer: those it uploads, and those parts of its asks answered
    /// before uploaded. Filled by the hub, never by its caller (whatever a
    /// caller sends is dropped); the ask keeps only what shows each file
    /// ([`crate::StoredFile`]), so this is how the asker gets where each is
    /// kept.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub kept_files: Vec<crate::assistant::AttachmentMeta>,
    /// Ids from `attachment.upload` attached to the note.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub note_files: Vec<AttachmentId>,
    /// What the hub kept of each of `note_files`, in their order: filled
    /// by the hub, never by its caller (whatever a caller sends is
    /// dropped). The hub's whole record of each rides in `kept_files`.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub note_stored: Vec<crate::ask::StoredFile>,
    /// Pill things the note points at.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Vec<crate::attach::RefSent>")]
    pub note_refs: Vec<crate::attach::Reference>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OneAnswer {
    pub ask: AskId,
    pub part: String,
    pub value: AnswerValue,
    #[serde(default, deserialize_with = "null_as_default")]
    pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_rev: Option<Revision>,
    /// Ids from `attachment.upload` attached to the note.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub note_files: Vec<AttachmentId>,
    /// What the hub kept of each of `note_files`, in their order: filled
    /// by the hub, never by its caller (whatever a caller sends is
    /// dropped). The hub's whole record of each rides in `kept_files`.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub note_stored: Vec<crate::ask::StoredFile>,
    /// Pill things the note points at.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Vec<crate::attach::RefSent>")]
    pub note_refs: Vec<crate::attach::Reference>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskAnswerMany {
    pub answers: Vec<OneAnswer>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub through: String,
    /// The hub's whole record of each file the asker is handed with this
    /// answer: those it uploads, and those parts of its asks answered
    /// before uploaded. Filled by the hub, never by its caller (whatever a
    /// caller sends is dropped); the ask keeps only what shows each file
    /// ([`crate::StoredFile`]), so this is how the asker gets where each is
    /// kept.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub kept_files: Vec<crate::assistant::AttachmentMeta>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskTakeBack {
    pub ask: AskId,
    pub part: String,
}

/// An open ask changed by its asker while it waits: its title, brief or
/// blocks, and parts added, rewritten or taken out, none of them answered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskUpdate {
    pub ask: AskId,
    /// What changed and why, in plain words, for the person answering.
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "update_brief_schema")]
    pub brief: Option<crate::ask::Brief>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocks: Option<Vec<crate::blocks::ReviewBlock>>,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(schema_with = "update_parts_schema")]
    pub add_parts: Vec<NewPart>,
    /// Each names the unanswered part it replaces by `id`.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(schema_with = "update_parts_schema")]
    pub replace_parts: Vec<NewPart>,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub remove_parts: Vec<String>,
    /// The files its blocks and parts name by a path where its thread runs,
    /// as the hub kept them: as [`AskRaise::kept_media`].
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub kept_media: Vec<KeptAskMedia>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

// `ask_update` takes parts and a brief exactly as `ask_raise` does: its
// schema names them rather than repeating that tool's whole part schema.
fn update_parts_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": "array", "items": { "type": "object", "description": "A part as ask_raise takes one." } })
}

fn update_brief_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": "object", "description": "The whole new brief, as an object: context (a thread's, read cold), figures, plan, not_measured." })
}

/// The one message a merged `To send` ask is sent as.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskCombine {
    pub ask: AskId,
    /// Empty: each draft's own text again.
    pub text: String,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

/// A part in the member's own words, before it is answered: a draft's
/// messages (the yes then sends exactly these, as one message or several in
/// order), or what a proposal would make (`patch`), the yes then making
/// exactly that.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskEdit {
    pub ask: AskId,
    /// The part's id within the ask.
    pub part: String,
    /// A draft's messages, in order: one for a single message. Never with
    /// `patch`.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<String>,
    /// What changes, by kind of part: a draft's messages, or a proposal's
    /// fields. Never with `messages`. A proposal's is the member's alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<AskEditPatch>,
    /// The ask's revision as read: refused if the part was rewritten since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_rev: Option<Revision>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

/// What `ask.edit` changes in a part: typed and allow-listed, so no command
/// is ever written through it, only fields a person reads in Inbox.
// Read once per call and never kept as a row: boxing its larger variants
// would only change how it is built, never what is sent.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AskEditPatch {
    /// A draft's messages, as `messages` says them.
    Draft {
        messages: Vec<String>,
    },
    /// A `change` part's proposal: its plain words after (`after`, for a
    /// rule's change raised with `ask.raise`), or its fields (`proposal`).
    Change {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        proposal: Option<ProposalPatch>,
    },
    /// An outward draft's recipients, subject and body, each given whole
    /// (left out, it stays), and attachments taken out by their place in
    /// its list (from 0): never one added, nor any id named.
    OutwardDraft {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cc: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subject: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        remove_attachments: Option<Vec<usize>>,
    },
}

/// The fields of a proposal a member may change before saying yes. Each
/// left out stays as proposed. Never an id, a scope, what a role picks up
/// or may use, nor a routine's programs.
// Read once per call and never kept as a row: boxing its larger variants
// would only change how it is built, never what is sent.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProposalPatch {
    /// A rule's words: a rule's change, `rule.add` or `rule.edit`.
    Rule { text: String },
    /// A proposed outcome's title and first statement.
    Outcome {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        statement: Option<String>,
    },
    /// A new role (`role.create`) or a role's change (`role.update`).
    Role {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<RoleModel>,
        /// No model: the role's job is off until one is set.
        #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
        clear_model: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at_once: Option<u32>,
        /// No limit on how many run at once.
        #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
        clear_at_once: bool,
        /// When to use it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    /// A proposed routine's words and model: never its programs.
    Routine {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// What its run is told to do.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<RoleModel>,
        #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
        clear_model: bool,
    },
    /// A new project (`project.create`): its name, icon and team's models.
    ProjectCreate {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Set, `null` to clear, or left out.
        #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::routine_script::set_or_clear")]
        icon: Option<Option<Icon>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hive: Option<RoleModel>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workhorse: Option<RoleModel>,
    },
    /// A whole project's setup (`project.propose`).
    ProjectSetup(ProjectSetupPatch),
}

/// A proposed project's setup as the member edits it: each field given is
/// the new value whole, each left out stays as proposed. What the agent
/// hands its setup discussion (`metadata`) is the agent's, never edited.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetupPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Set, `null` to clear, or left out.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::routine_script::set_or_clear")]
    pub icon: Option<Option<Icon>>,
    /// Set, `null` for the workspace's default, or left out.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::routine_script::set_or_clear")]
    pub hive: Option<Option<ProposedRoleModel>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::routine_script::set_or_clear")]
    pub workhorse: Option<Option<ProposedRoleModel>>,
}

impl ProjectSetupPatch {
    /// The setup with this patch on it: each field given replaces it.
    pub fn applied_to(&self, setup: &ProjectSetup) -> ProjectSetup {
        let mut next = setup.clone();
        if let Some(name) = &self.name {
            next.name = name.clone();
        }
        if let Some(icon) = &self.icon {
            next.icon = icon.clone();
        }
        if let Some(hive) = &self.hive {
            next.hive = hive.clone();
        }
        if let Some(workhorse) = &self.workhorse {
            next.workhorse = workhorse.clone();
        }
        next
    }
}

/// Takes merged drafts back out of an ask, each into its own ask. The first
/// draft, the one the ask was raised with, always stays, and so does one
/// whose thread was removed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskSplit {
    pub ask: AskId,
    /// The part to take out: never the first, nor one whose thread was
    /// removed. Left out, every other part.
    #[serde(default)]
    pub part: Option<String>,
}

/// An open ask raised to Hive (`for_hive`) passed on to the member's
/// Inbox by a Hive thread of its project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskEscalate {
    pub ask: AskId,
    /// The member it is for, who alone answers it. Left out: as raised.
    #[serde(default)]
    pub to: Option<MemberId>,
    /// Why, for the member.
    #[serde(default, deserialize_with = "null_as_default")]
    pub note: String,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

/// Withdraws an open ask: by the thread that raised it, a thread that started that thread, the Hive of that thread's project, the owner's assistant thread, or a member.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskWithdraw {
    pub ask: AskId,
    /// Why, for whoever reads it.
    #[serde(default, deserialize_with = "null_as_default")]
    pub note: String,
    /// The hub's whole record of each file attached to the note, handed to
    /// the threads that asked. Filled by the hub, never by its caller
    /// (whatever a caller sends is dropped); the ask keeps only what shows
    /// each file ([`crate::StoredFile`]).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub kept_files: Vec<crate::assistant::AttachmentMeta>,
    /// Ids from `attachment.upload` attached to the note.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub note_files: Vec<AttachmentId>,
    /// What the hub kept of each of `note_files`, in their order: filled
    /// by the hub, never by its caller (whatever a caller sends is
    /// dropped). The hub's whole record of each rides in `kept_files`.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub note_stored: Vec<crate::ask::StoredFile>,
    /// Pill things the note points at.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Vec<crate::attach::RefSent>")]
    pub note_refs: Vec<crate::attach::Reference>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

/// The most notices one `notice.post` withdraws as superseded.
pub const NOTICE_SUPERSEDES_MOST: usize = 32;

/// The most web links one notice carries (`NoticePost::links`).
pub const NOTICE_LINKS_MOST: usize = 12;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoticePost {
    #[serde(default)]
    pub id: Option<NoticeId>,
    pub text: String,
    /// A repeat with the same key is dropped.
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub thread: Option<ThreadId>,
    /// Active notices this one replaces or makes stale (at most 32; yours, your helpers' or your threads'): withdrawn with it, so only the latest stays in the Inbox.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub supersedes: Vec<NoticeId>,
    /// Web pages it points at (at most 12; `https://` or `http://`), drawn as links under its text.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<crate::blocks::ReviewLink>,
    // Pinned on it as it is posted, in the same step (`deliverable.pin`
    // changes them later): nothing is posted, and nothing superseded, when
    // one may not be pinned. No doc comment, as `AskRaise::deliverables`.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(schema_with = "crate::ask::deliverables_tool_schema")]
    pub deliverables: Vec<crate::deliverable::DeliverableRefBlock>,
}

/// A notice dismissed: marked past, as an aged one is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoticeDismiss {
    pub notice: NoticeId,
}

/// Withdraws a notice gone stale: by the thread that posted it, a thread
/// that started that thread, the Hive of that thread's project, the
/// owner's assistant thread, or a member; never by another thread when the
/// member or the hub posted it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoticeWithdraw {
    pub notice: NoticeId,
    #[serde(default, deserialize_with = "null_as_default")]
    pub note: String,
}

// --------------------------------------------------------------------- rule

fn plain_rule() -> RuleKind {
    RuleKind::Way
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RuleAdd {
    #[serde(default)]
    pub id: Option<RuleId>,
    /// The workspace or a project.
    pub scope: Scope,
    /// One role within the scope, if the rule holds for that role only.
    #[serde(default)]
    pub role: Option<RoleId>,
    pub text: String,
    /// The member's exact words and where said (their message or the ask they accepted). Needed
    /// for a standing approval; a thread's own way of working leaves it out.
    ///
    /// The member, their exact words, and where they were said. From an
    /// agent quoting the member it must name the member's message or the
    /// ask they accepted. A thread writing down a way of working it learned
    /// (`kind: way`) may leave it out: the rule is then its own, attributed
    /// to it (`origin.thread`). A standing approval always needs it.
    #[serde(default)]
    pub origin: Option<Origin>,
    /// How to work, or a standing approval with its gate and limits.
    #[serde(default = "plain_rule", deserialize_with = "null_as_plain_rule")]
    pub kind: RuleKind,
    #[serde(default, deserialize_with = "null_as_default")]
    pub private: bool,
    /// The open asks this rule answers.
    #[serde(default, deserialize_with = "null_as_default")]
    pub answers: Vec<AskId>,
    /// Older rules in the same scope that this one contradicts. They are
    /// removed, and each says what took its place.
    #[serde(default, deserialize_with = "null_as_default")]
    pub replaces: Vec<RuleId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RuleEdit {
    pub rule: RuleId,
    #[serde(default)]
    pub text: Option<String>,
    /// The member's words for the new text and where said. Left out by a thread changing a way
    /// of working a thread wrote; one a member said needs them.
    ///
    /// The member's words for the new text, and where they were said. A
    /// thread changing a way of working that a thread wrote down leaves it
    /// out (the change is then its own); one a member said needs them.
    #[serde(default)]
    pub origin: Option<Origin>,
    /// For a standing approval: its gate and limits.
    #[serde(default)]
    pub standing: Option<Standing>,
    #[serde(default)]
    pub private: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnRule {
    pub rule: RuleId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RuleMark {
    pub rule: RuleId,
    /// Which use, by its number in the rule's log.
    #[serde(rename = "use")]
    pub seq: u32,
    #[serde(default = "on", deserialize_with = "null_as_on")]
    pub wrong: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RuleUsed {
    pub rule: RuleId,
    /// The thread whose action went ahead on the rule. The rule must hold
    /// for it: in its project, and for its role.
    #[serde(default)]
    pub thread: Option<ThreadId>,
    #[serde(default)]
    pub item: Option<ItemId>,
    /// The thing acted on.
    #[serde(default)]
    pub thing: Option<ThingId>,
    /// Needed when a standing approval is used inside its minimum gap.
    #[serde(default)]
    pub reason: Option<String>,
}

// --------------------------------------------------------------------- role

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RoleCreate {
    #[serde(default)]
    pub id: Option<RoleId>,
    /// The workspace or a project.
    pub scope: Scope,
    pub name: String,
    /// The model its threads run on. A member's alone to set.
    #[serde(default)]
    pub model: Option<String>,
    /// The harness its threads run in. Needed where more than one
    /// harness has a name for the model. A member's alone to set.
    #[serde(default)]
    pub harness: Option<String>,
    // OpenCode or Pi's source: `account`, `pill_router` or `api:<provider>` (kept out of the schema: tool budgets).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    /// The speed (service tier) its threads ask on its model, one it offers.
    ///
    /// The role owns its model's speed: left out, its threads on that model
    /// run at `standard` (never the default's or the Assistant's). With no
    /// model of its own it owns none. Refused where the harness named cannot
    /// send it ([`crate::api::harness_takes_speed`]). A member's alone to set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
    /// Models in order, each with its harness and effort, used when the
    /// model refuses or is not up.
    #[serde(default, deserialize_with = "null_as_default")]
    pub fallbacks: Vec<Fallback>,
    /// Which items it may claim: the outcomes it works in and what an
    /// item must close on. A member's alone to set.
    #[serde(default, deserialize_with = "null_as_default")]
    pub picks_up: PicksUp,
    #[serde(default, deserialize_with = "null_as_default")]
    pub may_decide: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub may_use: MayUse,
    #[serde(default, deserialize_with = "null_as_default")]
    pub drafts_outward: bool,
    /// Its threads only read: they share the folder they work in. Left
    /// out, they edit, and each gets a git worktree of its own. A member's
    /// alone to set.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub reads_only: bool,
    /// False: Hive places its items, not the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_dispatch: Option<bool>,
    /// How much its harness must ask before it acts. A member's alone to
    /// set. Left out, the workspace's (System, Approvals).
    #[serde(default)]
    pub asks_first: Option<AsksFirst>,
    /// How many threads in this role run at once. A member's alone to set.
    /// Left out, there is no limit.
    #[serde(default)]
    pub at_once: Option<u32>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub compact: Compact,
    /// A member's alone: `200k` caps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<ContextWindow>,
    /// Tokens over which a thread idle 5+ min compacts first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_compact_cold_over: Option<u64>,
    /// Tokens at which a quiet idle thread's session rotates (30000+).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_rotate_over: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_cache_ttl: Option<crate::rows::PromptCacheTtl>,
    /// When to use it: when other agents should hand work to this role
    /// (not what it does). Also taken as `when_to_use`.
    #[serde(default, deserialize_with = "null_as_default", alias = "when_to_use")]
    pub text: String,
    /// Stuck if silent for, in minutes, for this role's threads in place
    /// of the project's. Left out, the project's.
    #[serde(default)]
    pub stuck_if_silent: Option<u32>,
    /// Where its threads run, in place of the project's; a member's alone
    /// to set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<crate::targets::ExecTarget>,
}

/// A field of a role that `role.update` can empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoleField {
    /// With no model, a built-in role's job is off.
    Model,
    Harness,
    Source,
    Effort,
    Fallbacks,
    PicksUp,
    MayDecide,
    MayUse,
    /// With no `at_once` there is no limit.
    AtOnce,
    Text,
    /// With none, the project's.
    StuckIfSilent,
    /// With none, the workspace's.
    AsksFirst,
    /// With none, its threads run where the project's do, else where the
    /// workspace's new runs start.
    Target,
    ContextWindow,
    AutoCompactColdOver,
    AutoRotateOver,
    /// With none, the CLI's own choice.
    PromptCacheTtl,
}

/// What is given changes; `clear` names the fields to empty.
/// A role command's arguments with `when_to_use` folded into `text`, so
/// one that sends both (an older client and a newer field at once) reads
/// as one: `text` when it says something, else `when_to_use`. Any other
/// command is left as it is.
pub fn fold_role_text(name: &str, args: &mut serde_json::Value) {
    if !matches!(name, "role.create" | "role.update") {
        return;
    }
    let Some(map) = args.as_object_mut() else { return };
    let Some(when) = map.remove("when_to_use") else { return };
    let said = |value: Option<&serde_json::Value>| value.and_then(serde_json::Value::as_str).is_some_and(|text| !text.trim().is_empty());
    if !said(map.get("text")) && !when.is_null() {
        map.insert("text".into(), when);
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RoleUpdate {
    pub role: RoleId,
    #[serde(default)]
    pub name: Option<String>,
    /// A member's alone to set: propose a connected frontier one.
    #[serde(default)]
    pub model: Option<String>,
    /// A member's alone to set.
    #[serde(default)]
    pub harness: Option<String>,
    // OpenCode or Pi's source: `account`, `pill_router` or `api:<provider>` (kept out of the schema: tool budgets).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// A member's alone to set.
    #[serde(default)]
    pub effort: Option<String>,
    /// The speed (service tier) its threads ask on its model; empty clears it.
    ///
    /// A member's alone to set, one its model offers and its harness can send
    /// ([`crate::api::harness_takes_speed`]); cleared, its threads on that
    /// model run at `standard`. With no speed named in the same change, a new
    /// or emptied model clears it, and so does a harness that cannot send it.
    /// The speed it had, said again on the same model and harness, never
    /// refuses the change: it is cleared where that harness cannot send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
    /// A member's alone to set.
    #[serde(default)]
    pub fallbacks: Option<Vec<Fallback>>,
    #[serde(default)]
    pub picks_up: Option<PicksUp>,
    #[serde(default)]
    pub may_decide: Option<Vec<String>>,
    #[serde(default)]
    pub may_use: Option<MayUse>,
    #[serde(default)]
    pub drafts_outward: Option<bool>,
    /// A member's alone to set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reads_only: Option<bool>,
    /// False: Hive places its items. True asks the member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_dispatch: Option<bool>,
    /// A member's alone to set.
    #[serde(default)]
    pub asks_first: Option<AsksFirst>,
    /// A member's alone to set.
    #[serde(default)]
    pub at_once: Option<u32>,
    #[serde(default)]
    pub compact: Option<Compact>,
    /// A member's alone to set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<ContextWindow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_compact_cold_over: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_rotate_over: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_cache_ttl: Option<crate::rows::PromptCacheTtl>,
    /// When to use it, for the other agents. Also taken as `when_to_use`.
    #[serde(default, alias = "when_to_use")]
    pub text: Option<String>,
    #[serde(default)]
    pub stuck_if_silent: Option<u32>,
    /// Where its threads run; a member's alone. Empty it with `clear`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<crate::targets::ExecTarget>,
    /// The fields to empty; all but text and stuck_if_silent are a
    /// member's alone.
    #[serde(default, deserialize_with = "null_as_default")]
    pub clear: Vec<RoleField>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnRole {
    pub role: RoleId,
}

// -------------------------------------------------------------------- model

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ModelAdd {
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub names: ModelNames,
    /// The efforts it offers.
    #[serde(default, deserialize_with = "null_as_default")]
    pub efforts: Vec<String>,
    /// The accounts that serve it, by name.
    #[serde(default, deserialize_with = "null_as_default")]
    pub accounts: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ModelUpdate {
    /// Its name here, as listed: not a harness's or a provider's for it.
    pub model: String,
    #[serde(default)]
    pub names: Option<ModelNames>,
    #[serde(default)]
    pub efforts: Option<Vec<String>>,
    #[serde(default)]
    pub accounts: Option<Vec<String>>,
}

/// What the hub found when it probed a model or looked at its accounts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ModelStateSet {
    pub model: String,
    #[serde(flatten)]
    pub state: ModelState,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnModel {
    pub model: String,
}

// ------------------------------------------------------ account and harness

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountAdd {
    pub name: String,
    /// The provider plugin it belongs to.
    #[serde(default, deserialize_with = "null_as_default")]
    pub provider: String,
    pub kind: AccountKind,
    /// Its plan, as the provider names it.
    #[serde(default, deserialize_with = "null_as_default")]
    pub plan: String,
    /// The request format its address speaks, by the format's name.
    pub format: String,
    /// Where it is reached: everything before the format's own paths.
    pub address: String,
    /// The name its credential is kept under in the hub's store, never the value. A key account
    /// names one; a sign-in account gets one when signed in.
    ///
    /// The name its credential is kept under in the hub's store. Never the
    /// value: a key is handed to the hub's store, not to the record. A key
    /// account names one; a sign-in account gets one when it is signed in.
    #[serde(default, deserialize_with = "null_as_default")]
    pub credential: String,
    /// How its key is put on a request. Left out, the way its format does.
    #[serde(default)]
    pub key_in: Option<KeyIn>,
    /// The models it serves: each model's name, and its name there (empty: what the model's
    /// names say its provider calls it, else its own name).
    ///
    /// The models it serves: each model's name, and its name there. A name
    /// left empty is what the model's names say its provider calls it, or
    /// else the model's own name.
    #[serde(default, deserialize_with = "null_as_default")]
    pub models: BTreeMap<String, String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub billed_by_use: bool,
    /// Which turns it serves: left out, any, through the hub. Every
    /// account goes through the hub; `own_turns` (held by a node) is
    /// refused.
    #[serde(default, deserialize_with = "null_as_default")]
    pub serves: Serves,
    /// The account's key, as the member pasted it in Settings. The hub takes
    /// it out before the command is applied, tries it and keeps it under
    /// `credential`: it is never written (not serialized), not in the schema
    /// (no tool sends it) and not shown by `Debug`.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub key: Option<crate::dictation::PastedKey>,
}

/// `harness.set_auth`: how one harness is signed in: its own sign-in (the
/// hub's account for Claude Code, Codex, Antigravity and Muse Code, or the
/// node's own for Muse Code before the hub holds one, or a harness a member
/// added), one API provider, or pill-router.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessSetAuth {
    /// The harness, by id (`claude-code`, `codex`, `opencode`).
    pub harness: String,
    pub mode: crate::api::AuthMode,
    /// The API provider, by its account's name: named for `api`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
}

/// `harness.set_sources`: OpenCode or Pi on several sources at once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessSetSources {
    /// `opencode` or `pi`.
    pub harness: String,
    /// Its own account (OpenCode alone).
    #[serde(default, deserialize_with = "null_as_default")]
    pub account: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub pill_router: bool,
    /// API providers by name, in the order turns try them.
    #[serde(default, deserialize_with = "null_as_default")]
    pub providers: Vec<String>,
}

/// `harness.set_model`: one model on or off for one harness alone, on one
/// of the sources it can run on. The source's own switch (an account's
/// catalog, pill-router's models) is shared by every harness on it and is
/// left as it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessSetModel {
    /// The harness, by id (`claude-code`, `opencode`, `pi`).
    pub harness: String,
    /// `account` (its own sign-in), `pill_router`, or `api:<provider>` (an
    /// API provider, by its account's name). Left out: the one it runs on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The model, by its name on that source (pill-router's canonical id).
    pub model: String,
    /// On or off for this harness; `null` clears its word on the model, so
    /// it goes by the source's own switch again.
    #[serde(default)]
    pub enabled: Option<bool>,
}

/// `harness.set_models`: several models on or off for one harness alone,
/// on one source, all or none.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessSetModels {
    /// The harness, by id.
    pub harness: String,
    /// As `harness.set_model`'s: left out, the one it runs on now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Each model, by its name on that source, on (`true`), off (`false`),
    /// or back to the source's own switch (`null`).
    pub models: BTreeMap<String, Option<bool>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnAccount {
    pub account: String,
}

/// What the hub learned about an account from a provider's answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountLearned {
    pub account: String,
    #[serde(flatten)]
    pub learned: Learned,
}

/// What an account's provider reported when the hub read its usage.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountRead {
    pub account: String,
    /// Its plan, as the provider names it. Left out, the plan stays.
    #[serde(default)]
    pub plan: Option<String>,
    /// Its limits. Left out, they stay as they were.
    #[serde(default)]
    pub windows: Option<Vec<Window>>,
    /// Its saved resets. Left out, they stay as they were. Whether each is
    /// to be spent at the best time is the member's choice and is kept.
    #[serde(default)]
    pub saved_resets: Option<Vec<SavedReset>>,
    /// A limit of its that had no known end is over.
    #[serde(default, deserialize_with = "null_as_default")]
    pub back: bool,
}

/// How a sign-in ended, once the provider had what was handed in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SignInResult {
    pub account: String,
    /// The name the new credential is kept under in the hub's store. Never
    /// the value.
    #[serde(default)]
    pub credential: Option<String>,
    /// Its plan, as the provider names it.
    #[serde(default)]
    pub plan: Option<String>,
    /// Why it failed. Left out, the account is signed in.
    #[serde(default)]
    pub failed: Option<String>,
}

/// A thread put on an account. With `from` set it is a move.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadBound {
    pub thread: ThreadId,
    pub account: String,
    #[serde(default)]
    pub from: Option<String>,
    /// Why, in a word or a line.
    #[serde(default, deserialize_with = "null_as_default")]
    pub why: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountSignIn {
    pub account: String,
    /// How to sign in. Left out, the provider's first choice.
    #[serde(default)]
    pub shape: Option<SignInShape>,
    /// The helper that will catch a local return and may then finish this
    /// sign-in. Left out, only a member finishes it.
    #[serde(default)]
    pub helper: Option<SignInHelper>,
    /// The loopback port (1024 or above) the caller listens on for the
    /// browser's return, where the provider takes any port.
    ///
    /// Taken only where the provider's client accepts any loopback port
    /// (RFC 8252); elsewhere the provider's own address stays. Where that
    /// address names this very port (Codex's 1455), the caller is taken to
    /// listen there, and no other machine is asked to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect_port: Option<u16>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountFinishSignIn {
    pub account: String,
    /// What the person pasted back.
    #[serde(default)]
    pub pasted: Option<String>,
    /// What a helper caught when the provider sent the browser back.
    #[serde(default)]
    pub caught: Option<String>,
    /// For a sign-in the hub holds: the token that renews what was pasted,
    /// where the provider gave one. Kept by the hub with it; in no row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    /// When what was pasted stops working, in ms since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<Millis>,
    /// Where the provider renews it (OAuth `token` endpoint).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_url: Option<String>,
    /// The OAuth client it was issued to, sent when it is renewed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
}

/// One saved reset, spent: named by its provider's id (`reset_id`), or by
/// the window it clears where it has none.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountSpendReset {
    pub account: String,
    /// The saved reset's id, as `accounts.list` gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_id: Option<String>,
    /// The window the saved reset clears, by name: for one with no id.
    #[serde(default, deserialize_with = "null_as_default")]
    pub clears: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountSpendWhenBest {
    pub account: String,
    /// The saved reset's id, as `accounts.list` gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_id: Option<String>,
    /// The window the saved reset clears, by name: for one with no id.
    #[serde(default, deserialize_with = "null_as_default")]
    pub clears: String,
    #[serde(default = "on", deserialize_with = "null_as_on")]
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountWarmUp {
    pub account: String,
    pub on: bool,
}

/// Changes an account's plan, address, format, the name its credential is
/// kept under, or the models it serves. Each left out stays as it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountUpdate {
    pub account: String,
    #[serde(default)]
    pub plan: Option<String>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub address: Option<String>,
    /// The name its credential is kept under on the hub. Never the value.
    #[serde(default)]
    pub credential: Option<String>,
    /// Every model it serves, each with its name there (empty: the same):
    /// the whole list, which takes the place of the one it has.
    #[serde(default)]
    pub models: Option<BTreeMap<String, String>>,
    /// Billed by use: taken only when no other is left, unless ordered.
    #[serde(default)]
    pub billed_by_use: Option<bool>,
}

/// `api_provider.add`: an API provider, as a key account the gateway
/// routes to. Its key is pasted (`key`): the hub tries it at the base URL
/// (unless `verify` is off), keeps it in its own store under a name it
/// picks (`credential`, filled by the hub; anything sent there is
/// replaced), and only that name reaches the record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ApiProviderAdd {
    /// Its account name: what routing and models name it by.
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub preset: crate::api::ApiPreset,
    /// The name it is shown by. Left out, the preset's.
    #[serde(default)]
    pub label: Option<String>,
    /// A custom provider's base URL: `https://`, or plain `http://` to
    /// `127.0.0.1`, `localhost` or a `.tail` name. A preset has its own and
    /// takes no other.
    #[serde(default)]
    pub base_url: Option<String>,
    /// The wire it speaks. Left out, the preset's first; a custom provider
    /// names one.
    #[serde(default)]
    pub wire: Option<crate::api::ApiWire>,
    /// The models it serves: each model's name, and its id at the provider
    /// (empty: the same). A model the workspace does not have yet is added.
    #[serde(default, deserialize_with = "null_as_default")]
    pub models: BTreeMap<String, String>,
    /// What each model can do, by its name, where its id does not say
    /// (defaulted from the id and wire, see `catalog::default_caps`).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "BTreeMap::is_empty")]
    pub caps: BTreeMap<String, crate::catalog::ModelCapsPatch>,
    /// The harnesses it serves, by id. Left out, the preset's; empty, any.
    #[serde(default)]
    pub harnesses: Option<Vec<String>>,
    /// Whether the hub tries the key before it is kept. Left out: yes.
    #[serde(default = "yes", deserialize_with = "null_as_yes")]
    pub verify: bool,
    /// The name the key is kept under: the hub's to fill.
    #[serde(default, deserialize_with = "null_as_default")]
    pub credential: String,
    /// The provider's API key, as the member pasted it. Taken out by the
    /// hub before the command is applied: never written, not in the schema,
    /// not shown by `Debug`.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub key: Option<crate::dictation::PastedKey>,
    /// The key named by a kept secret this thread reaches, never its value.
    /// Left out, the member is asked to paste the key with the change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_ref: Option<String>,
}

fn yes() -> bool {
    true
}

/// `api_provider.update`: what is given changes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ApiProviderUpdate {
    pub name: String,
    #[serde(default)]
    pub label: Option<String>,
    /// A custom provider's new base URL.
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub wire: Option<crate::api::ApiWire>,
    /// The whole list of models it serves, in place of the one it has.
    #[serde(default)]
    pub models: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub harnesses: Option<Vec<String>>,
    /// Whether a new key is tried before it is kept. Left out: yes.
    #[serde(default = "yes", deserialize_with = "null_as_yes")]
    pub verify: bool,
    /// The name a new key is kept under: the hub's to fill.
    #[serde(default)]
    pub credential: Option<String>,
    /// A new key (a rotation), as the member pasted it: kept by the hub, in
    /// place of the old, never written.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub key: Option<crate::dictation::PastedKey>,
    /// A new key named by the secret kept under it, never its value (a
    /// rotation a thread asks for). Not with a pasted key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_ref: Option<String>,
}

/// `api_provider.set_model`: a model it serves, added or given a new id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ApiProviderSetModel {
    pub name: String,
    /// The model's name in the workspace. One it does not have is added.
    pub model: String,
    /// Its id at the provider. Empty: the model's name.
    #[serde(default, deserialize_with = "null_as_default")]
    pub id: String,
    /// What it can do, where its id does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caps: Option<crate::catalog::ModelCapsPatch>,
}

/// `account.set_model`: one model of an account's catalog turned on or
/// off, given what it can do, or added by hand.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountSetModel {
    pub account: String,
    /// The model's name in the workspace. One the catalog does not have is
    /// added, named by hand.
    pub model: String,
    /// Its id at the provider. Left out: as it is (a new one: its name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// On or off. Left out: as it is (a new one: on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// What it can do: what is given is set, and kept when it is found
    /// again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caps: Option<crate::catalog::ModelCapsPatch>,
    /// What people see it called.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
}

/// `account.remove_model`: a model named by hand, taken out of the catalog.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountRemoveModel {
    pub account: String,
    pub model: String,
}

/// `hub.models_discovered`: what an account's subscription or provider
/// listed, or why it could not be asked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ModelsDiscovered {
    pub account: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub models: Vec<crate::catalog::FoundModel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The models a subscription listed as hidden from its pickers (Codex's
    /// `visibility: hide`), by name: its plan serves them, though none is
    /// offered ([`crate::catalog::Discovery::hidden`]).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
}

/// `hub.harness_models_discovered`: the models a harness signed in on a
/// node's own machine listed
/// ([`crate::api::NODE_MODEL_DISCOVERY_HARNESSES`]: Muse Code, Codex and
/// Claude Code), as the node sent them
/// ([`crate::wire::NodeFrame::HarnessModels`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessModelsDiscovered {
    /// The harness, as written anywhere ([`crate::api::harness_id`]).
    pub harness: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub models: Vec<crate::wire::DiscoveredHarnessModel>,
    /// Keep the harness's own models this list leaves out: the hub has not
    /// heard from every node yet since it started, and a model only one not
    /// back yet lists is not to go and come back.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub keep_unlisted: bool,
    /// No node lists any model of the harness: none has for as long as the
    /// hub keeps a list, or the last that did lost its access. `models` is
    /// not read, and every model of the harness's own goes. Without it, an
    /// empty `models` changes nothing.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub none_listed: bool,
}

/// `api_provider.remove_model`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ApiProviderRemoveModel {
    pub name: String,
    pub model: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnApiProvider {
    pub name: String,
}

/// How a provider's key fared when the hub tried it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ApiProviderTested {
    pub name: String,
    pub ok: bool,
    #[serde(default)]
    pub cause: Option<String>,
    /// Model ids it serves that the provider's list did not have.
    #[serde(default, deserialize_with = "null_as_default")]
    pub missing: Vec<String>,
}

/// `pill_router.connect`: the workspace's pill-router, at `url`. Its key,
/// where it takes one, is pasted (`key`): the hub keeps it in its own store
/// (`pill-router:key`), never the record, which is told only whether there
/// is one (`has_key`, the hub's to fill). Connected again at the same
/// address with no key, the key kept stays; at another address it goes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PillRouterConnect {
    /// Its address: `https://`, or plain `http://` to this machine, a
    /// private network or the tailnet.
    pub url: String,
    /// Left out: on.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// Whether the hub looks at it once it is connected. Left out: yes.
    #[serde(default = "yes", deserialize_with = "null_as_yes")]
    pub verify: bool,
    /// Whether the hub holds a key for it: the hub's to fill.
    #[serde(default, deserialize_with = "null_as_default")]
    pub has_key: bool,
    /// Its key, as the member pasted it. Taken out by the hub before the
    /// command is applied: never written, not in the schema, not shown by
    /// `Debug`.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub key: Option<crate::dictation::PastedKey>,
    /// Its key named by the secret kept under it, never its value: a
    /// thread's way to connect one that takes a key. Not with a pasted key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_ref: Option<String>,
}

/// `pill_router.update`: what is given changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PillRouterUpdate {
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
    /// Let the key the hub holds go. Not with a new `key`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub clear_key: bool,
    /// Whether the hub looks at it again. Left out: yes.
    #[serde(default = "yes", deserialize_with = "null_as_yes")]
    pub verify: bool,
    /// Whether the hub holds a key for it after the change, where it
    /// changes: the hub's to fill.
    #[serde(default)]
    pub has_key: Option<bool>,
    /// A new key (a rotation), as the member pasted it: kept by the hub in
    /// place of the old, never written.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub key: Option<crate::dictation::PastedKey>,
    /// A new key named by the secret kept under it, never its value. Not
    /// with a pasted key or `clear_key`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_ref: Option<String>,
}

/// As `{}` reads: nothing changes, and pill-router is looked at again.
impl Default for PillRouterUpdate {
    fn default() -> PillRouterUpdate {
        PillRouterUpdate { url: None, enabled: None, clear_key: false, verify: true, has_key: None, key: None, secret_ref: None }
    }
}

/// `pill_router.sync`: look at pill-router now and sync its models.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PillRouterSync {}

/// `pill_router.set_model`: a model pill-router routes, on or off.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PillRouterSetModel {
    /// Its canonical id at pill-router.
    pub model: String,
    pub enabled: bool,
}

/// `pill_router.disconnect`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PillRouterDisconnect {}

/// `hub.pill_router_synced`: how pill-router answered, and what it routes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HubPillRouterSynced {
    pub status: crate::api::PillRouterStatus,
    #[serde(default, deserialize_with = "null_as_default")]
    pub models: Vec<crate::api::PillRouterModel>,
    /// The address it looked at, and whether it sent the key the hub keeps:
    /// a look at an address or a key since changed is never kept. Left out
    /// (an older hub's): not checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_key: Option<bool>,
}

/// A node's skills: the whole list, which takes the place of the one it
/// has. The node is a paired node (`node`) or a place that is a node
/// (`place`): one of the two.
///
/// Deprecated by the skills the hub keeps (`skill.*`,
/// `architecture/centralized-skills-and-mcp`): kept working until a node
/// lays out the hub's skills (Slice 2) and the unified Settings draws them,
/// which retire it, its delivery and its screen together. No migration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeSetSkills {
    #[serde(default)]
    pub node: Option<NodeId>,
    #[serde(default)]
    pub place: Option<PlaceId>,
    pub skills: Vec<NodeSkill>,
}

/// A node's MCP servers: the whole list, as [`NodeSetSkills`] has it.
///
/// Deprecated by the MCP servers the hub keeps (`mcp_server.*`): kept
/// working until nodes host and proxy them (Slice 3) and the unified
/// Settings draws them, which retire it with its delivery and screen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeSetMcpServers {
    #[serde(default)]
    pub node: Option<NodeId>,
    #[serde(default)]
    pub place: Option<PlaceId>,
    pub servers: Vec<McpServer>,
}

/// Moves the hub to another server, or with `to` left out calls off a move
/// under way.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HubMoveTo {
    /// The server's https address. For a move to a new machine it may be
    /// left out: the machine says where it is when it takes the hub over.
    #[serde(default)]
    pub to: Option<String>,
    /// Keep the machine the hub leaves as a node. On when left out. Older
    /// callers only: `old_node` says more.
    #[serde(default)]
    pub keep_node: Option<bool>,
    /// Where the hub goes: a node's machine, or a new machine. With neither
    /// `to` nor `dest`, a move under way is called off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dest: Option<MoveDest>,
    /// What becomes of the node on the machine the hub leaves. Keep when
    /// left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_node: Option<OldNode>,
    /// The digest of the token a new machine takes the hub over with.
    /// Filled by the hub.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub digest: String,
}

/// Switches the node on the hub's machine on or off. The hub itself runs
/// no thread either way.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HubSetNode {
    pub on: bool,
    /// Its name, when switching it on makes it. Left out: `This machine`.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessAdd {
    pub name: String,
    /// Its picture, by where it is kept.
    #[serde(default)]
    pub icon: Option<String>,
    /// The version every node should have.
    pub version: String,
    /// Where it comes from.
    #[serde(default, deserialize_with = "null_as_default")]
    pub from: String,
    /// What a node writes before a run.
    #[serde(default, deserialize_with = "null_as_default")]
    pub settings: BTreeMap<String, String>,
    /// Only available: offered by setup, neither installed nor run until added. Adding one
    /// makes it added, its settings kept beneath those given.
    ///
    /// Only available: shipped as a default, offered by setup, and neither
    /// installed nor run in until it is added. Adding a harness that is
    /// available makes it added, its settings kept beneath those given.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub available: bool,
}

/// Sets a harness's settings, merged into what it has: a key given an empty
/// value is removed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessSet {
    pub harness: String,
    pub settings: BTreeMap<String, String>,
}

/// The model a project made with none is given, and its effort.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetDefaultModel {
    /// Empty clears it: the hub picks one again.
    pub model: String,
    #[serde(default)]
    pub harness: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    /// The speed (service tier) it runs at, one it offers; left out or empty:
    /// `standard`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
}

/// How close together drafts to one person are merged into one ask.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetDraftsWindow {
    /// In milliseconds. Zero: never merged.
    pub window: Millis,
}

/// The least inactivity auto-settle may be set to: a minute.
pub const AUTO_SETTLE_LEAST_MS: Millis = 60_000;
/// The most inactivity auto-settle may be set to: 365 days.
pub const AUTO_SETTLE_MOST_MS: Millis = 365 * 24 * 3_600_000;

/// How long a quiet discussion or thread waits before it is settled.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetAutoSettle {
    /// Inactivity in ms, a minute to 365 days. Null: off. Left out is refused.
    ///
    /// So is a misspelt one: never read as off.
    #[serde(deserialize_with = "explicit_millis")]
    #[schemars(required)]
    pub after_ms: Option<Millis>,
}

/// `workspace.set_idle_compact`: whether idle threads not settled are
/// compacted shortly before their prompt cache expires, across every
/// harness. `mode` is required; `lead_ms` and `min_tokens` left out (or
/// null) take their defaults.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetIdleCompact {
    /// `off` (default), `waiting` (on background work) or `idle` (all).
    pub mode: crate::rows::IdleCompactMode,
    /// How long before expiry: 10 to 180 seconds, in milliseconds. Left
    /// out: 30 seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead_ms: Option<Millis>,
    /// The fewest context tokens in use worth compacting: 10,000 or more.
    /// Left out: 30,000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_tokens: Option<u64>,
}

/// A field that must be there, null or a number: with `deserialize_with`,
/// serde no longer reads a missing `Option` as `None`.
fn explicit_millis<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<Millis>, D::Error> {
    Option::<Millis>::deserialize(de)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessSetIcon {
    pub harness: String,
    /// Its picture, by where it is kept. Left out, the picture is cleared.
    #[serde(default)]
    pub icon: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessSetVersion {
    pub harness: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnHarness {
    pub harness: String,
}

/// What `harness.sign_in` does to a harness's own account on one machine.
/// How it stands is read, never a command (`harness_sign_in`'s `status`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HarnessSignInStep {
    /// Start the harness's own device-code sign-in.
    Start,
    /// Call off a sign-in that waits.
    Cancel,
    /// Sign the harness out.
    Logout,
}

/// A harness's own account on one of the member's machines (Muse Code): a
/// sign-in started or called off, or a sign-out. The hub does it on the
/// machine once the record took it; nothing of the account is kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessSignInChange {
    /// The harness, by its id (`muse`).
    pub harness: String,
    /// The machine.
    pub node: NodeId,
    pub action: HarnessSignInStep,
}

/// What `harness.update` does to a harness's CLI on one machine. How it
/// stands, or a look for its newest release, is read, never a command
/// (`harness_updates`' `status` and `check`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HarnessUpdateStep {
    /// Update it to its newest release.
    Apply,
    /// Call off an update under way.
    Cancel,
}

/// An installed harness's CLI on one of the member's machines: updated to
/// its newest release, or its update called off. The hub does it on the
/// machine once the record took it, for the workspace's owner alone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessUpdateChange {
    /// The harness, by its id (`claude-code`).
    pub harness: String,
    /// The machine.
    pub node: NodeId,
    pub action: HarnessUpdateStep,
}

/// One of the member's own sign-ins for Views let go: a View's own
/// (`page`), or every View's (`scope: workspace`). The hub drops it from
/// where it keeps it sealed; the record keeps nothing of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SidebarPageAuthDisconnect {
    /// The View, for its own sign-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<SidebarPageId>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub scope: crate::sidebar_page::PageAuthScope,
    /// The provider (`github`).
    pub provider: String,
}

// ------------------------------------------------------------------- thread

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadCreate {
    #[serde(default)]
    pub id: Option<ThreadId>,
    /// Default: the calling thread's (its only choice), else none (Home).
    ///
    /// Left out by a thread in a project: that project, the only one it
    /// starts threads in. Left out by the member, or by a thread outside
    /// any project: the thread is outside any project (Home).
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub title: String,
    #[serde(default)]
    pub ask: Option<AskId>,
    #[serde(default)]
    pub role: Option<RoleId>,
    /// In place of its role's model, harness and fallbacks.
    ///
    /// The model for this thread, the member's or its starting thread's
    /// choice. Its role's model, harness and fallbacks then do not apply.
    /// Left out, the thread runs on what its role names.
    #[serde(default)]
    pub model: Option<String>,
    /// Needed if several harnesses have `model`.
    ///
    /// The harness for this thread, chosen as its model is. Needed with a
    /// model that more than one harness has a name for.
    #[serde(default)]
    pub harness: Option<String>,
    // OpenCode or Pi's source: `account`, `pill_router` or `api:<provider>` (kept out of the schema: tool budgets).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// One its model offers. Default: its role's, Assistant's, workspace's or
    /// model's own.
    ///
    /// The effort its turns ask of its model: one of the model's efforts,
    /// the thread's own. Left out, it has none of its own and each turn
    /// asks its role's, else the Assistant's (a thread that follows the
    /// Assistant), else the workspace default model's (on that model), else
    /// the model's own default, as they are at that turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The speed (service tier) its turns ask, one the model offers.
    ///
    /// Left out, on a model the thread chose itself: `standard`; else whoever
    /// owns the model it runs on: its role's fallback, its role (on the
    /// role's model), the Assistant or the workspace default. Never faster
    /// than picked ([`crate::api::clamp_speed`]). Refused where the harness
    /// named cannot send it ([`crate::api::harness_takes_speed`]). A member's
    /// alone to pick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
    #[serde(default)]
    pub place: Option<PlaceId>,
    /// An explicit default: a new Hive discussion runs where the project's
    /// tasks do, past its discussion target. Not with `place` or `target`.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub anywhere: bool,
    /// Left out, it is the caller.
    #[serde(default)]
    pub origin: Option<ThreadOrigin>,
    // Kept out of the tool's schema (only the `///` line below is sent):
    // a helper (`as: "helper"`) its parent starts with a message
    // (`first_message`, or the parent's own `thread_send`, a later task
    // too) is waited on at once: the parent is woken when the helper's
    // turn ends with nothing left out, or told of it in its next turn if
    // its own still runs. `thread_wait_helpers` sets how it waits
    // (`mode`, `wake_on_blocked`, `timeout_ms`) or ends the wait
    // (`clear`). One made with no message is waited on once its parent
    // sends it one; a handoff never is automatically.
    /// A helper wakes it when done.
    #[serde(default)]
    pub parent: Option<ThreadParent>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub outcomes: Vec<OutcomeId>,
    /// What it does, in a line (max 180 chars): registers it at once, by
    /// `title` (then max 80).
    ///
    /// Registers the new thread in the work registry at once, under its
    /// `title` (then 1..=80 characters): what it does, in 1..=180
    /// characters on one line. Checked as `thread.register` checks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_desc: Option<String>,
    /// With `short_desc`: files or folders 4+ levels deep (max 12, 120
    /// chars).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub focus_paths: Vec<String>,
    /// Where it runs: `sandbox:<id>`, `vm:<node>` or `node:<node>`. Default:
    /// its role's, else its project's, else the workspace's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<crate::targets::ExecTarget>,
    /// Sandbox template (`t3os`).
    ///
    /// What the cloud sandbox made for it starts from. With several
    /// providers to choose from, one that offers it is chosen. Left out (or
    /// `default`): its provider's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_image: Option<String>,
    /// Files or folders it may read on any node (absolute or `~/...`, max
    /// 32). Default: its starter's.
    ///
    /// The files and folders its task needs (absolute, or under the home
    /// folder; at most 32): it may read them on any connected node through
    /// the hub. Left out, a thread a thread starts takes its starter's.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// Never a branch; within `paths`' bounds. Left out: its starter's on its starter's machine, else the sandbox's workspace or its own.
    ///
    /// Left out, a thread takes the folder its starter was given, if any,
    /// when it runs on its starter's machine (directly or in that machine's
    /// VM); in a cloud sandbox, on another machine, or started from a
    /// sandbox it takes none, and works in the sandbox's workspace or a
    /// folder of its own. A thread names one within the bounds of `paths`
    /// (no whole volume, home or system folder, none holding keys or
    /// logins); a thread that runs isolated (an Isolated VM, a sandbox)
    /// names only its own, and only for a thread that runs where it does;
    /// a contact's conversation names none. A folder named must be on the
    /// machine or sandbox the thread runs in, or its turn fails saying so.
    /// One that edits gets its own git worktree of it, unless `worktree` is
    /// false; one whose role only reads shares it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// `false`: edits `folder` itself.
    ///
    /// For a folder set apart for the thread already (a worktree made for
    /// it), or one it was sent only to look at. Needs `folder`, and one
    /// other than where its starter works (the folder it was given, by any
    /// name, one that holds it, or its own in Pill's state, its worktree
    /// there too): a folder inherited is shared, and a thread that edits
    /// there gets its own worktree always. A folder inside its starter's is
    /// taken at the starter's word, as a worktree may be nested there. It
    /// goes to no fork of the thread and no thread it starts. Such a thread
    /// never runs in an Isolated VM, and is refused one; in a cloud sandbox
    /// it works in the sandbox's workspace. Leave to run a command or change
    /// a file there is the member's to give, never the Hive's. Left out, or
    /// `true`: as `folder` says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<bool>,
    /// Claims it, or refuses the create; its task: `first_message`.
    ///
    /// One whose `gate` is not empty is refused until its gate ask is
    /// approved or active standing approvals cover every gate on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim_item: Option<ItemId>,
    /// For `claim_item`, in ms (default 30 min).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim_lease_ms: Option<Millis>,
    /// Require the item held for this role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_holder_role: Option<RoleId>,
    /// Its task, queued and run at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_message: Option<String>,
    // An inline `handoff@1` (<=6 KiB) told in its opening as data. Said in
    // the tool's own words: the field is shown bare, so the Hive's lazy
    // opening keeps room for its board tools (`tool_budgets`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "crate::handoff::bare_object_schema")]
    pub handoff: Option<serde_json::Value>,
    // Or a board post's seq (not with `handoff`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "crate::handoff::bare_seq_schema")]
    pub handoff_post: Option<u64>,
}

/// What a thread says it is doing, for the work registry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadRegister {
    /// Left out: itself. Or one it started; a Hive: its project's.
    ///
    /// Left out by a thread: itself. It may register a thread it started
    /// (any depth); a project's Hive, any of its project's; the member, any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// One line, ≤80; needed the first time.
    ///
    /// Left out (or blank) after, the registered title stays.
    #[serde(default, deserialize_with = "null_as_default")]
    pub title: String,
    /// What it is doing: one line, ≤180; needed the first time.
    ///
    /// Longer is cut at a word, and the answer says so. Left out (or blank)
    /// after, the registered one stays.
    // Its most is said in its words alone, never as `maxLength`: a harness
    // that checks a call against the schema first (Pi's) would refuse what
    // the record cuts.
    #[serde(default, deserialize_with = "null_as_default")]
    pub short_desc: String,
    /// Files or folders 4+ levels deep (≤12, ≤120 characters each). Left
    /// out, kept; `[]` clears (read-only work); a list replaces.
    ///
    /// A file (`src/main.rs`, `Cargo.toml`) or a relative folder at least 4
    /// levels deep (`crates/hub/src/runner`). Never a repo, crate or app
    /// root (`crates/hub`, `crates/hub/src`), an absolute folder
    /// (`/srv/repo`), `..` or a wildcard: those are refused, saying why.
    /// A read-only or coordinating thread sends `[]`, so it never holds
    /// other work back: left out, the paths its task gave it would stay.
    // Left out (or `null`): `None`, the paths registered stay as they are (a
    // first registration has none) and are never checked again, so one kept
    // from before paths were checked never refuses an update of the words
    // alone (`registry::register`). `Some([])` clears them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_paths: Option<Vec<String>>,
    /// Why it was started, in a few words (at most 120 characters). The
    /// lineage itself is the record's: worked out from the threads' rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lineage_note: Option<String>,
    /// `finish`: its work is done; `hourly_refresh`: still current.
    ///
    /// Left out, it is `initial` for a first registration, else `update`.
    // `finish` persists (R1.2): the first `finish` over a registration
    // whose latest revision says otherwise is a revision of its own, even
    // with the same fields; said again, it only confirms. What moves the
    // latest reason (`SqliteStore::registration_summary`) on from it is the
    // thread's (or the member's) own later revision under another reason:
    // changed fields, or (but for `hourly_refresh`) `focus_paths` given,
    // even with every field the same. The same title and description with
    // `focus_paths` left out only confirm it, whatever the reason; where
    // giving them would reopen it, the answer's `note` says so. A
    // `lineage_note` changed alone writes no revision either. The hub's own
    // summary of a Discussion (`discussion_refresh`) is a revision that
    // keeps `finish`.
    //
    // What it does: the thread keeps its `focus_paths` (`threads_index`
    // still finds it by them; `[]` clears them), but auto-dispatch
    // (`Busy::of`) holds nothing back by them until it registers again as
    // under way, even woken again or claiming. The hub's stale-work guard
    // holds a finished thread at rest to a medium match, told of a change
    // on its next turn and never woken for it. One still running is steered
    // as any other. Duplicate detection (`ActiveWork`) never reads the
    // reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<crate::registry::RegReason>,
    /// The hub's compare-and-set: the registration's revision count as it
    /// was read. Refused when it has moved since (someone registered the
    /// thread in between), so a hub update never writes over a newer one.
    /// Left out of the tool's JSON schema (`#[schemars(skip)]`): it is for
    /// the hub's own writes. A tool call's arguments that carry it anyway
    /// are still read, harmlessly: it can only refuse that call's own
    /// write when it is stale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub expect_revision: Option<u32>,
}

/// How the hub reminded a thread that its registration is stale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NudgeDelivery {
    /// Steered into the turn running.
    Steer,
    /// Put before the message of the turn that starts.
    Preamble,
}

/// The hub reminded a thread of its registration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RegistryNudged {
    pub thread: ThreadId,
    pub delivery: NudgeDelivery,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnThread {
    pub thread: ThreadId,
}

/// `threads.settle_idle`: every idle, listed thread in one place settled
/// now, at the member's word, as auto-settle would once quiet long enough,
/// whatever the workspace's auto-settle says.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsSettleIdle {
    /// The project whose discussions are settled; left out or null: Home.
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// Threads never settled by it: the one open and those with a draft
    /// not sent yet.
    #[serde(default, deserialize_with = "null_as_default")]
    pub exclude: Vec<ThreadId>,
}

/// `thread.remove`: `{ "thread" }` as before, and whether it goes only while
/// it holds nothing (`only_if_empty`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadRemove {
    pub thread: ThreadId,
    /// Only while it holds nothing (no transcript, queue or turn, asleep),
    /// else refused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not", deserialize_with = "null_as_default")]
    pub only_if_empty: bool,
}

/// A removal whatever the thread holds, as `thread.remove` always was.
impl From<OnThread> for ThreadRemove {
    fn from(on: OnThread) -> Self {
        ThreadRemove {
            thread: on.thread,
            only_if_empty: false,
        }
    }
}

/// `thread.compact`: `{ "thread" }` as before, and what the compaction
/// must keep.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadCompact {
    pub thread: ThreadId,
    /// What to keep: decisions, branch, changed files, open jobs, next step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<String>,
}

/// A thread's context was compacted, as its node wrote it
/// (`hub.thread_compacted`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HubThreadCompacted {
    pub thread: ThreadId,
    /// The transcript piece that says so.
    pub seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_tokens: Option<u64>,
    /// What set it off, as the harness said (`auto`, `manual`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<String>,
    pub at: Millis,
}

/// A turn that ended for now (interrupted), its message never begun and
/// parked for its cloud sandbox, given up for good: its sandbox stayed away
/// past its time to live (`hub.turn_abandoned`). The thread's last turn is
/// told again as failed, `reason` its why.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TurnAbandoned {
    pub thread: ThreadId,
    /// The turn given up: the thread's last, ended interrupted.
    pub turn: TurnId,
    pub reason: String,
}

/// A turn whose node has just taken it (`hub.steer_queued_channels`): what
/// lines brought that waits in the thread's queue is steered into it. Its
/// turn and message, when given, are checked against the thread's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SteerQueuedChannels {
    pub thread: ThreadId,
    /// The turn the node took: nothing is steered into another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnId>,
    /// The message that turn took: nothing is steered into a turn that tries
    /// again a message put back after its turn failed (`failed-`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// A thread's harness session rotated in place (`thread.rotate`): the
/// thread keeps its id, and its next turn starts a fresh session.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadRotate {
    /// Left out by a thread: itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// A short note for the next session: what is in flight and what was
    /// about to happen (at most 2000 characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<String>,
    /// Carry the last messages over (true) or clear context, replaying
    /// none (false). Left out: true, or a pending rotation's own mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_recent: Option<bool>,
}

/// How long channel and assistant threads' sessions live before they
/// rotate, and how often a busy one past that is nudged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetSessionRotation {
    /// A channel's own, by its name; left out, the workspace's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// Session length in ms: 0 off, else a minute to 30 days; null the
    /// default (4 hours, or the workspace's for a channel).
    #[serde(default)]
    pub after_ms: Option<Millis>,
    /// How often a busy thread past it is nudged, in ms: 0 once only, else
    /// a minute to 30 days; null the default (hourly).
    #[serde(default)]
    pub nudge_ms: Option<Millis>,
}

/// A step of a thread's session rotation the hub took.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SessionRotationStep {
    pub thread: ThreadId,
    pub step: RotationStep,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum RotationStep {
    /// A busy thread past its time was nudged to wrap up and rotate.
    Nudged,
    /// An idle thread past its time (or one nudged that drained idle):
    /// its next turn starts a fresh session.
    Due,
    /// Its turn was handed a fresh session: the session numbered
    /// `generation` ended, and the next one begins now. `stamp`: the
    /// pending rotation's stamp (`PendingSessionRotation::rev`) as its
    /// brief told it, 0 when it told none; left out when the hub cannot say
    /// (it restarted). A rotation asked or changed after it stays pending.
    /// `frame`: the turn frame (`{turn}:{message}`) the node answered, so
    /// its answer said again starts nothing more.
    Started {
        generation: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stamp: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadText {
    pub thread: ThreadId,
    pub text: String,
    /// At most 16 tags.
    ///
    /// The roles, models or projects the message tags, beside its words
    /// (`@Review` in the text, and here the role it names). In a project's
    /// thread, a role of that project or of the workspace: `{"kind": "role",
    /// "role": "rol_…"}`. Anywhere, a model the workspace has, optionally
    /// with its harness and an effort it offers: `{"kind": "model", "model":
    /// "<name>", "harness": "<harness>", "effort": "high"}`; or a project
    /// the thread can see: `{"kind": "project", "project": "prj_…"}`. Each is checked
    /// when the message is sent; the turn's agent is told what was tagged,
    /// and the transcript draws the message with its tags. At most 16.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<crate::mention::TurnMention>,
    /// Harness, model, effort; switched between turns.
    ///
    /// For example `{"harness": "pi", "model": "<name>", "effort":
    /// "high"}`, each half optional. Checked as
    /// `thread.handoff` checks them when the message is queued (a contact's
    /// conversation's are the member's alone); the thread goes on there
    /// from the turn that takes it, its earlier conversation carried over
    /// by the hub. Messages run strictly in order: one with another target
    /// than the turn running is never steered into it, nor joined with one
    /// queued for another target. With `thread.steer`, it may name only the
    /// running turn's harness: any other harness, model or effort is
    /// refused (send it with `thread.send` instead).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_target: Option<crate::rows::ExecutionTarget>,
    /// The draft this message was written in, on a member's composer.
    ///
    /// Let go in the same write, unless it was changed since. A member's
    /// screens' alone: left out, no draft is touched, and one from anyone
    /// else is dropped by the hub and ignored by the record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub draft: Option<crate::composer::ClearComposerDraft>,
}

/// A new discussion with Hive in a project, started from a thread of any
/// project of the workspace, or by the member.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DiscussionCreate {
    pub project: ProjectId,
    pub title: String,
    /// What the discussion opens with: queued for its Hive.
    pub first_message: String,
    /// Roles, models or projects tagged (at most 16).
    ///
    /// As `thread.send` takes them: a role of the project or of the workspace,
    /// `{"kind": "role", "role": "rol_…"}`, a model, or a project it can see,
    /// `{"kind": "project", "project": "prj_…"}`.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<crate::mention::TurnMention>,
    /// The thread it is started from: the thread sending it, when a thread
    /// sends it.
    #[serde(default)]
    pub from_thread: Option<ThreadId>,
}

/// A question for another thread of the workspace, from the thread asking.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadAskPeer {
    /// The thread asked.
    pub thread: ThreadId,
    pub text: String,
    /// The asking turn waits for the answer, up to `wait` ms.
    #[serde(default, deserialize_with = "null_as_default")]
    pub blocking: bool,
    /// Milliseconds a blocking question waits; left out, until it is
    /// answered, comes back, or the turn ends.
    #[serde(default)]
    pub wait: Option<Millis>,
}

/// The asked thread's answer to a peer question.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadAnswerPeer {
    /// ID of the peer question you were asked (copy the bare ULID from the
    /// ask; not a thread ID or the question text).
    pub question: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadRespond {
    pub thread: ThreadId,
    /// The request from the agent that is being answered.
    pub request: String,
    #[serde(default)]
    pub response: Value,
    /// The hub's whole record of each file the asker is handed with this
    /// answer: those parts of its ask answered before uploaded. Filled by
    /// the hub, never by its caller (whatever a caller sends is dropped);
    /// the ask keeps only what shows each file ([`crate::StoredFile`]), so
    /// this is how the asker gets where each is kept.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub kept_files: Vec<crate::assistant::AttachmentMeta>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadRename {
    pub thread: ThreadId,
    pub title: String,
}

fn on() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadLink {
    pub thread: ThreadId,
    pub outcome: OutcomeId,
    /// False removes the link.
    #[serde(default = "on", deserialize_with = "null_as_on")]
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadMove {
    pub thread: ThreadId,
    /// Left out, the thread moves outside any project.
    #[serde(default)]
    pub project: Option<ProjectId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadHandoff {
    pub thread: ThreadId,
    #[serde(default)]
    pub model: Option<String>,
    /// Named alone, the thread's model goes on in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
    // OpenCode or Pi's source: `account`, `pill_router` or `api:<provider>` (kept out of the schema: tool budgets).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Effort from now (empty: inherit). Left out with a new model: kept where
    /// that model offers it, else cleared.
    ///
    /// The effort its turns ask from now: one of its model's efforts, or
    /// empty to clear the thread's own, so it goes back to inheriting (its
    /// role's, the Assistant's or the workspace default model's, else the
    /// model's own default). Left out with a new model: its own kept where
    /// that model offers it, else cleared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The speed (service tier) it goes on at; empty clears it.
    ///
    /// Cleared: `standard` on a model it chose, else the speed whoever owns
    /// its model set. Left out with a new model: cleared, as a speed goes
    /// with the model it was picked for; with another harness for the same
    /// model: kept only where that harness can send it
    /// ([`crate::api::harness_takes_speed`]). Named, refused where its harness
    /// cannot. A member's alone to pick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
    #[serde(default)]
    pub place: Option<PlaceId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadRestore {
    pub thread: ThreadId,
    /// A point a turn's changes can be restored to.
    pub point: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadPinPlace {
    pub thread: ThreadId,
    /// Left out, the pin is removed.
    #[serde(default)]
    pub place: Option<PlaceId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadPin {
    pub thread: ThreadId,
    #[serde(default = "on", deserialize_with = "null_as_on")]
    pub on: bool,
}

/// `thread.set_auto_settle`: whether the workspace's auto-settle may settle
/// this thread when it goes quiet. `false` is the member's `Don't auto
/// settle`; `true` lets it settle again, from a fresh window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadSetAutoSettle {
    pub thread: ThreadId,
    pub auto_settle: bool,
}

/// `thread.set_prompt_cache_ttl`: a thread's own prompt cache lifetime on
/// Claude Code, over its role's. Null: back to its role's, else the CLI's
/// own choice.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadSetPromptCacheTtl {
    pub thread: ThreadId,
    /// `5m` or `1h`; null clears it. Always said: left out is refused.
    #[serde(deserialize_with = "explicit_ttl")]
    #[schemars(required)]
    pub prompt_cache_ttl: Option<crate::rows::PromptCacheTtl>,
}

fn explicit_ttl<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<crate::rows::PromptCacheTtl>, D::Error> {
    Option::<crate::rows::PromptCacheTtl>::deserialize(de)
}

/// Threads in a new order, first first: a project's discussions, or with
/// no project the member's own Home threads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadReorder {
    /// The project whose discussions these are. Left out: Home threads,
    /// ones in no project.
    #[serde(default)]
    pub project: Option<ProjectId>,
    pub order: Vec<ThreadId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadSnooze {
    pub thread: ThreadId,
    /// Left out, the snooze ends.
    #[serde(default)]
    pub until: Option<Millis>,
}

/// How a thread waits on its helpers: woken as each ends or once all have,
/// parked with no end, and which helpers it waits on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadWaitHelpers {
    /// Left out by a thread: itself.
    #[serde(default)]
    pub thread: Option<ThreadId>,
    /// Left out: `each`.
    #[serde(default)]
    pub mode: Option<HelperWaitMode>,
    /// Parked, never settled or archived as idle, woken as any helper of its
    /// own ends, until `clear: true` or `indefinite: false`.
    #[serde(default)]
    pub indefinite: Option<bool>,
    /// Its helpers or the threads it started to wait on; one already done is reported at once.
    #[serde(default, deserialize_with = "null_as_default")]
    pub helpers: Vec<ThreadId>,
    /// Clear the indefinite wait (and the mode, back to `each`, unless
    /// `mode` is given); running helpers are not stopped.
    #[serde(default, deserialize_with = "null_as_default")]
    pub clear: bool,
    /// Also wake at once when an ask holds one up, or one is stuck or fails.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub wake_on_blocked: bool,
    /// Wake after this many ms with where each stands, if not all settled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<Millis>,
}

/// The longest `thread.wait_helpers` `timeout_ms`: seven days.
pub const HELPER_WAIT_TIMEOUT_MOST_MS: Millis = 7 * 24 * 3_600_000;

/// What the hub observed of delegated work (`hub.delegation`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Delegation {
    pub note: DelegationNote,
}

/// One thing the hub observed of delegated work ([`Delegation`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DelegationNote {
    /// A thread's turn settled: what it verifiably left behind, kept on
    /// its row for the report its waiting parent is told.
    Settled { thread: ThreadId, turn: TurnId, facts: crate::rows::SettlementFacts },
    /// A thread a parent waits on is blocked (an ask it raised): a parent
    /// that asked to be woken so (`wake_on_blocked`) is woken now.
    Blocked { thread: ThreadId, why: String },
    /// A parent's wait on its threads ran past its `timeout_ms`: it is
    /// woken with where each still stands.
    WaitTimedOut { thread: ThreadId },
}

/// A member edits a message he sent. The thread runs again from it as a new
/// version: the old version's transcript stays, under that version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadEdit {
    pub thread: ThreadId,
    /// The transcript piece of the member's message.
    pub message: u64,
    /// The new words.
    pub text: String,
    /// The version the message is in, the one shown when it was edited.
    /// Left out: the newest.
    #[serde(default)]
    pub version: Option<u32>,
}

/// A thread rewound to a message: the conversation from that message on is
/// set aside (kept whole, under the version it was in) and the thread goes
/// on from just before it, as a new version whose first turn starts its
/// harness afresh with only what came before. With `restore_files`, the
/// files its turns touched since go back as they were just before that
/// message, from the checkpoints its folder's git checkout kept; refused
/// where someone else changed one since, unless `confirm_conflicts`. A
/// folder in no git checkout, or a thread with none, rewinds the
/// conversation alone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadRewind {
    pub thread: ThreadId,
    /// The transcript piece of the member's message rewound to: it and all
    /// after it are set aside, and its words are given back to say again.
    pub message_seq: u64,
    /// Put back the files the thread's turns touched from that message on.
    #[serde(default, deserialize_with = "null_as_default")]
    pub restore_files: bool,
    /// Put them back even where someone else changed them since.
    #[serde(default, deserialize_with = "null_as_default")]
    pub confirm_conflicts: bool,
    /// The version the message is in, the one shown. Left out: the newest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    /// What the node did to the files, before the record was told: the
    /// hub's, never a caller's (the hub writes over one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub files: Option<RewoundFiles>,
    /// The files the message carried, given back with its words: the
    /// hub's, read from the transcript, never a caller's.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub message_files: Vec<crate::transcript::MessageFile>,
    /// When the hub began holding the thread for the rewind: what was
    /// queued before it is the conversation set aside, what came after is
    /// kept. The hub's, never a caller's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub held_at: Option<Millis>,
}

/// What a rewind did to a thread's files, as its node said.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RewoundFiles {
    /// The folder is a git checkout with checkpoints of that turn.
    #[serde(default, deserialize_with = "null_as_default")]
    pub has_git_checkpoints: bool,
    /// The paths put back.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub restored: Vec<String>,
    /// How many of the turns set aside had checkpoints, and how many had
    /// none (their files are not put back): what a client warns of.
    #[serde(default, deserialize_with = "null_as_default")]
    pub checkpoint_turns: u32,
    #[serde(default, deserialize_with = "null_as_default")]
    pub turns_without_checkpoints: u32,
    /// The ref of the snapshot taken before anything was put back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub safety_ref: Option<String>,
}

/// A member forks a thread: a new thread of its own, in the same project
/// (or outside any) with the same role, model and place, that begins with a
/// copy of the conversation the source shows, up to a piece or whole. The
/// source is left as it is; a settled one may be forked too. Nothing the
/// source holds or waits on (its claims, asks, queued messages, pins, rank,
/// outcomes, versions) comes with it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadFork {
    /// The thread forked from.
    pub thread: ThreadId,
    /// The last transcript piece the fork keeps, inclusive: a member's
    /// message or the end of an agent's turn. Left out: everything the
    /// source shows that is written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upto: Option<u64>,
    /// The version of an edited thread forked from, the one shown. Left
    /// out: the newest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    /// The fork's title. Left out: the source's, marked as a fork.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The new thread's id: the hub's, chosen before it copies the
    /// conversation into it, never a caller's (the hub writes over one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<ThreadId>,
    /// What the hub copied into it, as its row shows it before its first
    /// turn: the hub's, never a caller's (the hub writes over one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub copied: Option<ForkCopied>,
}

/// What the hub copied into a fork: the source's version, and the end of
/// the conversation as its thread's row shows it (`Thread::last_seq`,
/// `last_line`, `last_at`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ForkCopied {
    /// The version of the source copied: the one `version` named, or the
    /// newest when the copy was made.
    pub version: u32,
    /// The last piece copied.
    pub last_seq: u64,
    /// The words the copy ends on, as a thread's last line reads.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub last_line: String,
    /// When the copy's last turn was written, in ms since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_at: Option<Millis>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct QueuedEdit {
    pub thread: ThreadId,
    pub message: String,
    pub text: String,
    /// The tags it carries from now, as `thread.send` takes them. Left
    /// out, it keeps those it had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mentions: Option<Vec<crate::mention::TurnMention>>,
    /// Target harness, model and effort for this queued turn: set, `null` or `{}` to clear (only by a caller that may choose one), or omit to keep.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::routine_script::set_or_clear")]
    pub execution_target: Option<Option<crate::rows::ExecutionTarget>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct QueuedMove {
    pub thread: ThreadId,
    pub message: String,
    /// The place in line it moves to, counted from zero.
    pub to: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct QueuedOne {
    pub thread: ThreadId,
    pub message: String,
}

/// Several queued messages cancelled at once: those `messages` names, those
/// queued by `before_at`, or, given both, those that are both. One of the two
/// is needed, so a queue is never emptied by a call that names nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct QueuedClear {
    pub thread: ThreadId,
    /// Their ids (`thread_queued_list`). One no longer queued is passed over.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<String>,
    /// Those queued at or before this time (epoch ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_at: Option<Millis>,
    /// Why, in a line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// A thread's integration setup step the hub ran at once, as the member,
/// on his direct instruction its turn carried (`way_in`): the record keeps
/// its `setting.changed` line, as for any setting applied so.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DirectedStep {
    pub thread: ThreadId,
    /// The step's command, by its name.
    pub command: String,
    /// The member's direct instruction it ran on.
    pub directed: DirectAuth,
}

/// Messages sent into a thread's turn that did not reach it, kept in its
/// queue as one message so they are never lost: a hub that restarts finds
/// them there, and the thread's next turn takes them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SteerFolded {
    pub thread: ThreadId,
    pub text: String,
    /// Who sent them: a member (the turn then waits for a person), or the
    /// hub for what it, a routine or another thread sent.
    pub by: Actor,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<crate::mention::TurnMention>,
    /// The message the thread's running turn took, when it is still first
    /// in the queue: what is folded goes behind it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// The channel they came in on, by the channel's name, when a line
    /// brought them in: the folded message is told and answered as one
    /// from there ([`QueuedMessage::via`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    /// The provider's id of the newest of them on that channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_id: Option<String>,
    /// Who sent them on that channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_from: Option<ChannelAddress>,
    /// The group they came in on there, by the provider's key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_group: Option<String>,
    /// What came in on that channel: a message, or a reaction or an edit.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "crate::assistant::InboundEvent::is_message")]
    pub via_event: crate::assistant::InboundEvent,
    /// The files they came with, as stored: routed by the model of the
    /// turn that takes them, never baked into `text`.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<crate::assistant::AttachmentMeta>,
    /// A message the hub puts back that was at the head of the queue when
    /// its turn took it: it goes first, ahead of everything that waits
    /// (everything came after it), whatever `after` says.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub front: bool,
    /// It failed before the harness could answer it: it waits under an id
    /// of its own (`failed-`), and nothing that comes later joins it.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
    /// The provider's id of the message it answers there, for a single
    /// message ([`crate::QueuedMessage::via_reply_to`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_reply_to: Option<String>,
    /// A preview of what that message said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_reply_to_text: Option<String>,
    /// Each message of several folded into it apart, oldest first
    /// ([`crate::QueuedMessage::via_parts`]).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub via_parts: Vec<crate::ChannelMessagePart>,
    /// The name the line showed for who sent them
    /// ([`crate::QueuedMessage::via_from_name`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_from_name: Option<String>,
    /// Whether nothing proves who sent them
    /// ([`crate::QueuedMessage::via_unproven`]).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub via_unproven: bool,
    /// The routine whose run they are, as the hub kept it from when they
    /// were steered or queued (invariant 9): the folded message keeps that
    /// mark ([`crate::QueuedMessage::from_routine`]) whoever is said to
    /// have sent them, and whatever turn the thread runs by now. Left out,
    /// the record works it out as before (the sender's, or for the hub's,
    /// the turn's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_routine: Option<crate::RoutineId>,
    /// Whether any of them was sent with the hub's local key alone while a
    /// device was paired ([`crate::QueuedMessage::local_key`]).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub local_key: bool,
    /// Whether `thread.send_attached` wrote them all
    /// ([`crate::QueuedMessage::attached`]): `Some(true)` only when every
    /// steer folded was; None from an older hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attached: Option<bool>,
    /// It only tells that a released message's file has been opened
    /// ([`crate::QueuedMessage::opened_file`]): put back, it still does.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub opened_file: bool,
    /// The messages a turn took with it as it started
    /// ([`crate::QueuedMessage::coalesced_ids`]), for one put back.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub coalesced_ids: Vec<String>,
    /// Who sent those it holds ([`crate::QueuedMessage::coalesced_from`]),
    /// for one put back: several senders' words stay said as several's.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub coalesced_from: Vec<Actor>,
    /// When another thread sent it (the first of several), which its turn is
    /// told whenever it is taken. None from an older hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_at: Option<Millis>,
    /// The transcript shows it already, written by the turn it is put back
    /// from ([`crate::QueuedMessage::in_transcript`]). False from an older
    /// hub.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub in_transcript: bool,
}

impl SteerFolded {
    /// Steers folded with no channel of their own: what the hub, a routine,
    /// another thread or the member in the app sent.
    pub fn plain(thread: ThreadId, text: String, by: Actor, mentions: Vec<crate::mention::TurnMention>, after: Option<String>) -> SteerFolded {
        SteerFolded {
            thread,
            text,
            by,
            mentions,
            after,
            via: None,
            via_id: None,
            via_from: None,
            via_group: None,
            via_event: Default::default(),
            attachments: Vec::new(),
            front: false,
            failed: false,
            via_reply_to: None,
            via_reply_to_text: None,
            via_parts: Vec::new(),
            via_unproven: false,
            via_from_name: None,
            from_routine: None,
            local_key: false,
            attached: None,
            opened_file: false,
            coalesced_ids: Vec::new(),
            coalesced_from: Vec::new(),
            sent_at: None,
            in_transcript: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadSeen {
    pub thread: ThreadId,
    /// The revision the member has seen the thread at.
    pub rev: Revision,
}

// --------------------------------------------------------------------- wake

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WakeSet {
    #[serde(default)]
    pub id: Option<WakeId>,
    pub target: WakeTarget,
    /// When it fires, in epoch milliseconds.
    #[serde(default)]
    pub due_at: Option<Millis>,
    /// The name of an event that fires it.
    #[serde(default)]
    pub event: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnWake {
    pub wake: WakeId,
}

// ------------------------------------------------------------------ routine

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineCreate {
    #[serde(default)]
    pub id: Option<RoutineId>,
    pub scope: Scope,
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub note: String,
    #[serde(default)]
    pub reads: Option<Reads>,
    pub when: RoutineWhen,
    pub does: RoutineDoes,
    #[serde(default, deserialize_with = "null_as_default")]
    pub settings: RoutineSettings,
    // Gate-first: a routine that polls or watches on a schedule puts its
    // check in a zero-LLM `gate`, so a poll that finds nothing wakes no one
    // and spends no tokens. The gate exits non-zero on any API, auth or
    // runtime error (a loud, failed run; never an empty stdout), prints
    // nothing (or `{"skip": true}`; exit 1 in `exit_code` mode) only when
    // there is genuinely nothing new, and never advances a cursor itself:
    // the run that handles the work does. (`routine_script::RoutineGate`;
    // its doc comment's first paragraph is what a model reads, held short
    // for `hub/tests/tool_budgets.rs`.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<crate::routine_script::RoutineGate>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineUpdate {
    pub routine: RoutineId,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub reads: Option<Reads>,
    #[serde(default)]
    pub when: Option<RoutineWhen>,
    #[serde(default)]
    pub does: Option<RoutineDoes>,
    #[serde(default)]
    pub settings: Option<RoutineSettings>,
    /// Set, `null` to clear, or left out.
    // A change to any program it runs (watcher, gate or script) a thread
    // applies only on the member's direct word (`setting::by_thread`): else
    // the member is asked.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::routine_script::set_or_clear")]
    pub gate: Option<Option<crate::routine_script::RoutineGate>>,
}

/// The hub says something sets off a routine that runs on events: a record
/// event an `on` routine names, or a line its watcher printed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineTriggerEvent {
    pub routine: RoutineId,
    /// The event's name; for a watcher, `watch`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub event: String,
    /// What it carries, cut to 64 KiB at a character boundary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<String>,
    /// The record event, by its place in the history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<u64>,
    /// The event came from a routine's run: it never sets off a routine
    /// (invariant 9).
    #[serde(default, deserialize_with = "null_as_default")]
    pub origin_is_routine: bool,
    /// The event's parts an `on` routine's filter matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_kind: Option<String>,
}

/// A run's gate ended, read by `evaluate_gate_result` where it ran.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineGateFinished {
    pub run: RunId,
    pub evaluation: crate::routine_script::GateEvaluation,
    /// How long it ran.
    #[serde(default, deserialize_with = "null_as_default")]
    pub gate_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// True when the stage could not complete because of node/hub infrastructure
    /// (updating, offline, disconnected, restarted, or unresponsive node) rather
    /// than a routine script/config fault: the run still records `failed` with its
    /// diagnostic error, but does not increment `row.failures`, consume `runs`/
    /// `since_on`, wake `on_error`, or auto-disable the routine.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub infra: bool,
}

/// A run's script ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineScriptFinished {
    pub run: RunId,
    /// None: a signal ended it.
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub timed_out: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub duration_ms: u64,
    /// One line it said of itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// What it said when it failed (its stderr's tail).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// As [`RoutineGateFinished::infra`].
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub infra: bool,
}

/// How a routine's watcher stands, as the node supervising it says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineWatchStateChanged {
    pub routine: RoutineId,
    pub report: crate::routine_script::RoutineWatchReport,
}

/// A connection removed, and what becomes of the routines that read
/// through it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConnectionRemove {
    pub connection: ConnectionId,
    /// Needed while routines read through it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub then: Option<RemoveThen>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RemoveThen {
    /// Remove the routines that read through it.
    Purge,
    /// Keep them, off.
    Keep,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnRoutine {
    pub routine: RoutineId,
}

/// The hub starts a routine's run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RunStart {
    #[serde(default)]
    pub id: Option<RunId>,
    pub routine: RoutineId,
    /// Asked for by `routine.run_now`, not due.
    #[serde(default, deserialize_with = "null_as_default")]
    pub asked: bool,
    /// The event that set it off, for a routine `on` an event: its place in
    /// the history.
    #[serde(default)]
    pub cause: Option<u64>,
}

/// A run ended: `ok` or `failed`. A test run's result is `test` whatever is
/// given.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RunEnd {
    pub run: RunId,
    pub result: RunResult,
    #[serde(default, deserialize_with = "null_as_default")]
    pub counts: RunCounts,
    /// One line.
    #[serde(default, deserialize_with = "null_as_default")]
    pub summary: String,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub items: Vec<ItemId>,
    /// Where it stopped reading. Kept only from a run that is not a test.
    #[serde(default)]
    pub position: Option<String>,
}

/// A slot a routine could not run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RunMissed {
    pub routine: RoutineId,
    pub why: String,
}

/// What the hub found of a connection (its reader, CLI or MCP server), at a
/// version. The record keeps when it was checked and, unless `ok`, why.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConnectionChecked {
    pub connection: ConnectionId,
    pub version: u32,
    pub state: ConnectionState,
    #[serde(default)]
    pub reason: Option<String>,
}

/// How a Git account was found: its CLI signed in on its node, or its
/// secret good.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GitAccountChecked {
    pub git_account: GitAccountId,
    pub state: GitAccountState,
    #[serde(default)]
    pub reason: Option<String>,
}

/// A pull request as the forge has it now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PrChecked {
    pub pr_link: PrLinkId,
    pub state: PrState,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    /// Whether its head branch is in another repository than the one it
    /// merges into (a fork's pull request); none when the forge did not say.
    #[serde(default)]
    pub fork: Option<bool>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub checks: Vec<PrCheck>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub reviews: Vec<PrReview>,
}

// ---------------------------------------------------- connection and source

/// A new integration: a reader script, a CLI or an MCP server on a node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConnectionMake {
    #[serde(default)]
    pub id: Option<ConnectionId>,
    pub name: String,
    /// Its `#!` text, or where it is kept. Needed for a reader; a CLI or
    /// an MCP server may leave it out.
    #[serde(default, deserialize_with = "null_as_default")]
    pub reader: String,
    pub runs_on: RunsOn,
    /// What it can read, report and do, and what it needs.
    #[serde(default, deserialize_with = "null_as_default")]
    pub declares: Declares,
    /// The name of a credential in the hub's store. Never the value.
    #[serde(default)]
    pub credential: Option<String>,
    /// What kind of integration it is (`email`, `calendar`). Left out, it
    /// is worked out from what it declares.
    #[serde(default)]
    pub kind: Option<String>,
    /// How it runs: a reader script (left out), a CLI (preferred) or an MCP server.
    #[serde(default, deserialize_with = "null_as_default")]
    pub backend: ConnectionBackend,
    /// One line on what it is for.
    #[serde(default)]
    pub summary: Option<String>,
    /// When to use it, in plain words: propose it with the integration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_when: Option<String>,
    /// Who may use it. Left out: a project thread's project, else everywhere. Wider asks the
    /// member; `threads` left out is `all_outside`: name `threads: {kind: none}`.
    ///
    /// Who may use it. Left out: a project's thread makes it for its
    /// project alone; the member, or a thread wholly outside projects, for
    /// everywhere. Named by a project's thread, a reach beyond its project
    /// is asked of the member. A reach's `threads` left out is
    /// `all_outside` (every thread outside projects), which is beyond a
    /// project: name `threads: {kind: none}` to keep it to the project.
    #[serde(default)]
    pub reach: Option<Reach>,
    /// The reader's text, word for word, beside its kept `reader`
    /// (`sha256:`): set by the hub alone, as it keeps the text, so the
    /// member's ask on a thread's reader leads with what would run. Never
    /// kept in a row or a replay; anything a caller sends here is dropped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub reader_text: Option<String>,
}

/// A new version of an integration: a new reader, backend or description.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConnectionUpdate {
    pub connection: ConnectionId,
    /// Its `#!` text, or where it is kept. Needed for a reader; a CLI or
    /// an MCP server may leave it out.
    #[serde(default, deserialize_with = "null_as_default")]
    pub reader: String,
    #[serde(default)]
    pub declares: Option<Declares>,
    #[serde(default)]
    pub runs_on: Option<RunsOn>,
    /// A new kind; empty, it is worked out from what it declares again.
    #[serde(default)]
    pub kind: Option<String>,
    /// A new backend: a reader script, a CLI or an MCP server.
    #[serde(default)]
    pub backend: Option<ConnectionBackend>,
    /// A new one-line summary; empty clears it.
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_when: Option<String>,
    /// The reader's text, word for word, beside its kept `reader`
    /// (`sha256:`): set by the hub alone, as it keeps the text, so the
    /// member's ask on a thread's reader leads with what would run. Never
    /// kept in a row or a replay; anything a caller sends here is dropped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub reader_text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnConnection {
    pub connection: ConnectionId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SourceAdd {
    pub node: NodeId,
    pub path: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub name: String,
    pub format: SourceFormat,
    /// The project its sessions belong to, so that they follow its memory
    /// switch; none, the workspace's.
    #[serde(default)]
    pub project: Option<ProjectId>,
}

/// Memory answered a question. The hub writes it down.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Recalled {
    #[serde(default)]
    pub id: Option<RecallId>,
    pub question: String,
    /// The member, or a thread.
    pub by: Actor,
    pub answer: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub from: Vec<RecalledFrom>,
}

/// What the hub found when it read a source.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SourceRead {
    pub node: NodeId,
    pub path: String,
    pub sessions: u64,
    pub indexed: u64,
    pub state: SourceState,
    /// How many of its sessions the hub holds whole, entries and all; none,
    /// as it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ingested: Option<u64>,
    /// How many its node could not read whole: they are read from the node
    /// when opened, and tried again; none, as it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreadable: Option<u64>,
    /// How many folders (or entries) under it its node could not read (a
    /// permission it lacks, a read interrupted twice): the sessions in them
    /// are not read; none, as it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreadable_folders: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SourceRemove {
    pub node: NodeId,
    pub path: String,
}

/// Read a folder of past sessions again, as it is now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SourceRescan {
    pub node: NodeId,
    pub path: String,
    /// Every file read again, not only those whose size or time changed.
    #[serde(default, deserialize_with = "null_as_default")]
    pub full: bool,
}

// ---------------------------------------------------------------------- git

/// An account on a Git forge. A CLI keeps its own token on its node, and an
/// app sign-in names the secret kept for it; a token pasted in Settings
/// (`token`) is kept by the hub, never written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GitAccountAdd {
    #[serde(default)]
    pub id: Option<GitAccountId>,
    pub forge: Forge,
    /// Left out, the forge's own (`github.com`, `gitlab.com`); a Forgejo
    /// or other forge names it, or gives `base_url`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub host: String,
    /// For a forge not at its host's root, or `other`: its https address.
    #[serde(default)]
    pub base_url: Option<String>,
    pub login: String,
    pub sign_in: GitSignIn,
    /// The forge's token, as the member pasted it in Settings, for an app
    /// sign-in. The hub takes it out before the command is applied, keeps
    /// it under a `git:` name it picks and names that in `sign_in`: it is
    /// never written (not serialized), not in the schema (no tool sends it)
    /// and not shown by `Debug`.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub token: Option<crate::dictation::PastedKey>,
}

/// What is given changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GitAccountUpdate {
    pub git_account: GitAccountId,
    #[serde(default)]
    pub login: Option<String>,
    #[serde(default)]
    pub sign_in: Option<GitSignIn>,
    /// A new token, pasted in Settings: kept by the hub as for
    /// `git_account.add`, never written.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub token: Option<crate::dictation::PastedKey>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnGitAccount {
    pub git_account: GitAccountId,
}

/// Ties a pull request to an item or a thread.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PrLinkAdd {
    #[serde(default)]
    pub id: Option<PrLinkId>,
    /// `owner/name`.
    pub repo: String,
    pub number: u64,
    #[serde(default, deserialize_with = "null_as_default")]
    pub url: String,
    /// Left out, the account the project links the repo to.
    #[serde(default)]
    pub git_account: Option<GitAccountId>,
    #[serde(default)]
    pub item: Option<ItemId>,
    /// Left out with no item: the thread that sends it.
    #[serde(default)]
    pub thread: Option<ThreadId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnPrLink {
    pub pr_link: PrLinkId,
}

// ----------------------------------------------- resource, place, provider

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ResourceAdd {
    #[serde(default)]
    pub id: Option<ResourceId>,
    pub name: String,
    pub at_once: u32,
    #[serde(default)]
    pub stock: Option<Stock>,
    /// Who may take it or wait on it. Left out: a project's thread's
    /// resource reaches only that project; anyone else's, everywhere.
    #[serde(default)]
    pub reach: Option<Reach>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ResourceUpdate {
    pub resource: ResourceId,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub at_once: Option<u32>,
    #[serde(default)]
    pub stock: Option<Stock>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnResource {
    pub resource: ResourceId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ResourceTake {
    pub resource: ResourceId,
    /// Who takes it. Left out, it is the calling thread.
    #[serde(default)]
    pub by: Option<Runner>,
    /// How long the hold lasts, in milliseconds. Left out, until given back.
    #[serde(default)]
    pub lease: Option<Millis>,
    /// How much of its stock is used up.
    #[serde(default)]
    pub amount: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ResourceGiveBack {
    pub resource: ResourceId,
    #[serde(default)]
    pub by: Option<Runner>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlaceAdd {
    #[serde(default)]
    pub id: Option<PlaceId>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub provider: String,
    pub name: String,
    /// Hub or node. Left out, a node.
    #[serde(default, deserialize_with = "null_as_default")]
    pub kind: PlaceKind,
    #[serde(rename = "where")]
    pub location: Where,
    pub at_once: u32,
    pub when_full: WhenFull,
    /// How long an idle thread is kept there. Left out, the place's own way.
    #[serde(default)]
    pub keeps_idle: Option<Millis>,
    /// How a harness there is updated. Left out, a member is asked
    /// first.
    #[serde(default)]
    pub updates: Option<Updates>,
    /// The provider's region it runs in (`fra1`), where it has one.
    #[serde(default)]
    pub region: Option<String>,
    /// Whose threads it runs. Left out, everywhere.
    #[serde(default)]
    pub reach: Option<Reach>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlaceUpdate {
    pub place: PlaceId,
    #[serde(default)]
    pub name: Option<String>,
    /// Hub or node.
    #[serde(default)]
    pub kind: Option<PlaceKind>,
    #[serde(default)]
    pub at_once: Option<u32>,
    #[serde(default)]
    pub when_full: Option<WhenFull>,
    #[serde(default)]
    pub state: Option<PlaceState>,
    #[serde(default)]
    pub keeps_idle: Option<Millis>,
    #[serde(default)]
    pub updates: Option<Updates>,
    /// Set to empty `keeps_idle`, so the place's own way holds again.
    #[serde(default, deserialize_with = "null_as_default")]
    pub clear_keeps_idle: bool,
    /// Its provider's region. Empty text clears it.
    #[serde(default)]
    pub region: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnPlace {
    pub place: PlaceId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProviderInstall {
    pub name: String,
    #[serde(default)]
    pub settings: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnProvider {
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProviderAdd {
    /// `decisions`: a provider of decision models.
    pub kind: crate::rows::ProviderKind,
    pub name: String,
    /// Where it is reached, `https://`; its decisions are at
    /// `{base_url}/decisions`.
    pub base_url: String,
    /// The name its key is kept under, from the secret form. Never the
    /// key itself.
    pub key_ref: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetDecisionModel {
    /// The decision model, by its name at the provider. Empty clears it.
    pub model: String,
    /// The decisions provider it is reached through, by its name: one added
    /// already (`provider_add`).
    #[serde(default, deserialize_with = "null_as_default")]
    pub provider: String,
}

// -------------------------------------------------------------------- queue

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnQueued {
    /// The thread or job that waits.
    pub who: Runner,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct QueueMove {
    pub who: Runner,
    /// What it now waits for.
    pub to: Capacity,
}

// ---------------------------------------------------------- job, page, note

/// The most characters of a job's command: the record refuses a longer
/// one, and `job_start`'s schema says so (`maxLength`).
pub const JOB_COMMAND_MOST: usize = 8_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(transform = thread_left_out)]
pub struct JobStart {
    #[serde(default)]
    pub id: Option<JobId>,
    pub thread: ThreadId,
    /// Runs under /bin/sh: wrap bashisms (pipefail) in bash -lc '…'. Over 8,000 characters: use a file.
    #[schemars(length(max = JOB_COMMAND_MOST))]
    pub command: String,
    /// The thread's own only. Not with `sandbox`.
    #[serde(default)]
    pub place: Option<PlaceId>,
    // Run it in a sandbox, not on the thread's machine (`JobSandbox` says
    // so itself, all a model reads of it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<crate::sandbox_jobs::JobSandbox>,
    /// Env var to a kept secret's name (`{"KEY": "name"}`), never shown.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "BTreeMap::is_empty")]
    pub secrets: BTreeMap<String, String>,
    /// Approved ask giving a login in `secrets` its password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_ask: Option<AskId>,
    /// Wake the thread once it ends (default).
    // The default is a thread's own: a job the member starts himself wakes
    // nobody unless this says so (`reduce::job::start`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify_on_end: Option<bool>,
    /// Another machine (id or name, `places_list`) allowing remote commands. Not with `sandbox`.
    // A name too (`hub::tools::job_node_named` makes it the id before the
    // record reads it): the schema says a string, never the id's pattern,
    // so a harness that checks its input sends a name as given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub node: Option<NodeId>,
    /// To run in (absolute or `~/...`); remote default: home. Not with `sandbox`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Run only if already allowed: never asks.
    // Left out of what is sent and kept while false, so a job asked before
    // it was and one that says `false` read as the same (`said_himself`).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "is_false")]
    pub if_allowed: bool,
}

/// `job_start`'s schema says no `thread` as required (Hill-Climb Wave
/// 5C): a thread that leaves it out runs the job as its own, the hub
/// filling it in before the record reads the call (`hub::tools`,
/// `job_start_filled`), so a strict client (Pi's Ajv) never refuses one
/// without it. What the record takes is unchanged.
fn thread_left_out(schema: &mut schemars::Schema) {
    if let Some(serde_json::Value::Array(required)) = schema.get_mut("required") {
        required.retain(|name| name.as_str() != Some("thread"));
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnJob {
    // B95: also read as `id`, the key `job_start` answers with. Not in the schema.
    #[serde(alias = "id")]
    pub job: JobId,
}

/// `consult.cancel`: an in-flight `consult_model` stopped, by its id, or
/// every one running for a thread. Done by the hub, never the record.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConsultCancel {
    /// The consult to cancel (`cst_…`), as `consult_model` returns it.
    ///
    /// Also read as `id` or `consult`.
    #[serde(default, alias = "id", alias = "consult", skip_serializing_if = "Option::is_none")]
    pub consult_id: Option<String>,
    /// Cancel every consult running for this thread (with `consult_id`:
    /// only that one, and only if it is this thread's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
}

/// `consult.pause`: a running `consult_model` paused by its id, as a
/// client's Pause on its card asks: its node stops its turn where it stands
/// and keeps its session for a follow-up. Done by the hub, never the
/// record; never a cancel (`consult.cancel`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConsultPause {
    /// The consult to pause (`cst_…`), as `consult_model` returns it.
    ///
    /// Also read as `id` or `consult`.
    #[serde(alias = "id", alias = "consult")]
    pub consult_id: String,
    /// Only this turn of it (1 for its first): refused, nothing paused,
    /// where another turn of it runs now, so a press on Turn 1's card sent
    /// late never pauses Turn 2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<u32>,
}

/// What the hub saw of a job on its node: it started, or it ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct JobStateSet {
    pub job: JobId,
    pub state: JobState,
    #[serde(default)]
    pub exit_code: Option<i32>,
    /// Why it failed or stopped, in words.
    #[serde(default)]
    pub reason: Option<String>,
    /// Where a sandbox job runs and why, once it has a provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<crate::sandbox_jobs::JobPlacement>,
    /// On its end: how many bytes it printed in all.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "is_zero_u64")]
    pub output_bytes: u64,
    /// On a failure: the last of what it printed, already redacted, at
    /// most [`crate::JOB_ENDED_TAIL_BYTES`] bytes on a character boundary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tail: Option<String>,
    /// The sandbox a job made and keeps (`sandbox.keep`), once made. Said of
    /// an ended job too, with where it is (`placement`), where its row names
    /// none: it ended before the record was told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_id: Option<String>,
    /// The sandbox it kept is destroyed. Said of an ended job too, in its
    /// own end state again, when its sandbox is destroyed after it ended.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub sandbox_destroyed: bool,
}

fn is_zero_u64(n: &u64) -> bool {
    *n == 0
}

/// `hub.sandbox_destroying`: the hub is about to ask a provider to destroy
/// the sandbox `job` kept (`destroying`), or that ask failed and the
/// sandbox is still there (`!destroying`). Marked, no job is started in it
/// nor is it previewed until it is said destroyed or the mark is cleared;
/// refused while a job is queued or running in it, so a job is never
/// started in a sandbox being destroyed, nor one destroyed under a job.
/// Refused too while another destroy's mark holds (`being destroyed
/// already`). A mark never cleared (a hub that stopped mid-destroy) lapses
/// after [`crate::SANDBOX_DESTROYING_HOLD_MS`] (10 minutes).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxDestroying {
    pub job: JobId,
    pub destroying: bool,
}

/// `hub.job_observed`: a thread read the output of a job that has ended
/// (`job_output`), so what would still wake it for that end is let go.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct JobObserved {
    pub job: JobId,
    pub thread: ThreadId,
    /// The turn whose call answered it (an `op_wait`, `op_cancel` or
    /// `job_start` that waited), when one did: skipped once that turn no
    /// longer runs, so a wait its node let go never takes the end from a
    /// later turn. Left out (`job_output`, or an older hub): unchecked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnId>,
}

/// `hub.peer_observed`: a thread's `op_wait` (or `op_cancel`) answered it
/// what came back for a question it asked a peer, whose answer the record
/// had queued as a message for it (its asking turn was over). That message
/// leaves its queue if no turn has taken it yet, so the thread is told it
/// once: `Done` when one was let go, `Skipped` when none waits.
///
/// Also what `hub.peer_reading` is given, before such a call answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PeerObserved {
    pub asker: ThreadId,
    /// The question's bare id, as the record keeps it.
    pub question: String,
    /// The turn whose call answered it, when one did: skipped once that
    /// turn no longer runs (it ended, held work between turns, or a later
    /// turn took its place), so the message stays to wake the thread. Left
    /// out (an older hub, or a call made between turns): the asker need
    /// only run or hold work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnId>,
}

/// `hub.cancel_peer`: the thread that asked a peer a question withdrew it
/// (`op_cancel` of its `pa_` handle). The question leaves the peer's open
/// questions (and its queue, where it still waits there for a turn of its
/// own), the asker's wait on it ends, and it comes back unanswered marked
/// `self_cancelled`, so the asker is never told what it did itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CancelPeer {
    pub asker: ThreadId,
    /// The question's bare id, as the record keeps it.
    pub question: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `hub.card_action`: what a card's viewers sent, on its way to the card's
/// thread as a message of the hub's own, queued for a turn as `thread.send`
/// queues one. A thread the hub auto-settled is brought back for it first,
/// in the same write; one settled by hand, or in an archived project,
/// refuses it. No other word of the hub's brings a settled thread back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CardActionTold {
    pub thread: ThreadId,
    /// The whole message, its viewers' words already fenced as untrusted.
    pub text: String,
}

/// How replies and asks are read aloud when Play is pressed: a voice by
/// its name (as the device's speech lists it; none, the device's own) and
/// a speed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetReadAloud {
    #[serde(default)]
    pub voice: Option<String>,
    /// From 0.5 to 2; 1 is the voice's own.
    #[serde(default)]
    pub rate: Option<f32>,
    /// After reading, listen for a spoken answer. On unless set off.
    #[serde(default)]
    pub listen_after: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageCreate {
    #[serde(default)]
    pub id: Option<PageId>,
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub thread: Option<ThreadId>,
    pub title: String,
    /// A free string: `markdown`, `html`, `text`...
    #[serde(default, deserialize_with = "null_as_default")]
    pub kind: String,
    /// The first version's content. The hub keeps it and gives the record
    /// only where it is kept (`blob`); the record never holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// Where the first version's content is kept, as the hub names it.
    /// Left out when `content` is given.
    #[serde(default, deserialize_with = "null_as_default")]
    pub blob: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub inline: bool,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageAddVersion {
    // B95: also read as `id`, the key `page_create` answers with. Not in the schema.
    #[serde(alias = "id")]
    pub page: PageId,
    /// The new version's content; the hub keeps it, as for `page.create`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub blob: String,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageSignOff {
    pub page: PageId,
    pub version: u32,
}

// The message board's arguments are in `crate::board`.

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoteAdd {
    #[serde(default)]
    pub id: Option<NoteId>,
    pub page: PageId,
    // Left out or 0: the newest. (Plain comments here: a doc comment is
    // sent to every worker with the tool's schema.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    // Needed by a highlight and a drawing.
    #[serde(default, deserialize_with = "null_as_default")]
    pub anchor: String,
    pub kind: NoteKind,
    // A drawing may say nothing.
    #[serde(default, deserialize_with = "null_as_default")]
    pub body: String,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoteAddress {
    pub note: NoteId,
    // Left out or 0: the newest; never older than the note's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub how: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub outcome: NoteAddressOutcome,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NoteAddressOutcome {
    #[default]
    Addressed,
    Dismissed,
}

// ------------------------------------------------------ channel and contact

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelAdd {
    pub name: String,
    /// Which adapter serves it. Left out for a plugin's channel: the
    /// plugin's id.
    #[serde(default, deserialize_with = "null_as_default")]
    pub kind: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub settings: ChannelSettings,
    /// The installed plugin that runs it, by its id.
    #[serde(default)]
    pub plugin: Option<String>,
    /// Each of the plugin's auth names, to the name of a kept secret.
    #[serde(default, deserialize_with = "null_as_default")]
    pub secrets: Vec<SecretName>,
    // Refused: only the hub runs channels, so one set to a place would
    // stop. Still read, so whoever sends it is told why, and kept out of
    // the tools' schemas.
    #[serde(default)]
    #[schemars(skip)]
    pub place: Option<PlaceId>,
    /// The member's assistant line.
    #[serde(default, deserialize_with = "null_as_default")]
    pub assistant: bool,
    /// The channel's own line: the number it sends from, the speaker it
    /// speaks on.
    #[serde(default)]
    pub own_address: Option<ChannelAddress>,
    /// The member's own address on it: what he writes from.
    #[serde(default)]
    pub member_address: Option<ChannelAddress>,
    #[serde(default)]
    pub style: Option<ChannelStyle>,
    // Added by a setup screen and not finished yet: closed to everyone but
    // the member until `channel.update` sets it false. (Plain comments: a
    // doc comment is sent to every worker with the tool's schema.)
    #[serde(default, deserialize_with = "null_as_default")]
    pub setting_up: bool,
}

/// Each field left out stays as it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelUpdate {
    pub channel: String,
    #[serde(default)]
    pub settings: Option<ChannelSettings>,
    #[serde(default)]
    pub secrets: Option<Vec<SecretName>>,
    // Refused, unless it is the place the channel has already (set before
    // places were refused, and sent back by an app's settings form): only
    // the hub runs channels. Kept out of the tools' schemas.
    #[serde(default)]
    #[schemars(skip)]
    pub place: Option<PlaceId>,
    /// Moves a channel an older version set to a place, which stopped it,
    /// back to the hub, the only one that runs channels.
    #[serde(default, deserialize_with = "null_as_default")]
    pub clear_place: bool,
    #[serde(default)]
    pub assistant: Option<bool>,
    #[serde(default)]
    pub own_address: Option<ChannelAddress>,
    #[serde(default)]
    pub member_address: Option<ChannelAddress>,
    // Whether it is still being set up (`channel.add`'s `setting_up`).
    #[serde(default)]
    pub setting_up: Option<bool>,
    // Another installed plugin to run it, by its id: only while it is
    // being set up, or before anything went in or out on it and no contact
    // is reached on it. Its own addresses and health start over.
    #[serde(default)]
    pub plugin: Option<String>,
}

/// Tries what was pasted for a channel before any of it is kept: the
/// plugin, run on its own in a throwaway folder, signs in and says how it
/// would be. Nothing is written, to the record or to the key store.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelCheck {
    /// The installed plugin, by its id.
    pub plugin: String,
    /// The channel being changed, when it is one already: a secret left
    /// blank is its kept one.
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub settings: ChannelSettings,
    /// Each of the plugin's auth names, with the value pasted (never
    /// written, shown or offered to a tool).
    #[serde(default, deserialize_with = "null_as_default")]
    pub secrets: Vec<SecretName>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnChannel {
    pub channel: String,
}

/// A channel's style: any preset on any channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelStyleSet {
    pub channel: String,
    /// Left out: `texting`, the default.
    #[serde(default)]
    pub style: Option<ChannelStyle>,
}

/// A contact's own style on a channel they have an address on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ContactChannelStyleSet {
    pub contact: ContactId,
    pub channel: String,
    /// Left out: the channel's.
    #[serde(default)]
    pub style: Option<ChannelStyle>,
}

/// A contact's voice on a channel whose plugin lists voices.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ContactChannelVoiceSet {
    pub contact: ContactId,
    pub channel: String,
    /// A voice the plugin lists, by its name. Left out: the plugin's own.
    #[serde(default)]
    pub voice: Option<String>,
}

/// How Pill cards reach a contact on a channel they have an address on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ContactChannelCardsSet {
    pub contact: ContactId,
    pub channel: String,
    /// `auto`, `native_card` or `plain_link`. Left out: `auto`.
    #[serde(default)]
    pub cards_mode: Option<crate::cards::CardsMode>,
    /// Whether they have the line's iMessage card app. Left out: as it is.
    #[serde(default)]
    pub cards_app_installed: Option<bool>,
}

/// A message sent on a channel, by the sender's own choice: nothing a
/// turn ends with goes out on a channel by itself. To whom: the thread's
/// own correspondent (where its last message on a channel came from), a
/// contact by id or name, or the member on his assistant line. A message
/// to another person's agent is a message to the contact who is that
/// agent; their answer comes back to the thread that wrote to them last.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelSend {
    /// The channel, by its name. Left out: the one the thread replies on
    /// when the recipient is reached there, else the first the contact
    /// has an address on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// Who it goes to: a contact's id (`ctc_...`) or name, or `member` (his assistant line).
    /// Left out: whoever the thread's last channel message came from.
    ///
    /// Who it goes to: a contact's id (`ctc_...`) or name, or `member` for
    /// the member on his assistant line. Left out: whoever the thread's
    /// last message on a channel came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// What is sent, in order. On a channel written in `texting` each is
    /// its own message; every other style sends them as one.
    #[serde(default, deserialize_with = "null_as_default")]
    pub messages: Vec<String>,
    /// Files: `att_...` ids, card ids (`crd_...`) or paths on the thread's machine it may read. Its
    /// line refuses a type it cannot carry; at most ten.
    ///
    /// Files sent with it: an attachment id (`att_...`, from `render_image`
    /// or a channel), or a file's path on the thread's own machine (in its
    /// folder, or absolute inside what it may read), read there by the hub.
    /// The line's plugin uploads them; one of a type its line cannot carry
    /// (read from its bytes) is refused with why. To the owner, one too
    /// large for the line, or past ten in one send, goes by its path in the
    /// words instead; a contact's conversation is held to the line's size
    /// (25 MiB at most) and ten files.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<String>,
    /// The provider's id (`[id: ...]`) of a message it answers, threaded where the channel
    /// threads replies. Several messages: one send each, each with its `reply_to`.
    ///
    /// The provider's id of a message it answers, threaded onto it where
    /// the channel's plugin threads replies: any `[id: ...]` heard or sent
    /// in this conversation. To answer several messages one by one, send
    /// once for each, each with its own `reply_to`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    /// Tappable choices (1 to 16 short, different labels) where the channel shows buttons; a
    /// tap comes back as the label. Only with `messages` or `attachments`.
    ///
    /// Tappable choices under the message, where the channel's plugin
    /// shows buttons there: 1 to 16 short labels, each different. A tap
    /// comes back as a message whose words are the label. Only with
    /// something sent (`messages` or `attachments`).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
}

/// A message this thread sent on a channel, given new words (and new
/// choices, or none), where the channel's plugin edits there. Named by the
/// id `channel.send` answered with; only a message the thread itself sent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelEdit {
    /// The provider's id of the message, as `channel.send` answered it
    /// (`message_ids`).
    pub message_id: String,
    /// Its new words.
    pub text: String,
    /// Its choices now, as `channel.send`'s; left out, none.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
}

/// A message this thread sent on a channel, taken back, where the
/// channel's plugin deletes there. Named by the id `channel.send`
/// answered with; only a message the thread itself sent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelUnsend {
    /// The provider's id of the message, as `channel.send` answered it
    /// (`message_ids`).
    pub message_id: String,
}

/// The tapbacks a message takes on the In-app channel, by name.
pub const IN_APP_TAPBACKS: &[&str] = &["love", "like", "dislike", "laugh", "emphasize", "question"];

/// A message the member texts his assistant on the In-app channel: into
/// his assistant thread at once, as a message on any of his lines lands,
/// with no plugin between. Only the member's own In-app channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelInAppSend {
    /// The In-app channel, by its name.
    pub channel: String,
    /// Its words; empty for a message that is only files.
    #[serde(default, deserialize_with = "null_as_default")]
    pub text: String,
    /// Kept files (`att_…` from `attachment.upload`) sent with it, at most ten.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<AttachmentId>,
    /// The id of the message it answers there (`inapp_…`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    /// The app's own id for it, said back in the feed so an echo drawn
    /// before the hub answered is matched to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_msg_id: Option<String>,
    /// What the hub keeps of each file named in `attachments`, in order.
    /// Filled by the hub; anything sent is replaced.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub stored: Vec<crate::assistant::AttachmentMeta>,
}

/// A tapback the member puts on (or takes off) a message on his In-app
/// channel: his assistant's, or his own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelInAppReact {
    /// The In-app channel, by its name.
    pub channel: String,
    /// The message, by its id there (`inapp_…`).
    pub message_id: String,
    /// A tapback by name: `love`, `like`, `dislike`, `laugh`, `emphasize`
    /// or `question`; or one emoji.
    pub emoji: String,
    /// Take it off instead.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub remove: bool,
}

/// A reaction to a message on a channel (a tapback on iMessage), where the
/// channel's plugin sends reactions. To whom, and on which channel, as
/// `channel.send` resolves them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelReact {
    /// The channel, by its name. Left out: as `channel.send`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// Whose message: as `channel.send`'s `to`. Left out: whoever the
    /// thread's last channel message came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// An emoji, or a tapback by name: `love`, `like`, `dislike`, `laugh`,
    /// `emphasize`, `question`.
    pub emoji: String,
    /// The provider's id of the message (`[id: ...]` on a message). Left
    /// out: the last message that came in from whoever the thread answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
}

/// A request that someone share their location with a channel's line
/// (1:1 only, never a group), where its plugin requests locations. To
/// whom, and on which channel, as `channel.send` resolves them, under the
/// same checks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelLocationRequest {
    /// The channel, by its name. Left out: the line the thread answers on, else the one line that requests locations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// Whom: a contact (id or name) or `member`. Left out: whoever the thread answers, else the member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// What became of a message recorded as sent on a channel: how many of
/// the messages it went out as did, and why the rest did not.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelSendFailed {
    pub channel: String,
    /// The thread that sent it, if a thread did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// The id of the `channel.send` command it was.
    pub send: String,
    /// How many went out, of how many.
    #[serde(default, deserialize_with = "null_as_default")]
    pub sent: u32,
    #[serde(default, deserialize_with = "null_as_default")]
    pub of: u32,
    /// The messages that did not go out, in order.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub unsent: Vec<String>,
    pub reason: String,
    /// It stopped at a message the provider may or may not have taken:
    /// never told to be sent again blind, whatever `reason` says.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub uncertain: bool,
    /// Where it went: the address its messages went to (a group's for a
    /// group). With `ids`, what of it the thread may edit or take back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<ChannelAddress>,
    /// The provider's ids of the messages that did go out, in order.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<String>,
    /// What each of those said, beside its id in `ids`
    /// ([`ChannelDelivered::previews`]).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub previews: Vec<String>,
}

/// A message recorded as sent on a channel went out, all of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelDelivered {
    pub channel: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// The id of the `channel.send` command it was.
    pub send: String,
    /// How many messages it went out as.
    pub sent: u32,
    /// Where it went: the address its messages went to (a group's for a
    /// group). With `ids`, what the thread may edit or take back later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<ChannelAddress>,
    /// The provider's ids of the messages it went out as, in order.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<String>,
    /// What each of those said, beside its id in `ids` (a file's name for
    /// a file): kept as a short preview, so a reply to one is told what it
    /// answers. Shorter than `ids` where the hub could not say.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub previews: Vec<String>,
}

/// A message a channel received, in words: the hub writes a voice note
/// down before it sends this.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelReceived {
    pub channel: String,
    pub from: ChannelAddress,
    /// Its words; empty for a message that is only attachments.
    #[serde(default, deserialize_with = "null_as_default")]
    pub text: String,
    /// When it was sent.
    pub at: Millis,
    /// The provider's id for it (plugin spec 2): held messages and
    /// reveals name it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// A 1:1 or a group (spec 2). Left out: 1:1.
    #[serde(default, deserialize_with = "null_as_default")]
    pub conversation: crate::assistant::Conversation,
    /// Only `message` starts a turn.
    #[serde(default, deserialize_with = "null_as_default")]
    pub event: crate::assistant::InboundEvent,
    /// Attachments, by reference: never fetched by the hub.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<crate::assistant::InboundPart>,
    /// Attachments already stored on the conversation's place (by the hub,
    /// through the plugin's `fetch_media`, for a known contact).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<crate::assistant::AttachmentMeta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<crate::assistant::Transport>,
    /// The sender's name as the line gives it, if it does: matched against
    /// name-only pre-approvals, which never approve by it alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_name: Option<String>,
    /// The sender's public handle on the line (Telegram's `@username`),
    /// as the provider vouches for it beside `from`, never taken from the
    /// name they show: only a waiting pre-approval by handle on the line
    /// matches it, and the contact it makes keeps `from`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_handle: Option<String>,
    /// The provider's id of the message this one answers, when the line
    /// says (a reply, or a tap on a button under it): an ask's reply is
    /// matched to the prompt it answers by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    /// What the message it answers said, where the line quotes it (a
    /// Telegram reply: the part quoted, else that message as it is now).
    /// Told to the thread before its own preview of that message, which is
    /// only the fallback (the line's quote is the part meant, and current
    /// after an edit). Only beside `reply_to`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to_text: Option<String>,
    /// Locations shared in it, as the line gave them; its words say them
    /// too (`[Shared location] ...`).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub locations: Vec<crate::assistant::InboundLocation>,
}

impl ChannelReceived {
    /// A 1:1 text message, as spec 1 plugins sent them.
    pub fn text(channel: impl Into<String>, from: ChannelAddress, text: impl Into<String>, at: Millis) -> ChannelReceived {
        ChannelReceived {
            channel: channel.into(),
            from,
            text: text.into(),
            at,
            id: None,
            conversation: crate::assistant::Conversation::Direct,
            event: crate::assistant::InboundEvent::Message,
            parts: Vec::new(),
            attachments: Vec::new(),
            transport: None,
            from_name: None,
            from_handle: None,
            reply_to: None,
            reply_to_text: None,
            locations: Vec::new(),
        }
    }
}

/// A plugin package to install: what its manifest says, where it came
/// from, the folder the hub put it in, and the permissions approved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PluginInstall {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default = "channel_kind", deserialize_with = "null_as_channel_kind")]
    pub kind: String,
    pub manifest_hash: String,
    pub source: PluginSource,
    pub package: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub permissions: PluginPermissions,
    #[serde(default, deserialize_with = "null_as_default")]
    pub offers: PluginOffers,
}

fn channel_kind() -> String {
    "channel".into()
}

/// A new version of an installed plugin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PluginUpdate {
    pub plugin: String,
    pub version: String,
    pub manifest_hash: String,
    pub package: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub permissions: PluginPermissions,
    #[serde(default, deserialize_with = "null_as_default")]
    pub offers: PluginOffers,
}

/// Who may use a resource: an account, a place, a connection, a Git
/// account or a line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ReachSet {
    pub target: ReachTarget,
    /// Who may use it. Left out only with `inherit`.
    ///
    /// Who may use it. Left out only with `inherit` (refused otherwise, so
    /// a reach left out never widens it to everywhere).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach: Option<Reach>,
    /// Narrow it even past threads that stand on it now: each is unbound, placed again by its
    /// next turn and told so. Owed work and routines waiting on it stay.
    ///
    /// Narrow it even past threads that stand on it now: each is unbound
    /// and placed again by its next turn, and told so. Owed work and
    /// routines that wait on it are never left out.
    #[serde(default, deserialize_with = "null_as_default")]
    pub force: bool,
    /// `node_vm`: follows its machine's reach again; `sandbox_provider`:
    /// serves all work again. `reach` is not read.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub inherit: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CompartmentCreate {
    #[serde(default)]
    pub id: Option<CompartmentId>,
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub sealed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CompartmentUpdate {
    pub compartment: CompartmentId,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub sealed: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnCompartment {
    pub compartment: CompartmentId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetCompartment {
    pub project: ProjectId,
    /// Empty: in no compartment.
    #[serde(default)]
    pub compartment: Option<CompartmentId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnPlugin {
    pub plugin: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelRuleSet {
    pub channel: String,
    /// Who it matches, as the channel understands it.
    pub matches: String,
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub place: Option<PlaceId>,
    pub on: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub reply: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ContactAdd {
    #[serde(default)]
    pub id: Option<ContactId>,
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub addresses: Vec<Address>,
    #[serde(default)]
    pub place: Option<PlaceId>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub projects: Vec<ProjectId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ContactUpdate {
    pub contact: ContactId,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub addresses: Option<Vec<Address>>,
    #[serde(default)]
    pub place: Option<PlaceId>,
    #[serde(default)]
    pub projects: Option<Vec<ProjectId>>,
    /// Whether their conversation may publish public pill.link cards (default on). The member's
    /// alone to approve, unless on his direct word outside an Isolated VM.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cards_public_links: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnContact {
    pub contact: ContactId,
}

// ------------------------------------- workspace, member, device and node

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Named {
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetAssistantPicture {
    /// Where the hub keeps the picture (`sha256:<64 hex>`), as
    /// `picture.upload` answered. Left out or null: no picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetTimezone {
    /// A name from the time zone database, such as `Europe/Paris`.
    pub timezone: String,
}

/// How much a thread's harness asks before it acts, for every role that
/// does not say.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetAsksFirst {
    pub asks_first: AsksFirst,
}

/// What the workspace's threads' file tools reach on its machines, where
/// neither the machine nor the project says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SetFolderAccess {
    pub mode: FolderAccessMode,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetRulesBudget {
    /// Left out, there is no budget.
    #[serde(default)]
    pub words: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MemberRename {
    pub member: MemberId,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MemberWhatsNewSeen {
    /// The release version whose What's New the member dismissed, such as
    /// `1.6.0` or `1.6.0-redpill.2` (`pill_proto::release_version`): at
    /// most 64 characters.
    pub version: String,
}

/// The longest version `member.whats_new_seen` keeps.
pub const WHATS_NEW_SEEN_MAX: usize = 64;

/// `member.mark_in_app_read`: the member has read his In-app chat with his
/// assistant up to `read_at`, on every device of his.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemberMarkInAppRead {
    /// The time (milliseconds) of the newest assistant message he has seen.
    /// Only moves forward: one at or before the mark kept is skipped, and
    /// one ahead of the hub's clock is kept as now.
    pub read_at: Millis,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MemberSeen {
    /// Which list: `needs_you` (the Inbox), or `what_changed`, a legacy
    /// wire key no screen writes.
    pub list: crate::rows::SeenList,
    /// The revision the member has read it up to.
    pub rev: Revision,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DevicePair {
    #[serde(default)]
    pub id: Option<DeviceId>,
    pub name: String,
    pub public_key: String,
    /// The machine it runs on, where that is a node of the workspace's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceRename {
    pub device: DeviceId,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceSetNode {
    pub device: DeviceId,
    /// The machine it runs on. Left out: none.
    #[serde(default)]
    pub node: Option<NodeId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnDevice {
    pub device: DeviceId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodePair {
    #[serde(default)]
    pub id: Option<NodeId>,
    pub name: String,
    pub public_key: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeRename {
    pub node: NodeId,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnNode {
    pub node: NodeId,
}

// ---------------------------------------------------------- the hub's own

/// The node the hub runs on its own machine, once it is paired: the place
/// that is the hub's machine runs its threads there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HubLocalNode {
    pub node: NodeId,
}

/// The hub started at the address a move was under way to: the move is
/// done.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HubMoved {
    /// The address the hub started at.
    pub at: String,
    /// The digest of the token it took the hub over with, for a move to a
    /// new machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
}

// ------------------------------------------------- places: nodes and the hub

/// Makes the node on the hub's machine run threads: a standalone hub
/// becomes a hub with a node.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeEnableOnHub {
    /// The node's name, when this makes it. Left out: the hub's machine's.
    #[serde(default)]
    pub name: Option<String>,
}

/// How the node on the hub's machine stops taking work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NodeStop {
    Pause,
    Off,
}

/// A hub with a node becomes a standalone hub.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeDisableOnHub {
    pub mode: NodeStop,
}

/// A token a machine joins as a node with.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeJoinToken {
    /// Lets in any machine that runs it, until it expires, reaches
    /// `max_uses` or is revoked. Off: one machine.
    #[serde(default, deserialize_with = "null_as_default")]
    pub multi: bool,
    /// How long it lasts: 15 minutes for one machine; 1 hour (when left
    /// out) or 24 hours for several.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<Expiry>,
    /// For several machines: at most this many.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_uses: Option<u32>,
    /// `sha256:` and the digest of the token. Filled by the hub.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub digest: String,
}

/// A server attached as an Agent-Managed node of the calling thread's project.
///
/// `agent_node.attach`: a server an agent made through a Cloud/VPS
/// integration (`architecture/agent-managed-cloud-nodes`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AgentNodeAttach {
    /// Its connected integration (`hetzner-cloud`).
    pub integration_id: String,
    /// The integration's profile, by slug.
    pub profile: String,
    /// Its name (`Staging web`).
    pub label: String,
    /// Why, in a sentence, for the member.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub purpose: String,
    /// Its id at the provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_id: Option<String>,
    /// `ssh_tunnel` (default) or `outbound_join`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub transport: crate::rows::AgentManagedTransport,
    /// Kept when this thread is archived.
    #[serde(default, deserialize_with = "null_as_default")]
    pub persistent: bool,
    /// For `ssh_tunnel`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh: Option<AgentNodeSsh>,
    /// For `outbound_join`: its address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_display: Option<String>,
    /// The thread it is attached for. Filled by the record: a thread's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// The integration's name. Filled by the hub, from its catalog.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub integration_name: String,
    /// `sha256:` and the digest of its join token. Filled by the hub.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub digest: String,
}

/// Where the hub dials over SSH, with your project's key from `agent_node_list`.
///
/// A key is never sent, nor named: the server lets in the key the hub keeps
/// for the calling thread's project alone (`agent_node_list` says its
/// public half). Nothing of the hub user's own SSH setup is ever used.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AgentNodeSsh {
    /// Address (bare IPv6) or host name.
    pub host: String,
    /// Default 22.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Default `root`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// Its host key (`ssh-ed25519 AAAA…`), held to when given; else the first seen is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_key: Option<String>,
}

/// `agent_node.detach` and `node.detach_agent_managed`: an Agent-Managed
/// node let go and revoked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AgentNodeDetach {
    pub node: NodeId,
}

/// A link another screen pairs with, once.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DevicePairLink {
    /// The address it names. Left out: the tailnet when it is on, else the
    /// owner's address, else this machine. `lan` is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<Via>,
    /// The link this one takes the place of: revoked, unless it was used or
    /// a screen waits on it. Only the member's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<EnrollmentId>,
    /// `sha256:` and the digest of the token. Filled by the hub.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub digest: String,
}

/// A join or pairing token, by its id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnEnrollment {
    pub enrollment: EnrollmentId,
}

/// How screens reach the hub. What is left out stays as it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetConnection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tailscale: Option<bool>,
    /// Offer the hub's local network address to screens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lan: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefer_tailnet: Option<bool>,
    /// An https address for the hub. Empty clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<String>,
    /// The pill.link relay, on or off. Off (the default), the hub makes
    /// no connection to any relay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay: Option<bool>,
    /// The relay's origin, for one the owner runs: `https://` and a host (and port), nothing
    /// after it; `http://` only on this machine. Empty: `https://pill.link`.
    ///
    /// The relay's origin, for one the owner runs: `https://` and a host
    /// (and a port), nothing after it; plain `http://` only on this
    /// machine. Empty: back to `https://pill.link`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_url: Option<String>,
}

/// A change to the usage settings (what `usage_settings` reads): the time
/// zone usage days are read in, a price of the member's own, or a monthly
/// plan. The same store the usage screen changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UsageSetSettings {
    /// One change by `op`: `tz` (IANA; empty: the hub's own), `price` (USD per M tokens from a
    /// day), `drop_price`, `plan` (`usd_month`) or `drop_plan`.
    ///
    /// One change, by its `op`: `{op: "tz", tz}` (IANA; empty: the hub
    /// machine's own), `{op: "price", model, tier, from, usd_in, usd_out, ...}`
    /// (USD per million tokens from a day `YYYY-MM-DD` on),
    /// `{op: "drop_price", model, tier, from}`, `{op: "plan", id?, name,
    /// provider?, usd_month}` or `{op: "drop_plan", id}`.
    pub change: crate::usage::UsageChange,
}

/// No arguments.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoArgs {}

/// The threads whose last line the hub read again from their transcripts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsRelined {
    pub threads: Vec<ThreadId>,
}

/// Adds a sandbox provider: an integrated one by its id, or a CLI plugin by
/// its path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxProviderAdd {
    pub kind: SandboxKind,
    /// The integrated provider's id (`boat.dev`), or the plugin's path.
    pub plugin: String,
    /// Its name in the list. Left out: the integrated provider's own, or
    /// the plugin's from `describe`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The name of the kept secret it is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
    /// What the plugin said it reports. Filled by the hub from `describe`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<SandboxFields>,
    /// What the plugin said its sandboxes can do (`capabilities`, and
    /// `isolated` in `create`). Filled by the hub from `describe`, never
    /// by a caller: not offered to one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub capabilities: Option<crate::places::SandboxCapabilities>,
    /// Where the provider is set up. Filled by the hub from `describe`; an
    /// integrated provider's is its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_url: Option<String>,
    /// The plan the provider's account is on. Filled by the hub from
    /// `describe`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<crate::tier::PluginTier>,
    /// The provider's key, as the member pasted it in Settings. The hub
    /// takes it out before the command is applied and keeps it under a name
    /// it picks (`credential`): it is never written (not serialized), not in
    /// the schema (no tool sends it) and not shown by `Debug`.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub key: Option<crate::dictation::PastedKey>,
    /// Every heavy job (builds, test suites, installs, containers) runs on it, not on a
    /// thread's machine; each thread is told so every turn.
    ///
    /// Every heavy job (builds, test suites, dependency installs,
    /// containers) runs on it rather than on the machine a thread runs on:
    /// each thread is told so, every turn.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub use_for_heavy_jobs: bool,
}

/// Changes a sandbox provider in place: its name, its key (a pasted one
/// replaces the one the hub kept, under the same name where only it used
/// that name; the old one is dropped otherwise), or whether heavy jobs go
/// to it. What is left out stays as it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxProviderUpdate {
    pub provider: SandboxProviderId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The name of the kept secret it is given instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
    /// A new key, as the member pasted it. Taken out by the hub before the
    /// command is applied, as for `sandbox_provider.add`.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub key: Option<crate::dictation::PastedKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_for_heavy_jobs: Option<bool>,
    /// Jobs' and threads' sandboxes at once (default: no limit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_sandboxes: Option<crate::places::JobCap>,
    /// Threads' sandboxes at once (default: `max_sandboxes`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_threads: Option<crate::places::JobCap>,
    /// Jobs at once (default: `max_sandboxes`, else 8).
    ///
    /// Unlimited, the provider says when it is out of capacity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_jobs: Option<crate::places::JobCap>,
    // Said by its type (`OverflowPolicy`), once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overflow: Option<crate::places::OverflowPolicy>,
    /// For `after_wait`, in seconds (default 90).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overflow_wait_s: Option<u32>,
    /// Sandbox minutes a day; 0 clears.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily_minutes: Option<u32>,
    /// Sandbox minutes a month; 0 clears.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monthly_minutes: Option<u32>,
    // Said by its type (`ProviderJobRouting`), once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing: Option<crate::places::ProviderJobRouting>,
    /// Seconds until `pinned_only` ends (most 604800); 0: never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_for_s: Option<u32>,
    // The member's ceiling on one heavy job here (Settings, Places). A
    // thread may propose the three Linux ones: always asked of the member,
    // his alone to answer (`settings::hard_floor_always_asked`).
    /// A size name; "": default.
    ///
    /// The largest heavy job it takes, by one of its size names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_size: Option<String>,
    /// 0: default.
    ///
    /// The most vCPUs a heavy job may ask for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_vcpu: Option<u32>,
    /// 0: default.
    ///
    /// The most GiB of RAM a heavy job may ask for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_ram_gb: Option<u32>,
    // Whether GPUs are allowed, the most a GPU may be ("" clears), and
    // whether macOS and Windows sandboxes are allowed: not offered to a
    // tool, and refused from a thread at the hub's door.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub allow_gpu: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub max_gpu: Option<String>,
    /// Whether heavy jobs may ask for a macOS sandbox here; the member's
    /// alone, as GPUs are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub allow_macos: Option<bool>,
    /// Whether heavy jobs may ask for a Windows sandbox here; the member's
    /// alone, as macOS is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub allow_windows: Option<bool>,
    /// A template it offers; "": its own.
    ///
    /// What its Linux sandboxes, a thread's or a heavy job's, start from
    /// when none is asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_image: Option<String>,
}

impl SandboxProviderUpdate {
    /// Whether it sets, or clears, a Linux ceiling on one heavy job here:
    /// its max size, vCPUs or RAM.
    pub fn sets_linux_sizing(&self) -> bool {
        self.max_size.is_some() || self.max_vcpu.is_some() || self.max_ram_gb.is_some()
    }
}

/// Puts the workspace's sandbox providers in a new order: every provider,
/// once each. A heavy job with no provider named goes to the first that
/// takes heavy jobs, and fails over to the next, in this order, when one
/// cannot take it. With limits alone (any of the three), the order stays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxProviderReorder {
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub providers: Vec<SandboxProviderId>,
    /// Sandboxes at once across all providers, jobs' and threads' together (default: no limit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandboxes_at_once: Option<crate::places::JobCap>,
    /// Threads' sandboxes awake at once across all providers (default: `sandboxes_at_once`).
    ///
    /// With neither set, unlimited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threads_at_once: Option<crate::places::JobCap>,
    /// Sandbox jobs at once across all providers (default: `sandboxes_at_once`, else the hub's).
    ///
    /// The hub's is unlimited while a heavy-job provider is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jobs_at_once: Option<crate::places::JobCap>,
}


/// Attaches a plugin a member built: a cloud sandbox's or a channel's, by
/// the folder it is in (or, for a sandbox, its program). The hub checks it
/// whole first (`plugin.validate`): its manifest, its program and a short
/// probe of it. Refused with every check that failed; attached, it is a
/// sandbox provider or an installed channel plugin like any.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PluginAttach {
    pub kind: crate::places::PluginAttachKind,
    /// The plugin's folder, or a sandbox plugin's program, by its full
    /// path on the hub's machine.
    pub path: String,
    /// Its name in the list. Left out: the plugin's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// For a sandbox plugin: the name of the kept secret it is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
    /// For a sandbox plugin: its key, as the member pasted it. Taken out by
    /// the hub before the command is applied.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub key: Option<crate::dictation::PastedKey>,
    /// For a sandbox plugin: heavy jobs go to it.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub use_for_heavy_jobs: bool,
    /// What the hub found when it checked it. Filled by the hub; a command
    /// that reaches the record without it is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<crate::places::PluginChecked>,
}


#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnSandboxProvider {
    pub provider: SandboxProviderId,
}

/// Stops one sandbox of a provider that offers it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxStop {
    pub provider: SandboxProviderId,
    pub sandbox: String,
    /// Stop now, losing unsynced work. Off: a thread's sandbox checkpoints
    /// first, and a job's stops at the provider without syncing.
    #[serde(default, deserialize_with = "null_as_default")]
    pub kill: bool,
    /// What became of it, as the provider said. Filled by the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
}

/// Wakes one sleeping sandbox of a provider that can wake a stopped one
/// (`resume`): a thread's sandbox is reached again, ready for its next
/// turn. Never a thread's: its own next turn wakes its sandbox.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxWake {
    pub provider: SandboxProviderId,
    pub sandbox: String,
    /// What became of it, as the provider said. Filled by the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
}

/// How a thread's cloud sandbox is being made ready for the turn running
/// now, or that it no longer is (`status` left out).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxStatusSet {
    pub thread: ThreadId,
    pub turn: TurnId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<SandboxReadying>,
}

/// A running turn that nothing took yet waits in the queue instead, for
/// cloud sandboxes to have room: no more of them may be awake now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TurnSandboxWait {
    pub thread: ThreadId,
    pub turn: TurnId,
    /// The provider whose limit it waits on. None: the limit across them
    /// all, or several of its providers' at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<SandboxProviderId>,
}

/// That a thread's running turn waits for its harness's account lease, and
/// why, or no longer does (`wait` left out).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LeaseWaitSet {
    pub thread: ThreadId,
    pub turn: TurnId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<LeaseWait>,
}

/// That a thread's running turn was let in at `place`, whose machine is
/// away, while every other place it may run at is full.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TurnStranded {
    pub thread: ThreadId,
    pub turn: TurnId,
    /// Where the record had it as the hub looked.
    pub place: PlaceId,
    /// Where it may run once there is room, each on a connected machine.
    pub places: Vec<PlaceId>,
}

/// A machine joined with a token: the hub checked the token's digest and
/// the record pairs it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeJoined {
    /// The digest of the token it showed.
    pub digest: String,
    #[serde(default)]
    pub id: Option<NodeId>,
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub os: String,
    /// `sha256:` and the digest of the key the node made.
    pub public_key: String,
}

/// A screen paired with a link: the record pairs it as the device of the
/// member who made the link.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceJoined {
    pub digest: String,
    #[serde(default)]
    pub id: Option<DeviceId>,
    pub name: String,
    /// `sha256:` and the digest of the device's token.
    pub public_key: String,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub os: String,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub client: String,
}

/// A screen showed a pairing link the hub checked: it waits for a member
/// to approve it, and the link is held for it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PairingRequested {
    /// The request's id, made by the hub.
    pub request: PairingId,
    /// `sha256:` and the digest of the link's token.
    pub digest: String,
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub os: String,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub client: String,
    /// `sha256:` and the digest of the token the hub made for the device.
    pub public_key: String,
    /// Said only by a hub started in review mode (`PILL_HUB_REVIEW_MODE`):
    /// a reviewer link's screen is let in at once. Left out (every other
    /// hub), a reviewer link is refused.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub review: bool,
}

/// The reviewer pairing link of a hub started in review mode
/// (`PILL_HUB_REVIEW_MODE`), said by the hub at each start; or, with no
/// `digest`, every reviewer link revoked (a hub not in review mode, at
/// start, while any is left).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ReviewPairing {
    /// `sha256:` and the digest of the link's token. None: revoke them all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    /// The member its screens are paired as: one of that name who is no
    /// owner, made if there is none.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub member: String,
    /// How many days it lasts, 1 to 90.
    #[serde(default, deserialize_with = "null_as_default")]
    pub days: u32,
    /// How many screens it lets in, 1 to 500.
    #[serde(default, deserialize_with = "null_as_default")]
    pub max_uses: u32,
}

/// A pairing request, by its id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnPairing {
    pub request: PairingId,
}

/// A pairing request nobody answered in time, or whose screen went away.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PairingEnded {
    pub request: PairingId,
    /// Why, in a few words.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// The screen never took its token: one approved just before is not left
    /// paired, unless its device has connected since.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
}

/// `hub.device_seen`: a paired device was connected to the hub at `at`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceSeen {
    pub device: DeviceId,
    pub at: Millis,
    /// It connected or left just now: its row is written even where its time
    /// does not move, so every screen is told how it stands.
    #[serde(default, deserialize_with = "null_as_default")]
    pub force: bool,
}

/// `hub.node_seen`: a paired machine was connected to the hub at `at`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeSeen {
    pub node: NodeId,
    pub at: Millis,
    /// It connected or left just now: its row, and that of every device
    /// linked to it, is written even where its time does not move, so every
    /// screen is told how they stand.
    #[serde(default, deserialize_with = "null_as_default")]
    pub force: bool,
}

/// What the hub found of its machine and how screens reach it, at start or
/// when it was asked to look again.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConnectionFound {
    #[serde(default)]
    pub host: Option<HubHost>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub local: String,
    /// The hub's https address on the tailnet, while `tailscale serve`
    /// proxies it to the hub: screens on the tailnet reach it. None
    /// otherwise.
    #[serde(default)]
    pub tailscale: Option<String>,
    /// Tailscale runs but serves nothing to the hub: the line that makes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tailscale_setup: Option<String>,
    /// The hub's address on the local network (`http://<address>:<port>`),
    /// while its clients' address listens beyond this machine. None
    /// otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lan: Option<String>,
    /// The clients' address listens on this machine alone: what makes it
    /// listen on the network too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lan_setup: Option<String>,
    /// The hub can use a relay. Left out by a hub from before relays:
    /// what is kept stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_available: Option<bool>,
    /// The hub's id at the relay (32 characters of `a-z2-7`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_hub_id: Option<String>,
    /// The hub's Ed25519 public key (43 characters of base64url).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_hub_key: Option<String>,
    /// Looked for again while the hub runs, not as it starts: what a start
    /// puts right in the record is left to the next one, and a hub turned
    /// off stays off.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub refresh: bool,
}

/// What a node said of its machine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeReported {
    pub node: NodeId,
    #[serde(default, deserialize_with = "null_as_default")]
    pub os: String,
    /// Its machine's memory and CPUs, when it said them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity: Option<crate::vm::HostCapacity>,
    /// The sandbox provider whose sandbox it runs in, if it said so: it
    /// takes that provider's runs and is no machine of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<SandboxProviderId>,
    /// The folder it keeps its threads' own folders in, if it said one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threads_dir: Option<String>,
    /// The person's home folder on its machine, if it said one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
}

// ------------------------------------------------- a node's Isolated VM

/// Changes how a node's Isolated VM is set. What is left out stays as it
/// is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeVmConfigure {
    pub node: NodeId,
    /// On or off. Off stops the VMs it runs now; targets naming it are kept
    /// and refuse runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// How long a VM with nothing to do waits before it sleeps: 1 to 60
    /// minutes, in milliseconds (screens offer 2, 5, 15 and 30 minutes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_sleep_ms: Option<u64>,
    /// The memory one VM may grow to, in MB: 512 to 65536, a multiple of
    /// 256 (screens offer 1, 2, 4 and 8 GB). What it does not use goes back
    /// to the machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<u32>,
    /// How many VMs it runs at once (1 to 64). Together, at their memory and CPU caps, they
    /// must fit the machine with room left, else refused.
    ///
    /// How many VMs it runs at once, at most (1 to 64). Together, at their
    /// memory and CPU caps, they must fit the node's machine with room
    /// left for it: on a 64 GB machine, 10 VMs of 8 GB (80 GB) are refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_vms: Option<u32>,
    /// The CPUs one VM may use (1 to 64), held to the node's machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpus: Option<u32>,
    /// How its VMs reach the network unless a project or thread narrows it: `on`, `lan`,
    /// `tailnet`. Host loopback and cloud metadata never.
    ///
    /// How its VMs reach the network unless a project or a thread narrows
    /// it: `on` (a network device at all), `lan`, `tailnet`. Host loopback
    /// and cloud metadata are never reachable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<crate::vm::VmNetwork>,
}

impl NodeVmConfigure {
    /// The settings a node would have after this: what is left out stays.
    pub fn applied_to(&self, had: crate::vm::VmSettings) -> crate::vm::VmSettings {
        crate::vm::VmSettings {
            enabled: self.enabled.unwrap_or(had.enabled),
            idle_sleep_ms: self.idle_sleep_ms.unwrap_or(had.idle_sleep_ms),
            memory_mb: self.memory_mb.unwrap_or(had.memory_mb),
            max_vms: self.max_vms.unwrap_or(had.max_vms),
            cpus: self.cpus.unwrap_or(had.cpus),
            network: self.network.unwrap_or(had.network),
        }
    }
}

/// Stops one VM a node runs: its thread's next command starts it again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeVmStop {
    pub node: NodeId,
    /// The VM, by the id the node gave it (`active_vms[].id`).
    pub vm: String,
}

/// What a node said of its Isolated VM.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeVmReported {
    pub node: NodeId,
    pub report: crate::vm::VmReport,
}

// ------------------------------------------------- a node's computer use

/// Changes how a node's computer use is set (`crate::cua`). What is left
/// out stays as it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeCuaConfigure {
    pub node: NodeId,
    /// On or off. Off: no harness on the node is given the `pill_cua`
    /// tools, and its driver stops.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Live frames of the desktop to the screens that have the driving
    /// thread open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pip_enabled: Option<bool>,
    /// Live frames a second at most, 1 to 5.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pip_fps: Option<u8>,
    /// The agent's cursor is shown where it acts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor_highlight: Option<bool>,
    /// Screens fold the live frame away while the driving thread is idle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_minimize_pip_on_idle: Option<bool>,
    /// Threads at other places (a cloud sandbox, another machine) may drive
    /// this machine's desktop through the hub, while computer use is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_enabled: Option<bool>,
}

impl NodeCuaConfigure {
    /// The settings a node would have after this: what is left out stays.
    pub fn applied_to(&self, had: crate::cua::ComputerUseSettings) -> crate::cua::ComputerUseSettings {
        crate::cua::ComputerUseSettings {
            enabled: self.enabled.unwrap_or(had.enabled),
            pip_enabled: self.pip_enabled.unwrap_or(had.pip_enabled),
            pip_fps: self.pip_fps.unwrap_or(had.pip_fps),
            cursor_highlight: self.cursor_highlight.unwrap_or(had.cursor_highlight),
            auto_minimize_pip_on_idle: self.auto_minimize_pip_on_idle.unwrap_or(had.auto_minimize_pip_on_idle),
            remote_enabled: self.remote_enabled.unwrap_or(had.remote_enabled),
        }
    }
}

/// Turns a machine's remote commands on or off: whether threads at other
/// places (a cloud sandbox, another machine) may work on it, by running
/// commands there (`job.start` with `node`, each still asked of the member
/// unless a standing approval covers it), starting threads there or moving
/// threads onto it. On for a paired machine until the member turns it off.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeRemoteCommandsConfigure {
    pub node: NodeId,
    pub enabled: bool,
}

/// What threads' file tools reach on a machine, whatever the project,
/// unless the project says otherwise there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeSetFolderAccess {
    pub node: NodeId,
    /// Left out: cleared, as the workspace says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<FolderAccessMode>,
}

/// One OS permission of a node's computer use, by its name
/// (`crate::cua::permission`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeCuaPermission {
    pub node: NodeId,
    /// `accessibility`, `screen_recording`, `automation`,
    /// `full_disk_access`, `desktop_session`, `admin_apps` or
    /// `screen_and_input`.
    pub permission: String,
}

/// Stops a thread's computer use now, on the machine it drives: its own,
/// or another it drives from elsewhere (`crate::remote_cua`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadCuaStop {
    pub thread: ThreadId,
    /// The machine whose desktop it drives. Left out: every one it drives
    /// now (this turn's, those whose desktop it holds or waits for, its own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// The machines the hub passed the thread's calls to this turn, filled
    /// by the hub when no `node` is named: a caller's own is never taken.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub resolved_nodes: Vec<NodeId>,
}

/// What a node said of its computer use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeCuaReported {
    pub node: NodeId,
    pub report: crate::cua::ComputerUseStatus,
}

// ------------------------------------------------- a node's disk

/// Changes how a node's retention sweep is set (`crate::storage`): what is
/// left out stays as it is. `reset` first clears every setting back to the
/// node's own (its environment's), `clear` then the ones it names; the
/// fields given are set last.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeRetentionConfigure {
    pub node: NodeId,
    /// Every setting back to the node's own first.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub reset: bool,
    /// These settings back to the node's own, by name
    /// (`crate::storage::RETENTION_FIELDS`).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub clear: Vec<String>,
    /// The sweep on its schedule, on or off. A cleanup asked for runs
    /// either way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// A harness's sessions' cap, in MiB: 0 (no cap) or 128 to 1048576.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness_max_mb: Option<u64>,
    /// An open, idle thread's worktree, in hours: 0 (never) or 24 to 8760.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_worktree_keep_hours: Option<u64>,
    /// An open, idle thread's folder of only what the node makes again, in
    /// hours: 0 (never) or 24 to 8760.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_empty_dir_keep_hours: Option<u64>,
    /// An open, idle thread's sessions kept for it, in hours: 0 (always)
    /// or 24 to 8760.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_session_keep_hours: Option<u64>,
    /// An archived thread's sessions kept for it, in hours: 0 (always) or
    /// 1 to 8760.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_session_keep_hours: Option<u64>,
    /// An archived thread's own folder, in hours: 0 (never) or 1 to 8760.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_dir_keep_hours: Option<u64>,
}

impl NodeRetentionConfigure {
    /// The settings a node would have after this, or why it cannot.
    pub fn applied_to(&self, had: &crate::storage::NodeRetentionSettings) -> Result<crate::storage::NodeRetentionSettings, String> {
        let mut want = if self.reset { crate::storage::NodeRetentionSettings::default() } else { had.clone() };
        for field in &self.clear {
            want.clear(field)?;
        }
        if let Some(enabled) = self.enabled {
            want.enabled = Some(enabled);
        }
        let set = |into: &mut Option<u64>, value: Option<u64>| {
            if let Some(value) = value {
                *into = Some(value);
            }
        };
        set(&mut want.harness_max_mb, self.harness_max_mb);
        set(&mut want.open_worktree_keep_hours, self.open_worktree_keep_hours);
        set(&mut want.open_empty_dir_keep_hours, self.open_empty_dir_keep_hours);
        set(&mut want.open_session_keep_hours, self.open_session_keep_hours);
        set(&mut want.archived_session_keep_hours, self.archived_session_keep_hours);
        set(&mut want.thread_dir_keep_hours, self.thread_dir_keep_hours);
        want.validate()?;
        Ok(want)
    }
}

/// Runs a node's retention sweep now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeGcRun {
    pub node: NodeId,
    /// Only say what it would take: nothing goes.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub dry_run: bool,
}

/// What a node said its folder holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeStorageReported {
    pub node: NodeId,
    pub report: crate::storage::NodeStorageReport,
}

// ------------------------------------------------- a Mac's Spotlight

/// Changes which of a Mac's folders are kept out of Spotlight
/// (`crate::spotlight`): what is left out stays as it is. `reset` first puts
/// all back to never set (off, no folder named); then folders are taken
/// from the lists, then added. A folder is in one list at most: added to
/// one, it leaves the other.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeSpotlightConfigure {
    pub node: NodeId,
    /// Off, and no folder named, first.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub reset: bool,
    /// Keep code and AI folders out of Spotlight. Off, all Pill excluded is
    /// given back; what was excluded in macOS by hand stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Folders to exclude besides those the machine finds: `/...` or
    /// `~/...`, at most 64.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub add_extra_paths: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub remove_extra_paths: Vec<String>,
    /// Folders the machine finds to leave in Spotlight, at most 64.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub add_keep_indexed: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub remove_keep_indexed: Vec<String>,
}

impl NodeSpotlightConfigure {
    /// The settings a Mac would have after this, their `rev` raised if they
    /// changed, or why it cannot. `status`: how it last said it stands: its
    /// user's home, so a path in full is the `~/...` one it is, and which
    /// kept folders are gone, let go of where there would be too many.
    pub fn applied_to(&self, had: &crate::spotlight::NodeSpotlightSettings, status: Option<&crate::spotlight::NodeSpotlightReport>) -> Result<crate::spotlight::NodeSpotlightSettings, String> {
        use crate::spotlight::{excludable, path_ok, under_home, NodeSpotlightSettings, MAX_EXTRA_PATHS, MAX_KEEP_INDEXED_PATHS};
        let home = status.and_then(|status| status.home.as_deref());
        let mut want = if self.reset { NodeSpotlightSettings { rev: had.rev, ..Default::default() } } else { had.clone() };
        if let Some(enabled) = self.enabled {
            want.enabled = enabled;
        }
        let take = |from: &mut Vec<String>, path: &str| from.retain(|kept| under_home(kept, home) != path);
        for path in &self.remove_extra_paths {
            take(&mut want.extra_paths, &under_home(&path_ok(path)?, home));
        }
        for path in &self.remove_keep_indexed {
            take(&mut want.keep_indexed_paths, &under_home(&path_ok(path)?, home));
        }
        let put = |into: &mut Vec<String>, path: String| {
            if !into.iter().any(|kept| under_home(kept, home) == path) {
                into.push(path);
            }
        };
        for path in &self.add_extra_paths {
            let path = excludable(path, home)?;
            take(&mut want.keep_indexed_paths, &path);
            put(&mut want.extra_paths, path);
        }
        for path in &self.add_keep_indexed {
            let path = under_home(&path_ok(path)?, home);
            take(&mut want.extra_paths, &path);
            put(&mut want.keep_indexed_paths, path);
        }
        if want.extra_paths.len() > MAX_EXTRA_PATHS {
            return Err(format!("At most {MAX_EXTRA_PATHS} folders."));
        }
        // One that is gone from the Mac is in no list of its, so nobody
        // could take it away: it is let go of before anything is refused.
        if let Some(status) = status.filter(|_| want.keep_indexed_paths.len() > MAX_KEEP_INDEXED_PATHS) {
            want.keep_indexed_paths.retain(|kept| !had.keep_indexed_paths.contains(kept) || !status.gone(&under_home(kept, home), had.rev));
        }
        if want.keep_indexed_paths.len() > MAX_KEEP_INDEXED_PATHS {
            return Err(format!("At most {MAX_KEEP_INDEXED_PATHS} folders are kept indexed."));
        }
        if want != *had {
            want.rev = had.rev.saturating_add(1);
        }
        Ok(want)
    }
}

/// How a Mac said its Spotlight exclusions stand.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeSpotlightReported {
    pub node: NodeId,
    pub report: crate::spotlight::NodeSpotlightReport,
}

// ------------------------------------------------- where runs start

/// Where new runs start. None: wherever the places and the queue send
/// them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetTarget {
    /// As `places.targets` lists them.
    #[serde(default)]
    pub target: Option<crate::targets::ExecTarget>,
}

/// Where a project's threads run, unless a thread names its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetTarget {
    pub project: ProjectId,
    /// None: where the workspace's new runs start.
    #[serde(default)]
    pub target: Option<crate::targets::ExecTarget>,
}

/// Where one thread runs from its next turn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadSetTarget {
    pub thread: ThreadId,
    /// None: its role's, else its project's, else the workspace's.
    #[serde(default)]
    pub target: Option<crate::targets::ExecTarget>,
    /// A thread moving itself: what it is sent to go on with there.
    ///
    /// Queued on the thread once its target is set, so its next turn runs
    /// where it moved, with the conversation so far and these words. Only
    /// for the thread itself; never queued when the move is refused. At most
    /// [`crate::targets::CONTINUE_WITH_MOST`] characters (`maxLength`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = crate::targets::CONTINUE_WITH_MOST))]
    pub continue_with: Option<String>,
}

/// How a project's threads' Isolated VMs reach the network, unless a
/// thread names its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetVmNetwork {
    pub project: ProjectId,
    /// None: the node's default.
    #[serde(default)]
    pub network: Option<crate::vm::VmNetwork>,
}

/// How one thread's Isolated VM reaches the network, from its next turn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadSetVmNetwork {
    pub thread: ThreadId,
    /// The whole of it: `on` and `lan` default true, `tailnet` false.
    /// None: its project's, else the node's default.
    #[serde(default)]
    pub network: Option<crate::vm::VmNetwork>,
}

/// How many sandboxes a provider has active, as the hub last read it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxCounted {
    pub provider: SandboxProviderId,
    pub count: u32,
}

/// What a provider's plugin says of itself now (`describe`), as the hub
/// last read it: the fields it reports and what its sandboxes can do. A
/// plugin upgraded after its provider was added is followed without the
/// provider being added again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxDescribed {
    pub provider: SandboxProviderId,
    pub fields: crate::places::SandboxFields,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "crate::places::SandboxCapabilities::is_empty")]
    pub capabilities: crate::places::SandboxCapabilities,
    /// Its sizes and GPUs (v1.2 `describe.resources`).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "crate::places::SandboxResources::is_empty")]
    pub resources: crate::places::SandboxResources,
}

/// A pinned-only provider's time is up: it takes every job again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxRoutingExpire {
    pub provider: SandboxProviderId,
}

/// Whether the hub is told of pill-router's grant broker, said at each
/// start: with one, Antigravity's account is leased from it (one account
/// row, `leased`, serving `models`); without, that row goes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AntigravityBroker {
    pub on: bool,
    /// The models Antigravity's account serves, each with its name there:
    /// its provider's own list.
    #[serde(default, deserialize_with = "null_as_default")]
    pub models: std::collections::BTreeMap<String, String>,
    /// The efforts each model offers, where it offers more than one: the
    /// harness's model is its name there with the effort after a dash
    /// (`gemini-4-neon` at `high` runs as `gemini-4-neon-high`).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub efforts: std::collections::BTreeMap<String, Vec<String>>,
}

/// The hub moved: this copy of the record takes no more commands. Taken
/// only once the snapshot of it was made, which `export_id` names.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HubDemoted {
    pub to: String,
    /// The snapshot the hub moved with (its manifest's `export_id`).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub export_id: String,
}

impl Command {
    /// The command as its caller sent it: what the hub fills in before the
    /// record sees it (a token's digest, a plugin's fields and name, what a
    /// plugin said) left out. A command told again is the same command
    /// whether or not the hub filled it in again.
    pub fn as_sent(&self) -> std::borrow::Cow<'_, Command> {
        use std::borrow::Cow;
        let mut sent = match self {
            Command::NodeJoinToken(_) | Command::DevicePairLink(_) | Command::WorkspaceMoveHub(_) | Command::SandboxStop(_) | Command::SandboxWake(_) => self.clone(),
            Command::SandboxProviderAdd(a) if a.kind == SandboxKind::Custom => self.clone(),
            Command::PluginAttach(_) => self.clone(),
            // What the hub kept of an upload (a fresh `att_` each time),
            // and what it keeps of a message's files: its own, never the
            // caller's. Its bytes are taken out before the record too.
            Command::AttachmentUpload(_) => self.clone(),
            Command::ThreadSendAttached(a) if !a.stored.is_empty() || !a.promoted_files.is_empty() => self.clone(),
            Command::ChannelInAppSend(a) if !a.stored.is_empty() => self.clone(),
            // The files an answer uploads, as the hub keeps them, and the
            // name it kept a secret under: its own.
            Command::AskAnswer(a) if a.value.hub_filled() || !a.kept_files.is_empty() || !a.note_stored.is_empty() => self.clone(),
            Command::AskAnswerMany(a) if a.answers.iter().any(|one| one.value.hub_filled() || !one.note_stored.is_empty()) || !a.kept_files.is_empty() => self.clone(),
            Command::ThreadRespond(a) if !a.kept_files.is_empty() => self.clone(),
            Command::AskWithdraw(a) if !a.kept_files.is_empty() || !a.note_stored.is_empty() => self.clone(),
            // The files an ask names by their paths, as the hub kept them:
            // its own, kept afresh (another `att_`) each time it is tried.
            // And the kind of the item a part unlocks, as the vault has it
            // then: an older hub said none, and the item may be saved again
            // as another.
            Command::AskRaise(a) if !a.kept_media.is_empty() || a.parts.iter().any(|part| part.spec.hub_filled()) => self.clone(),
            Command::AskUpdate(a) if !a.kept_media.is_empty() || a.add_parts.iter().chain(&a.replace_parts).any(|part| part.spec.hub_filled()) => self.clone(),
            // What the hub kept of the files a deliverable's note or reply
            // carries: its own.
            Command::DeliverableNoteAdd(a) if !a.stored.is_empty() => self.clone(),
            Command::DeliverableNoteUpdate(a) if !a.stored.is_empty() => self.clone(),
            Command::DeliverableNoteSendBatch(a) if a.replies.iter().any(|reply| !reply.stored.is_empty()) => self.clone(),
            Command::DeliverableAnswerReview(a) if a.replies.iter().any(|reply| !reply.stored.is_empty()) => self.clone(),
            // Whether the hub holds pill-router's key: filled from how
            // things stand when it is applied, which a replay need not match.
            Command::PillRouterConnect(_) | Command::PillRouterUpdate(_) => self.clone(),
            // The machines a stop goes to, as the hub found them then.
            Command::ThreadCuaStop(a) if !a.resolved_nodes.is_empty() => self.clone(),
            // The fork's id and what was copied into it: the hub's, chosen
            // afresh for each try.
            Command::ThreadFork(a) if a.id.is_some() || a.copied.is_some() => self.clone(),
            // What the hub found trying an MCP server on its host: its own,
            // and another each time it is tried.
            Command::McpServerTest(a) if a.result.is_some() => self.clone(),
            // The connections the move to on-by-default opens, as the hub
            // read them at that start: another start may read others.
            Command::HubIntegrationMigrateProxyDefault(a) if !a.turned_on.is_empty() => self.clone(),
            // The plugin's hash, where it is and what it runs, as the hub
            // read them when it was asked: its own, and others once the
            // plugin changes. The hash a caller checked before an add stays.
            Command::IntegrationPluginApprove(a) if a.manifest_sha256.is_some() || a.node.is_some() || a.file.is_some() || a.preview.is_some() => self.clone(),
            Command::IntegrationPluginAdd(a) if a.canonical_file.is_some() || a.pinned_sha256.is_some() || a.preview.is_some() => self.clone(),
            // Where a profile's secrets were as the hub weighed a thread's
            // step: its own, and another once the profile has moved.
            Command::IntegrationProfileSecretSet(a) if a.node_id.is_some() || a.hub_keyed => self.clone(),
            Command::IntegrationProfileSecretClear(a) if a.node_id.is_some() || a.hub_keyed => self.clone(),
            // The kit a View's bundle needs, as the hub read it: with no
            // bundle sent, the one the View had then, which a replay may
            // find another of.
            Command::SidebarPageUpsert(a) if a.kit.is_some() => self.clone(),
            // Where the thread that asks is, as the hub weighed it then: asked
            // again after a reconnect, or of an upgraded hub, it may be weighed
            // otherwise. Never one in an Isolated VM: what was let start outside
            // one is not the answer to it.
            Command::HubHelperWanted(a) if a.caller_in_vm != Some(true) && (a.caller_in_vm.is_some() || a.caller_node.is_some()) => self.clone(),
            _ => return Cow::Borrowed(self),
        };
        match &mut sent {
            Command::NodeJoinToken(a) => a.digest.clear(),
            Command::DevicePairLink(a) => a.digest.clear(),
            Command::WorkspaceMoveHub(a) => a.digest.clear(),
            Command::SandboxStop(a) => a.said = None,
            Command::SandboxWake(a) => a.said = None,
            Command::SandboxProviderAdd(a) => {
                a.fields = None;
                a.capabilities = None;
                a.name = None;
            }
            Command::PluginAttach(a) => a.checked = None,
            // Its `digest` stays: a reused id with other bytes is reused.
            Command::AttachmentUpload(a) => {
                a.data = None;
                a.kept = None;
            }
            Command::ThreadSendAttached(a) => {
                a.stored.clear();
                a.promoted_files.clear();
            }
            Command::ThreadFork(a) => {
                a.id = None;
                a.copied = None;
            }
            Command::SidebarPageUpsert(a) => a.kit = None,
            Command::HubHelperWanted(a) => {
                a.caller_in_vm = None;
                a.caller_node = None;
            }
            Command::ChannelInAppSend(a) => a.stored.clear(),
            Command::AskAnswer(a) => {
                a.value.clear_hub_filled();
                a.note_stored.clear();
                a.kept_files.clear();
            }
            Command::AskAnswerMany(a) => {
                a.answers.iter_mut().for_each(|one| {
                    one.value.clear_hub_filled();
                    one.note_stored.clear();
                });
                a.kept_files.clear();
            }
            Command::ThreadRespond(a) => a.kept_files.clear(),
            Command::AskWithdraw(a) => {
                a.note_stored.clear();
                a.kept_files.clear();
            }
            Command::AskRaise(a) => {
                a.kept_media.clear();
                a.parts.iter_mut().for_each(|part| part.spec.clear_hub_filled());
            }
            Command::AskUpdate(a) => {
                a.kept_media.clear();
                a.add_parts.iter_mut().chain(&mut a.replace_parts).for_each(|part| part.spec.clear_hub_filled());
            }
            Command::DeliverableNoteAdd(a) => a.stored.clear(),
            Command::DeliverableNoteUpdate(a) => a.stored.clear(),
            Command::DeliverableNoteSendBatch(a) => a.replies.iter_mut().for_each(|reply| reply.stored.clear()),
            Command::DeliverableAnswerReview(a) => a.replies.iter_mut().for_each(|reply| reply.stored.clear()),
            Command::PillRouterConnect(a) => a.has_key = false,
            Command::PillRouterUpdate(a) => a.has_key = None,
            Command::ThreadCuaStop(a) => a.resolved_nodes.clear(),
            Command::McpServerTest(a) => a.result = None,
            Command::HubIntegrationMigrateProxyDefault(a) => a.turned_on.clear(),
            Command::IntegrationPluginApprove(a) => {
                a.manifest_sha256 = None;
                a.node = None;
                a.file = None;
                a.preview = None;
            }
            Command::IntegrationPluginAdd(a) => {
                a.canonical_file = None;
                a.pinned_sha256 = None;
                a.preview = None;
            }
            Command::IntegrationProfileSecretSet(a) => {
                a.node_id = None;
                a.hub_keyed = false;
            }
            Command::IntegrationProfileSecretClear(a) => {
                a.node_id = None;
                a.hub_keyed = false;
            }
            _ => {}
        }
        Cow::Owned(sent)
    }

    /// A command of the hub's own that lets a machine or a screen in or
    /// starts work: a copy of the record that moved away takes none.
    pub fn joins_or_runs(&self) -> bool {
        matches!(
            self,
            Command::HubNodeJoined(_)
                | Command::HubDeviceJoined(_)
                | Command::HubPairingRequested(_)
                | Command::HubReviewPairing(_)
                | Command::HubTurnWanted(_)
                | Command::HubTurnBegun(_)
                | Command::HubTurnStarted(_)
                | Command::HubTurnTaken(_)
                | Command::HubTurnStranded(_)
                | Command::HubSandboxAdmit(_)
                | Command::HubHelperWanted(_)
                | Command::HubLocalNode(_)
                | Command::HubMoved(_)
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TurnWanted {
    pub thread: ThreadId,
    /// A person is waiting on it, so it goes first in the queue.
    #[serde(default, deserialize_with = "null_as_default")]
    pub person_waiting: bool,
    /// Only moves a thread that waits in the queue up: one that runs is
    /// left so, and one that no longer waits (its wait was cancelled
    /// since the hub looked) is refused, never started or queued again.
    /// Left out when false, so a command asked before it existed is the
    /// same command still.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub move_up_only_if_queued: bool,
}

/// A turn a thread's node began by itself, which the record did not start:
/// a message given as the last turn ended begins the next, a harness wakes
/// when its own background work is done, an engine runs a cut turn again
/// after a crash. It is asked for as [`TurnWanted`] is, except that when
/// room is all it lacks (its role, or the place it runs at, has as many
/// running as `at_once` lets it), it is let in over that room: stopping it
/// frees nothing and loses what it was for. Counted as running from then,
/// it holds back what waits behind it until the count is under the limit
/// again. Anything else that keeps a turn out still does, and the hub stops
/// the turn: a paused hub or project, a place or node that is off or
/// paused (the node running it among them), a model that is not up, or
/// work out of reach leave the thread waiting in the queue; an ask of its
/// own that blocks it is answered `Blocked`, the thread queued nowhere.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TurnBegun {
    pub thread: ThreadId,
    /// A person is waiting on it: should it wait in the queue, it goes
    /// first there.
    #[serde(default, deserialize_with = "null_as_default")]
    pub person_waiting: bool,
    /// The node running the turn. One revoked, or taking no work, keeps it
    /// out, whatever place has room; a thread with no node yet takes it.
    /// Left out when unknown, so a command asked before it existed is the
    /// same command still.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// The provider of the sandbox whose link the turn began on, when it
    /// began in a cloud sandbox of the thread's own: judged and kept as
    /// [`TurnStart::sandbox_provider`] is, in the same write that lets the
    /// turn in, so where it runs is known from its first moment. Passed over
    /// for a turn on a node the record knows, or at a place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_provider: Option<SandboxProviderId>,
    /// The workspace recorded for that sandbox, as
    /// [`TurnStart::sandbox_workspace`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_workspace: Option<String>,
    /// It began in its node's Isolated VM, as [`TurnStart::in_vm`]: the last
    /// turn the hub sent there runs in one, and what its node begins by
    /// itself runs beside it, whatever the thread's target became since.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub in_vm: bool,
}

/// Where a turn the record let in runs: the thread's row takes its node,
/// its harness, its model and its place. What is left out stays as it was.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TurnStart {
    pub thread: ThreadId,
    pub turn: TurnId,
    #[serde(default)]
    pub node: Option<NodeId>,
    #[serde(default)]
    pub harness: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    /// The last transcript piece stored before the turn began: what it adds
    /// comes after. A version waiting for its first turn begins there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    /// The place it runs at, when the hub ran it at another than the
    /// record put it at: its machine was away, and this one may take it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PlaceId>,
    /// The message the hub hands the turn: its queue's head, or a carry-on
    /// of the hub's own (a cut or retried turn's) that is in no queue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The sandbox provider the turn runs in, when the hub placed it in a
    /// cloud sandbox of the thread's own (naming no node): what a
    /// `sandbox:auto` or chained target chose. The record keeps it only for
    /// a turn it judges in a sandbox, and only a provider the thread's
    /// target (or a contact's pin) allows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_provider: Option<SandboxProviderId>,
    /// The folder the turn works in inside that sandbox, as the hub
    /// recorded it when it readied the sandbox (its provider's workspace):
    /// never one the hub assumes. The record keeps it only with
    /// `sandbox_provider` and only a folder a task may name
    /// ([`crate::sandbox_workspace_ok`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_workspace: Option<String>,
    /// The hub placed it in its node's Isolated VM: kept for the turn
    /// ([`crate::Thread::turn_in_vm`]), so a target changed while it runs
    /// never has it taken for one on the machine itself. Left out when
    /// false, so a command asked before it existed is the same command still.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub in_vm: bool,
    /// Its node began it by itself (a helper's run, a harness waking itself):
    /// the hub says only where it found it running, and placed nothing, so
    /// `node` is never [`crate::Thread::turn_node`]. Never told by `message`,
    /// which a carry-on the hub does place may leave out too. Left out when
    /// false, as `in_vm` is.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub node_begun: bool,
}

/// A turn ended, and how.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TurnEnd {
    pub thread: ThreadId,
    /// The turn. Left out only while the hub does not yet name its turns:
    /// then the turn that runs now ends.
    #[serde(default)]
    pub turn: Option<TurnId>,
    #[serde(default = "completed", deserialize_with = "null_as_completed")]
    pub how: HowEnded,
    /// Why, for a turn that was interrupted or failed.
    #[serde(default)]
    pub reason: Option<String>,
}

fn completed() -> HowEnded {
    HowEnded::Completed
}

/// A turn cut short by a crash where it ran.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TurnCut {
    pub thread: ThreadId,
    pub turn: TurnId,
    pub reason: String,
}

/// One turn of a thread.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnTurn {
    pub thread: ThreadId,
    pub turn: TurnId,
    /// For `hub.stuck`: why the turn is judged stuck, from the stuck-or-slow
    /// check. Silence alone is never a verdict: a stuck with no reason
    /// hands nothing on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Whether a thread's harness holds background work now, as its node said.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadHoldsWork {
    pub thread: ThreadId,
    #[serde(default, deserialize_with = "null_as_default")]
    pub holds_work: bool,
    /// The work is its harness's alone and its node can leave it draining
    /// while the thread goes on in another (NH-3): a move to another
    /// harness is never held for it. Left out by an older hub: held.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub drains: bool,
    /// The provider of the cloud sandbox the work runs in, when it holds
    /// work over a sandbox's link: judged as [`TurnStart::sandbox_provider`]
    /// is, and kept only where the record does not know where the thread
    /// runs (its turn's end came before this word did).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_provider: Option<SandboxProviderId>,
    /// The workspace recorded for that sandbox, as
    /// [`TurnStart::sandbox_workspace`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_workspace: Option<String>,
}

/// What a running turn last did. Left out, a value stays as it was.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TurnProgress {
    pub thread: ThreadId,
    pub turn: TurnId,
    /// The number of its last piece in the transcript.
    pub last_seq: u64,
    #[serde(default)]
    pub last_line: Option<String>,
    /// When its last piece came.
    #[serde(default)]
    pub last_at: Option<Millis>,
    #[serde(default)]
    pub context: Option<ContextUse>,
}

/// A helper a harness wants to start from a thread, or a later task
/// it gives to a helper it started before. The node holds the helper's run
/// and asks the hub, which sends this.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HelperWanted {
    /// The helper. Before its first run, the id the node proposed for it:
    /// left out, one is made. For a later task, the helper it is given to.
    #[serde(default)]
    pub id: Option<ThreadId>,
    /// The thread that starts it.
    pub parent: ThreadId,
    #[serde(default, deserialize_with = "null_as_default")]
    pub title: String,
    /// The role asked for. With neither this nor `role_name`, the helper
    /// is in its parent's role. A later task names no role, or the
    /// helper's own.
    #[serde(default)]
    pub role: Option<RoleId>,
    /// The role asked for, by the name the tool that started the helper
    /// gave: a role of the parent's project, or else of the workspace.
    #[serde(default)]
    pub role_name: Option<String>,
    /// The harness the helper was started in.
    #[serde(default)]
    pub harness: Option<String>,
    /// The model the helper was started on.
    #[serde(default)]
    pub model: Option<String>,
    /// The item it works on, whose step limit counts its runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<ItemId>,
    /// A new helper with no room is refused, leaving no row, instead of
    /// written queued. Set for a run a node holds at its engine's door:
    /// the thread that asked holds room of its own while it waits, so it
    /// must never wait for room. A later task for a helper there is already
    /// is asked for as any turn is, and is not refused.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub no_queue: bool,
    /// How the parent is woken by its helpers from now (`each`: as each
    /// ends; `all`: once all it waits on have). Left out: as it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_mode: Option<HelperWaitMode>,
    /// Whether the thread that starts it is in an Isolated VM of the machine
    /// that asks: true, as the hub sent it there or that machine says so;
    /// false, only where that machine says it is not and the hub sent it to
    /// none. Left out: not known, and the record goes by its own rows. False
    /// never takes out of a VM one the record has in one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller_in_vm: Option<bool>,
    /// The paired machine that asks, by the connection it asked on, never by
    /// its own word. Left out for a cloud sandbox's link, which is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller_node: Option<NodeId>,
}

/// The draft as it is about to be sent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DraftSent {
    pub recipient: String,
    pub text: String,
}

/// The spend as it is about to be made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SpendMade {
    pub vendor: String,
    pub item: String,
    pub amount: i64,
    pub currency: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AnswerUse {
    pub ask: AskId,
    pub part: String,
    /// For a draft: what is about to be sent, to whom.
    #[serde(default)]
    pub draft: Option<DraftSent>,
    /// For a spend: what is about to be paid.
    #[serde(default)]
    pub spend: Option<SpendMade>,
    /// The last message from the recipient as it is now.
    #[serde(default)]
    pub last_message: Option<String>,
    /// Marked used without being done: why (a token lost as the hub
    /// stopped, a refusal at a restart, a picture no longer held, the hub
    /// not turned off as it starts). Then nothing is written as changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unapplied: Option<String>,
}

// ------------------------------------------------------------- the list

/// Who may run a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Caller {
    /// A member, an agent, or an outside caller with a grant.
    Anyone,
    /// A member alone. An agent that wants it raises a `change` ask.
    Member,
    /// The hub alone: something it records about what it did itself. Not
    /// offered through the interface, MCP or the command line.
    Hub,
}

/// One command, described.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CommandSpec {
    /// For example `project.create`.
    pub name: &'static str,
    pub description: &'static str,
    pub caller: Caller,
    /// True when the command is a member's alone.
    pub member_only: bool,
    /// For a command that is a member's alone only in some cases: which.
    pub member_only_when: Option<&'static str>,
    /// A JSON schema of its arguments.
    pub args: Value,
}

impl CommandSpec {
    /// The part before the dot: what the command acts on.
    pub fn group(&self) -> &'static str {
        self.name.split('.').next().unwrap_or(self.name)
    }
    /// The part after the dot: what it does.
    pub fn verb(&self) -> &'static str {
        self.name.split_once('.').map(|(_, verb)| verb).unwrap_or("")
    }
    /// The lowest tier whose core list advertises it under the tiered tool
    /// surface ([`COMMAND_CORE`]); None: it is never advertised there, and
    /// a thread allowed it finds it (`tool_find`) and calls it by name.
    pub fn core(&self) -> Option<Core> {
        command_core(self.name)
    }
    /// Whether it is advertised to every caller allowed it and never run
    /// through `tool_run` ([`FLAT_ONLY`], which says the one exception: a
    /// Hive Review of the wiki).
    pub fn flat_only(&self) -> bool {
        FLAT_ONLY.contains(&self.name)
    }
}

/// The tiers of the tiered tool surface, each advertising its own core list
/// and every lower tier's: a project's worker (and a worker whose role
/// writes outside), a project's Hive, and Home (the owner's own assistant
/// and threads outside every project). A tool's core tier is said for it by
/// name ([`COMMAND_CORE`], `reads::READ_CORE`), never by a prefix: a tool
/// added later is advertised nowhere until it is named. Advertising is not
/// authorization: what a caller may call is the hub's `allowed`, and only
/// a tool it is allowed is ever advertised to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Core {
    Worker,
    Hive,
    Home,
}

/// Each command in a core list, with the lowest tier it is core for. Kept
/// small: every tool in a core list is sent to that tier's model in full on
/// every turn, within the tier's count and byte quotas
/// (`hub/tests/tool_budgets.rs`). Gated outward commands are [`FLAT_ONLY`]
/// instead, advertised to every caller allowed them.
pub const COMMAND_CORE: &[(&str, Core)] = &[
    // A worker's everyday work: its items claimed, kept, handed on, closed
    // or said blocked; the board posted and answered on; a peer asked and
    // answered. (`item.hold` took the place of `board.task_move` in
    // Hill-Climb 5B: some 485 calls of it in 84 hours against none.)
    ("item.claim", Core::Worker),
    ("item.renew", Core::Worker),
    ("item.close", Core::Worker),
    ("item.stuck", Core::Worker),
    ("item.hold", Core::Worker),
    ("board.post", Core::Worker),
    ("board.reply", Core::Worker),
    ("thread.ask_peer", Core::Worker),
    ("thread.answer_peer", Core::Worker),
    // The Hive's orchestration: work filed under its outcome, threads
    // started and told, board tasks seeded (a playbook is a wiki page in
    // `playbooks/`, no tool's: `playbook.file` is no thread's). Stopping a
    // thread or a job is rare for a coordinator: found with `tool_find` when
    // needed. (`thread.register` and `threads.index` do not fit the Hive's
    // core quota of 48 KB with `ask.raise`, `item.file` and `thread.create`
    // listed: both are said in its prompt and run through `tool_run`.)
    ("item.file", Core::Hive),
    ("outcome.propose", Core::Hive),
    ("thread.create", Core::Hive),
    ("thread.send", Core::Hive),
    ("board.task_create", Core::Hive),
    // Home: projects, and a project's first discussion; and the owner's
    // own assistant's answer to every agent-to-agent message (only the
    // owner is allowed it, so only the owner is listed it).
    ("project.create", Core::Home),
    ("discussion.create", Core::Home),
    ("assistant.a2a.reply", Core::Home),
];

/// The tools a thread's turn reaches for first, most used first, by
/// command or read name: the schemas Antigravity read before its first
/// call over its last 40 sessions, then the rest of the work every thread
/// is asked to do (claim, close, post, file). A harness that loads tool
/// schemas lazily is told these first, in this order, before the core lists
/// (`node::lazy_tools`), whichever surface the thread is on: a project's
/// worker these, its Hive [`HIVE_FIRST_REACHED`], a thread outside every
/// project [`HOME_FIRST_REACHED`] ([`first_reached`]). `threads.index`
/// and `item.file` are large: they come after the small ones they would
/// otherwise keep out of the budget.
pub const FIRST_REACHED: &[&str] = &[
    "thread.register",
    "wiki.read",
    "record.rows",
    "recall.ask",
    "board.read",
    "wiki.index",
    "item.claim",
    "item.close",
    "board.post",
    "board.reply",
    "thread.send",
    "thread.create",
    "item.renew",
    "wiki.search",
    "recall.search",
    "board.list_channels",
    "threads.index",
    "item.file",
];

/// The tool whose offer marks a project's thread as its Hive for what a
/// lazily loading harness is told first ([`HIVE_FIRST_REACHED`]): Hive core
/// under both surfaces, and never a worker's, whatever else a worker is
/// given (`thread.create` and `thread.send` are a worker's too, for its own
/// helpers).
pub const HIVE_TIER_MARKER: &str = "outcome.propose";

/// What a project's Hive (a thread offered [`HIVE_TIER_MARKER`]) reaches
/// for first, ahead of [`FIRST_REACHED`]'s worker order. Said in this order
/// while each fits; one that does not is passed over and the next tried. So
/// that first-fit packing never trades an everyday tool for a large schema,
/// the order is by size class as well as use:
///
/// - the everyday tools it coordinates by, each small: the board it hands
///   off and merges on, its helpers told and answered, the record, the
///   wiki and its own items;
/// - `thread.create`, said slim (`LAZY_SLIM_OVER`, [`lazy_slim`]);
/// - what only the full surface lists (registering, a second opinion, the
///   threads' index, the wiki's, the board's tasks and search, an item let
///   go), so the tiered list's packing never sees them;
/// - the small tail of its core (stuck, an item handed on, an outcome
///   proposed, the outward edits), ahead of every large schema;
/// - `item.file`, said slim;
/// - the rest the full surface lists, then the large ones by how often a
///   Hive reaches for them (`job.start`, `ask.raise`, ...), last so none
///   keeps out a tool before it.
///
/// `board.post` and `board.reply` (everyday), `item.file` (slim) and
/// `ask.raise` (large) are always here, each in its own group: the
/// handoffs, tasks and owner asks a Hive coordinates by
/// (`hub/tests/tool_budgets.rs`, `HIVE_ALWAYS_FIRST_REACHED`).
///
/// Pi's bare tools are ranked by the whole of it after [`PI_FIRST_REACHED`];
/// a lazy harness's opening passes over those in [`HIVE_NOTE_LAZY`].
///
/// Held by `node::lazy_tools`'s and `hub/tests/tool_budgets.rs`'s golden
/// tests: the tools a Hive's opening says, on both surfaces, `item.file`
/// and `job.start` too on the tiered one, but for a check-in's, which says
/// [`HIVE_CHECK_IN_FIRST_REACHED`] in the room of `job.start`.
pub const HIVE_FIRST_REACHED: &[&str] = &[
    "board.read",
    "board.post",
    "board.reply",
    "thread.send",
    "record.rows",
    "wiki.read",
    "item.claim",
    "item.close",
    "item.renew",
    "thread.ask_peer",
    "thread.answer_peer",
    "thread.create",
    "thread.register",
    "consult.model",
    "threads.index",
    "wiki.index",
    "board.tasks",
    "item.release",
    "board.search",
    "item.stuck",
    "item.hold",
    "outcome.propose",
    "channel.react",
    "channel.edit",
    "channel.unsend",
    "item.file",
    "job.output",
    "recall.ask",
    "wiki.check_watch_paths",
    "board.list_channels",
    "wiki.search",
    "job.start",
    "ask.raise",
    "board.task_create",
    "channel.send",
];

/// What a Hive's check-in reaches for first beyond [`HIVE_FIRST_REACHED`]:
/// the ledger it writes and the state it reads. A tiered lazy opening
/// (`node::lazy_tools::note`) says them in this order, ranked just before
/// [`HIVE_CHECK_IN_BEFORE`], whole, in the room `job.start` is given in any
/// other Hive's. Only a check-in is listed them there
/// (`hub::tools::CHECK_IN_LISTED`), so no other thread's opening changes.
///
/// `outcome.hand_over` is listed to a check-in too and is not one of them: no
/// check-in called it in two measured runs (266 sessions), and its room goes
/// to `integration.exec`, which check-ins call. Ranked nowhere, it is said
/// only in room nothing else takes.
///
/// A list of its own, and never part of [`HIVE_FIRST_REACHED`]: that one
/// ranks the full surface's opening too, where every Hive is listed these.
pub const HIVE_CHECK_IN_FIRST_REACHED: &[&str] = &["project.set_check_in_ledger", "project.check_in_state"];

/// The tool of [`HIVE_FIRST_REACHED`] that [`HIVE_CHECK_IN_FIRST_REACHED`]
/// is ranked just before: a place in that order, whether or not an opening
/// says the tool itself (it is in [`HIVE_NOTE_LAZY`]).
pub const HIVE_CHECK_IN_BEFORE: &str = "item.stuck";

/// What a Hive's lazy opening (`node::lazy_tools::note`) never says, however
/// much room is left: each stays listed and callable, its schema read when
/// needed. The opening alone: Pi's bare tools ([`HIVE_FIRST_REACHED`]) and
/// every other tier's opening are as they were.
///
/// - the outward edits (`channel.*`), which a Hive did not call in 14 hours
///   of sessions while it read `job.start`'s schema file 32 times;
/// - `ask.raise`, whose slim schema (2.7 KB) would take the room
///   `job.start` is given, and which a Hive reads whole before it asks;
/// - `board.task_create` and `channel.send`, so the room left stays spare
///   for the schemas said to grow in;
/// - `item.stuck` and `outcome.propose`, which no Hive called in two measured
///   runs (333 sessions): with them left out, a check-in's opening has room
///   for `integration.exec` whole. `outcome.propose` still marks a Hive
///   ([`HIVE_TIER_MARKER`]), which is read from the thread's list, never
///   from its opening.
pub const HIVE_NOTE_LAZY: &[&str] = &["channel.edit", "channel.react", "channel.unsend", "ask.raise", "board.task_create", "channel.send", "item.stuck", "outcome.propose"];

/// What the lazy opening of Home or the owner's own assistant never says,
/// however much room is left, as [`HIVE_NOTE_LAZY`] is a Hive's: each stays
/// listed and callable, its schema read when needed, and Pi's bare tools are
/// as they were.
///
/// - the outward edits (`channel.*`) and `project.create`, which no such
///   thread called in a week measured, while their 3.4 KB kept the owner's
///   `assistant.a2a.reply` out of its opening;
/// - `job.start`, never said there for want of room: [`FLAT_ONLY`], so ranked
///   before Home's own core, its 4 KB would take all the room those leave.
///
/// `ask.raise` stays said: how such a thread reaches its person.
///
/// A contact's conversation, outside every project too, is told the outward
/// edits it is listed ([`note_lazy_for`]): contacts reacted in 3 of 28
/// sessions in a week and 7 of 71 in 22 days (to 2027-01-01; no edit or
/// unsend), and its few tools leave room for all three.
pub const HOME_NOTE_LAZY: &[&str] = &["channel.edit", "channel.react", "channel.unsend", "project.create", "job.start"];

/// The tool whose absence marks a thread outside every project as a
/// contact's conversation: Home and the owner's assistant are always offered
/// it, on both surfaces, and a contact's never is, whatever its access
/// (`hub::tools::allowed`).
pub const HOME_MARKER: &str = "ask.raise";

/// What a lazy opening of a thread of this tier never says
/// ([`HIVE_NOTE_LAZY`], [`HOME_NOTE_LAZY`]); nothing of a worker's. A
/// contact's is read with [`note_lazy_for`].
pub const fn note_lazy(tier: Core) -> &'static [&'static str] {
    match tier {
        Core::Home => HOME_NOTE_LAZY,
        Core::Hive => HIVE_NOTE_LAZY,
        Core::Worker => &[],
    }
}

/// [`note_lazy`] for a thread offered `tools` (by tool name): nothing of a
/// contact's conversation, one outside every project without
/// [`HOME_MARKER`].
pub fn note_lazy_for<'a>(tier: Core, mut tools: impl Iterator<Item = &'a str>) -> &'static [&'static str] {
    let marker = HOME_MARKER.replace('.', "_");
    if tier == Core::Home && !tools.any(|name| name == marker) {
        return &[];
    }
    note_lazy(tier)
}

/// What a Pi thread in a project (a worker or a Hive) is given bare first
/// (`node::lazy_tools::pi_eager_tools`), in this order while each fits: the
/// tools such threads called most over Pi's two meta-tools (Hill-Climb 5B).
/// One its list does not hold is passed over; its tier's
/// [`first_reached`] follow in the room left. `item.file` stays behind the
/// meta-tools whatever its size. Pi's bare tools alone: no lazy harness's
/// opening reads it, and Home, with no project, never does.
pub const PI_FIRST_REACHED: &[&str] = &[
    "thread.send",
    "item.claim",
    "item.close",
    "board.post",
    "record.rows",
    "job.output",
    "project.set_check_in_ledger",
    "thread.register",
    "project.check_in_state",
    "threads.index",
    "board.read",
    "wiki.read",
    "item.hold",
    "wiki.index",
    "wiki.search",
    "items.closed",
];

/// What a thread outside every project (Home, the owner's own assistant)
/// reaches for first: helpers started, told and found, a second opinion,
/// the record and Memory, the owner's channels, a project offered, and its
/// machines' files and jobs. Never a project's items, board or wiki: it has
/// no project of its own, so those stay lazy (read when needed). Said in
/// this order while each fits the budget; one that does not is passed over,
/// and so is one a lazy opening never says ([`HOME_NOTE_LAZY`]).
pub const HOME_FIRST_REACHED: &[&str] = &[
    "thread.create",
    "thread.send",
    "consult.model",
    "threads.index",
    "thread.register",
    "record.rows",
    "recall.ask",
    "recall.search",
    "channel.send",
    "project.create",
    "discussion.create",
    "files.read_from_node",
    "job.output",
    "sandboxes.list",
];

/// The tools a thread of this tier reaches for first, most used first.
pub fn first_reached(tier: Core) -> &'static [&'static str] {
    match tier {
        Core::Worker => FIRST_REACHED,
        Core::Hive => HIVE_FIRST_REACHED,
        Core::Home => HOME_FIRST_REACHED,
    }
}

/// The most the schemas in one lazy opening may take, in compact JSON
/// (`node::lazy_tools::BUDGET`). Kept here, as the four after it are, so the
/// node that packs an opening and the hub's tests that weigh its own schemas
/// against it read the one number.
pub const LAZY_BUDGET: usize = 16 * 1024;

/// The largest input schema a lazy opening says, in compact JSON
/// (`node::lazy_tools::PER_TOOL_MAX`).
pub const LAZY_PER_TOOL_MAX: usize = 6 * 1024;

/// What the tools Pi registers bare may take (`node::lazy_tools::PI_EAGER_BUDGET`).
pub const PI_EAGER_BUDGET: usize = 12 * 1024;

/// The largest tool Pi registers bare (`node::lazy_tools::PI_EAGER_PER_TOOL_MAX`).
pub const PI_EAGER_PER_TOOL_MAX: usize = 3 * 1024;

/// The most tools Pi registers bare (`node::lazy_tools::PI_EAGER_MAX_TOOLS`).
pub const PI_EAGER_MAX_TOOLS: usize = 16;

/// An input schema larger than this, in compact JSON, is said slim in a
/// Hive's lazy opening ([`lazy_slim`], [`Core::Hive`] alone); one this size
/// or smaller, and every schema said to Home or a worker, is said exactly
/// as the tool server serves it.
pub const LAZY_SLIM_OVER: usize = 2 * 1024;

/// A large input schema as a Hive's lazy opening says it
/// (`node::lazy_tools::note`, for [`Core::Hive`] alone): every property name, `type`, `enum`,
/// `const`, `oneOf`/`anyOf`, `items`, `default` and `required` list kept;
/// the `description` and `pattern` of the input itself and of a required
/// top-level field kept; and an opaque object's description (one with no
/// shape of its own, which its words alone say: `item_file`'s `waits_on`).
/// Every other description and pattern (an optional field's, and any below
/// a field) is left out. Display only: the tool server serves the schema
/// whole, a call is read by it as ever, and the model may still read the
/// schema file for the words left out. A property named `description` or
/// `pattern` is a name, never dropped.
pub fn lazy_slim(input: &Value) -> Value {
    let Some(root) = input.as_object() else { return input.clone() };
    let required: Vec<&str> = root.get("required").and_then(Value::as_array).map(|names| names.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let slim = root
        .iter()
        .map(|(key, value)| {
            let value = match (key.as_str(), value) {
                ("properties", Value::Object(fields)) => Value::Object(fields.iter().map(|(name, field)| (name.clone(), unsaid(field, required.contains(&name.as_str())))).collect()),
                ("description" | "pattern", _) => value.clone(),
                _ => unsaid_under(key, value),
            };
            (key.clone(), value)
        })
        .collect();
    Value::Object(slim)
}

/// The keywords that give a schema a shape of its own: one with none of
/// them (an object said in its words alone) keeps its description in
/// [`lazy_slim`].
const SHAPED_BY: [&str; 10] = ["properties", "patternProperties", "additionalProperties", "items", "oneOf", "anyOf", "allOf", "enum", "const", "$ref"];

/// A schema with no description or pattern anywhere in it but an opaque
/// object's description, or, `own` (a required top-level field), with its
/// own description and pattern kept ([`lazy_slim`]).
fn unsaid(schema: &Value, own: bool) -> Value {
    match schema {
        Value::Object(map) => {
            let object = match map.get("type") {
                Some(Value::String(kind)) => kind == "object",
                Some(Value::Array(kinds)) => kinds.iter().any(|kind| kind == "object"),
                _ => false,
            };
            let opaque = object && !SHAPED_BY.iter().any(|key| map.contains_key(*key));
            Value::Object(
                map.iter()
                    .filter(|(key, value)| match key.as_str() {
                        "description" => !value.is_string() || own || opaque,
                        "pattern" => !value.is_string() || own,
                        _ => true,
                    })
                    .map(|(key, value)| (key.clone(), unsaid_under(key, value)))
                    .collect(),
            )
        }
        Value::Array(list) => Value::Array(list.iter().map(|inner| unsaid(inner, false)).collect()),
        other => other.clone(),
    }
}

/// A keyword's value with nothing [`unsaid`] leaves out in any schema it
/// holds: a map of names to schemas (`properties`, `$defs`...) keeps every
/// name; a value that is data, not a schema (`enum`, `const`, `default`,
/// `examples`, `required`), is kept as it is.
fn unsaid_under(key: &str, value: &Value) -> Value {
    match (key, value) {
        ("enum" | "const" | "default" | "examples" | "required", _) => value.clone(),
        ("properties" | "patternProperties" | "$defs" | "definitions", Value::Object(named)) => Value::Object(named.iter().map(|(name, schema)| (name.clone(), unsaid(schema, false))).collect()),
        _ => unsaid(value, false),
    }
}

/// The commands advertised to every caller allowed them, whatever its tier,
/// and refused through `tool_run`: what asks a person, runs a job, or speaks
/// outside for the owner. A model calls them by their own name, so each call
/// reads as what it is wherever it is gated or allowlisted.
///
/// One thread is not listed them all: a Hive Review of the wiki, listed a
/// core of its own under the tiered surface (the hub's `WIKI_REVIEW_CORE`),
/// `ask.raise` alone among these. There `job.start` is found and run through
/// `tool_run`, checked by the hub as called by its name, though what matches
/// tool names outside the hub sees `tool_run`; and the `channel.*` ones it
/// neither finds with `tool_find` nor runs through `tool_run`.
pub const FLAT_ONLY: &[&str] = &["ask.raise", "job.start", "channel.send", "channel.react", "channel.edit", "channel.unsend"];

/// A command's core tier ([`COMMAND_CORE`]).
pub fn command_core(name: &str) -> Option<Core> {
    COMMAND_CORE.iter().find(|(command, _)| *command == name).map(|(_, core)| *core)
}

fn schema_of<T: JsonSchema>() -> Value {
    serde_json::to_value(schemars::schema_for!(T)).unwrap_or(Value::Null)
}

/// A command's advertised schema: its arguments' own, or, for a command
/// written `Args as Shown`, `Shown`'s (a smaller schema the same arguments
/// read under; `board.reply`).
macro_rules! args_schema {
    ($args:ty) => {
        schema_of::<$args>()
    };
    ($args:ty as $schema:ty) => {
        schema_of::<$schema>()
    };
}

macro_rules! commands {
    ($( $name:tt => $variant:ident($args:ty $(as $schema:ty)?), $caller:ident, $when:expr, $description:tt; )*) => {
        /// A command: its name and its arguments.
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
        #[serde(tag = "name", content = "args")]
        pub enum Command {
            $( #[serde(rename = $name)] $variant($args), )*
        }

        impl Command {
            pub fn name(&self) -> &'static str {
                match self { $( Command::$variant(_) => $name, )* }
            }

            pub fn caller(&self) -> Caller {
                match self { $( Command::$variant(_) => Caller::$caller, )* }
            }
        }

        /// Every command, in the order of the record's own list.
        pub fn registry() -> Vec<CommandSpec> {
            vec![
                $( CommandSpec {
                    name: $name,
                    description: $description,
                    caller: Caller::$caller,
                    member_only: matches!(Caller::$caller, Caller::Member),
                    member_only_when: $when,
                    args: args_schema!($args $(as $schema)?),
                }, )*
            ]
        }

        /// The names of every command.
        pub const COMMAND_NAMES: &[&str] = &[ $( $name, )* ];

        impl Command {
            /// The command `name` with `args` read as its own arguments'
            /// type by `reader`, not through the tagged `Command` (which
            /// buffers them and loses where in them a value went wrong).
            /// None: no command has that name.
            pub fn read_with<R: ReadArgs>(name: &str, args: Value, reader: &mut R) -> Option<Result<Command, R::Error>> {
                match name {
                    $( $name => Some(reader.read::<$args>(args).map(Command::$variant)), )*
                    _ => None,
                }
            }
        }
    };
}

/// Reads one command's arguments as their own type, for
/// [`Command::read_with`]: so a caller may read them its own way, as the
/// hub does to say where in them a value is wrong (B114).
pub trait ReadArgs {
    type Error;
    fn read<T: serde::de::DeserializeOwned>(&mut self, args: Value) -> Result<T, Self::Error>;
}

commands! {
    "project.create" => ProjectCreate(ProjectCreate), Anyone, Some("it chooses what its Hive or its workhorse runs on"), "Create a project: roles `hive` (the member's thread; coordinates) and `workhorse` (does the work) on the member's models. The member's yes makes it: then hand them to `setup_thread`, its setup discussion.";
    "project.propose" => ProjectPropose(ProjectPropose), Anyone, None, "Propose a new project to the member in one ask they can edit: its name, icon and the models of its Hive and workhorse. All you learned goes in `metadata`: said yes to, it opens the project's \"Project setup\" discussion, where its Hive settles the rest with them.";
    "project.rename" => ProjectRename(ProjectRename), Anyone, None, "Rename a project.";
    "project.set_icon" => ProjectSetIcon(ProjectSetIcon), Anyone, None, "Set or clear a project's icon: a picture or a glyph.";
    "project.set_description" => ProjectSetDescription(ProjectSetDescription), Anyone, None, "Set or clear what a project is for, in one line of at most 300 characters: what the workspace's other threads are told of it. The member or the project's own Hive.";
    "project.rank" => ProjectRank(ProjectRank), Anyone, None, "Move a project in the list of projects.";
    "project.set_places" => ProjectSetPlaces(ProjectSetPlaces), Anyone, None, "Set where a project's tasks (`threads` or `tasks`) and jobs may run, in order, with a switch each.";
    "project.set_discussion_target" => ProjectSetDiscussionTarget(ProjectSetDiscussionTarget), Member, None, "Set where a project's new discussions with Hive run (`sandbox:<provider>`; `sandbox:auto` or `sandbox:<provider>,<provider>,...` for sandboxes tried in order; `vm:<node>` or `node:<node>`), unless their starter names another target or asks for the tasks' with `anywhere`; or none, for where its tasks run. A node is named only where its place reaches the project.";
    "project.set_rule" => ProjectSetRule(ProjectSetRule), Anyone, None, "Set the owner's placement rule for a project, as text.";
    "project.set_sent" => ProjectSetSent(ProjectSetSent), Anyone, None, "Set what is sent with a project's work, whole each time: `folders` (paths, or `{path, node}`), `credentials` (kept secrets' names, never values) and `connections` (ids).\n\nSet what is sent with a project's work: folders, credentials by name, connections.";
    "project.set_folder_access" => ProjectSetFolderAccess(ProjectSetFolderAccess), Member, None, "Set what a project's threads read and write on machines: `all_folders`, or `fine_grained` (its folders and paths the member allowed; elsewhere folders are only listed). `node`: that machine alone. No `mode`: cleared.";
    "project.set_gates" => ProjectSetGates(ProjectSetGates), Member, None, "Set the kinds of action that are checked in a project and who decides each.";
    "project.set_stuck_if_silent" => ProjectSetStuckIfSilent(ProjectSetStuckIfSilent), Anyone, None, "Set Stuck if silent for: how many minutes a running thread may make no progress before it is nudged, and if still quiet, called stuck. A role may set its own. Left out, the hub's own.";
    "project.set_hive_heartbeat" => ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat), Anyone, None, "Set Hive check-in: how many minutes apart the hub wakes the project's Hive to place ready items and look over running work. `skip_when_inactive` (default on) skips an inactive project; given alone, `minutes` stays.";
    "project.set_repos" => ProjectSetRepos(ProjectSetRepos), Anyone, None, "Set the repositories a project's work is in, each with the Git account that reaches it.";
    "project.set_compartment" => ProjectSetCompartment(ProjectSetCompartment), Member, None, "Put a project in a compartment, or take it out. It then uses what reaches its compartment. Refused while one of its threads runs or is bound to something the new compartment would put out of reach, naming them.";
    "project.set_memory" => ProjectSetMemory(ProjectSetMemory), Anyone, None, "Turn a project's memory off or on, by the member or the project's Hive. Off, its transcripts are not indexed for recall, a question to memory does not find its sessions, and its threads get no memory; it goes through a change ask that says how many threads would be forgotten. On, it indexes from then, or from the start with `from_start`: at once for the member, through a change ask for Hive.";
    "project.set_memory_filters" => ProjectSetMemoryFilters(ProjectSetMemoryFilters), Anyone, None, "Set a project's memory filters, soft defaults only. `default_excluded`: other projects, projectless threads, the Assistant and the member leave its sessions out of recall unless they name it (or `all`). `interests`: where its threads look when they name no project (`all`, or `only`/`except` the projects named and `projectless`). Neither stops indexing nor turns memory on or off.\n\nSet a project's memory filters, soft defaults only. `default_excluded`: other projects, threads outside any project, the Assistant and the member leave its sessions out of `recall_search` and `recall_ask` unless they name it (or `all`); its own threads always find them. `interests`: what its threads look in when they name no project (`all`, `only` or `except` the projects named and `projectless`), always itself too. Neither stops its sessions being indexed, nor keeps out a project named, and memory stays on or off as it is.";
    "project.pause" => ProjectPause(ProjectPause), Anyone, Some("the caller is not the project's Hive"), "Pause a project, with a reason and what keeps going. Running turns finish; nothing new starts.";
    "project.resume" => ProjectResume(OnProject), Anyone, Some("the caller is not the one who paused it"), "Resume a paused project. Wakes that came due while it was paused fire.";
    "project.stop" => ProjectStop(ProjectPause), Member, None, "Stop a project: its threads are interrupted and parked and its claims released, except what is kept. Ask the owner first (`ask_raise`) unless just confirmed.";
    "project.start" => ProjectStart(OnProject), Member, None, "Start a stopped project again.";
    "project.archive" => ProjectArchive(OnProject), Anyone, None, "Archive a project. Check impact first with `lifecycle_preflight`. Confirm via `ask_raise` before archiving existing records (even if told \"go\"); skip only for a throwaway you just created.";
    "project.set_target" => ProjectSetTarget(ProjectSetTarget), Member, None, "Set where a project's threads run (`sandbox:<provider>`; `sandbox:auto` or `sandbox:<provider>,<provider>,...` for sandboxes tried in order; `vm:<node>` or `node:<node>`), unless a thread names its own; or none, for where the workspace's new runs start. A node is named only where its place reaches the project.";
    "project.set_vm_network" => ProjectSetVmNetwork(ProjectSetVmNetwork), Member, None, "Set how a project's threads' Isolated VMs reach the network (`on`, `lan`, `tailnet`), unless a thread names its own; or none, for the node's default. It only narrows the node's default.";
    "project.set_check_in_ledger" => ProjectSetCheckInLedger(ProjectSetCheckInLedger), Anyone, None, "What Hive carries between check-ins: holds, commitments, `pending_asks`, efficiency marks; long text cut, stale holds skipped. The member or its Hive.";
    "project.set_check_in_policy" => ProjectSetCheckInPolicy(ProjectSetCheckInPolicy), Anyone, None, "Set a project's check-in policy: lane WIP limits (new starts only; claims already over one stay until they end or are reclaimed), nudge and reclaim timers, stale-item days (0 turns a timer off), micro check-ins, stale-work pushes, path-exempt roles. Only the fields named change. The member or its Hive.";
    "project.set_notifications" => ProjectSetNotifications(crate::notifications::ProjectSetNotifications), Member, None, "Set whether a project notifies the member (`can_notify`, *Can notify you*) and whether its agents may ping him with `notify_user` (`agent_pings_enabled`). Only the fields named change. A thread's call is asked of the member, and his alone to answer.";
    "card.set_public_links" => CardSetPublicLinks(crate::cards::CardSetPublicLinks), Member, None, "Turn a project's (or, with no `project`, the member's own Assistant's) blanket approval for public pill.link card shares on or off: on, its agents make a card a public link without asking each time. A thread's call applies at once on the member's direct word; else, or from an Isolated VM, he is asked, his alone to answer.";
    "picture.upload" => PictureUpload(PictureUpload), Anyone, None, "Upload a base64 image and get its stored ref. Pass `data` (PNG, JPEG, GIF, WebP <= 1 MiB); returns `at: sha256:...` for icons and inline pictures. A thread's file: `thread_send_attached`.";
    "attachment.upload" => AttachmentUpload(AttachmentUpload), Member, None, "Upload a file for a message to carry: any file, of any size, in base64 in `data`, with its `name` and, optionally, its declared `mime`. A file over 25 MiB goes in pieces: the same `upload_id` on each, `offset` where each begins, `done: false` on all but the last (each answered `done`). The hub keeps it, sniffs its type and answers with its id (`att_…`), name, type, size, class and a picture's width and height. `thread.send_attached` carries it by that id, in `attachments` or inline in its words as `[[pill:att:<id>:<name>]]`: a picture goes to a model that takes pictures as one, natively, and every file is staged onto the turn's machine, or, past what a turn copies (25 MiB a file, 8 files, 50 MiB together), handed to it by its path.";

    "outcome.propose" => OutcomePropose(OutcomePropose), Anyone, None, "Propose a new top-level outcome from a discussion, as its project's Hive: a title and a first statement (raises the `change` ask itself; accepted, creates and links it; declined, won't re-offer the same title there). If direction or done-criteria are open, raise a `choice` ask first; spend or destructive acts still need an `approve`/`spend` ask.";
    "outcome.create" => OutcomeCreate(OutcomeCreate), Anyone, None, "Create an outcome, or with a parent a part of one. An agent makes a new top-level one here only on the member's direct word to make it now, else proposes it (`outcome_propose`). A part is made by the project's Hive alone.";
    "outcome.rename" => OutcomeRename(OutcomeRename), Anyone, None, "Rename an outcome.";
    "outcome.rank" => OutcomeRank(OutcomeRank), Anyone, None, "Move one outcome among its siblings: `rank` is a sort key compared as text, between its new neighbours' (in `record_rows`). To set an order by ids: `outcome_reorder`.";
    "outcome.reorder" => OutcomeReorder(OutcomeReorder), Anyone, None, "Set the order of a project's sibling outcomes by their ids, first first (one alone: `outcome_rank`). It is their priority: when a role has no room, its queued threads start in that order.";
    "outcome.hand_over" => OutcomeHandOver(OutcomeHandOver), Anyone, None, "Make another open Hive discussion of its project (`to`, a thread id, never a role) an outcome's keeper, with why: sent by its keeper, the member or the project's Hive check-in. Naming the current keeper does nothing; a hidden check-in is refused: start a fresh Hive thread for a stalled or split outcome. Metadata only: events about it go to a hidden Hive check-in, never its keeper.";
    "outcome.move" => OutcomeMove(OutcomeMove), Anyone, None, "Move an outcome under another, or to the top level.";
    "outcome.park" => OutcomePark(OutcomePark), Anyone, None, "Put an outcome off until a time, or until resumed. To freeze items together behind one hold, use `hold_set`/`hold_release`.";
    "outcome.resume" => OutcomeResume(OnOutcome), Anyone, None, "Bring a parked outcome back.";
    "outcome.state" => OutcomeState(OutcomeStatement), Anyone, None, "Write the statement of where an outcome stands.";
    "outcome.close" => OutcomeClose(OnOutcome), Anyone, None, "Mark an outcome done. Refused while anything under it is still owed. Ask the owner first (`ask_raise`) unless just confirmed.";

    "item.file" => ItemFile(ItemFile), Anyone, None, "File one task (`touches` paths); fold 2-5 small related fixes into one call (never split; bulk: `item_batch`). Joins open. Never file gated, spend or destructive work before an `approve`/`spend` ask's yes.";
    "item.claim" => ItemClaim(ItemClaim), Anyone, None, "Claim an item, with a lease, for the calling thread: leave `thread` out. To start a worker on it, pass `claim_item` to `thread_create`.\n\nClaim an item, with a lease, for the calling thread: leave `thread` out. To start a worker on it, pass `claim_item` to `thread_create`. An item whose `gate` is not empty is refused until its gate ask is approved or active standing approvals cover every gate on it, which lifts them as it is claimed; its live holder claims it again all the same.";
    "item.renew" => ItemRenew(ItemClaim), Anyone, None, "Renew the lease on a claimed item, never shortening it; a thread leaves `thread` out. A lapsed lease is not renewed.";
    "item.release" => ItemRelease(ItemRelease), Anyone, None, "Give up your claim; the holder stays for another thread to claim. Not needed after `item_hold`, which clears it.";
    "item.hold" => ItemHold(ItemHold), Anyone, None, "Hand an item on, clearing any claim. Member: also `ask_raise`. Outside: `item_park`, `wake_set` or a watcher routine (no project: `wake_set`). Brief its worker: `handoff` (handoff@1, <=6 KiB) or board `handoff_post`.";
    "item.wait" => ItemWait(ItemWait), Anyone, None, "Set several waits on an item (`on`: items, times, events, room, holds; `replace` drops the others). A single one: `wait_add`.";
    "item.stuck" => ItemStuck(ItemStuck), Anyone, None, "Say an item is stuck, with the reason in words. Its holder or the project's Hive says so; the reason is shown as the cause until the item next moves.";
    "item.update" => ItemUpdate(ItemUpdate), Anyone, None, "Edit an open or parked item's title or body: write a spec into the item or amend it. The member, the project's Hive, the thread that owes it, the thread holding its active claim (or a helper), or Home.";
    "item.rank" => ItemRank(ItemRank), Anyone, None, "Move an item within its outcome.";
    "item.park" => ItemPark(ItemPark), Anyone, None, "Put an item off until a time or an event. Give `until` (epoch ms; an outside wait's recheck date), `event` or both, whichever comes first: at least one required. Name an event by id: `ask.answered:<ask>`, `job.ended:<job>`, `item.closed:<item>`; bare names are refused. `item_resume` brings it back early. Parking again replaces its earlier park and any `wake_set`. To freeze several: `hold_set`.";
    "item.resume" => ItemResume(OnItem), Anyone, None, "Bring a parked item (`item_park`) back to open now. To take off one wait: `wait_remove`.";
    "item.close" => ItemClose(ItemClose), Anyone, None, "Close an item with its `proof`, an object of its `closes_on` kind (`{kind:\"manual\",note}`).";
    "item.reopen" => ItemReopen(ItemNote), Anyone, None, "Reopen a closed or dropped item as a new round.";
    "item.drop" => ItemDrop(ItemNote), Anyone, None, "Drop an item no longer owed, with a note why; its solo open asks are withdrawn and reopening does not restore them. Ask the owner first (`ask_raise`) to drop several, unless just confirmed.";
    "item.move" => ItemMove(ItemMove), Anyone, None, "Move an item to another outcome or another project.";
    "item.set_scope" => ItemSetScope(ItemSetScope), Anyone, None, "Set an item's lanes (for the project's lane WIP limits) and what its work touches (never started beside work that meets it). The member, the project's Hive, or the thread holding its claim.";
    "item.batch" => ItemBatch(ItemBatch), Anyone, None, "One action on up to 32 items already filed, in one call, each on its own: `dispatch`, `reclaim`, `close_stale` or `hold` (one shared hold: `hold_set`; new items: `item_file`). The member or the project's Hive.\n\n`dispatch` starts a worker on each ready item (lane limits, role room and overlaps checked), `reclaim` takes back idle claims, `close_stale` closes items untouched past the stale age, `hold` keeps items from the hub (with `reason` and `recheck_condition`, held in the check-in ledger). A `dispatch` with `target` runs its workers there (`places_targets`), ahead of each item's own target and its role's, never changing the role. Each item answers `ok`, or a `code` and why.";
    "item.decide_overlap" => ItemDecideOverlap(ItemDecideOverlap), Anyone, None, "Decide an overlap of two items about one thing, which holds both from dispatch (`overlap_undecided`) until decided: `parallel` (side by side; explicit waits kept; across projects, `item`'s side only), `queue` (`item` waits on `other`) or `yield` (`item` dropped for `other`, `note` its drop note). `thing` narrows it to one shared thing. The member or the item's project's Hive.";

    "playbook.create" => PlaybookCreate(PlaybookCreate), Anyone, None, "Create a legacy playbook row: how this project handles one kind of work, as guidance and its usual steps (each with its role, proof, gate, whether it loops, and what it waits on). The member's, and older records': no thread is offered it, as a project's playbooks are wiki pages in `playbooks/` now.";
    "playbook.update" => PlaybookUpdate(PlaybookUpdate), Anyone, None, "Change a legacy playbook row's name, guidance or steps (the member's; playbooks are wiki pages in `playbooks/` now). Outcomes started from it keep the items they have.";
    "playbook.remove" => PlaybookRemove(OnPlaybook), Member, None, "Remove a playbook. Outcomes started from it keep their items and the record of where they started.";
    "playbook.copy" => PlaybookCopy(PlaybookCopy), Member, None, "Copy a playbook into another project of the workspace: a copy, not a link. A playbook is a project's, made, changed and used there.";
    "playbook.file" => PlaybookFile(PlaybookFile), Anyone, None, "Start an outcome from a playbook, as a Hive thread of its project or the member: its steps are filed as items under the outcome, each waiting on the steps it names (the one before, when it names none). The outcome records the playbook; each change to its plan after is a line in its history.";
    "hold.set" => HoldSet(HoldSet), Anyone, None, "Freeze or park a selection of items behind one hold, released by an item, a time or a member's go. A `go` hold can only be released by a member directly; use `time` or `item` when a thread may release it early.";
    "hold.release" => HoldRelease(OnHold), Anyone, Some("the hold is released by a member's go"), "Release a hold and every item waiting on it. Only `time` or `item` holds can be released by a thread; `go` holds require the member.";
    "wait.add" => WaitAdd(WaitAdd), Anyone, None, "Add one wait on an item or routine (paired with `wait_remove`): an item, place, connection, account, or event (`ask.answered:<ask>`, `job.ended:<job>`, `item.closed:<item>`). Several at once: `item_wait`. Place/connection/account waits stay open while down.";
    "wait.remove" => WaitRemove(WaitRemove), Anyone, None, "Take a wait off an item or a routine.";

    "thing.upsert" => ThingUpsert(ThingUpsert), Anyone, None, "Record a thing work is about, or update it. Its key is normalized so two reports of one thing match.";
    "thing.link" => ThingLink(ThingLink), Anyone, None, "Say an item is about a thing.";
    "thing.unlink" => ThingUnlink(ThingUnlink), Anyone, None, "Say an item is no longer about a thing.";
    "thing.report" => ThingReport(ThingReport), Anyone, None, "Report a thing's state, its version, an event, or the result of a check on it.";

    // `ask.raise`: its refusal hint is a second paragraph on purpose, so the
    // tool, which says its first paragraph alone, spends its 4 KB on the
    // parts and restraint (AB-3A); the refusal itself says what is missing.
    "ask.raise" => AskRaise(AskRaise), Anyone, None, "Ask in parts, one per question: `choice` for forks, `approve`/`spend` before gated acts. Not if settled, delegated or asked. Bundle setting/rule/project/role: `settings_propose`; goal: `outcome_propose`.\n\nOne lacking something is refused with what is missing and an example.";
    "ask.answer" => AskAnswer(AskAnswer), Anyone, None, "Answer one part of an ask: the member (or owner's assistant), or the project's Hive if raised to it (never `audience: member`, a draft, spend or standing approval).\n\nOf settings a thread asked to change, Hive answers only a sandbox `job_start` raised to it: its yes starts the job.";
    "ask.answer_many" => AskAnswerMany(AskAnswerMany), Anyone, None, "Answer several parts of asks at once.";
    "ask.take_back" => AskTakeBack(AskTakeBack), Anyone, None, "Take an answer back. Refused once it has been used. The member, or the owner's own assistant thread.";
    "ask.update" => AskUpdate(AskUpdate), Anyone, None, "Change your open ask while it waits, saying why in `reason`: title, brief, blocks, or unanswered parts added, replaced or removed. Answered parts stay as they are; an ask for a gate is never changed.";
    "ask.combine" => AskCombine(AskCombine), Anyone, None, "Write the one message a merged To send ask is sent as: Hive folds the drafts, or the member edits it. Empty: each draft's own text again.";
    "ask.edit" => AskEdit(AskEdit), Anyone, None, "Rewrite a draft before it is answered, as one message or several in order: the yes sends exactly that. A folded message of a merged ask is cleared. The member, or the owner's own assistant thread. A proposal's fields (`patch` of kind `change`) are the member's alone to edit.";
    "ask.split" => AskSplit(AskSplit), Anyone, None, "Take a merged draft back out of a To send ask into its own ask; with no part named, every draft that can be. The first draft always stays, and so does one whose thread was removed: naming it is refused. The member, or the owner's own assistant thread.";
    "ask.escalate" => AskEscalate(AskEscalate), Anyone, None, "Pass an open ask raised to Hive on to the Inbox: a Hive thread of its project may; the member answers it then, not Hive. `to` names the member; `note` says why.";
    "ask.withdraw" => AskWithdraw(AskWithdraw), Anyone, None, "Withdraw an open ask: its asker, a thread above it, its project's Hive, the owner's assistant, or a member. Not an answer; a blocking ask stops blocking. A member's or the owner's assistant's `note` (words, files or references) wakes each asker; none, no wake.";
    "notice.post" => NoticePost(NoticePost), Anyone, None, "Tell a person something that needs no answer. Post one for a finished request, artifact or major milestone; its `deliverables` (documents, files, UI images) arrive with it, web pages go in `links`. A repeated key is dropped. Check active notices first (`record_rows` `notices`): name each replaced one in `supersedes`.";
    "notice.dismiss" => NoticeDismiss(NoticeDismiss), Anyone, None, "Dismiss a notice: marked past, it leaves the active notices. The member, or the owner's own assistant thread; a security notice, the member alone.";
    "notice.withdraw" => NoticeWithdraw(NoticeWithdraw), Anyone, None, "Withdraw an active notice gone stale, as feedback or newer work makes it: the thread that posted it, a thread that started that thread, the Hive of that thread's project, the owner's assistant thread, or a member may; never one the member or the hub posted, unless you are the owner's assistant (a security notice: the member alone). `note` says why.";

    "rule.add" => RuleAdd(RuleAdd), Anyone, Some("the rule is a standing approval"), "Add a lasting project or workspace rule; for messaging channel reply or tone rules use `channel_rule_set` and `channel_style_set`. A way of working (`kind: way`) is told to threads. Learned rules take no `origin`; quoting the member, `origin` names their message/ask with exact words. Answers open asks.";
    "rule.edit" => RuleEdit(RuleEdit), Anyone, Some("the rule is a standing approval"), "Change a rule. Only what is given changes. A thread changes a way of working a thread wrote down on its own; one the member said needs his words in `origin`.";
    "rule.remove" => RuleRemove(OnRule), Member, None, "Remove a rule, in one step. An agent that wants one gone raises a change ask.";
    "rule.mark" => RuleMark(RuleMark), Member, None, "Mark a use of a rule as wrong.";
    "rule.used" => RuleUsed(RuleUsed), Hub, None, "Log a use of a rule: the judge let a thread's action go ahead on it. A standing approval's limits are enforced here.";

    "role.create" => RoleCreate(RoleCreate), Anyone, Some("it sets the role's model, harness, effort or fallbacks, where its threads run, how many of its threads run at once, what the role may do, or how much its harness asks first"), "Create a role in a project. Pass `scope` (`{kind: \"project\", project}`), `name` and `text` (when to use it); threads omit member-only `model`/`harness`/`effort`/`reads_only`/`picks_up`.\n\nCreate a role in a project. Pass `scope: {kind: \"project\", project}`, `name`, and `text` (when to use it, written for the other agents who hand work to it). Roles are a project's; the workspace keeps only the five that do the system's own work. Setting `model`, `harness`, `effort`, `reads_only`, `picks_up` or concurrency is member-only (threads omit those fields).";
    "role.update" => RoleUpdate(RoleUpdate), Anyone, Some("it sets or empties the role's model, harness, effort or fallbacks, where its threads run, how many of its threads run at once, what the role may do, or how much its harness asks first"), "Change a role's given fields. A thread's change to a member-only field asks the member just what changes; their yes applies it.";
    "role.remove" => RoleRemove(OnRole), Anyone, None, "Remove a role. Confirm via `ask_raise` before removing existing records (even if told \"go\"); skip only for a throwaway you just created.";

    "model.add" => ModelAdd(ModelAdd), Anyone, None, "Add a model: `name`, the `names` each harness or provider calls it by, its `efforts`, and the `accounts` that serve it, by name (`accounts_list`).";
    "model.update" => ModelUpdate(ModelUpdate), Anyone, None, "Change a model's names, efforts, or accounts. Only given fields change; update harness or provider aliases via `names` while `model` stays the lookup key for updates and `model_remove`.";
    "model.remove" => ModelRemove(OnModel), Anyone, None, "Remove a model.";

    "account.add" => AccountAdd(AccountAdd), Member, None, "Add a sign-in or a key with a model provider. A provider has one sign-in: a second is refused, and the one there is signed in again (`account.sign_in`) to change it.";
    "account.sign_in" => AccountSignIn(AccountSignIn), Member, None, "Start a sign-in for an account.";
    "account.finish_sign_in" => AccountFinishSignIn(AccountFinishSignIn), Anyone, Some("the caller is not the hub, sending what the helper named in the sign-in caught"), "Finish a sign-in with what the person pasted, or what a helper caught. With neither, the return one of the member's machines caught is used, where one was. Sent by the member, or by the hub for the helper named in the sign-in. What is handed in goes to the provider and is kept in no row.";
    "account.turn_off" => AccountTurnOff(OnAccount), Member, None, "Switch an account off. Its threads move to another account that serves the same model.";
    "account.turn_on" => AccountTurnOn(OnAccount), Member, None, "Switch an account back on.";
    "account.spend_reset" => AccountSpendReset(AccountSpendReset), Member, None, "Spend one saved reset. A repeat of the same command spends nothing more.";
    "account.spend_when_best" => AccountSpendWhenBest(AccountSpendWhenBest), Member, None, "Let the hub spend a saved reset at the time it advises (`hub_reset_plan`): only when its account was read in the last 10 minutes and the provider says it can be spent.";
    "account.warm_up" => AccountWarmUp(AccountWarmUp), Member, None, "Switch warm-up on or off: a small request just after a window ends, so the next starts early.";
    "account.remove" => AccountRemove(OnAccount), Member, None, "Remove an account.";
    "account.update" => AccountUpdate(AccountUpdate), Member, None, "Change an account's plan, address, format, credential or billing. To add, map, edit or toggle a single model on an account, use `account_set_model`.";
    "account.cancel_sign_in" => AccountCancelSignIn(OnAccount), Member, None, "Call off a sign-in under way: what the hub kept for it (its PKCE verifier, its device code) is let go, and polling for it stops. A sign-in already with the provider is not called off.";
    "account.discover_models" => AccountDiscoverModels(OnAccount), Member, None, "Ask an account's subscription (Claude, ChatGPT, Antigravity, the Gemini CLI) or API provider for its models now. A subscription's are indexed and on; a provider's are offered, off. The hub also asks on sign-in, every 6 hours, and when a harness is added or upgraded.";
    "account.set_model" => AccountSetModel(AccountSetModel), Member, None, "Turn one of an account's models on or off, set what it can do (tools, reasoning, vision, context window, small and fast), or add one by hand (never to an AI lab's sign-in).";
    "account.remove_model" => AccountRemoveModel(AccountRemoveModel), Member, None, "Remove a model added to an account by hand. One its subscription lists is turned off instead.";
    "api_provider.add" => ApiProviderAdd(ApiProviderAdd), Member, None, "Add an API provider: a preset (Anthropic API, OpenAI API, OpenRouter, OpenCode Zen) or a custom base URL and wire (`anthropic`, `openai_compatible` or `gemini`), model ids and harnesses. Key kept by hub (`secret_ref`, or member pastes). Call directly; hub raises the approval ask.";
    "api_provider.update" => ApiProviderUpdate(ApiProviderUpdate), Member, None, "Change an API provider: its label, a custom one's base URL or wire, its models (the whole list), its harnesses, or its key (pasted in Settings, or a kept secret named by `secret_ref`; the old one is let go).";
    "api_provider.set_model" => ApiProviderSetModel(ApiProviderSetModel), Member, None, "Add a model an API provider serves, or give one it serves a new id there.";
    "api_provider.remove_model" => ApiProviderRemoveModel(ApiProviderRemoveModel), Member, None, "Stop an API provider serving a model.";
    "api_provider.test" => ApiProviderTest(OnApiProvider), Member, None, "Try an API provider's key at its base URL now, and keep how it fared on the provider.";
    "api_provider.remove" => ApiProviderRemove(OnApiProvider), Member, None, "Remove an API provider: the key the hub kept for it is let go, and routing no longer names it.";
    "pill_router.connect" => PillRouterConnect(PillRouterConnect), Member, None, "Connect the workspace's pill-router at its address. Its key is pasted in Settings, or named by a kept secret (`secret_ref`), and kept by the hub, never in the record. Harnesses run on it once put on it with `harness.set_auth` (`pill_router`).";
    "pill_router.update" => PillRouterUpdate(PillRouterUpdate), Member, None, "Change pill-router: its address, on or off, or its key (pasted in Settings, named by `secret_ref`, or let go with `clear_key`). Switched off, turns on it are refused, never run on anything else.";
    "pill_router.sync" => PillRouterSync(PillRouterSync), Member, None, "Ask the hub to look at pill-router again and sync the models it routes (it also looks every five minutes while connected and on).";
    "pill_router.set_model" => PillRouterSetModel(PillRouterSetModel), Member, None, "Turn a model pill-router routes on or off, among those the hub synced: off, no harness runs it on pill-router.";
    "pill_router.disconnect" => PillRouterDisconnect(PillRouterDisconnect), Member, None, "Disconnect pill-router: its key is let go, and each harness on it is left on API with no provider chosen, its turns refused until another is chosen.";
    "harness.add" => HarnessAdd(HarnessAdd), Member, None, "Add a harness the workspace runs. After adding, change settings like `models.default` with `harness_set`, picture or icon with `harness_set_icon`, and auth with `harness_set_auth`. One shipped as a default stays available until added.";
    "harness.set" => HarnessSet(HarnessSet), Member, None, "Change a harness's settings after it is added (`models.default` and the rest), merged into what it has; a key given an empty value is removed. Every node is sent them again.";
    "harness.set_icon" => HarnessSetIcon(HarnessSetIcon), Member, None, "Set or clear a harness's picture.";
    "harness.set_version" => HarnessSetVersion(HarnessSetVersion), Member, None, "Set the version of a harness every node should have.";
    "harness.remove" => HarnessRemove(OnHarness), Member, None, "Remove a harness.";
    "harness.set_auth" => HarnessSetAuth(HarnessSetAuth), Member, None, "Choose how a harness signs in: its own account (Claude, ChatGPT, Antigravity, Muse, OpenCode; signed in once at the hub, which hands each turn a grant), one API provider whose key the hub holds (the harness reaches the hub with the thread's token, never the key), or `pill_router`, the workspace's pill-router once connected. One auth per harness: no pool, no routing between accounts.\n\nChoose how a harness is signed in: its own account (Claude, ChatGPT, Antigravity; signed in once at the hub, which renews it and hands the turn's node or cloud sandbox a grant before each turn: Claude and ChatGPT get the access token alone, never the refresh token; Antigravity gets its own token file, refresh token included, as its server renews mid-turn) or one API provider the hub holds the key of (the harness is pointed at the hub with the thread's token, never the key), or `pill_router`, the workspace's pill-router once connected (no provider). One auth per harness: there is no pool and nothing routes between accounts. A harness whose API provider is removed stays on API with none chosen, its turns refused, until another provider or its account is chosen. Muse is an account harness too: signed in once at the hub, each turn gets a key the hub mints, or the sign-in its node keeps until the hub holds one. OpenCode is an account harness too: signed in once at the hub with its console's device code (and the org it acts for), each turn gets the access token alone, never the refresh token, or the sign-in its node keeps until the hub holds one; it may also take an Anthropic or OpenAI-compatible API provider or pill-router. Only Pi runs on API providers alone and never takes `account`. A harness a member added (not Pi) takes `account` too: back on the sign-in its node keeps. Muse may also take an OpenAI-compatible API provider or pill-router (it sends OpenAI's Responses API through the gateway).";
    "harness.set_sources" => HarnessSetSources(HarnessSetSources), Member, None, "Put OpenCode or Pi on several sources at once (its `account`, `pill_router`, `providers`), each with its own models. A thread picks one by `source`; else the first serving its model. AI lab harnesses take one source (`harness.set_auth`).";
    "harness.set_model" => HarnessSetModel(HarnessSetModel), Member, None, "Turn one model on or off for one harness alone, on one source (`account`, `pill_router` or `api:<provider>`; left out, the one it runs on now), or `enabled: null` to follow the source's switch again. Harnesses sharing a provider each keep their own subset; the provider's own switch, credentials and catalog stay shared and untouched.";
    "harness.set_models" => HarnessSetModels(HarnessSetModels), Member, None, "Turn several models on or off for one harness alone, on one source (as `harness.set_model`), all or none: 1 to 500 at once, each checked before any is set.";
    "harness.sign_in" => HarnessSignIn(HarnessSignInChange), Member, None, "Start, call off or sign out a harness's own sign-in (Muse) on one machine. A thread sends it through `harness_sign_in`, which reads how it stands too.";
    "harness.update" => HarnessUpdate(HarnessUpdateChange), Member, None, "Update a harness's CLI on one machine to its newest release, or call its update off: the workspace's owner alone. A thread sends it through `harness_updates`, which reads how it stands and checks for a release too.";

    "thread.create" => ThreadCreate(ThreadCreate), Anyone, None, "Create a thread, in a project or outside any. A thread starts another only in its own role or one that may do no more (none named: its own); a project's Hive, in any project role. It may name the new thread's `model`, `harness` and `effort`; else the role's or the workspace default runs. `handoff` (handoff@1, <=6 KiB) or `handoff_post` (a board seq): told as data.\n\nCreate a thread, in a project or outside any. A thread in a project that leaves out `project` starts it in its own project; a project's role is for that project's threads only. The member picks no role: a thread he starts outside a project has none, and one he starts in a project is a discussion with Hive; naming a role, he is refused. A thread starts another only in its own role or in one that may do no more; a project's Hive starts its project's threads in any role. With no role named, a thread a thread starts is in its starter's role. A thread may choose the `model`, `harness` and `effort` of a thread it starts, checked as a member's choice is. In a harness that runs nothing without a model, one naming none gets its role's or the workspace default where that harness runs it, or is refused naming the models it runs.";
    "thread.send" => ThreadSend(ThreadText), Anyone, None, "Queue a message for a thread's next turn (`thread_steer` enters a running one). `mentions` may tag roles (of that project or the workspace), models (name, harness, effort) or projects (`{kind: project, project}`), which the turn's agent honors when it coordinates or delegates. A file `attachment_upload` kept, named in the words as `[[pill:att:<id>:<name>]]`, goes with it.\n\nSend a message to a thread. It waits in the thread's pending list until the thread's next turn takes it, never put into one that runs (`thread.steer` does that): consecutive messages other threads sent, alike in where they run and whose word they carry, are taken together by one turn, oldest first, each under its sender and when it was sent. The answer says how the thread stands and how many wait. It may tag roles (in a project's thread: a role of that project or of the workspace), models (by name, with a harness and an effort) or projects it can see in `mentions`: the turn's agent is told to honor them when it coordinates or delegates the work. A file `attachment.upload` kept, named in the words as `[[pill:att:<id>:<name>]]`, goes with the message as `thread.send_attached` carries it. A member writing in an archived (settled) thread brings it back, as `thread.unarchive` does, and the message is queued in the same command (`thread.unarchived`, then an untitled thread's `thread.renamed`, then `thread.message_queued`); a thread of an archived project stays settled and the message is refused. Anyone else is refused while the thread is archived.";
    "thread.send_attached" => ThreadSendAttached(crate::attach::SendAttached), Anyone, None, "Send a thread a message with extras: comments, record `refs` (`[{kind,id}]`, never files), view events, node `files` (`[{path}]`, no upload needed), and kept `attachments` (`att_...` via `attachment_upload`, not `picture_upload`'s `sha256:...`). Inline chips: `[[pill:ref:<kind>:<id>]]`, `[[pill:att:<id>:<name>]]`, `[[pill:file:<node>:<path>]]`. `steer`: into running turn.\n\nSend a thread one message with what it carries besides words: comments pinned to what an agent brought (lines of a diff, a region of a picture, a PDF page, a moment of a video, an element of a page, a failing check or review comment), references (a thread, discussion, project, outcome, item, ask, notice, page, routine, wiki page or board message), events an interactive view sent, files the hub keeps (`attachments`, ids `attachment.upload` gave) and files on nodes (`files`). The words may carry chips where they stand: `[[pill:ref:<kind>:<id>]]`, `[[pill:att:<id>:<name>]]`, `[[pill:file:<node or empty>:<path>]]`. Each reference is resolved to what the receiving thread may see, never across a sealed compartment. The thread reads the words with each chip as a link where it stood, a plain list of the rest, and the whole structure in a `pill-attached` block. With `steer`, into the running turn. Without `steer`, a member writing in an archived (settled) thread brings it back as `thread.send` does (`thread.unarchived`, then any auto-title's `thread.renamed`, then `thread.message_queued`, in one command); anyone else is refused while it is archived.";
    "thread.steer" => ThreadSteer(ThreadText), Anyone, None, "Send a message into the turn that is running, without stopping what it does. Refused when no turn runs: send it instead. Its `mentions`, and a kept file named in its words, are those of `thread.send`.";
    "thread.interrupt" => ThreadInterrupt(OnThread), Anyone, None, "Stop a thread's turn and everything it started; the thread stays warm. A turn only wanted or waiting for room is dropped at once.";
    "thread.respond" => ThreadRespond(ThreadRespond), Member, None, "Answer a request the thread's agent made: `request` is the ask's id; `response` is one answer when one part is open (an answer, or words), or the answers by part.";
    "thread.ask_peer" => ThreadAskPeer(ThreadAskPeer), Anyone, None, "Ask another thread of the workspace a question directly. It reaches that thread at its next step, as a steer does (waking it if asleep). With `blocking`, your turn waits up to `wait` for the answer (none: until answered; a later one still arrives); without, it comes at your next step. Ask your own project's Hive with an ask; another project's Hive asks it here (never across a sealed compartment).\n\nAsk another thread of any project of the workspace a question directly, from the thread asking. It reaches that thread at its next step, as a steer does (an asleep thread is woken), and the answer comes back to the asker: with `blocking`, the asking turn waits for it up to `wait` (any length; left out, until it is answered, comes back or the turn ends), then goes on told there is no answer yet (a later answer still arrives); one call is held at most twenty minutes and then answers `waiting` while the turn still waits: the same question asked again (same thread, same words) waits on it again, never asked twice, or with `blocking: false` stops waiting; without, it reaches the asker at its next step. A question to a thread that ends, is removed or cannot answer comes back with why. Hive is not told. A project's own threads ask its Hive with an ask, never this way; another project's Hive (or the owner's thread outside projects) asks a project's Hive directly here, never one across a sealed compartment, nor its hidden check-in.";
    "thread.answer_peer" => ThreadAnswerPeer(ThreadAnswerPeer), Anyone, None, "Answer a question another thread asked this one, in a line or two. It goes back into the asking turn, or to the asking thread as a message when that turn has ended.";
    "thread.rename" => ThreadRename(ThreadRename), Anyone, None, "Rename a thread.";
    "thread.link" => ThreadLink(ThreadLink), Anyone, None, "Link a thread to an outcome, or with `on: false` remove the link.\n\nLink a thread to an outcome, or remove the link.";
    "thread.move" => ThreadMove(ThreadMove), Anyone, Some("it moves a contact's conversation or the owner's own, or a thread into or out of sealed work"), "Move a thread to a project, or outside any. One with no role coming in is a discussion with its Hive; one with Hive leaving has no role. A thread moves one it manages; a project's thread none out to Home nor in with another's Hive, its worker none out of it; none leaves isolation.";
    "thread.handoff" => ThreadHandoff(ThreadHandoff), Anyone, None, "Continue this same thread on another model, harness, effort or place from its next turn (`thread_create` is for new work); refused while a turn runs or waits. The member, the thread, a thread that started it or its project's Hive may hand it off, to a place its role may use; a contact's model is the member's. Name the harness with a model 2+ harnesses run; a thread that has run keeps its harness.\n\nContinue a thread on another model, harness, effort or place from its next turn; refused while a turn runs or waits. The member, the thread, a thread that started it or its project's Hive may hand it off, to a place its role may use; a contact's conversation's model is the member's. Name the harness with a model 2+ harnesses run; a thread that has run keeps its harness.";
    "thread.compact" => ThreadCompact(ThreadCompact), Anyone, None, "Compact a thread's context before its next turn, in the same session (`thread_rotate`: a fresh one); refused while a turn runs or waits. `handoff` says what it must keep. The member, the thread itself or a thread that started it (when its role compacts `auto`), or its project's Hive.\n\nCompact a thread's context before its next turn; refused while a turn runs or waits. `handoff` says what it must keep. The member, the thread itself or a thread that started it (when its role compacts `auto`), or its project's Hive.";
    "thread.rotate" => ThreadRotate(ThreadRotate), Anyone, None, "Rotate a thread's harness session in place: same thread, fresh session from its next turn, opened with a brief (your `handoff`, the last messages, where full history is). `include_recent: false` clears context instead: no message replayed, only your `handoff`. Waits for a running turn; nothing is stopped. The thread itself, the member, the hub, a thread that started it, or its project's Hive.";
    "thread.restore" => ThreadRestore(ThreadRestore), Anyone, None, "Undo what a thread's turns changed, back to a point a `changes` entry in its transcript offers (an archived thread: `thread_unarchive`); refused while a turn runs or waits. The member, the thread itself, a thread that started it or its project's Hive.";
    "thread.pin_place" => ThreadPinPlace(ThreadPinPlace), Anyone, None, "Pin a thread to a place it moves to, or unpin.";
    "thread.allow_paths" => ThreadAllowPaths(ThreadAllowPaths), Member, None, "Add folders to a task's own: `paths` (absolute, or under the home folder; never `..`) it works in and hands on, saying `why` in a line. Reading files on a node (`files_list_on_node`, `files_read_from_node`) needs this only where folder access there is fine-grained, or on a node too old to read past a task's folders. A thread's call is always asked of the member.";
    "thread.pin" => ThreadPin(ThreadPin), Anyone, None, "Pin a thread, or unpin it.";
    "thread.set_auto_settle" => ThreadSetAutoSettle(ThreadSetAutoSettle), Anyone, None, "Keep a thread from being auto settled, or let it settle by itself again. `auto_settle: false` is the member's Don't auto settle; `true` lets it settle when quiet, from a fresh window. Settling it by hand still works.";
    "thread.set_prompt_cache_ttl" => ThreadSetPromptCacheTtl(ThreadSetPromptCacheTtl), Anyone, None, "Set a thread's own Claude prompt cache lifetime, over its role's: `5m` or `1h` (cache writes cost more for `1h`, so only the member sets it; reads after a long pause stay warm). Null goes back to its role's, else the CLI's own choice. Other harnesses ignore it.";
    "thread.reorder" => ThreadReorder(ThreadReorder), Member, None, "Put discussions of one project, or with no project the Home threads, in a new order, first first: the member's own order. Ones left out keep their places among them; ones not placed (new, or written in by the member since) show above, the last made or written in first.";
    "thread.snooze" => ThreadSnooze(ThreadSnooze), Anyone, None, "Snooze a thread until a time, or end the snooze.";
    "thread.wait_helpers" => ThreadWaitHelpers(ThreadWaitHelpers), Anyone, None, "Wait on your helpers or threads you started (left out: you), never your own commands: `mode` `each` (default), `all` or `any`; `helpers` names them, one already done is reported at once; `wake_on_blocked` wakes on an ask holding one up, stuck item or failure; `timeout_ms` wakes with their status; `indefinite` parks until `clear`. Reports list verified files, items, deliverables and Git state.";
    "thread.fork" => ThreadFork(ThreadFork), Member, None, "Fork a thread into a new one of its own (same project, role, model and place) that begins with a copy of its conversation: whole, or up to a transcript piece (`upto`, inclusive) of the version shown (`version`). A settled thread may be forked; the fork starts active. Nothing the source holds or waits on comes with it. A contact's conversation is never forked.";
    "thread.rewind" => ThreadRewind(ThreadRewind), Anyone, None, "Rewind a thread to a member's message: the conversation from it on is set aside as an earlier version and it goes on from just before, its harness started afresh; with `restore_files`, files its turns touched since are put back from its git checkpoints, refused where changed outside the thread unless `confirm_conflicts`. The member, the thread itself, one that started it or its project's Hive.\n\nRewind a thread to a member's message: the conversation from it on is set aside as an earlier version and the thread goes on from just before it, its harness started afresh; with `restore_files`, the files its turns touched since are put back from its git checkpoints, refused where changed outside the thread unless `confirm_conflicts`. The member, the thread itself, a thread that started it or its project's Hive.";
    "thread.edit" => ThreadEdit(ThreadEdit), Member, None, "Edit a message the member sent and run the thread again from it, as a new version in the same thread: the turn running is stopped (its transcript stays under the old version), the old version's open asks are withdrawn, and its tasks and outcomes are left for Hive to keep or close.";
    "thread.queued_edit" => ThreadQueuedEdit(QueuedEdit), Anyone, None, "Edit a message that is queued to be sent.";
    "thread.queued_move" => ThreadQueuedMove(QueuedMove), Anyone, None, "Move a queued message to another place in line.";
    "thread.queued_cancel" => ThreadQueuedCancel(QueuedOne), Anyone, None, "Cancel a message that is queued to be sent.";
    "thread.queued_clear" => ThreadQueuedClear(QueuedClear), Anyone, None, "Cancel several queued messages at once: those `messages` names, those queued by `before_at`, or both together (one is needed). Never the one a running turn is taking. A thread clears its own queue or one it manages; elsewhere, only messages it sent. Read them first with `thread_queued_list`.";
    "thread.archive" => ThreadArchive(OnThread), Anyone, None, "Archive a thread: kept, back with `thread_unarchive` (`thread_remove` is for good). Its claims, board schedules, watches and open asks end; unarchiving does not bring those back.";
    "thread.unarchive" => ThreadUnarchive(OnThread), Member, None, "Bring an archived thread back, asleep: it takes messages again. Refused while its project is archived.";
    "thread.remove" => ThreadRemove(ThreadRemove), Member, None, "Remove a thread for good, with what it holds (messages, asks, wakes, claims, helpers); running turns stop, log stays. To keep it: `thread_archive`. Ask the owner first (`ask_raise`) unless just confirmed.";
    "thread.seen" => ThreadSeen(ThreadSeen), Member, None, "Record the revision a member has seen a thread at.";
    "thread.integration_choose" => ThreadIntegrationChoose(IntegrationChoose), Member, None, "Say which integration of a kind a thread uses, among the equally matched ones of that kind that cover it: no ask need come first, and a later choice changes an earlier one.";
    "thread.register" => ThreadRegister(ThreadRegister), Anyone, None, "Register what this thread is doing (it is registered from its first message; call this to name its paths or when its focus shifts). A field left out is kept. Its title becomes the thread's unless the member named it. Others find it with `threads_index`.\n\nA thread is registered from its first message; call this to name the paths it touches or when its focus shifts: a title (one line, at most 80 characters; needed only the first time), a description (one line, at most 180; needed only the first time; longer is cut at a word boundary and the answer's `note` says so) and paths (at most 12; left out or `null`, the paths registered stay as they are; `[]` clears them; a list replaces them). `reason: finish` says its work is done: that stays the registration's latest reason until a later change of its fields. The record works its lineage out itself. The first call over an automatic registration is a new revision, the caller's; after that the same fields only confirm it. Its title becomes the thread's unless the member named it. Others find it with `threads_index`, and Memory by any title or description it ever had.";
    "thread.set_target" => ThreadSetTarget(ThreadSetTarget), Anyone, None, "Set where a thread runs from its next turn: `node:<node>`, `vm:<node>`, `sandbox:<provider>`, `sandbox:auto` or `sandbox:<p1>,<p2>`; none for its role's, project's or workspace's. A thread moves itself and threads under it to any machine or sandbox that reaches it (`places_targets`), conversation carried; one in an Isolated VM stays in one. `continue_with` goes on there once this turn ends.";
    "thread.set_vm_network" => ThreadSetVmNetwork(ThreadSetVmNetwork), Anyone, None, "Set how a thread's Isolated VM reaches the network from its next turn (`on`, `lan`, `tailnet`), or none for its project's, else the node's default. It only narrows the node's default. A thread sets it only for itself and the threads under it, and only narrower: widening it is the member's.";
    "thread.cua_stop" => ThreadCuaStop(ThreadCuaStop), Member, None, "Stop a thread's computer use now: its call in flight is refused, its desktop hold or queue place let go.";
    "threads.settle_idle" => ThreadsSettleIdle(ThreadsSettleIdle), Member, None, "Settle every idle thread in Home (`project` left out) or one project's discussions now, as auto-settle would, leaving out the `exclude`d threads and any with something open or waiting (asks, background work, jobs, helpers, peers, claims, replies, watches, wakes, routines). Gives the threads settled.";
    "discussion.create" => DiscussionCreate(DiscussionCreate), Anyone, None, "Start a discussion with a project's Hive, from a thread of any project (or by the member); sealed work opens one only in its own compartment. It links back to the thread it came from, says who started it and where, and opens with `first_message`, queued for that Hive, tagging the roles or projects in `mentions`.";

    "wake.set" => WakeSet(WakeSet), Anyone, None, "Wake an item or a thread at `due_at` or on `event`, whichever comes first; at least one is required. `job.ended:<job>`, `ask.answered:<ask>`, `item.closed:<item>` fire at once if already so; never poll by time.";
    "wake.cancel" => WakeCancel(OnWake), Anyone, None, "Cancel a wake.";

    "routine.propose" => RoutinePropose(RoutineCreate), Anyone, None, "Propose a routine: Hive for a project, Home for workspace (`change` ask; accepted, made on; declined, not re-offered). `when`: `{kind:\"at\",at:{times:[540],days:[\"mon\"]}}` (540=09:00) or `{kind:\"every\",interval}` (ms). `does`: `{kind:\"turn\",text}`, optional `to` (`{kind:\"same_thread\"}`) and, outside a project only, `role` (`rol_...`). Polling: `gate`. Report updates where the member reads them.";
    "routine.create" => RoutineCreate(RoutineCreate), Member, None, "Make a routine, on. `when`: `{kind:\"at\",at:{times:[540],days:[\"mon\"]}}` (540=09:00). `does`: `{kind:\"turn\",text}`, optional `to` (`{kind:\"same_thread\"}`) and, outside a project only, `role` (`rol_...`). Agents: `routine_propose`.";
    "routine.update" => RoutineUpdate(RoutineUpdate), Member, None, "Change a routine.";
    "routine.turn_on" => RoutineTurnOn(OnRoutine), Member, None, "Turn a routine on.";
    "routine.turn_off" => RoutineTurnOff(OnRoutine), Member, None, "Turn a routine off.";
    "routine.test" => RoutineTest(OnRoutine), Anyone, None, "Put a routine in test: it runs, records what it would have done, and changes nothing. The member or its project's Hive.";
    "routine.run_now" => RoutineRunNow(OnRoutine), Anyone, None, "Run a routine now, once. The member or its project's Hive; never a routine.";
    "routine.reset_position" => RoutineResetPosition(OnRoutine), Member, None, "Forget where a routine stopped reading.";
    "routine.remove" => RoutineRemove(OnRoutine), Member, None, "Remove a routine. Its runs stay in the log.";
    "settings.propose" => SettingsPropose(SettingsPropose), Anyone, None, "Propose several settings to the member as one ask, a part each with why: roles made or changed, rules, a project's name, icon, gates, places, repositories, shared work, targets, memory, check-ins, quiet timeout, and new routines or outcomes. 1 to 32 changes, in one or more projects, the workspace, or both. Together (default), the yeses are made at once or not at all.";

    "connection.make" => ConnectionMake(ConnectionMake), Anyone, None, "Make an integration: requires `name`, `kind`, `runs_on`, `summary`, and one backend (`reader` `#!` script, `cli`, or `mcp`), plus `use_when`. Audit open source before building one. It runs in test first.";
    "connection.update" => ConnectionUpdate(ConnectionUpdate), Anyone, None, "A new version of an integration: its reader, backend, summary, `use_when` (empty clears it) or declarations. It runs in test again unless only words change while ok.";
    "connection.test" => ConnectionTest(OnConnection), Anyone, None, "Test a connection: ids last between reads, reading twice returns nothing twice, the position only moves forward.";
    "connection.sign_in" => ConnectionSignIn(OnConnection), Member, None, "Sign in to a connection.";
    "connection.remove" => ConnectionRemove(ConnectionRemove), Member, None, "Remove a connection. While routines read through it, say what becomes of them: `purge` removes them (their runs stay in the log), `keep` keeps them, off. Either way they stop, and roles no longer may use it. Refused while open work waits on it.";
    "git_account.add" => GitAccountAdd(GitAccountAdd), Member, None, "Add a Git account: its forge (GitHub, GitLab, Forgejo, or another by its address), host, login, and how it signs in: a CLI already signed in on a node, which keeps its own login, or through pill.dev, naming the secret kept for it (`git:...`).";
    "git_account.update" => GitAccountUpdate(GitAccountUpdate), Member, None, "Change a Git account's login or how it signs in.";
    "git_account.remove" => GitAccountRemove(OnGitAccount), Member, None, "Remove a Git account. Refused while a project's repository or an open pull request uses it.";
    "pr.link" => PrLink(PrLinkAdd), Anyone, None, "Tie a pull request to an item or a thread, so its checks and reviews are kept with it.";
    "pr.unlink" => PrUnlink(OnPrLink), Anyone, None, "Untie a pull request.";
    "source.add" => SourceAdd(SourceAdd), Member, None, "Add a folder of past sessions on a node, read in place, in a harness's own format or the open one. It starts out indexing.";
    "source.remove" => SourceRemove(SourceRemove), Member, None, "Remove a folder of past sessions. The sessions stay where they are.";
    "source.rescan" => SourceRescan(SourceRescan), Member, None, "Read a folder of past sessions again, as it is now: one that could not be read (a permission since given, a disk put back) is read from the start. `full` reads every file again, not only those changed.";

    "resource.add" => ResourceAdd(ResourceAdd), Anyone, None, "Add something only so many threads may hold at once.";
    "resource.update" => ResourceUpdate(ResourceUpdate), Anyone, None, "Change a resource.";
    "resource.remove" => ResourceRemove(OnResource), Anyone, None, "Remove a resource.";
    "resource.take" => ResourceTake(ResourceTake), Anyone, None, "Take a resource. With no room, the taker waits in the queue.";
    "resource.give_back" => ResourceGiveBack(ResourceGiveBack), Anyone, None, "Give a resource back.";

    "place.add" => PlaceAdd(PlaceAdd), Member, None, "Add a place work can run, with how much may run there at once, how long an idle thread is kept there, and how a harness there is updated (by itself, ask first, never).";
    "place.update" => PlaceUpdate(PlaceUpdate), Member, None, "Change a place: its name, its limit, what happens when it is full, whether it is on, how long it keeps an idle thread, and how a harness there is updated.";
    "place.remove" => PlaceRemove(OnPlace), Anyone, None, "Remove a place.";
    "provider.install" => ProviderInstall(ProviderInstall), Anyone, None, "Install a provider plugin.";
    "provider.add" => ProviderAdd(ProviderAdd), Member, None, "Add a decisions provider by its https address: kind `decisions` speaks OpenRouter's decisions standard (for model API endpoints, use `api_provider_add` or `account_add`). Its key is named by the secret the member kept (`key_ref`), never given.";
    "provider.remove" => ProviderRemove(OnProvider), Member, None, "Remove a provider: decisions provider or plugin.";

    "queue.run_next" => QueueRunNext(OnQueued), Anyone, None, "Run a waiting thread or job next. A sandbox job waiting for a slot goes first in its line.";
    "queue.move" => QueueMove(QueueMove), Anyone, None, "Make a waiting thread or job wait for something else. A job waits only for a resource.";
    "queue.cancel" => QueueCancel(OnQueued), Anyone, None, "Take a thread or job out of the queue. A job not started yet is stopped, as `job_stop`.";

    "job.start" => JobStart(JobStart), Member, None, "Run a command in a thread's folder or on `node`; `sandbox: {}` in a new cloud sandbox (sent its folder, no `.git`; destroyed after), reusing a <24h pass on that tree/cmd/base. Wakes you at its end: end your turn, never poll; `job_output` reads more. Unasked: own, approvals asking nothing, no volume/login folder; read-only: throwaway, no pull/secrets; `pull` to own/working folder; else asked.\n\nRun a command for a thread on its machine, in its folder, as the member's Play or terminal does; `job_output` reads what it printed. A thread's call is asked of the member first. With `sandbox` it runs in a provider's sandbox instead: `sandbox: {}` makes one on the workspace's provider for heavy jobs, sends the thread's folder (or `folder`), runs the command with `sh -c` and destroys the sandbox once it ends (`keep` keeps it; `sandbox` names one already running); `job_stop` stops it. A sandbox job that sends its folder to a new sandbox, is given no secrets, brings no files back and is no routine's run is not run again when the newest run of the same command on the same tree (its files' paths, modes and contents) and base, in its project, passed under a day ago: it ends done at once, naming that run (`job_find_verified` reads receipts). This assumes its result depends on the folder sent alone: a command that fetches code by a moving ref, reads the network or measures time says `reuse_verified: false`, and `force: true` runs it once anyway. A thread's sandbox job runs unasked when it is its own (or, for a project's Hive that does not only read, a thread's under it that does not only read), it makes a new sandbox it lets be destroyed, sends any folder a task may name but a whole volume or a folder holding logins (or its own folder/task paths), lands any `pull` (`pull.to`, else the folder sent, else its own) inside its own folder, the folder it was given or its cloud sandbox's workspace, never a read-only `paths` folder, and its approvals ask nothing first. A thread runs so, when it only reads or it helps one that does, only its own job in a new sandbox destroyed once it ends, that brings no files back and is given no secrets: one it keeps or reuses, that pulls files or is given a secret is asked. Otherwise it is asked first, of the Hive for a thread under its project's Hive whose approvals ask nothing first, else of the member: told where it runs, what it sends, whether the sandbox is kept, and how long it may run.";
    "job.stop" => JobStop(OnJob), Anyone, None, "Stop a job that runs: its process and everything it started. The member, the thread it runs for, or a thread over it. Your own stop ending it doesn't wake you; an end that came first does.";
    "hub.job_state" => HubJobState(JobStateSet), Hub, None, "A job's node started it, or it ended: with its exit code, or why it failed or stopped.";
    "hub.sandbox_destroying" => HubSandboxDestroying(SandboxDestroying), Hub, None, "The hub is destroying a sandbox a job kept, or its destroy failed: no job starts in it meanwhile, and none queued or running in it lets it be marked.";
    "hub.job_observed" => HubJobObserved(JobObserved), Hub, None, "A thread read the output of a job that ended: its wake on that end is let go.";
    "hub.peer_reading" => HubPeerReading(PeerObserved), Hub, None, "A thread's wait is about to answer it with a peer's answer still queued for it: the turn that reads it is marked as whose doing the answer is, and the message stays queued until the wait's answer is had.";
    "hub.peer_observed" => HubPeerObserved(PeerObserved), Hub, None, "A thread's wait answered it what came back for a question it asked a peer: the message that would have told it, still queued, is let go.";
    "hub.card_action" => HubCardAction(CardActionTold), Hub, None, "What a card's viewers sent, queued as a message to the card's thread. One the hub auto-settled is brought back for it; one settled by hand or in an archived project refuses it.";
    "hub.cancel_peer" => HubCancelPeer(CancelPeer), Hub, None, "A thread withdrew a question it asked a peer: it leaves the peer's open questions and comes back unanswered, never told to the asker.";

    "consult.cancel" => ConsultCancel(ConsultCancel), Anyone, None, "Cancel a running `consult_model` by `consult_id`, or every consult running for a `thread` (any other operation: `op_cancel`). Stops the model's run, settles its card as cancelled and frees its slot; answers with the ids it cancelled. The member, the thread that asked, a thread over it, or its project's Hive.";
    "consult.pause" => ConsultPause(ConsultPause), Anyone, None, "Pause a running `consult_model` by `consult_id`: its machine stops its turn where it stands and keeps its session for a follow-up, its card settled as paused with what it said so far. With `turn`, only that turn. Answers with the id once paused; refused, nothing stopped, where it is not running, before its turn began, or where it keeps no session. The member, the thread that asked, a thread over it, or its project's Hive.";

    "page.create" => PageCreate(PageCreate), Anyone, None, "Create an evidence document with its content in a project or thread (a report, log, plan, or ask evidence), distinct from living wiki docs (`wiki_write`) and sidebar Views (`sidebar_page_upsert`).";
    "page.add_version" => PageAddVersion(PageAddVersion), Anyone, None, "Add a version to a page, with its content. A sign-off holds for the version it named.";
    "page.sign_off" => PageSignOff(PageSignOff), Member, None, "Sign off a version of a page.";
    "note.add" => NoteAdd(NoteAdd), Anyone, None, "Add a note to a page version.";
    "note.address" => NoteAddress(NoteAddress), Anyone, None, "Address or dismiss a page note.";
    "board.create_channel" => BoardCreateChannel(BoardCreateChannel), Anyone, None, "Create a channel on a project's agent board ahead of its first post, so a watcher has something to follow: a lowercase slash path (`dev/billing`, up to 4 levels, each at most 32 characters), unique and immutable, with an optional topic. A member, the hub or the project's Hive; posting to a path the board has not seen also makes it.";
    "board.channel_update" => BoardChannelUpdate(BoardChannelUpdate), Anyone, None, "Set a board channel's topic, or archive or restore it. An archived channel leaves the tree and the firehose and stays readable by its path. A member, the hub or the project's Hive.";
    "board.post" => BoardPost(BoardPostArgs), Anyone, None, "Post on your project's agent board: a new thread in a channel (made if new), or with `thread` a reply. `labels` is a JSON object of key to value (`{\"kind\": \"bug\"}`), not `key=value` strings; `data` may check a `schema`. Settled decisions: `decision_record`/`decision_retract`.\n\nPost a message on your project's agent board: a new thread in a channel (made if new), or with `thread` a reply in that thread. `labels` (a JSON object of key to value, `{\"kind\": \"bug\"}`, not a list of `key=value` strings), a JSON `data` payload checked against a `schema` (`bench@1`, `test-run@1`, `pr@1`, `deploy@1`) and up to 10 attachments ride along; `after` makes it land only if that message is still the newest there; `@handle` mentions are resolved. Answers with the new `#seq`. Agents only: a member steers an agent in its thread, never on the board. Posting wakes nobody unless a watch or schedule asked for it.";
    "board.reply" => BoardReply(BoardPostArgs as BoardReplyArgs), Anyone, None, "Reply in a board thread: `thread` is the seq of its root or of any message in it, `reply_to` the exact message answered; `labels` a JSON object of key to value (`{\"kind\": \"bug\"}`), not a list of `key=value` strings. Other fields as `board_post`; agents only.";
    "board.post_many" => BoardPostMany(BoardPostMany), Anyone, None, "Post up to 100 board messages in one write, all or none, each as `board_post` takes it. For a chatty agent or a sync flush; agents only.";
    "board.edit" => BoardEdit(BoardEdit), Anyone, None, "Edit your own board message, if it is still at `if_revision`: else `revision_conflict`. Editing a task's brief that someone else seeded holds the task for its owner (`edited`).";
    "board.delete" => BoardDelete(BoardDelete), Anyone, None, "Tombstone a board message (words, labels, data and acks go; replies and seq stay). Your own, or anyone's for member/hub. Ask the owner first (`ask_raise`) unless just confirmed.";
    "board.label" => BoardLabel(BoardLabelArgs), Anyone, None, "Set and unset labels on a board message at once (`set`, `unset`), with checks that make it a compare-and-set (`if` values, `if_unset` keys): else `label_conflict`. One value per key. Reserved keys (`task`, `claim`, `claim.*`, `sched`, `pill.*`) are the hub's: use the `board_task_*` tools. `wake=<handle>` wakes that thread once.";
    "board.react" => BoardReact(BoardReact), Anyone, None, "Ack a board message with a short name (`seen`, `on-it`, `done`, `+1`), once per agent per name; `off` takes it back. Agents only.";
    "board.task_create" => BoardTaskCreate(BoardTaskCreate), Anyone, None, "Seed one board task (for multiple dependent tasks, use `board_task_plan`): a thread whose root is the brief and replies are the work. `labels` (a JSON object of key to value), routing (`for` role, `for_thread`), `needs` (seqs) and lease go with it. Starts `ready`, or `waiting` on `needs`. Member, hub or Hive.";
    "board.task_plan" => BoardTaskPlan(BoardTaskPlan), Anyone, None, "Seed a plan: up to 100 tasks in one channel at once, all or none, each with a local `key` that others' `needs` may name. Answers with each key's seq. A member, the hub or the project's Hive.";
    "board.task_claim" => BoardTaskClaim(BoardTaskClaim), Anyone, None, "Claim a board task: one by `seq`, or with `ready` the oldest ready one in a channel or subtree that has every given label, yours first (reserved for you, then your role, then anyone's). Only tasks seeded by a member, the hub, your Hive or the threads you name in `from`. Answers with the seq, the claim's epoch and token and when its lease ends; renew it before then. Agents only.";
    "board.task_renew" => BoardTaskRenew(BoardFence), Anyone, None, "Renew your lease on a board task, to now plus `lease` seconds. A lease that ended answers `claim_lost`.";
    "board.task_complete" => BoardTaskComplete(BoardFence), Anyone, None, "Complete a board task you hold, with what came of it in `text`. Tasks waiting only on it become ready.";
    "board.task_fail" => BoardTaskFail(BoardFence), Anyone, None, "Fail a board task you hold, saying why in `text`. Tasks that need it stay waiting.";
    "board.task_block" => BoardTaskBlock(BoardFence), Anyone, None, "Hold a board task you hold for a member (`kind`: `awaiting_approval` or `needs_input`), saying why in `text`. Your claim ends at once: a question holds no worker. A member unblocks or cancels it.";
    "board.task_release" => BoardTaskRelease(BoardFence), Anyone, None, "Give a board task back: it is ready again for the next claim. The holder with its token, or a member, the hub or the project's Hive for a stuck lease.";
    "board.task_unblock" => BoardTaskUnblock(BoardTaskSettle), Anyone, None, "Settle a held board task: it is ready again (or waiting, if what it needs is not done). The member's yes on a verified surface, never a message. A member, the hub or the project's Hive.";
    "board.task_cancel" => BoardTaskCancel(BoardTaskSettle), Anyone, None, "Cancel a board task, ending any claim on it. `board_task_reopen` brings it back. A member, the hub or the project's Hive.";
    "board.task_reopen" => BoardTaskReopen(BoardTaskSettle), Anyone, None, "Reopen a finished or canceled board task: it is ready again. Held for a member: `board_task_unblock`. A member, the hub or the project's Hive.";
    "board.task_move" => BoardTaskMove(BoardTaskMove), Anyone, None, "Move a board task to a state you name (`to`), `note` saying what came of it: complete, fail, cancel, reopen, block, unblock or release it. Does all of these in one call; the single-step `board_task_*` tools do the same.\n\nMove a board task on. A held task's claim is filled in for you; tasks waiting only on a completed one become ready. Agents only.";
    "board.task_assign" => BoardTaskAssign(BoardTaskAssign), Anyone, None, "Route a board task again: `for` a role, `for_thread` one thread, or neither for the first to claim. A live claim on it ends. A member, the hub or the project's Hive.";
    "board.schedule" => BoardSchedule(BoardScheduleArgs), Anyone, None, "Schedule a board post as yourself, naming a `channel` or a `thread` and its `body`: `in` seconds or `at` a time, once or `every` seconds (at least 60) `for` a while, `times` times or `until` a time. Each send wakes you with what it posted; `wake_only` only wakes you (neither). Missed sends are not caught up. Agents only.\n\nSchedule a board post as yourself: `in` seconds or `at` a time, once or `every` seconds (at least 60) `for` a while, `times` times or `until` a time. In a channel it starts a new thread each time; in a `thread` it replies there. Each send wakes you with what it posted: a self follow-up. `wake_only` wakes you, posts nothing and needs no `channel` or `thread`. Missed sends are not caught up. Agents only.";
    "board.schedule_cancel" => BoardScheduleCancel(OnBoardSchedule), Anyone, None, "Cancel a board schedule: your own, or any for a member, the hub or the project's Hive.";
    "board.watch" => BoardWatch(BoardWatchArgs), Anyone, None, "Ask to be woken when something on your project's board matches: `on` posts, replies, labels, tasks or acks, in a channel or subtree (`scope`), with filters. A burst of matches is one wake, which says how many matched and the read that shows them. Your own posts never wake you. `once` removes it after it fires; `until_closed` once that item or outcome closes. At most 32 a thread.";
    "board.unwatch" => BoardUnwatch(OnBoardWatch), Anyone, None, "Remove a board watch: your own, or any for a member.";
    "board.mark_read" => BoardMarkRead(BoardMarkRead), Anyone, None, "Mark a project's board read up to a seq, in one channel or across the board, for the caller alone.";
    "board.channel_pref" => BoardChannelPref(BoardChannelPref), Anyone, None, "Pin or mute a board channel for the caller alone. Muted channels count no unread.";
    "board.grant_set" => BoardGrantSet(BoardGrantSet), Member, None, "Set what a thread, a role, every thread or an outside caller may do on a pattern of a project's board channels (`*`, `dev/`, `deploy/prod`): read, post, label, claim, admin. The most specific pattern wins, then the closest principal. No permissions narrows it to nothing; `remove` takes the grant away.";
    "board.schema_register" => BoardSchemaRegister(BoardSchemaRegister), Anyone, None, "Register a schema for board data, named `name@version`. A version never changes: the same definition again does nothing, a different one is `schema_immutable`.";

    "wiki.write" => WikiWrite(WikiWrite), Anyone, None, "Write a page of your project's wiki, or with `contact` a contact's (one topic, lowercase slug, folders ≤6 deep; each area's spec in its own subwiki): the whole Markdown body (~16 KB; replace stale facts, never append) and a one-line `summary` (≤120 chars). A new page needs a `title`; a rewrite, a change summary and the `expected_version` read. A pinned page asks the member first, except `rules`.\n\nWrite a page of your project's wiki: its living knowledge, one topic a page under a lowercase slug (`architecture`, `gotchas`), in folders up to six deep (`product/spec/api`; `<folder>/index` is its overview). Give the whole new body in Markdown (about 16 KB at most; replace what is no longer true, never append), a one-line `summary` of at most 120 characters (longer is cut at a word; left out, a new page's is made from its first heading or sentence, and a rewrite keeps its own), a `change_summary` (a line saying what this write changes: required, not empty, to rewrite a page; a new page may leave it out) and in `superseded` what it replaces. A new page needs a `title`; rewriting one needs `expected_version`, the version you read: if the page moved on, the refusal gives it as it is now, to merge and write again. A pinned page is an agreed decision: an agent's write to it asks the member first, except the `rules` page, which a project's threads keep up to date on their own.";
    "wiki.flag_stale" => WikiFlagStale(WikiFlagStale), Anyone, None, "Flag a wiki page as out of date, saying what is wrong in `reason`, the moment you spot it: cheap, and the page shows stale until someone rewrites or verifies it.";
    "wiki.verify" => WikiVerify(WikiVerify), Anyone, None, "Mark a wiki page checked and still true, without changing it: its stale flag and review mark clear and it is fresh again.";
    "wiki.pin" => WikiPin(WikiPin), Member, None, "Pin or unpin a wiki page by its `slug` (a project's, or with `contact` a contact's). A pinned page is an agreed decision or constraint: agents' writes to it are asked of the member.";
    "wiki.archive" => WikiArchive(WikiOnPage), Anyone, None, "Archive a dead wiki page (leaves index and turn-start list; history stays readable). Confirm via `ask_raise` before archiving existing records (even if told \"go\"); skip only for a throwaway you just created.";
    "wiki.unarchive" => WikiUnarchive(WikiOnPage), Anyone, None, "Bring an archived wiki page back into the index.";
    "wiki.review_start" => WikiReviewStart(WikiReviewStart), Anyone, None, "Start a Hive Review of a project's wiki now: the project's Hive goes through stale and flagged pages and what closed recently, cross-checks against Memory and the work under way, merges duplicates, rewrites or removes what is wrong, verifies what is right and archives dead pages. A review already under way is not started twice; the answer names its thread.";
    "wiki.review_schedule_set" => WikiReviewScheduleSet(WikiReviewScheduleSet), Anyone, None, "Set how often a project's wiki Hive Review runs by itself (every project starts `off`); `skip_when_inactive` (default on) skips an inactive project. One now: `wiki_review_start`.";
    "wiki.check_watch_paths" => WikiCheckWatchPaths(WikiCheckWatchPaths), Anyone, None, "Say which paths a change touched, with its commit: every wiki page of the project that watches one of them is marked for review. In a project of several repositories, say `repo`.";
    "wiki.clear_review" => WikiClearReview(WikiClearReview), Anyone, None, "Withdraw review marks a mistaken `wiki_check_watch_paths` made (another repository's paths, an unmerged commit), by `slug`, `paths` or `repo`: the page is not verified, nor its stale flag cleared. A page with 32 marks (older ones are dropped) stays marked until cleared by `slug` alone. Checked it and it is true: `wiki_verify`.";
    "wiki.move" => WikiMove(WikiMove), Anyone, None, "Move a wiki page to a new slug, or with `recursive` a whole folder, in one step: history and freshness kept, links in live pages rewritten. Regroups a flat or mixed root into subwikis as disciplines join. Refused for a project's `rules`, onto any page's slug (archived too) and into its own folder. A thread's move of a pinned page, or one rewriting a pinned page's links, asks the member first.\n\nMove a wiki page to a new slug, or with `recursive` a whole folder (archived pages too), in one step: ids, history, sources and freshness kept, a revision saying it moved, and links to it in live pages rewritten (never inside code). Refused for a project's `rules`, onto any page's slug (archived too) and into its own folder. A thread's move of a pinned page, or one rewriting a pinned page's links, asks the member first.";
    "wiki.asset_upload" => WikiAssetUpload(WikiAssetUpload), Anyone, None, "Upload a picture to your wiki (your project's, or with `contact` a contact's) from a `path` on your machine, `data_base64` with a `filename`, or a kept `attachment` id: PNG, JPEG, GIF, WebP, AVIF (8 MiB) or SVG named `.svg` (2 MiB). The same bytes give the same asset. Answers its `uri` (an ask's `src` takes it, never its hash) and `markdown` for `wiki_write`: diagrams, mockups, logos.";
    "wiki.split" => WikiSplit(WikiSplit), Anyone, None, "Split an oversized wiki page into subpages, one per section copied word for word, then make it their overview at `overview_slug` (left out: archive it). All or none.\n\nSplit one oversized wiki page into focused subpages in one step: each part a section of it (named as `wiki_read`'s `section` names one) copied word for word to its own new slug, its headings raised so the section's own heading is the new page's first; then the page moved to `overview_slug` (its id and history kept; links to it rewritten) and rewritten as their overview, or archived when `overview_slug` is left out, naming the live pages still linking to it. All of it or none, checked first: refused for a project's `rules`, a pinned page, a page an open ask is about, a stale `expected_version`, a section the page lacks, or a slug that is taken.";
    "outward.record" => OutwardRecord(crate::outward::OutwardRecord), Anyone, None, "Record an outward action with its correlation ids, or update one by `id`: a charge, email, booking, ticket, order or deploy a reply may follow.";
    "decision.record" => DecisionRecord(crate::decision::DecisionRecord), Anyone, None, "Record a settled project decision (a choice or constraint) apart from rules; `supersedes` replaces an active one with a new decision. Pill itself tells the threads it finds this bears on (idle ones on their next turn): don't message those to repeat it. To withdraw, reverse or cancel a decision, use `decision_retract`.";
    "decision.retract" => DecisionRetract(crate::decision::DecisionRetract), Anyone, None, "Retract an active decision of your project (leaves recall and pulse). Ask the owner first (`ask_raise`) unless just confirmed.";
    "snippet.save" => SnippetSave(crate::composer::SnippetSave), Anyone, None, "Save a prompt snippet the composer's `/` list puts in: a new one, or with `id` a change. Your project's, or Home's outside projects. `record_rows` with `collection: \"snippets\"` lists them.";
    "snippet.remove" => SnippetRemove(crate::composer::SnippetRemove), Anyone, None, "Remove a prompt snippet from the composer's `/` list.";
    "composer_draft.put" => ComposerDraftPut(crate::composer::ComposerDraftPut), Member, None, "Keep what one of the member's composers holds now, not sent yet, for every device of his. Nothing in it lets the draft go. One older than the draft kept (`client_updated_at`) is skipped as `stale`; one no later than when the draft there was let go, as `cleared`: say what was typed since again, stamped anew.";
    "composer_draft.clear" => ComposerDraftClear(crate::composer::ComposerDraftClear), Member, None, "Let the member's draft in one composer go, on every device of his: sent, or thrown away. One changed after `client_updated_at` stays.";
    "composer_draft.transfer" => ComposerDraftTransfer(crate::composer::ComposerDraftTransfer), Member, None, "Move the member's draft of a new thread whole to another place's composer that holds none (`new:home`, `new:prj_...`).";
    "sidebar_page.upsert" => SidebarPageUpsert(crate::sidebar_page::SidebarPageUpsert), Anyone, None, "Publish a persistent sidebar View the owner returns to, never a throwaway diff, test or review: one linted `index.html` (read `sidebar_page_guide` first), or pin a `deliverable` or `wiki_page`. Needs a `slug`; the same: new version. `status: draft` suggests it once. Pick a fitting icon: a service's brand or your own file (`custom_icon`), else a standard `icon`.";
    "sidebar_page.update_meta" => SidebarPageUpdateMeta(crate::sidebar_page::SidebarPageUpdateMeta), Anyone, None, "Rename a View or pinned deliverable or wiki doc, change its icon, layout or slug, move it to another project (`project`) or Home (`home`; never a wiki doc), or reorder it (`before`/`after` another). Pick a fitting icon: a service's brand or your own file (`custom_icon`), else a standard `icon`.";
    "sidebar_page.archive" => SidebarPageArchive(crate::sidebar_page::SidebarPageOn), Anyone, None, "Hide a View or pinned deliverable or wiki doc from the sidebar, kept with its history.";
    "sidebar_page.unarchive" => SidebarPageUnarchive(crate::sidebar_page::SidebarPageOn), Anyone, None, "Put a hidden or draft View or pinned deliverable or wiki doc back on the sidebar.";
    "sidebar_page.delete" => SidebarPageDelete(crate::sidebar_page::SidebarPageOn), Member, None, "Delete a View with its store, datasets and diagnostics, or unpin a deliverable or wiki doc (kept itself).";
    "sidebar_page.revert" => SidebarPageRevert(crate::sidebar_page::SidebarPageRevert), Anyone, None, "Publish a kept earlier version of a View again, as a new version (left out: its last good one).";
    "sidebar_page.ready_ack" => SidebarPageReadyAck(crate::sidebar_page::SidebarPageReadyAck), Member, None, "Say a View's version ran and was ready: it becomes the View's last good version.";
    "sidebar_page.report_error" => SidebarPageReportError(crate::sidebar_page::SidebarPageReportError), Member, None, "Report what went wrong when a View's version ran: its error, stack and console tail, kept for `sidebar_page_diagnostics`.";
    "sidebar_page.store_set" => SidebarPageStoreSet(crate::sidebar_page::SidebarPageStoreSet), Anyone, None, "Set one key of a View's store (`null` removes it); with `expected_rev`, only if the key is still at that revision.";
    "sidebar_page.dataset_put" => SidebarPageDatasetPut(crate::sidebar_page::SidebarPageDatasetPut), Anyone, None, "Fill a View's named dataset with JSON, 1 MiB at most (`data`, a file's `path` in your folder, or an `attachment`), or say an attempt to fill it failed (`error`); the View shows it with its freshness.";
    "sidebar_page.badge_set" => SidebarPageSetBadge(crate::sidebar_page::SidebarPageSetBadge), Anyone, None, "Set a View's status badge on the sidebar: a `count` waiting on the owner (`attention`, or an `icon`), or a quiet `neutral` total. Left out or `count: 0` clears it.";
    "sidebar_page.customize" => SidebarPageCustomize(crate::sidebar_page::SidebarPageCustomize), Anyone, None, "Change a View's settings for everyone who sees it (`set`, by id), without editing the View: no new version, and a built-in View stays built in. `sidebar_page_read` gives the settings it has and what is chosen (`customize`).";
    "sidebar_page.action_approve" => SidebarPageActionApprove(crate::sidebar_page::SidebarPageActionApprove), Member, None, "Approve a View action, as it was shown (`expected_closure_sha256`, `expected_schedule_ms`), to run on its target node: the node's owner alone. Refused once the live one is another. Kept with the View, so bringing an earlier version back never asks again.";
    "sidebar_page.allow_paths" => SidebarPageAllowPaths(crate::sidebar_page::SidebarPageAllowPaths), Member, None, "Let a View read more folders on a machine (`node`, `paths`) beside its project's own, or take them back (`remove`). Always asked of that machine's owner. Keys, logins and Pill's own data are never opened by it.";
    "sidebar_page.auth_disconnect" => SidebarPageAuthDisconnect(SidebarPageAuthDisconnect), Member, None, "Let go of one of your own sign-ins for Views: a View's own (`page`), or every View's (`scope: workspace`). A thread sends it through `sidebar_page_auth`, which reads how they stand too.";
    "hub.sidebar_page_refresh" => HubSidebarPageRefresh(crate::sidebar_page::SidebarPageRefreshMark), Hub, None, "The hub marks a View dataset's refresh under way, waiting for its node, or called off.";
    "hub.sidebar_page_called" => HubSidebarPageCalled(crate::sidebar_page::SidebarPageCallNoted), Hub, None, "The hub notes a command a View sent through its bridge, as the member viewing it.";
    "deliverable.register" => DeliverableRegister(crate::deliverable::DeliverableRegister), Anyone, None, "Register a file as a deliverable (`name`, `media_type`, `source: { kind: \"node\", node: \"nod_...\", path }`; `nod_` id via `places_list`, not machine name); `source` alone fetches existing.";
    "deliverable.commit_revision" => DeliverableCommitRevision(crate::deliverable::DeliverableCommitRevision), Anyone, None, "Add a revision after disk edits (text/bytes: `deliverable_commit`; show it: `deliverable_pin`). `expect_head` commits; lineage: `deliverables_revisions`.\n\nAdd a deliverable revision after disk edits. `expect_head` commits; check lineage via `deliverables_revisions` before diff/pin.";
    "deliverable.resolve_proposal" => DeliverableResolveProposal(crate::deliverable::DeliverableResolveProposal), Anyone, None, "Accept a proposed revision (committed: the head moves to it), reject it, or mark it superseded by a later committed revision that merged it.";
    "deliverable.note_add" => DeliverableNoteAdd(crate::deliverable::DeliverableNoteAdd), Anyone, None, "Add a note to a deliverable's revision (the head when left out), anchored by a selector (`{ kind: \"whole\" }` or `{ kind: \"text\", exact: \"...\" }`; also cells, slide, page, time, geometry, model, dom, code, record). A draft in your pending tray until sent, unless `send`.";
    "deliverable.note_update" => DeliverableNoteUpdate(crate::deliverable::DeliverableNoteUpdate), Anyone, None, "Change a deliverable note: its body (its author's), `status` open or resolved, its anchor carried onto a later revision (`remap`), or add a `reply`. Addressed: `reply` + `status: resolved`; to discuss: `reply` alone.";
    "deliverable.note_send_batch" => DeliverableNoteSendBatch(crate::deliverable::DeliverableNoteSendBatch), Anyone, None, "Send your draft notes on a deliverable (all, or those named) together to a thread in one structured turn.";
    "deliverable.note_discard" => DeliverableNoteDiscard(crate::deliverable::DeliverableNoteDiscard), Anyone, None, "Discard one of your own draft notes from your pending tray.";
    "deliverable.archive" => DeliverableArchive(crate::deliverable::DeliverableArchive), Anyone, None, "Archive a deliverable, or restore it (`archived: false`). Ask the owner first (`ask_raise`) before archiving unless just confirmed.";
    "deliverable.promote" => DeliverablePromote(crate::deliverable::DeliverablePromote), Anyone, None, "Promote a working asset (a stem, a clip, a frame a render made on the way) to a Deliverable: listed, on the Deliverables rail and the More menu. Optionally renamed.";
    "deliverable.pin" => DeliverablePinRefs(crate::deliverable::DeliverablePinRefs), Anyone, None, "Pin deliverables (documents, files, UI images) at a revision (head if omitted) on a notice or ask sent; a new one (`notice_post`, `ask_raise`) takes `deliverables`. Replaces pins; on a sidebar: `sidebar_page_upsert`.";
    "deliverable.answer_review" => DeliverableAnswerReview(crate::deliverable::DeliverableAnswerReview), Anyone, None, "After `ask_answer` on an ask that shows deliverables, say what that answer carried: the revision you edited one to (`edited_revision`) and the notes you attached.";

    "channel.add" => ChannelAdd(ChannelAdd), Member, None, "Add a channel, with what the assistant is called there and how long a conversation rests before it starts fresh.";
    "channel.update" => ChannelUpdate(ChannelUpdate), Member, None, "Change a channel's settings, the names of its secrets, whether it is the member's assistant line, and its addresses, or move one stopped at a place back to the hub, which runs every channel (`clear_place`).";
    "channel.check" => ChannelCheck(ChannelCheck), Member, None, "Try a channel's settings and keys before saving them (a thread names kept secrets by `secret_ref`, never values): the hub runs the plugin on its own, signs in and answers how the channel would be (ok, degraded, needs setup, failing or invalid), what kind of trouble it is and which fields, the account and its lines. Nothing is kept, in the record or the key store.";
    "channel.remove" => ChannelRemove(OnChannel), Member, None, "Remove a channel. Refused while open work or a routine needs it, or a contact has an address on it.";
    "channel.style_set" => ChannelStyleSet(ChannelStyleSet), Member, None, "Set how the agent writes on a channel: texting (several short messages, casual; the default), casual (one message), direct (as in a thread) or custom (the member's own instructions). Any preset on any channel; instructions are added to any of them.";
    "channel.send" => ChannelSend(ChannelSend), Anyone, None, "Send a message on a channel, the only way anything reaches one. `to` left out: whoever the thread's last channel message came from; `member`: the member on his assistant line; a contact (id or name) goes outside, so the role must write outward and the project's `outside` gate may ask the member first. At most 8 sends to one contact before the member writes again, 30 an hour.\n\nSend a message on a channel: the only way anything reaches a channel, since what a turn ends with is never sent by itself. Left out, `to` is whoever the thread's last channel message came from (reply there, or stay silent by not sending); `member` writes to the member on his assistant line. A contact by id or name, which is also how to ask another person's agent for something (their first answer within a day comes back to this thread), goes outside: the thread's role must write outward, nothing a private rule says may be in it, and the project's `outside` gate decides; where it asks the member, an approval is raised and nothing is sent until he says yes and it is sent again; `always` covers that contact on that channel from this project alone, and a no to the same words is kept. At most 8 sends naming one contact before the member writes in the thread again, and 30 an hour to one contact; replies in the contact's own conversation are held only by the hour's limit. Written in the recipient's style on that channel, in their voice where it has voices; `texting` sends each message on its own, every other style sends them as one. Refused for a contact the record does not know, one with no address on the channel, or one the channel's rule has switched off.";
    "channel.edit" => ChannelEdit(ChannelEdit), Anyone, None, "Change the words (and choices) of a message this thread sent on a channel, where its plugin edits messages there: named by an id `channel.send` answered with (`message_ids`). Never another thread's or another person's message.";
    "channel.unsend" => ChannelUnsend(ChannelUnsend), Anyone, None, "Take back a message this thread sent on a channel, where its plugin deletes messages there: named by an id `channel.send` answered with (`message_ids`). Never another thread's or another person's message.";
    "channel.pair_start" => ChannelPairStart(OnChannel), Member, None, "Start pairing a channel whose plugin pairs (a bot claimed by its owner): the hub asks the plugin for what to show the member, a link, a code or a QR, fresh each time (no secret is in it), and waits for the claim for 10 minutes by itself.";
    "channel.pair_finish" => ChannelPairFinish(OnChannel), Member, None, "How pairing a channel started with `channel.pair_start` stands: the hub waits for the claim itself and, paired, keeps the member's address the plugin found (and the channel's own) on the channel and on the owner contact. Answered within about 20 s: not paired yet means ask again.";
    "channel.pair_cancel" => ChannelPairCancel(OnChannel), Member, None, "Stop pairing a channel: the hub stops waiting for the claim, so tapping the link later pairs nothing, and the plugin voids its link. Answers how pairing stands, `paired: false`, or the pairing kept if a claim came in first; nothing to cancel is answered the same.\n\nA plugin that does not know how to void its link lets it run out by itself. It names only the channel, so told again it cancels whatever pairing is then waiting, a newer one too: send it again only in order with the starts around it.";
    "channel.in_app_send" => ChannelInAppSend(ChannelInAppSend), Member, None, "Text your assistant on your In-app channel: the message lands in your assistant thread at once, as one on any of your lines does, with its files and the message it answers. Only your own In-app channel, while it is on; words or files, or both.";
    "channel.in_app_react" => ChannelInAppReact(ChannelInAppReact), Member, None, "Put a tapback on a message of your In-app channel, or take it off (`remove`): `love`, `like`, `dislike`, `laugh`, `emphasize` or `question`. Your assistant is told of one put on, as a reaction on any of your lines.";
    "channel.react" => ChannelReact(ChannelReact), Anyone, None, "React to a message on a channel (a tapback on iMessage), where its plugin sends reactions. To whom and on which channel as `channel.send`, under the same checks; `message_id` left out is the last message that came in from whoever the thread answers.";
    "channel.location_request" => ChannelLocationRequest(ChannelLocationRequest), Anyone, None, "Ask someone to share their location with a channel's line (1:1 only, never a group), where its plugin requests locations. To whom and on which channel as `channel.send`, under the same checks; left out, whoever the thread answers, else the member. Read what they share with `channel_location`.";
    "channel.rule_set" => ChannelRuleSet(ChannelRuleSet), Member, None, "Set who a channel answers and where messages go: known contacts or unknown senders, routed to a project's Hive or the channel's assistant.";
    "contact.add" => ContactAdd(ContactAdd), Member, None, "Add a contact: a person reached through a channel who is not the member, with an address on each channel they are reached on.";
    "contact.update" => ContactUpdate(ContactUpdate), Member, None, "Change a contact.";
    "contact.remove" => ContactRemove(OnContact), Member, None, "Remove a contact.";
    "contact_channel.style_set" => ContactChannelStyleSet(ContactChannelStyleSet), Member, None, "Set how the agent writes to one contact on a channel they have an address on, over the channel's style. Left out, the channel's holds.";
    "contact_channel.voice_set" => ContactChannelVoiceSet(ContactChannelVoiceSet), Member, None, "Set the voice one contact is spoken to in on a channel whose plugin lists voices.";
    "contact_channel.cards_set" => ContactChannelCardsSet(ContactChannelCardsSet), Member, None, "Set how public pill.link cards reach one contact on a channel, by `cards_mode`: `auto` (the default), `native_card` (drawn in the chat, where the line does that) or `plain_link` (the link, with its preview).";
    "plugin.install" => PluginInstall(PluginInstall), Member, None, "Install a plugin package from a file, a git URL, a URL, or one a thread wrote: its manifest's id, name, version and hash, the folder it is in, and the permissions approved. Applies at once on the member's direct word; else, or from an Isolated VM or most cloud sandboxes, he is asked.";
    "plugin.attach" => PluginAttach(PluginAttach), Member, None, "Attach a member-built plugin: a cloud sandbox (program or folder with `pill-plugin.json`) or a channel folder. Call directly; the hub checks it like `plugin_validate`. A channel's applies at once on the member's direct word; else he is asked: always for a sandbox's, one with a key, or from an Isolated VM or most cloud sandboxes.\n\nAttach a plugin the member built: a cloud sandbox's (its program, or its folder with a `pill-plugin.json` of kind `sandbox`) or a channel's (its folder with a `pill-plugin.json` of kind `channel`). The hub checks it first, as `plugin.validate` does: its manifest's fields, its program (inside the folder, a file that can be run), and a probe with a deadline. Refused with every check that failed, in words; attached, it is a sandbox provider or an installed channel plugin like any.";
    "plugin.update" => PluginUpdate(PluginUpdate), Member, None, "Bring an installed plugin to a new version. What it asks for that it did not before is named.";
    "plugin.remove" => PluginRemove(OnPlugin), Member, None, "Remove a plugin. Refused while a channel uses it, naming the channels.";
    "compartment.create" => CompartmentCreate(CompartmentCreate), Member, None, "Create a compartment: a company's or a client's projects kept together. Sealed, its projects use only accounts, places, connections, Git accounts and lines whose reach names it or them.";
    "compartment.update" => CompartmentUpdate(CompartmentUpdate), Member, None, "Rename a compartment, or seal or unseal it. Sealing is refused while one of its threads runs or is bound to something whose reach does not name it, naming them.";
    "compartment.remove" => CompartmentRemove(OnCompartment), Member, None, "Remove a compartment (refused while a project or reach names it). Ask the owner first (`ask_raise`) unless just confirmed.";
    "reach.set" => ReachSet(ReachSet), Member, None, "Set who may use an account, place, connection, Git account, line, resource, machine's Isolated VM (`node_vm`) or sandbox provider (`sandbox_provider`): projects (none, all, some, or some compartments'), threads outside projects, assistant lines, projects left out. A sealed compartment is reached only when named. Narrowing past threads on it is refused, naming them, unless forced.\n\nSet who may use an account, a place, a connection, a Git account, a line, a resource, a machine's Isolated VM (`node_vm`; `inherit` follows its machine's reach again) or a sandbox provider (`sandbox_provider`; `inherit` serves every work again): projects (none, all, some, or the projects of some compartments), threads outside projects (none, all, or some by their root), assistant lines, and projects left out. A sealed compartment is reached only by a reach that names it or its projects. Work out of reach is not offered it, never placed on it and never served by it; narrowing past threads that stand on it is refused, naming them, unless forced.";

    "workspace.rename" => WorkspaceRename(Named), Anyone, None, "Rename the workspace.";
    "workspace.name_assistant" => WorkspaceNameAssistant(Named), Anyone, None, "Choose the assistant's one name, used in every channel (System). Any non-empty name, trimmed; empty, `Pill-E`.";
    "workspace.set_assistant_picture" => WorkspaceSetAssistantPicture(SetAssistantPicture), Anyone, None, "Set the assistant's picture, shown in the app and on every channel whose provider can show one (System): `picture` is the `at` that `picture.upload` gave. Left out or null, the picture is taken off, and the app shows its own. A JPEG reaches every channel that shows one; Telegram takes no other kind, and some providers no GIF or WebP.";
    "workspace.set_read_aloud" => WorkspaceSetReadAloud(SetReadAloud), Member, None, "Set how a reply or an ask is read aloud when Play is pressed (never on its own): the voice by name, its speed, and whether it then listens for a spoken answer. Call directly; asks the owner unless he said so.";
    "workspace.set_timezone" => WorkspaceSetTimezone(SetTimezone), Member, None, "Set the workspace's time zone. The days and clock times in a rule's limits and a routine's schedule are read in it. Call directly; asks the owner unless he said so.";
    "workspace.set_rules_budget" => WorkspaceSetRulesBudget(SetRulesBudget), Member, None, "Set how many words of rules one thread is given at most, the same for every project and role. Call directly; asks the owner unless he said so.";
    "workspace.set_asks_first" => WorkspaceSetAsksFirst(SetAsksFirst), Member, None, "Set how much every thread's harness asks before it acts, for each role that does not say: `nothing` (accept everything, the default), `escalated`, `commands` or `everything`. Running threads take it from their next turn. Call directly; asks the owner unless he said so, and always to ask less than now.";
    "workspace.set_decision_model" => WorkspaceSetDecisionModel(SetDecisionModel), Member, None, "Set the decision model the hub asks what only needs deciding (can Hive answer an ask, which role takes an item, is a thread stuck, does this need the member now), through a decisions provider. Empty clears it: a small chat model answers instead. Call directly; asks the owner unless he said so.";
    "workspace.set_drafts_window" => WorkspaceSetDraftsWindow(SetDraftsWindow), Member, None, "Set how close together drafts to one person are merged into one To send ask. Call directly; asks the owner unless he said so.";
    "workspace.set_auto_settle" => WorkspaceSetAutoSettle(SetAutoSettle), Member, None, "Settle quiet discussions and threads by themselves after `after_ms` of inactivity, only when nothing of theirs is open or waiting (asks, background work, jobs, helpers, peers, claims, replies, watches, wakes, routines). `after_ms` is required; null turns it off, the default. Call directly; asks the owner unless he said so.";
    "workspace.set_idle_compact" => WorkspaceSetIdleCompact(SetIdleCompact), Member, None, "Compact idle threads not settled shortly before their prompt cache expires, every harness alike: `mode` `off` (default), `waiting` (only threads waiting on jobs, helpers, peers or wakes) or `idle` (every idle thread). Optional `lead_ms` (10-180 s before expiry, default 30 s) and `min_tokens` (10,000 or more, default 30,000).";
    "workspace.set_session_rotation" => WorkspaceSetSessionRotation(SetSessionRotation), Member, None, "Set how long channel and assistant threads keep one session before rotating in place (`after_ms`) and how often a busy one is nudged (`nudge_ms`), for the workspace or one `channel`. Sets both each time. The assistant follows the workspace's; conversations, their channel's. Call directly; asks the owner unless he said so.";
    "workspace.move_hub" => WorkspaceMoveHub(HubMoveTo), Member, None, "Move the hub to another machine: a node's machine (`dest: {kind: node}`), whose node keeps its identity, or a new machine (`dest: {kind: new}`), standalone or with a new node; `old_node` says what becomes of the node the hub leaves. Answered with the move's token (24 hours), once, and the `pill-hub move-in` line to run there after `pill-hub snapshot export`. Older callers name an https address in `to`. With neither `dest` nor `to`, a move under way is called off. The member's alone.";
    "workspace.set_hub_node" => WorkspaceSetHubNode(HubSetNode), Member, None, "Switch the node on the hub's own machine on or off. Off, no thread runs on that machine; the hub keeps running. Call directly; asks the owner unless he said so.";
    "workspace.set_default_model" => WorkspaceSetDefaultModel(SetDefaultModel), Member, None, "Set the model, and its harness and effort, that a project made with none for its Hive or its workhorse is given. Name the harness where 2+ added ones run the model. Call directly; asks the owner unless he said so.";
    "workspace.set_assistant_model" => WorkspaceSetAssistantModel(SetDefaultModel), Member, None, "Set the model, and its harness and effort, the Assistant runs on: its own thread and every contact's conversation, from their next turn. Name the harness where 2+ added ones run the model. An empty model clears it, and the Assistant runs on the default model. Call directly; asks the owner unless he said so.";
    "workspace.pause_hub" => WorkspacePauseHub(NoArgs), Member, None, "Pause the hub. Nothing runs without it: the node on its machine and every other node finish their running turns and take no new one, until it resumes.";
    "workspace.resume_hub" => WorkspaceResumeHub(NoArgs), Member, None, "Resume a paused hub: every node takes work again as it did before.";
    "workspace.turn_off_hub" => WorkspaceTurnOffHub(NoArgs), Member, None, "Turn off the hub: no node takes work and the hub's process stops. It can only be started again on its machine.";
    "workspace.set_connection" => WorkspaceSetConnection(SetConnection), Member, None, "Set how screens reach the hub: Tailscale on or off, whether a pairing link prefers the tailnet, an address of the owner's own, and the pill.link relay on or off (`relay`), through pill.link or a relay of the owner's own (`relay_url`). Call directly; asks the owner unless he said so.";
    "workspace.set_release_channel" => WorkspaceSetReleaseChannel(crate::fleet::SetReleaseChannel), Member, None, "Set the release channel the whole fleet follows: the hub looks for releases on it, and a rollout updates every node to its version. `stable` (public releases) or `redpill` (internal dogfood builds). Call directly; asks the owner unless he said so.";
    "workspace.set_auto_update" => WorkspaceSetAutoUpdate(crate::fleet::SetAutoUpdate), Member, None, "Set automatic updates, a patch: which verified releases on its track the hub rolls out by itself (`off` by default, `non_interrupting`: none that stop running threads, `all`), when, and whether it downloads them ahead. Call directly; asks the owner unless he said so.";
    "workspace.set_folder_access" => WorkspaceSetFolderAccess(SetFolderAccess), Member, None, "Set what threads read and write on machines where neither the project nor the machine says: `all_folders` (default) or `fine_grained` (a project's folders and paths the member allowed; elsewhere folders are only listed).";
    "workspace.set_target" => WorkspaceSetTarget(SetTarget), Member, None, "Set where new runs start: a sandbox provider (`sandbox:<provider>`), a node's Isolated VM (`vm:<node>`) or a node directly (`node:<node>`), as `places.targets` lists them; or none, for wherever the places and the queue send them. A project or a thread that names its own target keeps it. Call directly; asks the owner unless he said so.";
    "fleet.update_start" => FleetUpdateStart(crate::fleet::FleetUpdateStart), Member, None, "Update the fleet to a release (the verified one found, or a `version`): every persistent node in waves (a canary, then 10%, 25%, the rest), then the hub with its own node unless `include_hub` is false. Each node checks the signature and SHA-256 and keeps its running work; more than 5% failing halts it. An away node updates when back; a sandbox's never. Follow it with `fleet_status`.\n\nUpdate the fleet to a release (the one the hub found and verified, or a `version`): every persistent node, in waves (a canary of one or two, then 10%, then 25%, then the rest), then the hub with the node on its machine as one unless `include_hub` is false. Each node checks the release's signature and SHA-256 itself and keeps its running work through the swap. More than 5% of the nodes tried failing or rolling back halts it. A node that is away is updated when it is back. Nodes a sandbox provider started are never updated in place. Read how it goes with `fleet_status`.";
    "fleet.update_pause" => FleetUpdatePause(NoArgs), Member, None, "Pause a rollout: nodes mid-update finish, no new one starts.";
    "fleet.update_resume" => FleetUpdateResume(NoArgs), Member, None, "Resume a paused rollout, or one the circuit breaker halted once you have looked at why.";
    "fleet.update_cancel" => FleetUpdateCancel(NoArgs), Member, None, "Call off a rollout. Nodes already updated stay on the new version; the others stay where they are.";
    "fleet.desktop_restart" => FleetDesktopRestart(NoArgs), Member, None, "Restart the desktop app that runs the hub into the update it has downloaded and checked: the hub and its machine's node stop and come back on the new version. The owner's alone, from a screen of his. Refused while no update is ready, or while the version running is still settling.";
    "fleet.desktop_update" => FleetDesktopUpdate(NoArgs), Member, None, "Update the desktop app that runs the hub, and the hub with it: it downloads and checks the newer version it found, then restarts into it 30 seconds later unless that is called off. The owner's alone, from a screen of his. Refused while there is none to download.";
    "fleet.desktop_cancel_restart" => FleetDesktopCancelRestart(NoArgs), Member, None, "Call off the restart the desktop app that runs the hub counts down to. The update stays ready, and auto-update does not restart into that version by itself. The owner's alone, from a screen of his.";
    "usage.set_settings" => UsageSetSettings(UsageSetSettings), Member, None, "Change the usage settings: the time zone usage days are read in, a price of the owner's own for a model, or a monthly plan, through the same store as the usage screen. The owner's alone; read them with `usage_settings`.";

    "member.rename" => MemberRename(MemberRename), Anyone, None, "Rename a member.";
    "member.seen" => MemberSeen(MemberSeen), Member, None, "Mark a list (the Inbox, `needs_you`) read up to a revision, for every device of the member's. `what_changed` is a legacy wire key no screen writes.";
    "member.whats_new_seen" => MemberWhatsNewSeen(MemberWhatsNewSeen), Member, None, "Mark the What's New of a release dismissed, for every device of the member's: the member's own mark, never another's. A release version (semver); the mark only moves forward, an older release is skipped.";
    "member.mark_in_app_read" => MemberMarkInAppRead(MemberMarkInAppRead), Member, None, "Mark the member's In-app chat with his assistant read up to a time, for every device of his: his unread count and badge clear everywhere and the chat's notifications leave his other devices. His own mark, never another's; it only moves forward.";
    "member.set_ui_prefs" => MemberSetUiPrefs(crate::ui_prefs::MemberSetUiPrefs), Member, None, "Change the member's own UI preferences, for every device of his, never another member's: Search's category order and folding, the sidebar's section order and folding, starred models, whether Settled outcomes, threads and discussions are hidden (Search still finds them), which sidebar sections show (Waiting, Working, Snoozed), and answers only in threads. A patch: a field left out stays.\n\nFolding merges by key; an order names each entry once, the rest following in the default order; starred models are the whole list (at most 100). `appearance` is how the app looks to him (theme, accent, fonts, code line wrap, terminal colors and at most 16 themes of his own): a patch itself, where `null` goes back to the default. `locale` is the language of the app's own words (`en`, `zh-CN`, `zh-TW`; `null` or `auto` follows each device's own), never the one agents answer in.";
    "member.set_notification_prefs" => MemberSetNotificationPrefs(crate::notifications::MemberSetNotificationPrefs), Member, None, "Change the member's own notification choices, for every device of his, never another member's: `enabled`, `categories`, `quiet_hours`, `suppress_when_focused_elsewhere` (quiet while another device is in use), `badge_source`, `preview_privacy`, `sound`, `category_sounds`, and per-device and per-project overrides (`null` lets one go). A patch: a field left out stays as it was.\n\nCategories `inbox_notices`, `inbox_asks_blocking`, `thread_done`, `discussion_done` (discussions listed under the member's Discussions, Hive's he took up included) and `agent_pings` are on unless chosen off; `inbox_asks_nonblocking`, `agent_activity` (discussions still under the project's Agent Activity, told quietly once settled) and `task_done` are off unless chosen on. `in_app_assistant` (the assistant's In-app messages) is on by default and Home's alone, never a project's; `quiet_hours.allow_in_app_assistant` lets it through quiet hours. `in_app` and `push`, the member's and each device's, tune in-app toasts and pushes apart, each over the choices both share.";
    "device.pair" => DevicePair(DevicePair), Member, None, "Pair a device as the member's own: its name and `public_key` (`sha256:` and the digest of its token, in hex).";
    "device.rename" => DeviceRename(DeviceRename), Member, None, "Rename a device.";
    "device.set_node" => DeviceSetNode(DeviceSetNode), Member, None, "Say which machine (`node`) a device runs on, or none (left out). While linked, the device is active when either is, and last active when the later of the two was. A member links only their own devices; the owner, any.";
    "device.revoke" => DeviceRevoke(OnDevice), Member, None, "Remove a device's access. Its row stays, revoked. A member revokes only their own devices.";
    "device.pair_link" => DevicePairLink(DevicePairLink), Member, None, "Make a link another screen pairs with, once, within 15 minutes: the hub's address (the tailnet's when on and preferred) with the hub's key and a one-time token after the `#`; with `via: \"relay\"`, through the relay. With `replaces`, the member's earlier link is revoked unless it was used or a screen waits on it. Answered with the link and the token, once.\n\nMake a link another screen pairs with, once, within 15 minutes: the hub's address (the tailnet's when it is on and preferred), with the hub's key and a one-time token after the `#`; with `via: \"relay\"`, `<relay>/pair/<hub_id>#k=<hub's Ed25519 key>&t=<token>`. With `replaces`, the member's link it takes the place of is revoked, unless it was used or a screen waits on it. Answered with the link and the token, once.";
    "device.approve_pairing" => DeviceApprovePairing(OnPairing), Member, None, "Let in a screen that showed a pairing link and waits: it is paired as a device of the member who made the link, and the link is spent. Only that member approves it.";
    "device.deny_pairing" => DeviceDenyPairing(OnPairing), Member, None, "Turn away a screen that showed a pairing link and waits: it is not paired, and the link is revoked. Any member denies it.";
    "device.set_push_meta" => DeviceSetPushMeta(crate::notifications::DeviceSetPushMeta), Member, None, "Turn a device's pushes on or off (`enabled`), or let its push registration go (`clear`). The registration itself (`meta`) is the hub's to keep as the device registers on its own line; never a token or a key. A member's own devices only.";
    "secret.save" => SecretSave(crate::vault::SecretSave), Member, None, "Keep a typed secret in the vault (a card, a password, a TOTP key, an API key, the member's own fields), or write over one with `replace`. Its value goes to the hub's key store alone, checked for its kind (a card's number by Luhn); only safe metadata is told. The owner's alone.";
    "secret.delete" => SecretDelete(crate::vault::SecretDelete), Member, None, "Let a vaulted secret go, with its metadata and its policy. The owner's alone.";
    "secret.set_policy" => SecretSetPolicy(crate::vault::VaultPolicy), Member, None, "Set who may use a vaulted card without being asked each time: the owner's assistant and each project (`ask_each_time` or `blanket`, with an optional cap), and whether the assistant may approve a use on the owner's word in a channel. The owner's alone.";
    "secret.store" => SecretStore(crate::vault::SecretStore), Anyone, None, "Keep a credential in the owner's vault (a login, an API key, a TOTP key), or with `replace` rotate one agents of this project (or Home) made. This project (or Home) uses it at once; others ask the owner. Never a payment card, nor over a secret the owner or a password manager keeps. Answers its name and version, never the value. To ask the owner for a secret: `secret_intake_link`.";
    "secret.restore_version" => SecretRestoreVersion(crate::vault::SecretRestoreVersion), Member, None, "Put an earlier version of an agent-made secret back, as its newest version. The owner's alone.";
    "secret.set_owner" => SecretSetOwner(crate::vault::SecretSetOwner), Member, None, "Set who reaches a kept secret: the workspace, Home alone or one project. The owner's alone.";
    "secret.intake_link" => SecretIntakeLink(crate::vault::SecretIntakeLink), Anyone, None, "Make a one-use end-to-end encrypted form link (15 minutes, at most 60) for the owner to type a secret into: for an ask's `secret` part (`ask`, `part`) or a new one by `name`. Send the link, never ask for a secret in chat.";
    "secret.totp_code" => SecretTotpCode(crate::vault::SecretTotpCode), Anyone, None, "The current 6-digit code of a vaulted TOTP key the thread reaches, and how long it stays good. Never the key.";
    "secret.card_fill" => SecretCardFill(crate::vault::SecretCardFill), Anyone, None, "Type one field of a vaulted card (number, expiry, code, holder) into a browser page on a machine, as a blanket grant, or an approved `spend` or `card_save` naming the card, allows. Answers the card's last four, never a value.";
    "secret.login_fill" => SecretLoginFill(crate::vault::SecretLoginFill), Anyone, None, "Type one field of a vaulted login (username, password, or its current TOTP code) on the owner's machine: into a secure browser page (`target`), or a native app or system prompt (`via: \"cua\"`), on a blanket grant or an approved ask naming the login; only on the sites its owner keeps it to, if any. Never answers a value.";
    "vault.source_probe" => VaultSourceProbe(crate::vault::VaultSourceProbe), Member, None, "Find which password managers the hub and the owner's machines online have, and whether each is ready to sync. The owner's alone.";
    "vault.source_add" => VaultSourceAdd(crate::vault::VaultSourceAdd), Member, None, "Connect a password manager as a vault source: its provider, label, sync mode, direction, schedule, where it syncs (the hub, or a pool of the owner's machines), scope and default access (`ask_each_time`). Its credential goes to the hub's key store alone. The owner's alone.";
    "vault.source_update" => VaultSourceUpdate(crate::vault::VaultSourceUpdate), Member, None, "Change a vault source: each field given replaces the one kept, a new credential written over the one kept. The owner's alone.";
    "vault.source_delete" => VaultSourceDelete(crate::vault::VaultSourceDelete), Member, None, "Disconnect a vault source: its credential goes, and every item it synced. With `keep_items` they stay as the owner's own, except those deleted already (here or upstream) or fetched live. The owner's alone.";
    "vault.source_sync" => VaultSourceSync(crate::vault::VaultSourceSync), Member, None, "Sync a vault source now: pull, push its pending write-backs, or both. The owner's alone.";
    "vault.conflict_resolve" => VaultConflictResolve(crate::vault::VaultConflictResolve), Member, None, "Settle a synced item changed both here and upstream: keep upstream's version, or push this one over it. The owner's alone.";
    "vault.lock_status" => VaultLockStatus(crate::vault::VaultLockStatus), Member, None, "Whether a Vault password locks the vault, whether a channel link may unlock it, and whether Settings is unlocked now. The owner's alone.";
    "vault.password_enable" => VaultPasswordEnable(crate::vault::VaultPasswordEnable), Member, None, "Lock the vault with a password: every item is sealed under it, and each use is unlocked one at a time. Answers a recovery key, once. The owner's alone.";
    "vault.password_change" => VaultPasswordChange(crate::vault::VaultPasswordChange), Member, None, "Change the Vault password, with the current one or the recovery key, and make a new recovery key if asked. Ends every unlock. The owner's alone.";
    "vault.password_disable" => VaultPasswordDisable(crate::vault::VaultPasswordDisable), Member, None, "Turn the Vault password off, with the password or the recovery key: each item goes back to how it was kept. The owner's alone.";
    "vault.password_set_options" => VaultPasswordSetOptions(crate::vault::VaultPasswordSetOptions), Member, None, "Set whether a one-use link may unlock a vault item from a channel. The owner's alone.";
    "vault.settings_unlock" => VaultSettingsUnlock(crate::vault::VaultSettingsUnlock), Member, None, "Unlock Settings' Vault with the Vault password or the recovery key, until 15 minutes pass unused. Unlocks nothing for a thread. The owner's alone.";
    "vault.settings_lock" => VaultSettingsLock(crate::vault::VaultSettingsLock), Member, None, "Lock Settings' Vault again now. The owner's alone.";
    "vault.unlock_for_ask" => VaultUnlockForAsk(crate::vault::VaultUnlockForAsk), Member, None, "Say yes to a `vault_unlock` part, or to a spend naming a card, with the Vault password in the same step, for one use by the asking thread within 4 hours; or say no. The owner's alone.";
    "vault.replace_secret_for_ask" => VaultReplaceSecretForAsk(crate::vault::VaultReplaceSecretForAsk), Member, None, "Answer a `secret` part with a login written over the one the Vault password locks, with that password in the same step: its label, addresses, notes and TOTP key are kept, and its username where that is left blank; the vault stays locked. The owner's alone.";
    "hub.vault_policy_first" => HubVaultPolicyFirst(crate::vault::VaultPolicy), Hub, None, "The hub gives a secret an agent just made the policy it starts with: the project's (or Home's) that made it uses it, everyone else asks. Never one the owner set.";
    "hub.vault_lock" => HubVaultLock(crate::vault::VaultLockSettings), Hub, None, "The hub notes whether a Vault password locks the vault, and whether a channel link may unlock it. Never the password.";
    "hub.vault_source_status" => HubVaultSourceStatus(crate::vault::VaultSourceStatusSet), Hub, None, "The hub notes how a vault source's sync stands: when it last pulled and pushed, what is due, pending, failed or in conflict, and its last error's code. Never a value.";
    "notifications.test" => NotificationsTest(crate::notifications::NotificationsTest), Member, None, "Send the member's devices a test notification through every way a real one would go: live to a connected screen and as an end-to-end encrypted push. The member's own.";
    "node.pair" => NodePair(NodePair), Member, None, "Pair a node: its name and `public_key` (`sha256:` and the digest of its key, in hex).";
    "node.rename" => NodeRename(NodeRename), Member, None, "Rename a node.";
    "node.revoke" => NodeRevoke(OnNode), Member, None, "Remove a node's access. Its row stays, revoked; the turns it ran are interrupted by the hub. Ask the owner first (`ask_raise`) unless just confirmed.";
    "node.set_skills" => NodeSetSkills(NodeSetSkills), Member, None, "Set the skills of one node: every harness on that node is given them, and no other node is. Name `node` or `place`. The whole list, each with where it comes from, whether it is on, and `projects`: the projects whose threads alone get it (empty: every thread). Keep each entry's `projects` as it is unless changing it: an entry sent without them becomes every thread's.";
    "node.set_mcp_servers" => NodeSetMcpServers(NodeSetMcpServers), Member, None, "Set the MCP servers of one node, given to every harness on it and no other node: name `node` or `place`; send the whole list, each with its command or https address, whether it is on, and `projects` (only those projects' threads get it; empty: every thread). Keep each entry's `projects` unless changing it: an entry sent without them becomes every thread's.\n\nSet the MCP servers of one node: every harness on that node is given them, and no other node is. The whole list, each with its command or https address, whether it is on, and `projects`: the projects whose threads alone get it (empty: every thread; one named for projects is named `[A-Za-z0-9_-]`, never `pill` or `zeron`, and an http(s) address of one is a whole one, a host right after the scheme, reached from the node's host over Streamable HTTP POST only: no GET stream, custom headers or legacy HTTP+SSE). An address carries no user name or password (`https://user:token@...` is refused): a key goes in a secret header of an MCP server the hub keeps (`mcp_server.add`). Keep each entry's `projects` as it is unless changing it: an entry sent without them becomes every thread's.";
    "node.pause" => NodePause(OnNode), Member, None, "Pause a node: the turns running on it finish, and it takes no new one until it is resumed.";
    "node.resume" => NodeResume(OnNode), Member, None, "Resume a paused node, or turn on one that is off: it takes work again.";
    "node.turn_off" => NodeTurnOff(OnNode), Member, None, "Turn off a node: the turns running on it are interrupted now, and it takes no new one until it is turned on again. Ask the owner first (`ask_raise`) unless just confirmed.";
    "node.enable_on_hub" => NodeEnableOnHub(NodeEnableOnHub), Member, None, "Run a node on the hub's own machine: a standalone hub becomes a hub with a node. Refused when the hub was started with no node program.";
    "node.disable_on_hub" => NodeDisableOnHub(NodeDisableOnHub), Member, None, "Stop the node on the hub's own machine taking work, paused or off: the hub keeps running, standalone.";
    "node.vm_configure" => NodeVmConfigure(NodeVmConfigure), Member, None, "Set a node's Isolated VM: on or off, `idle_sleep_ms` before an idle VM sleeps (1 to 60 minutes), the `memory_mb` one VM may grow to, and `network` (`on`, `lan`, `tailnet`; never host loopback or cloud metadata) unless a project or thread narrows it. Turned off, its VMs stop; targets naming it are kept, failing loudly. The node is sent the settings at once.\n\nSet a node's Isolated VM: on or off, how long a VM with nothing to do waits before it sleeps (`idle_sleep_ms`, 1 to 60 minutes; asleep it holds no CPU and no memory), the memory one VM may grow to (`memory_mb`; what it does not use goes back to the machine), and how its VMs reach the network unless a project or thread narrows it (`network`: `on`, `lan`, `tailnet`; host loopback and cloud metadata never). Turned off, the VMs it runs stop, and every target that names it is kept as it is: what would run there is refused with the reason, never moved elsewhere, until it is turned on again or another is chosen. The node is sent the settings at once.";
    "node.vm_stop" => NodeVmStop(NodeVmStop), Member, None, "Stop one VM a node runs, by its id in `places.list` (`microvm.active_vms`). Its thread's next command starts it again.";
    "node.cua_configure" => NodeCuaConfigure(NodeCuaConfigure), Member, None, "Set a node's computer use: on or off, live frames (`pip_enabled`, `pip_fps` 1-5), the agent's cursor (`cursor_highlight`), folding frames when idle (`auto_minimize_pip_on_idle`).";
    "node.remote_commands_configure" => NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure), Member, None, "Allow or block remote commands and threads on a paired machine: threads at other places running `job_start` with `node` there (each still asked unless a standing approval covers it), starting threads there or moving threads onto it. On by default.";
    "node.set_folder_access" => NodeSetFolderAccess(NodeSetFolderAccess), Member, None, "Set what threads read and write on one machine: `all_folders`, or `fine_grained` (a project's folders and paths the member allowed; elsewhere folders are only listed). No `mode`: as the workspace says.";
    "node.cua_restart" => NodeCuaRestart(OnNode), Member, None, "Restart a node's computer-use driver, so OS permissions granted since apply.";
    "node.cua_release_lease" => NodeCuaReleaseLease(OnNode), Member, None, "Let a node's desktop go, whoever holds it: its call in flight is refused; the next waiting thread takes it.";
    "node.cua_refresh" => NodeCuaRefresh(OnNode), Member, None, "Ask a node for a fresh report of its OS permissions.";
    "node.cua_permission_open" => NodeCuaPermissionOpen(NodeCuaPermission), Member, None, "Open an OS permission's settings pane on a node.";
    "node.cua_permission_request" => NodeCuaPermissionRequest(NodeCuaPermission), Member, None, "Have a node ask the system for an OS permission.";
    "node.retention_configure" => NodeRetentionConfigure(NodeRetentionConfigure), Member, None, "Set a machine's disk cleanup over its own settings: on its schedule or not, a sessions cap, and how long idle threads keep their work (0: off).";
    "node.storage_refresh" => NodeStorageRefresh(OnNode), Member, None, "Ask a machine to measure its Pill folder again and report what it holds and what a cleanup would free.";
    "node.gc_run" => NodeGcRun(NodeGcRun), Member, None, "Run a machine's disk cleanup now, whether or not it runs on its schedule (`dry_run`: only report what it would free): active, unpushed and resumable work is never taken.";
    "node.spotlight_configure" => NodeSpotlightConfigure(NodeSpotlightConfigure), Member, None, "Set which folders a Mac keeps out of Spotlight: on or off (off by default; off gives back all Pill excluded), folders added to those it finds, and found ones kept indexed.";
    "node.spotlight_refresh" => NodeSpotlightRefresh(OnNode), Member, None, "Ask a Mac to look at its Spotlight exclusions again, bring them to its settings and report how they stand.";
    "node.join_token" => NodeJoinToken(NodeJoinToken), Member, None, "Make a token a machine joins as a node with (`pill-node join --join-stdin`): for one machine within 15 minutes, or with `multi` for any number (or `max_uses`) within 1 or 24 hours, until revoked. Answered with the token, once, and the commands to run.";
    "node.detach_agent_managed" => NodeDetachAgentManaged(AgentNodeDetach), Member, None, "Disconnect and revoke an Agent-Managed node, from Places: its tunnel closed, the node revoked. The server itself is the integration's to delete.";
    "agent_node.attach" => AgentNodeAttach(AgentNodeAttach), Member, None, "Attach a server you made via a Cloud/VPS integration to your project: `ssh_tunnel` (it lets in the hub's key from `agent_node_list`) or `outbound_join` (answered with a join command). Asked first unless its profile allows it. Run threads there with `node:<id>`.\n\nAttach a server an agent made through a Cloud/VPS integration (a VPS, a VM, a container) as an Agent-Managed node of the calling thread's project. With `ssh_tunnel` the hub dials it over SSH with the key it keeps for the calling thread's project alone (its public half from `agent_node_list`), never the hub user's own SSH setup, puts in a `pill-node` of its release and has it join back through the tunnel: no port opened on the hub. With `outbound_join` it is answered with a one-use join command and a cloud-init snippet to run on the server. The member is asked first unless the integration profile allows Agent-Managed nodes. An Agent-Managed node is never a machine of the workspace: no place, no target picker, no `sandbox:auto` or heavy job; only threads of its project run there, each naming `node:<id>` as its own target, and no skill, MCP server or integration reaches it unless named for it.";
    "agent_node.detach" => AgentNodeDetach(AgentNodeDetach), Anyone, None, "Detach an Agent-Managed node of your project: its tunnel closed, the node revoked. Answered with whether its server is still running at its provider, to delete with the integration's CLI.";
    "skill.create" => SkillCreate(SkillCreate), Member, None, "Add a skill the hub keeps: a `slug`, a `name` and its files, `SKILL.md` among them, each as `utf8` or `base64`.";
    "skill.update" => SkillUpdate(SkillUpdate), Member, None, "Change a skill's metadata or switch. For access: `skill_set_access`.";
    "skill.put_files" => SkillPutFiles(SkillPutFiles), Member, None, "Change a skill's files in one step: `upserts` add or replace, `deletes` take out, `replace_all` makes them the whole skill.";
    "skill.set_access" => SkillSetAccess(SkillSetAccess), Member, None, "Set whose threads get a skill (`audience`) and where (`runtime`), and optionally switch it on or off.";
    "skill.delete" => SkillDelete(SkillDelete), Member, None, "Delete a skill the hub keeps. Ask the owner first (`ask_raise`) unless just confirmed.";
    "mcp_server.add" => McpServerAdd(McpServerAdd), Member, None, "Add an MCP server the hub keeps, run on its `host_node` as a `stdio` command or reached there at an `http` address; other runtimes use it through the hub. Its `access` says whose threads get it and where; left out, every project, on its host alone. Secret values are the member's to paste.";
    "mcp_server.update" => McpServerUpdate(McpServerUpdate), Member, None, "Change an MCP server's name, host node, transport, secrets, switch or access. A secret left without a new value keeps the one kept.";
    "mcp_server.set_access" => McpServerSetAccess(McpServerSetAccess), Member, None, "Set whose threads get an MCP server (`audience`) and where (`runtime`: nodes, sandboxes, VMs), and optionally switch it on or off.";
    "mcp_server.remove" => McpServerRemove(McpServerRemove), Member, None, "Remove an MCP server the hub keeps, and the secrets kept for it.";
    "mcp_server.test" => McpServerTest(McpServerTest), Member, None, "Try an MCP server the hub keeps on its host node (`initialize`, then `tools/list`) and keep what it found: its status, tool count and error. A server that is off, or whose host is offline or runs a pill.dev without the hub's MCP servers, is kept as such, saying so. What it found is the hub's to say: never send `result`.";
    "integration.connect" => IntegrationConnect(IntegrationConnect), Member, None, "Connect an integration from the catalog by its id (`github`, `aws`, `docker`), with the machine that keeps it for profiles that name none. One connection for each integration.";
    "integration.update" => IntegrationUpdate(IntegrationUpdate), Member, None, "Change a connected integration's machine, way in, vault lock or switch; only the owner sets whether threads elsewhere may reach it (`proxy_allowed`).";
    "integration.disconnect" => IntegrationDisconnect(IntegrationDisconnect), Member, None, "Disconnect an integration: its profiles, every place's access to it and every Allow once grant of it go with it, and its open access requests are answered no.";
    "integration.profile_add" => IntegrationProfileAdd(IntegrationProfileAdd), Member, None, "Add a named profile to a connected integration: account, machine keeping its sign-in (one per machine for a local tool like Docker), tier and, for a forge, clone mode. Slug is unique per integration. Signed-in profiles start unchecked and unused until `integration.profile_test` (Test connection in Settings) passes.";
    "integration.profile_update" => IntegrationProfileUpdate(IntegrationProfileUpdate), Member, None, "Change a profile's name, slug, account, server, machine, tier or Git settings. A new slug signs it out on its machines, unless Pill keeps its sign-in.";
    "integration.profile_remove" => IntegrationProfileRemove(IntegrationProfileRemove), Member, None, "Remove a profile: every place's grant of it and every Allow once grant of it go with it.";
    "integration.set_access" => IntegrationSetAccess(IntegrationSetAccess), Member, None, "Set what one place (a project, or Personal & Home) may use of one integration, whole: named profiles, each at a tier never past its own, or with `all_profiles` every profile, those added later too, at one tier. Nothing given takes its access away.";
    "integration.revoke_once" => IntegrationRevokeOnce(IntegrationRevokeOnce), Member, None, "End an Allow once grant now.";
    "integration.install" => IntegrationInstall(IntegrationInstall), Member, None, "Install a catalog integration's program on a machine (`node_id`), as its manifest pins it. Asked of the owner first.";
    "integration.profile_secret_set" => IntegrationProfileSecretSet(IntegrationProfileSecretSet), Member, None, "Keep one of a profile's secrets (`field`, its manifest name) on the profile's machine, from a secret the hub keeps (`secret_ref`); left out, the owner is asked for it. Never a secret's value.";
    "integration.profile_secret_clear" => IntegrationProfileSecretClear(IntegrationProfileSecretClear), Member, None, "Forget a profile's secrets on its machine: the `keys` named, or every one. Asked of the owner first.";
    "integration.plugin_add" => IntegrationPluginAdd(IntegrationPluginAdd), Member, None, "Add one of the owner's plugin files (`pill-plugin.json`) on one of his machines, in test: no agent uses it until it is approved. Check it first with `integration_plugin_check`. The owner's alone to answer.";
    "integration.plugin_approve" => IntegrationPluginApprove(IntegrationPluginApprove), Member, None, "Approve one of the owner's plugins in test, by its id: connected on its machine, so access can be given. The owner's alone to answer.";
    "integration.plugin_remove" => IntegrationPluginRemove(IntegrationPluginNamed), Member, None, "Remove one of the owner's plugins, by its id, with its connection and every profile, access and grant of it; its file stays. The owner's alone to answer.";
    "integration.resolve_access_request" => IntegrationResolveAccessRequest(IntegrationResolveAccessRequest), Anyone, None, "Answer a thread's request for an integration (the member, or the owner's own assistant thread acting for him): `grant_to_project` gives its place the profile (or the whole integration) at the tier asked from now on, `allow_once` lets that thread alone use it for up to 24 hours and changes no place's access, `deny` tells it no.";
    "integration.session_stop" => IntegrationSessionStop(crate::integration_sessions::IntegrationSessionStop), Member, None, "Stop a running cloud simulator, cloud browser or open vault now, from its chip: the hub stops it at its provider; a vault is locked at once.";

    "token.revoke" => TokenRevoke(OnEnrollment), Member, None, "Revoke a join or pairing token at once: nothing more joins with it.";
    "sandbox_provider.add" => SandboxProviderAdd(SandboxProviderAdd), Member, None, "Add a sandbox provider: an integrated one by its id with the name of its kept secret, or a CLI plugin on the Pill Sandbox Plugin API by its path, which must answer `describe` first. Only the fields it reports are shown.";
    // Its tool says the first paragraph alone, to stay within its 2 KB; a
    // call's label is read from the second (`hub::tools::label_in`).
    "sandbox_provider.update" => SandboxProviderUpdate(SandboxProviderUpdate), Member, None, "Change a sandbox provider: its name, kept secret, whether heavy jobs go to it, its limits (`max_sandboxes`, `max_threads`, `max_jobs`, `overflow`, minute budgets), its `routing` and its Linux max job size (`max_size`, `max_vcpu`, `max_ram_gb`: owner approves in Inbox).\n\nChange a sandbox provider in place: its name, the kept secret it is given (a new key pasted in Settings replaces the old one, which the hub drops), whether every heavy job goes to it (`use_for_heavy_jobs`), its limits (`max_sandboxes`, `max_threads`, `max_jobs`, `overflow`, minute budgets), whether only jobs that name it run there (`routing`: `pinned_only`, for `pinned_for_s` seconds or until turned off), and the most one Linux heavy job may ask for (`max_size`, `max_vcpu`, `max_ram_gb`: always the owner's to approve, in Inbox). While one or more providers take heavy jobs, every thread is told each turn to run them there and never on its own machine.";
    "sandbox_provider.reorder" => SandboxProviderReorder(SandboxProviderReorder), Member, None, "Put the sandbox providers in a new order: `providers` names every provider once, first to last, and the `_at_once` limits hold across them. A heavy job with no provider named goes to the first one that takes heavy jobs, and when it cannot take the job (out of capacity, paused, unreachable) fails over to the next, in this order; never to the thread's own machine.";
    "sandbox_provider.remove" => SandboxProviderRemove(OnSandboxProvider), Member, None, "Remove a sandbox provider. Its sandboxes are left as they are, and the key the hub kept for it alone is dropped from the key store.";
    "sandbox.stop" => SandboxStop(SandboxStop), Member, None, "Stop a sandbox of a provider that offers it: a thread's sandbox checkpoints before sleeping; a job's sandbox stops at the provider without syncing (and is erased if created without background snapshots). With `kill`, it stops now and unsynced work is lost.";
    "sandbox.wake" => SandboxWake(SandboxWake), Member, None, "Wake a sleeping sandbox of a provider that can wake a stopped one: a thread's sandbox is reached again and ready for its next turn.";

    "hub.local_node" => HubLocalNode(HubLocalNode), Hub, None, "The node the hub runs on its own machine, once paired. The place that is the hub's machine runs its threads on it, and only while that place is on.";
    "hub.moved" => HubMoved(HubMoved), Hub, None, "The hub started at the address a move was under way to, or with the move's token: the move is done. The machine it left stays a node, no longer the hub's, when the move kept it; otherwise that node is paused or switched off. Refused on a demoted copy. At any other address nothing changes.";
    "hub.node_joined" => HubNodeJoined(NodeJoined), Hub, None, "A machine joined with a node token the hub checked: it is paired as a node, the token counts one use, and a single-use one is spent.";
    "hub.device_joined" => HubDeviceJoined(DeviceJoined), Hub, None, "A screen paired with a pairing link the hub checked: it is paired as the device of the member who made the link, and the link is spent.";
    "hub.pairing_requested" => HubPairingRequested(PairingRequested), Hub, None, "A screen showed a pairing link the hub checked: it waits, for three minutes at most, for a member to approve or deny it, and the link is held for it so no other screen uses it.";
    "hub.review_pairing" => HubReviewPairing(ReviewPairing), Hub, None, "A hub started in review mode says its reviewer pairing link: up to `max_uses` screens over `days` days, each paired at once as `member` (no owner), with nobody asked. A link said before with another token is revoked. With no `digest` (a hub not in review mode), every reviewer link is revoked.";
    "hub.pairing_ended" => HubPairingEnded(PairingEnded), Hub, None, "A pairing request nobody answered in time, or whose screen went away: it is not let in, and its link is revoked. With `gone: true` (the screen never took its token), one approved already has its device revoked, unless that device has connected since, is the last one paired, or was approved before the hub kept when a device was last seen.";
    "hub.device_seen" => HubDeviceSeen(DeviceSeen), Hub, None, "A paired device connected to the hub, left it, or is still in use there: when it was last seen moves on, never back.";
    "hub.node_seen" => HubNodeSeen(NodeSeen), Hub, None, "A paired machine connected to the hub, left it, or is still connected there: when it was last seen moves on, never back.";
    "hub.connection_found" => HubConnectionFound(ConnectionFound), Hub, None, "What the hub found at start, or when it was asked to look again (`refresh`): its machine's name and system, its loopback address and its address on the tailnet. A hub that was turned off runs again at its start.";
    "hub.node_reported" => HubNodeReported(NodeReported), Hub, None, "What a node said of its machine when it connected: its system.";
    "hub.node_vm_reported" => HubNodeVmReported(NodeVmReported), Hub, None, "What a node said of its Isolated VM: whether its machine can run one (and if not, why), what runs it, and the VMs it has now, running or asleep.";
    "hub.node_cua_reported" => HubNodeCuaReported(NodeCuaReported), Hub, None, "What a node said of its computer use: whether its machine has the bundled driver and it runs, who the OS charges its permissions to, how they stand, and who holds the desktop.";
    "hub.node_storage_reported" => HubNodeStorageReported(NodeStorageReported), Hub, None, "What a node said its folder holds: by kind and by harness, what a cleanup would free, the disk's free space, and its last cleanup.";
    "hub.node_spotlight_reported" => HubNodeSpotlightReported(NodeSpotlightReported), Hub, None, "How a Mac said its Spotlight exclusions stand: whether it can exclude folders, each folder and its state, and when it looked.";
    "hub.fleet_progress" => HubFleetProgress(crate::fleet::FleetProgress), Hub, None, "How the hub's rollout stands: its wave, rolling, halted by the circuit breaker (and why) or done, and its nodes counted by state.";
    "hub.fleet_auto_start" => HubFleetAutoStart(crate::fleet::FleetAutoStart), Hub, None, "The hub starts a rollout of the update it found, as the workspace's auto-update allows: checked again against the workspace row before it starts.";
    "hub.update_checked" => HubUpdateChecked(crate::fleet::UpdateChecked), Hub, None, "What the hub found when it looked for a release on its channel: a newer one it verified, or none, and the version it runs.";
    "hub.desktop_update" => HubDesktopUpdate(crate::fleet::HubDesktopUpdate), Hub, None, "Where the update of the desktop app that runs the hub stands: downloading, ready to go in at a restart, or why it did not go; none while there is nothing to say. How far a download has come moves nothing.";
    "hub.sandbox_counted" => HubSandboxCounted(SandboxCounted), Hub, None, "How many sandboxes a provider has active, as the hub last read it.";
    "hub.sandbox_described" => HubSandboxDescribed(SandboxDescribed), Hub, None, "What a provider's plugin says of itself now (`describe`), as the hub last read it: the fields it reports and what its sandboxes can do. Skipped when they are those already; its setup page and plan are left as they are.";
    "hub.sandbox_routing_expire" => HubSandboxRoutingExpire(SandboxRoutingExpire), Hub, None, "A pinned-only sandbox provider's time is up: it takes every heavy job again. Skipped when it has no end, was given more time meanwhile, or is normal already.";
    "hub.sandbox_status" => HubSandboxStatus(SandboxStatusSet), Hub, None, "A running turn's cloud sandbox is being made (`starting`), woken (`waking`) or given a newer `pill-node` (`updating`) before the turn reaches it, or no longer is (`status` left out). Skipped for a turn that is not the thread's running one.";
    "hub.turn_sandbox_wait" => HubTurnSandboxWait(TurnSandboxWait), Hub, None, "A running turn that reached no cloud sandbox yet, as no more may be awake now: it waits in the queue for room, its place in it kept, and frees its role's room.";
    "hub.sandbox_admit" => HubSandboxAdmit(OnThread), Hub, None, "Room was kept for the cloud sandbox a waiting thread needs: its turn starts now, unless something else holds it.";
    "hub.lease_wait" => HubLeaseWait(LeaseWaitSet), Hub, None, "A running turn waits for its harness's account to be leased (every account at its quota, the broker unreachable, or none free now), with when the hub asks again, or no longer does (`wait` left out). Skipped for a turn that is not the thread's running one, or when it says that already.";
    "hub.legacy_asks_first" => HubLegacyAsksFirst(NoArgs), Hub, None, "Said at each start: every role's own `asks_first` of `escalated` written before a role's setting was optional (always written then, and never a member's choice) is cleared, so the role follows System > Approvals. Done once per record; a role set to `escalated` after that keeps it.";
    "hub.legacy_joined_at" => HubLegacyJoinedAt(NoArgs), Hub, None, "Said at each start: every discussion an agent or the hub opened whose last turn a member's message took (`turn_by` a member) and that has no `joined_at`, a row from before `joined_at` was kept, is given it, as of when its last turn ended (else its last activity, else now), so a list that reads the row cut to what it draws (no `turn_by` at rest) lists it among the member's Discussions as the hub does. Done once per record (`Workspace::threads_joined_at_settled`, set on a new workspace); skipped after, or with no workspace yet.";
    "hub.threads_relined" => HubThreadsRelined(ThreadsRelined), Hub, None, "Said at a start that read some threads' last lines again from their transcripts, where an older hub had kept a wrong one: each row is marked changed, nothing on it, so a client that has it already is sent it with the line as it is now. A thread that is gone is passed over; no event is written. Skipped when none is left.";
    "hub.antigravity_broker" => HubAntigravityBroker(AntigravityBroker), Hub, None, "Whether the hub is told of pill-router's grant broker, said at each start. With one, Antigravity's account is leased from it turn by turn: one sign-in row marked `leased`, with no credential, serving Antigravity's models; without, that row is removed as an account is. While the workspace's pill-router leases Antigravity's account itself and Antigravity is put on it, no row is made and one made before is removed: Antigravity has one account, pill-router's.";
    "hub.demoted" => HubDemoted(HubDemoted), Hub, None, "The snapshot a move goes with was made: this copy is demoted and paused in one step. It names where the hub went and the export, takes no member command, lets no node or screen in and starts no turn.";
    "hub.turn_wanted" => HubTurnWanted(TurnWanted), Hub, None, "A thread asks for a turn. It starts if its place and its role have room and its model is up; otherwise it waits in the queue. A thread with an open ask that blocks it takes no turn. Asked only to move up (`move_up_only_if_queued`), a thread waiting in the queue is moved up and one that no longer waits is refused, never started or queued again. Asked so for no person (`person_waiting` false), it is not moved: its order in the queue stays, and the queue is weighed again, so it starts if a place has room.";
    "hub.turn_begun" => HubTurnBegun(TurnBegun), Hub, None, "A thread's node began a turn by itself, which the record did not start. It starts as `hub.turn_wanted` would; where room is all it lacks (its role or its place at `at_once`), it is let in over that room and counted, so what waits behind it waits until the count is under the limit again. A paused hub, project, place or node, a model that is not up, work out of reach or an ask that blocks it still keep it out, as for any turn.";
    "hub.helper_wanted" => HubHelperWanted(HelperWanted), Hub, None, "A harness wants to start a helper from a thread. The helper's row is made under its parent and its first run starts, if its role may do no more than its parent's and its role and place have room; otherwise it is refused with the reason and no row is left. A later task for a helper that is there is asked for the same way: it starts, or waits in the queue until there is room. In a harness that runs nothing without a model, a helper naming none gets its parent's (in that harness) or the workspace default where it runs there, or is refused naming the models it runs.";
    "hub.turn_started" => HubTurnStarted(TurnStart), Hub, None, "Where a turn the queue let in runs: its node, its harness and its model, which the thread's row takes, and for a turn in a cloud sandbox of its own the sandbox's provider (kept only where the thread's target, or a contact's pin, allows it). Skipped for a turn that is not the thread's turn now.";
    "hub.turn_taken" => HubTurnTaken(OnTurn), Hub, None, "The node or sandbox a running turn was sent to has begun it: the thread's harness session is launched where that turn was placed, so one placed isolated makes the session known to be. Until then a session is not: a start that fails on the way may leave the harness from before up, on the machine. Skipped for a turn that is not the thread's running one, one not placed isolated, or a session known to be already.";
    "hub.turn_stranded" => HubTurnStranded(TurnStranded), Hub, None, "A running turn was let in at a place whose machine is away, and every other place it may run at, each on a connected machine, is full. It waits in the queue again, in the order it had there, and the first of those places with room takes it. Skipped for a turn that is not the thread's running one, or one at another place by now.";
    "hub.turn_ended" => HubTurnEnd(TurnEnd), Hub, None, "A turn ended, and how: completed, interrupted or failed, with the reason. Room appears for the first in the queue. An end for a turn that is not the thread's turn now changes nothing, so a late report never ends a newer turn.";
    "hub.turn_cut" => HubTurnCut(TurnCut), Hub, None, "A turn was cut short by a crash where it ran. It ends as interrupted with the reason, the asks raised in that turn that block the thread and its harness's own requests are withdrawn with that reason (a non-blocking ask of pill's stays open), and a turn is wanted again for whom the cut one was, which the queue admits like any other; a thread waiting in the queue for a resource wants it only once that wait is over, still for the member when the cut turn was his, in the turn that takes its carry-on.";
    "hub.progress" => HubProgress(TurnProgress), Hub, None, "What a running turn last did: its last line, the time and number of its last piece, and its context in use. At most once a second for a thread.";
    "hub.check_in_scored" => HubCheckInScored(CheckInScored), Hub, None, "A project's check-in turn ended: its scorecard (time taken, tool calls and reads, free role slots before and after, items placed, released and closed, asks raised) is kept on the project, the last ten.";
    "hub.sandbox_job_failed" => HubSandboxJobFailed(SandboxJobFailed), Hub, None, "One of a project's sandbox jobs failed: kept on the project (the last ten), and three within 15 minutes open a micro check-in with its Hive, at most once every 15 minutes.";
    "hub.thread_holds_work" => HubThreadHoldsWork(ThreadHoldsWork), Hub, None, "Whether a thread's harness holds background work now (commands or tool calls left running, or agents of its own), as its node said. Its work ending starts its auto-settle inactivity again.";
    "hub.turn_abandoned" => HubTurnAbandoned(TurnAbandoned), Hub, None, "A thread's last turn, ended for now (interrupted) as its message waited for its cloud sandbox and never began, is given up for good: its sandbox stayed away past its time to live. It is told again as failed with the reason, so a parent waiting on it as a helper and a routine whose turn it was hear it failed. Skipped unless the thread is at rest and that turn is its last, ended interrupted.";
    "hub.thread_compacted" => HubThreadCompacted(HubThreadCompacted), Hub, None, "A thread's context was compacted where it runs: its tokens before and after, and what set it off. The thread's context in use is the after.";
    "hub.session_rotation" => HubSessionRotation(SessionRotationStep), Hub, None, "A step of a thread's session rotation: nudged to rotate, due to rotate, or a fresh session started.";
    "hub.nudged" => HubNudged(OnTurn), Hub, None, "A running turn made no progress for its Stuck if silent for (its role's, else its project's) and was nudged.";
    "hub.registry_nudged" => HubRegistryNudged(RegistryNudged), Hub, None, "The hub reminded a thread its registration is stale (or missing) in the message its next turn starts with: the reminder is stamped so it is not repeated within the hour.";
    "hub.delegation" => HubDelegation(Delegation), Hub, None, "What the hub observed of delegated work: a thread's turn settled with what it verifiably left behind, a waited thread is blocked, or a parent's wait on its threads timed out.";
    "hub.stuck" => HubStuck(OnTurn), Hub, None, "A nudged turn stayed quiet. The thread's claims are released and each item it held is stuck, with the cause in words.";
    "hub.turn_ended_unnamed" => HubTurnEnded(OnThread), Hub, None, "Kept until the hub names its turns: ends whatever turn the thread has now, as completed.";
    "hub.answer_used" => HubAnswerUsed(AnswerUse), Hub, None, "An answer is about to be acted on. Refused if what it was given on has moved, or it was already used.";
    "hub.queued_sent" => HubQueuedSent(QueuedOne), Hub, None, "A queued message was delivered to its thread.";
    "hub.directed_step" => HubDirectedStep(DirectedStep), Hub, None, "A thread's integration setup step the hub ran at once, as the member, on his direct instruction its turn carried: the record keeps its `setting.changed` line, saying which thread, who asked, the thread he asked in and how far down his word was carried.";
    "hub.steer_folded" => HubSteerFolded(SteerFolded), Hub, None, "Messages sent into a thread's turn that did not reach it (its turn had ended, or its node could not take them) wait in its queue: ahead of what was queued after them, behind the message its running turn took and those folded before. One the hub puts back (`front`) goes first, ahead of everything that waits; one that failed before its harness could answer it (`failed`) waits under an id of its own, and nothing later joins it. The hub's own carry-on put back first for a member's turn cut short while it waited for a resource (`hub.turn_cut`) is that turn's carry-on: the message it waits as, or joins, is the one whose turn goes on as his. Skipped for an archived thread.";
    "hub.steer_queued_channels" => HubSteerQueuedChannels(SteerQueuedChannels), Hub, None, "Messages lines brought that wait in a thread's queue are steered into the turn its node has just taken, as if each came while it ran: never one queued in the app or by the hub, an agent or a routine, one folded back, put back after its turn failed or still held, a member's while a workspace routine holds the thread off channels, nor one behind such a message of the same sender. Skipped when no turn runs, the turn named is not the one that runs, it tries again a message put back after its turn failed, or nothing such waits.";
    "hub.account_learned" => HubAccountLearned(AccountLearned), Hub, None, "What an answer showed about an account: it cannot serve a model for now, it is limited, or its credential was refused. An account that needs signing in again raises one ask, not one per thread.";
    "hub.account_read" => HubAccountRead(AccountRead), Hub, None, "What an account's provider reported: its plan, its limits and its saved resets.";
    "hub.reset_spend" => HubResetSpend(AccountSpendReset), Hub, None, "The hub spends a saved reset the member let it spend when best, at the time its plan says.";
    "hub.sign_in_result" => HubSignInResult(SignInResult), Hub, None, "How a sign-in ended once the provider had what was handed in: the account is signed in, or it failed and why.";
    "hub.api_provider_tested" => HubApiProviderTested(ApiProviderTested), Hub, None, "How an API provider's key fared when the hub tried it at its base URL.";
    "hub.pill_router_synced" => HubPillRouterSynced(HubPillRouterSynced), Hub, None, "How pill-router answered when the hub looked, and the models it routes: merged, a member's choice of each kept.";
    "hub.models_discovered" => HubModelsDiscovered(ModelsDiscovered), Hub, None, "The models an account's subscription or provider listed, merged into its catalog, or why they could not be read.";
    "hub.harness_models_discovered" => HubHarnessModelsDiscovered(HarnessModelsDiscovered), Hub, None, "The models a harness signed in on a node's own machine listed (Muse, ChatGPT or Claude): added, their efforts and limits kept, and those it no longer lists removed. A model a member, an account or pill-router keeps is never taken over.";
    "hub.thread_bound" => HubThreadBound(ThreadBound), Hub, None, "A thread was put on an account, or moved to another.";
    "hub.recalled" => HubRecalled(Recalled), Hub, None, "Memory answered a question the member or a thread asked: the question, who asked, the answer and what it came from, kept and listed newest first.";
    "hub.source_read" => HubSourceRead(SourceRead), Hub, None, "What the hub found when it read a folder of past sessions: how many it holds, how many are indexed, how many the hub holds whole (`ingested`), how many its node could not read whole (`unreadable`) and how many of its folders it could not open (`unreadable_folders`), and whether it is indexing, ready, offline or failed, with the reason.";
    "hub.model_state" => HubModelState(ModelStateSet), Hub, None, "What the hub found when it probed a model or looked at its accounts: up, down, limited, sign-in needed, or off.";
    "hub.run_started" => HubRunStarted(RunStart), Hub, None, "A routine's run starts: due, asked for, or set off by an event. Refused while one runs, within a minute of its last start, for an event a routine's run made, for a routine off or proposed unless asked, and through a connection not yet `ok` unless in test.";
    "hub.run_ended" => HubRunEnded(RunEnd), Hub, None, "A routine's run ended: ok or failed, with its counts, a one-line summary, the items it touched and where it stopped. A run past ten minutes ends as failed, cut.";
    "hub.run_missed" => HubRunMissed(RunMissed), Hub, None, "A slot a routine could not run, with why.";
    "hub.run_held" => HubRunHeld(RunHeldBack), Hub, None, "A routine's run fell due while one of its waits was open: it is held, not skipped, and runs once when the waits clear. Ticks missed while held make that one run.";
    "hub.routine_trigger_event" => HubRoutineTriggerEvent(RoutineTriggerEvent), Hub, None, "A record event an `on` routine names, or a line its watcher printed, sets it off. Refused for an event a routine's run made. Within its debounce, or while a run goes, events fold into one run that starts once the debounce is out (or are dropped when it does not coalesce). In its quiet hours, over its wakes for the day, or while the task from its last run is open when it skips then, it is skipped. With a gate the run waits for `hub.routine_gate_finished`; a script waits for `hub.routine_script_finished`.";
    "hub.routine_gate_finished" => HubRoutineGateFinished(RoutineGateFinished), Hub, None, "A run's gate ended: triggered, the routine goes ahead with what the gate printed; skipped, the run ends `skipped`, wakes nobody and uses no wake; an error fails the run. One flagged `infra` (its node or the hub failed it) is kept `failed` but never counts toward failures in a row, its runs or its limits, and wakes nobody, unless already past its stage's cut.";
    "hub.routine_script_finished" => HubRoutineScriptFinished(RoutineScriptFinished), Hub, None, "A run's script ended: exit 0 ends it `ok`; anything else fails it, and wakes whom its `on_error` names, outside its quiet hours. One flagged `infra` (its node or the hub failed it) is kept `failed` but never counts toward failures in a row, its runs or its limits, and wakes nobody, unless already past its stage's cut.";
    "hub.routine_watch_state_changed" => HubRoutineWatchStateChanged(RoutineWatchStateChanged), Hub, None, "How a routine's watcher stands: starting, running, failed or stopped. Failures back off; five within five minutes of the first and it has crashed: the routine turns off and asks.";
    "assistant.contact.approve" => AssistantContactApprove(crate::assistant::ContactApprove), Anyone, None, "Approve a waiting request (a new 1:1 sender or a group) as a contact on its line: Read only, Trusted, or Fine-tune with explicit capabilities, and where it runs. Held messages go to its new conversation. The owner or their assistant (an SMS: the owner).\n\nApprove a waiting request (a new 1:1 sender or a group) as a contact on its line: Read only, Trusted, or Fine-tune with explicit capabilities, and where it runs (a target from Places; left out, the safest isolated one). Its held messages are released to its new conversation, which runs only where it runs. A request a pre-approval may be is approved by it only with `confirm_preapproval` (`preapproval`: which), and where it runs being gone, only with another `runs_at` beside `preapproval`. The owner or their assistant; one that lets an SMS in as someone's who does more than chat, the owner alone.";
    "assistant.contact.set_tier" => AssistantContactSetTier(crate::assistant::ContactSetTier), Anyone, None, "Change a contact's access: Read only, Trusted (each a fixed preset), Fine-tune with explicit capabilities (auto-reply, public lookups, memory off/read/store/read and store, run tools, agent-to-agent), or Blocked. A preset with other capabilities is refused. The owner or their assistant.";
    "assistant.contact.update" => AssistantContactUpdate(crate::assistant::ContactAssistantUpdate), Anyone, None, "Change a contact's name, where it runs (a Places target), linked agent or addresses, name a group's people (`member_names`), or let in SMS in their name (`sms`; on: the owner alone). The owner or their assistant.";
    "assistant.contact.block" => AssistantContactBlock(crate::assistant::ContactBlock), Anyone, None, "Block a contact or a waiting request: what they send is dropped quietly, nothing answered or stored. The owner or their assistant.";
    "assistant.contact.add_owner_line" => AssistantContactAddOwnerLine(crate::assistant::OwnerLineAdd), Anyone, None, "Add one of the owner's own handles (You) on a line: what he sends from it reaches his assistant. He may be You on any number of lines. The owner alone.";
    "assistant.contact.remove_owner_line" => AssistantContactRemoveOwnerLine(crate::assistant::OwnerLineRemove), Anyone, None, "Remove one of the owner's own handles (You) on a line. The owner alone.";
    "assistant.contact.preapprove" => AssistantContactPreapprove(crate::assistant::PreapprovalCreate), Anyone, None, "Pre-approve someone on one line (never all lines) before they write: their handle as that line takes it and/or a name hint, a note, an expiry, access and where it runs. By name only it grants nothing: their first message waits for the owner to confirm the handle. The owner or their assistant.\n\nPre-approve someone on one line (never all lines) before they write: their handle as that line takes it (iMessage: phone or Apple ID; WhatsApp: phone; Telegram: @username; Email: address) and/or a name hint, a note, an expiry, and the same access and where-it-runs as an approved contact. A name-only pre-approval never grants anything by itself: their first message waits for the owner to confirm the handle. The owner or their assistant.";
    "assistant.contact.update_preapproval" => AssistantContactUpdatePreapproval(crate::assistant::PreapprovalUpdate), Anyone, None, "Change a waiting pre-approval: handle (a new one lifts Not them), name, note, expiry, access or place; null clears first 4. The owner or their assistant.";
    "assistant.contact.revoke_preapproval" => AssistantContactRevokePreapproval(crate::assistant::OnPreapproval), Anyone, None, "Revoke a waiting pre-approval. The owner or their assistant.";
    "assistant.request.reply_once" => AssistantRequestReplyOnce(crate::assistant::RequestReplyOnce), Anyone, None, "Send one reply to a waiting sender without approving them: they stay waiting. The owner or their assistant.";
    "assistant.request.dismiss_match" => AssistantRequestDismissMatch(crate::assistant::RequestDismissMatch), Member, None, "Say a waiting sender is not the person a pre-approval names (Not them): the match goes, and that pre-approval, until given a new handle, never lets them in by itself. Said of an SMS alone, it holds for SMS alone. The pre-approval stays waiting.";
    "assistant.request.reveal" => AssistantRequestReveal(crate::assistant::RequestReveal), Member, None, "Show one held attachment from a waiting sender: the owner's explicit choice. Until then it is never fetched or shown; once chosen the hub fetches it through the line's plugin into quarantine.";
    "assistant.policy.set_unknown" => AssistantPolicySetUnknown(crate::assistant::PolicySetUnknown), Anyone, None, "Set what happens to messages from unknown senders, 1:1 and groups alike: hold them and text the owner a fixed notice (quiet hours, bundling; no agent is told), hold in Requests (optional daily digest), or ignore. Never answered. `owner_sms`: SMS from the owner's own number counts as theirs, else is held; left out, unchanged. The owner or their assistant; `owner_sms` on: the owner alone.";
    "assistant.line.update" => AssistantLineUpdate(crate::assistant::LineUpdate), Anyone, None, "Change a line's own unknown-sender policy over the default, or pause it. `debounce` (none, 1.5s, 2s waiting while typing, 5s): only for a line with no plugin, others wait as their plugin's manifest says (`channels_catalog`). The owner or their assistant.";
    "assistant.routine.upsert" => AssistantRoutineUpsert(crate::assistant::RoutineUpsert), Anyone, None, "Make or change an Assistant routine owned by one person: You, or one approved contact (their agent included). Any other routine: `routine_propose`. It runs where its owner runs, with its owner's tier and memory. The owner or their assistant.";
    "assistant.routine.toggle" => AssistantRoutineToggle(crate::assistant::RoutineToggle), Anyone, None, "Turn an Assistant routine on or off. The owner or their assistant.";
    "assistant.a2a.send" => AssistantA2aSend(crate::assistant::A2aSend), Anyone, None, "Send an agent-to-agent message to the owner's assistant: a request you cannot do yourself (reading his messages or email, his Mac, spending), a spend or approval (always routed here), a handoff you were asked for, or an urgent alert. Not for other projects: Hives coordinate directly, and a project's thread asks its own Hive. The assistant decides what to do.\n\nSend an agent-to-agent message to the owner's assistant: a request for something you cannot do yourself (reading his messages or email, his Mac, spending), a spend or approval (always routed here, never per contact), a handoff you were asked for, or an urgent alert you raise yourself. The owner's assistant decides whether to handle it, answer you, or tell the owner; it is never passed straight to him. It is not for coordinating with another project of the workspace, which is internal: a project's Hive coordinates with another project's Hive directly (`thread_ask_peer`, `thread_send`, `discussion_create`), and a project's own thread asks its own Hive (`ask_raise`). Any task, job, discussion or thread may send; a contact's agent only where agent-to-agent is on for them. The owner's assistant may also send to them.";
    "assistant.a2a.reply" => AssistantA2aReply(crate::assistant::A2aReply), Anyone, None, "The owner's assistant records its decision on an agent-to-agent message: `handled` (silently), `replied` (answered to its sender), or `escalated` (a record only, never sent to the owner: tell him with `channel_send`). The owner or their assistant.";
    "assistant.subscription.upsert" => AssistantSubscriptionUpsert(crate::assistant::SubscriptionUpsert), Anyone, None, "Have the owner's assistant watch a task, a project's tasks, a thread, a discussion, a job, or the Inbox, with what to watch for. Only what its reach sees. The owner or their assistant.";
    "assistant.subscription.remove" => AssistantSubscriptionRemove(crate::assistant::OnSubscription), Anyone, None, "Stop the owner's assistant watching something. The owner or their assistant.";
    "assistant.audit.undo" => AssistantAuditUndo(crate::assistant::AuditUndo), Anyone, None, "Undo one change to the assistant's people, lines or rules, as one change of its own. Refused when what it changed has changed again since. The owner or their assistant.";
    "assistant.note.write" => AssistantNoteWrite(crate::assistant::AssistantNoteWrite), Anyone, None, "Keep a short note for the conversations sharing the assistant's hive mind: `owner_only`, `trusted_circle` or `with_owner` (one contact). `supersedes` replaces an active note of the same scope (a contact's: one it wrote or kept with it). The owner, their assistant, or a contact's conversation within its hive mind.";
    "assistant.note.resolve" => AssistantNoteResolve(crate::assistant::AssistantNoteResolve), Anyone, None, "Settle an active shared assistant note: done with, it is told no more. The owner, their assistant, or a contact's conversation for a note it wrote or one kept with its own contact.";
    "hub.assistant_revealed" => HubAssistantRevealed(crate::assistant::RequestRevealed), Hub, None, "A held attachment the owner chose to see was fetched by its line's plugin into quarantine: its stored attachment.";
    "hub.line_counted" => HubLineCounted(crate::assistant::LineCounted), Hub, None, "Messages that went out on a line, counted in its traffic.";
    "hub.assistant_attached" => HubAssistantAttached(crate::assistant::AssistantAttached), Hub, None, "A file a released sender's held message carried was fetched where their assistant runs: it is put on their conversation, beside the message it came with.";
    "hub.assistant_flush" => HubAssistantFlush(crate::assistant::AssistantFlush), Hub, None, "The hub's minute tick: the owner is told of new senders held back by quiet hours or bundling once those end, without waiting for another to write. The hub texts him the notice itself; no thread is told.";
    "hub.git_account_checked" => HubGitAccountChecked(GitAccountChecked), Hub, None, "How a Git account was found: its CLI signed in on its node, or its secret good.";
    "hub.pr_checked" => HubPrChecked(PrChecked), Hub, None, "A pull request as the forge has it now: its state, its checks with their failing lines, and its reviews.";
    "hub.channel_received" => HubChannelReceived(ChannelReceived), Hub, None, "A message a channel received, in words. From the member on his assistant line it goes to his assistant thread; from a contact with that address on the channel, to the open thread that wrote to them there last, else their conversation there. The thread answers with `channel.send`; nothing it ends a turn with is sent.";
    "hub.integration_ask" => HubIntegrationAsk(IntegrationAsk), Hub, None, "Several integrations of one kind could serve a thread, none scoped closer than another: the record asks the member once, on the thread, which it uses. A new one of the kind is asked about again.";
    "hub.integration_request_access" => HubIntegrationRequestAccess(IntegrationRequestAccess), Hub, None, "A thread asks for an integration, or one profile of it, its place cannot use: the record keeps the request with the thread's own place and a tier never past the profile's own, for the member to answer.";
    "hub.ask_secret_lease_status" => HubAskSecretLeaseStatus(AskSecretLeaseStatus), Hub, None, "A `secret_lease` part's vault lock or lease moved on (unlocked, locked, minted, used, expired, revoked): kept on the part, never a secret's value.";
    "hub.ask_unlock_kind" => HubAskUnlockKind(AskUnlockKind), Hub, None, "The vault item a waiting `vault_unlock` part names was saved as another kind: the part says that one from now on.";
    "hub.ask_spend_status" => HubAskSpendStatus(AskSpendStatus), Hub, None, "A payment provider's request an ask's spend part names moved on (Stripe Link's spend request): its status and step-up kept on the part; approved, it is answered yes, denied, expired or cancelled, no, through the provider, and the asker is woken.";
    "hub.integration_profile_checked" => HubIntegrationProfileChecked(IntegrationProfileChecked), Hub, None, "How a profile's sign-in was found: signed in, signed out, locked, or a machine's permission taken back.";
    "hub.integration_grants_expire" => HubIntegrationGrantsExpire(IntegrationGrantsExpire), Hub, None, "End every Allow once grant past its time, or whose thread is archived or gone.";
    "hub.retention_purge" => HubRetentionPurge(RetentionPurge), Hub, None, "What the record keeps of a retention-bound integration's data goes: every wiki page, revision, board message and decision a thread wrote after calling it (with that profile, or none, when one is named; taken in at or before `before`, when set) is tombstoned in place and leaves every search and Memory, with the Assistant's memory of the threads named. Counts only in its event.";
    "hub.integration_migrate_proxy_default" => HubIntegrationMigrateProxyDefault(IntegrationMigrateProxyDefault), Hub, None, "Said at each start: connected integrations are reachable from other machines and sandboxes by default (`#26009`). No connection is written: one its owner said nothing of reads as on, and one its owner turned off (`proxy_allowed: false`) stays off. The connections the hub names (`turned_on`: enabled, nothing said, unreachable from elsewhere before) and those kept off go in one `SettingChanged` entry, only when it names any. Done once per record (`Workspace::integrations_proxy_default_migrated`, set on a new workspace); skipped after, or with no workspace yet.";
    "hub.integration_migrate_git" => HubIntegrationMigrateGit(IntegrationMigrateGit), Hub, None, "Move every Git account not moved yet to a profile of its forge's integration, with the places that reach it or bind its repositories: nothing of the account is lost, and a second run changes nothing.";
    "hub.integration_sync_catalog" => HubIntegrationSyncCatalog(IntegrationSyncCatalog), Hub, None, "Said at a start that finds a connected built-in whose manifest changed: its connection and profiles brought to what the manifest says now (its tier, its levels, no machine for a hosted server, no way in it no longer names), and every level given past those offered held down. Said too as the owner updates a plugin of his own in place (`plugin_sha256`): that connection's levels alone; no other of his plugins is ever touched. A second run changes nothing, but an update is said each time.";
    "hub.integration_session_upsert" => HubIntegrationSessionUpsert(crate::integration_sessions::IntegrationSessionUpsert), Hub, None, "A metered integration session the hub saw start (a cloud simulator, a cloud browser, a vault opened for a while), or saw again: kept so it outlives a restart and every screen sees it. Never a secret or a CDP address.";
    "hub.integration_session_heartbeat" => HubIntegrationSessionHeartbeat(crate::integration_sessions::IntegrationSessionHeartbeat), Hub, None, "Something was done with a running integration session: its idle time starts again.";
    "hub.integration_session_stop" => HubIntegrationSessionStop(crate::integration_sessions::IntegrationSessionEnd), Hub, None, "A step of an integration session's stop as the hub takes it: stopping, then stopped, reaped (by its idle or hard limit, or its thread's end) or teardown_failed (its provider did not take it, said scrubbed).";
    "hub.integration_vault_lock" => HubIntegrationVaultLock(crate::integration_sessions::IntegrationVaultLock), Hub, None, "A vault opened for a while is locked again, and the session that kept it open ends.";
    "hub.reply_sent" => HubReplySent(ReplySent), Hub, None, "Kept for records that hold it: a turn's answer was marked sent on the channel its thread replies on. The hub no longer sends what a turn ends with; a thread sends with `channel.send`.";
    "hub.channel_delivered" => HubChannelDelivered(ChannelDelivered), Hub, None, "A message recorded as sent on a channel (`channel.send`) went out, all of it: said on the thread that sent it.";
    "hub.channel_send_failed" => HubChannelSendFailed(ChannelSendFailed), Hub, None, "A message recorded as sent on a channel (`channel.send`) did not go out in full: how many went out of how many, the ones that did not, and why, on the thread that sent it. When none went out, what the send noted of its recipient is undone.";
    "hub.plugin_built_in" => HubPluginBuiltIn(PluginInstall), Hub, None, "A plugin shipped with pill.dev, installed or brought to the version this hub ships, with its manifest's permissions and what it offers (whom it reaches, its kinds of address, its voices, what it does in each kind of conversation and the parts it sends): brought up to date when those change, its manifest the same.";
    "hub.health_checked" => HubHealthChecked(HealthChecked), Hub, None, "What the hub found of a place, an account or a connection: good, degraded, down or signed out. Down and signed out hold the work that needs it; it recovers on the second good check in a row.";
    "hub.connection_checked" => HubConnectionChecked(ConnectionChecked), Hub, None, "What the hub found of a connection (its reader, CLI or MCP server) at a version: from a test, `ok`, `broken` or `sign_in`; later, also `failing`. It keeps when it checked and, unless `ok`, why (cleaned, at most 500 characters). A broken one leaves `broken` only by a new version.";
    "hub.device_push" => HubDevicePush(crate::notifications::DeviceSetPushMeta), Hub, None, "A device registered for pushes on its own line, or its registration went (the relay said its token is no longer good, or the device unregistered): the record keeps what it is (`meta`), never its token nor its key, which the hub keeps sealed.";
    "dictation.set_transcription" => DictationSetTranscription(crate::dictation::SetTranscription), Member, None, "Set how the hub writes speech down: `off`, a verified `local` model the hub downloaded (`local_model`), or a cloud `api` provider (`provider` preset, `base_url`, `wire_format` of `audio_transcriptions` or `chat_input_audio`, any `model` id it takes, and `key_ref`, the name of a secret the hub keeps for it), with an optional `language` hint. Each field given replaces the one kept.";
    "dictation.set_cleanup" => DictationSetCleanup(crate::dictation::SetCleanup), Member, None, "Set dictation cleanup model: pass `enabled: true` together with account-served `harness`+`model` when unset, plus optional `effort` (empty: lowest), `prompt` (`reset_prompt` restores default), and `skip_short`/`short_max_words` (1-500; on, 40 default): shorter speech stays as spoken.";
    "dictation.vocab_add" => DictationVocabAdd(crate::dictation::VocabAdd), Member, None, "Add a term to the dictation vocabulary, or change one kept (matched whatever its case; `was` renames one): how it is written, how it may sound (`aliases`), and a `note`. Both the transcription and the cleanup model are given it.";
    "dictation.vocab_remove" => DictationVocabRemove(crate::dictation::VocabRemove), Member, None, "Remove a term from the dictation vocabulary, matched whatever its case.";
    "dictation.vocab_import_csv" => DictationVocabImportCsv(crate::dictation::VocabImportCsv), Member, None, "Import dictation vocabulary from CSV text: `term` or `term,aliases,note` a line (aliases split by `;`), an optional header, quoted fields. `merge` keeps the terms there and changes those named again; `replace` makes the import the vocabulary. Says how many were added, updated and skipped.";
    "dictation.local_model_download" => DictationLocalModelDownload(crate::dictation::LocalModelArgs), Member, None, "Download a verified local transcription model onto the hub (`dictation.status` lists the catalog): each file is checked against its pinned SHA-256 before it is kept, and so is the runner the hub installs for it where it has none. With `activate`, the model is used once both are in place. `dictation.status` shows how it goes.";
    "dictation.local_model_remove" => DictationLocalModelRemove(crate::dictation::LocalModelArgs), Member, None, "Remove a downloaded local transcription model from the hub, or stop its download. Refused while it is the one in use: choose another first. With `runner_only`, only the install of the runner it waits on stops, and the model is kept.";
    "tts.set_config" => TtsSetConfig(crate::tts::SetTtsConfig), Member, None, "Set how replies and asks are read aloud; only the fields given change. `mode`: `device` (nothing sent to the hub), `local` (a downloaded `local_model` and its `local_voice`) or `api` (`provider` `openai`, `elevenlabs` or `custom`, `base_url`, `wire_format`, `api_model`, `api_voice`, `key_ref`: a `tts:` secret's name). Device voice and pace: `workspace.set_read_aloud`.";
    "tts.local_model_download" => TtsLocalModelDownload(crate::tts::TtsLocalModelArgs), Member, None, "Download a verified local speech model onto the hub (`tts_status` lists the catalog): each file is checked against its pinned SHA-256 before it is kept, and so is the runner the hub installs for it where it has none. With `activate`, the model is used once both are in place.";
    "tts.local_model_remove" => TtsLocalModelRemove(crate::tts::TtsLocalModelArgs), Member, None, "Remove a downloaded local speech model from the hub, or stop its download. Refused while it is the one in use: choose another first. With `runner_only`, only the install of the runner it waits on stops, and the model is kept.";
}

/// What a caller saw: a row and its revision. Zero means the row did not
/// exist.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Expect {
    pub row: RowRef,
    pub rev: Revision,
}

/// A command as it is sent: the caller's id for it, who sends it, the
/// command, and optionally what the caller saw.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Envelope {
    /// Chosen by the caller, so that a retry is harmless.
    pub id: CommandId,
    pub actor: Actor,
    #[serde(flatten)]
    pub command: Command,
    /// Rows and the revisions the caller saw. If any has moved on, the
    /// command changes nothing and the current rows come back.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub expect: Vec<Expect>,
    /// What its sender showed the hub: the hub's own word, set where the
    /// command comes in. Never read from a line, nor written anywhere.
    #[serde(skip)]
    pub shown: Shown,
}

/// What a command's sender showed the hub to be let in ([`Envelope::shown`]).
/// A member's commands say the same `Actor` however they came, and some
/// ask for more than the hub's local key. Of a thread's command the hub acts
/// on first, what the hub did with it at its door.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Shown {
    /// Nothing of note: the hub's own doing, a thread's, or a member's by a
    /// way that proved them.
    #[default]
    Unsaid,
    /// The hub's local key and nothing more, which any program of the same
    /// user on the hub's machine can read.
    LocalKey,
    /// The token of one of the member's paired devices.
    Device(DeviceId),
    /// A thread's command the hub acts on first (`hub_acts_first`), acted
    /// on already at its door, on the member's direct word: the record
    /// applies it on that word or refuses it, and never asks him for what
    /// is done. It names no member: what the hub does first
    /// (`places::before`) is the same whoever's word it was, and the record
    /// weighs whose holds now. Should that ever depend on the member, name
    /// him here and have the record hold it to him.
    HubActed,
    /// One the hub held off from, the door seeing no word of the member's
    /// to act on: the record asks him, and never applies it on a word that
    /// came meanwhile, since the hub's part of it would be left undone.
    HubHeldOff,
    /// A thread's View (`sidebar_page.upsert`) that came in while the thread
    /// was kept off the owner's machines (in a cloud sandbox, an Isolated VM
    /// or on an Agent-Managed server, itself or through one it helps). The
    /// hub checks a View before the record is told of it, and the thread may
    /// be on a machine by then: what it publishes is still held as from where
    /// it was sent. `on`: the sandbox's or server's node it lived on then,
    /// whose actions alone it may approve by itself.
    KeptOff { on: Option<NodeId> },
    /// The job by which the hub itself makes the sandbox of a screen a thread
    /// starts (`sandbox_screen_start`), and destroys with that screen: kept
    /// for a bounded time, it is not asked for where only its built-in
    /// provider's stopping it, not destroying it, as that time runs out would
    /// have it asked. A thread's own `job.start` never says so, whatever its
    /// words are.
    ForScreen,
}

impl Envelope {
    pub fn new(id: impl Into<CommandId>, actor: Actor, command: Command) -> Envelope {
        Envelope {
            id: id.into(),
            actor,
            command,
            expect: Vec::new(),
            shown: Shown::Unsaid,
        }
    }

    pub fn expecting(mut self, row: RowRef, rev: Revision) -> Envelope {
        self.expect.push(Expect { row, rev });
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(name: &str, args: Value) -> Result<Command, serde_json::Error> {
        serde_json::from_value(serde_json::json!({ "name": name, "args": args }))
    }

    /// Reading a peer's answer and having it are two commands of the same
    /// arguments: the one that lets the message go is written as it always
    /// was, so one an older hub wrote reads the same, and neither is ever
    /// taken for the other.
    #[test]
    fn a_peers_answer_read_and_had_are_two_commands_and_the_older_reads_as_it_was() {
        let args = serde_json::json!({ "asker": "thr_01JD0000000000000000000001", "question": "q1" });
        let read = |name: &str| serde_json::from_value::<Command>(serde_json::json!({ "name": name, "args": args })).unwrap();
        let (Command::HubPeerObserved(had), Command::HubPeerReading(reading)) = (read("hub.peer_observed"), read("hub.peer_reading")) else { panic!("each its own") };
        assert_eq!((&had, &had.turn), (&reading, &None), "no turn named: an older hub's");
        assert_eq!(serde_json::to_value(Command::HubPeerObserved(had)).unwrap(), serde_json::json!({ "name": "hub.peer_observed", "args": args }));
    }

    /// `project.set_check_in_ledger` and its three inputs refuse a key they
    /// do not know (a misnamed field would be dropped, the call taken as
    /// one naming nothing), naming the keys they do; every key they know,
    /// `null` and `[]` among them, still reads, and what is written reads
    /// back the same.
    #[test]
    fn check_in_ledger_refuses_unknown_keys() {
        let project = "prj_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let item = "itm_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let release = "itm_01ARZ3NDEKTSV4RRFFQ69G5FAW";
        let ask = "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let read = |args: Value| command("project.set_check_in_ledger", args);
        let refused = |args: Value, unknown: &str, expected: &[&str]| {
            let error = read(args).expect_err(unknown).to_string();
            assert!(error.contains(&format!("unknown field `{unknown}`")), "{error}");
            for field in expected {
                assert!(error.contains(&format!("`{field}`")), "{field} named: {error}");
            }
        };

        refused(
            serde_json::json!({ "awaited_asks": [{ "ask": ask }] }),
            "awaited_asks",
            &["project", "upsert_holds", "remove_holds", "commitments", "pending_asks", "efficiency_marks"],
        );
        refused(serde_json::json!({ "efficiency_marks": [{ "key": "review.queue", "status": "applied", "why": "x" }] }), "why", &["key", "status", "note"]);
        refused(
            serde_json::json!({ "upsert_holds": [{ "item": item, "reason": "proofs", "recheck_condition": "back", "release": release }] }),
            "release",
            &["item", "reason", "recheck_condition", "release_item"],
        );
        refused(serde_json::json!({ "pending_asks": [{ "ask": ask, "notes": "x" }] }), "notes", &["ask", "note"]);
        for (direct, unknown) in [
            (serde_json::from_value::<ProjectSetCheckInLedger>(serde_json::json!({ "holds": [] })).map(|_| ()), "holds"),
            (serde_json::from_value::<CheckInEfficiencyMarkInput>(serde_json::json!({ "key": "k", "status": "proposed", "extra": 1 })).map(|_| ()), "extra"),
            (serde_json::from_value::<CheckInHoldInput>(serde_json::json!({ "item": item, "reason": "r", "recheck_condition": "c", "extra": 1 })).map(|_| ()), "extra"),
            (serde_json::from_value::<CheckInPendingAskInput>(serde_json::json!({ "ask": ask, "extra": 1 })).map(|_| ()), "extra"),
        ] {
            let error = direct.expect_err(unknown).to_string();
            assert!(error.contains(&format!("unknown field `{unknown}`")), "{error}");
        }

        let valid = [
            serde_json::json!({}),
            serde_json::json!({ "project": project, "commitments": [] }),
            serde_json::json!({ "upsert_holds": null, "remove_holds": null, "commitments": null, "pending_asks": null, "efficiency_marks": null }),
            serde_json::json!({ "upsert_holds": [], "remove_holds": [], "commitments": [], "pending_asks": [], "efficiency_marks": [] }),
            serde_json::json!({
                "project": project,
                "upsert_holds": [
                    { "item": item, "reason": "proofs", "recheck_condition": "back", "release_item": release },
                    { "item": item, "reason": "proofs", "recheck_condition": "back" },
                ],
                "remove_holds": [release],
                "commitments": ["Ship it"],
                "pending_asks": [{ "ask": ask, "note": "the printer" }, { "ask": ask, "note": null }, { "ask": ask }],
                "efficiency_marks": [
                    { "key": "review.queue", "status": "applied", "note": "one per three" },
                    { "key": "review.queue", "status": "proposed", "note": null },
                    { "key": "review.queue", "status": "declined" },
                ],
            }),
            serde_json::json!({ "efficiency_marks": [{ "key": "review.queue", "status": "applied" }] }),
        ];
        for args in valid {
            let Ok(Command::ProjectSetCheckInLedger(a)) = read(args.clone()) else { panic!("{args}") };
            let written = serde_json::to_value(Command::ProjectSetCheckInLedger(a.clone())).unwrap();
            let Ok(Command::ProjectSetCheckInLedger(back)) = serde_json::from_value::<Command>(written.clone()) else { panic!("{written}") };
            assert_eq!(back, a, "{written}");
        }
        let Ok(Command::ProjectSetCheckInLedger(a)) = read(serde_json::json!({ "pending_asks": [{ "ask": ask, "note": null }], "efficiency_marks": [] })) else { panic!() };
        assert_eq!(a.pending_asks.unwrap()[0].note, "");
        assert_eq!(a.efficiency_marks, Some(Vec::new()), "`[]` kept: it clears");
        assert!(a.commitments.is_none(), "left out stays left out");
    }

    /// `project.set_check_in_policy` refuses a key it does not know, naming
    /// the ones it does (a misnamed field would be dropped, and the rest of
    /// the call kept as if whole); every key it knows, `null` and its
    /// clearing value among them, still reads and is written back the same.
    #[test]
    fn check_in_policy_refuses_unknown_keys() {
        let project = "prj_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let role = "rol_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let read = |args: Value| command("project.set_check_in_policy", args);
        let every = serde_json::json!({
            "project": project,
            "lane_limits": { "hot": 1 },
            "nudge_idle_mins": 30,
            "reclaim_idle_mins": 120,
            "reclaim_after_check_ins": 3,
            "stale_item_days": 14,
            "micro_check_ins": false,
            "failed_reclaim_mins": 10,
            "reactive_stale_work": false,
            "path_conflict_exempt_roles": [role],
            "event_coalesce_secs": 60,
            "route_item_events_to_owner": false,
            "stale_work_idle_wakes": "all",
            "empty_micro_backoff_mins": 20,
        });
        let keys: Vec<&String> = every.as_object().unwrap().keys().collect();

        // The schema names these keys and no other: one added to the
        // command is added here too.
        let spec = registry().into_iter().find(|spec| spec.name == "project.set_check_in_policy").expect("the command");
        let (mut named, mut wanted): (Vec<&String>, Vec<&String>) = (spec.args["properties"].as_object().unwrap().keys().collect(), keys.clone());
        named.sort_unstable();
        wanted.sort_unstable();
        assert_eq!(named, wanted);
        assert_eq!(spec.args["additionalProperties"], false, "{}", spec.args);

        for (args, unknown) in [
            (serde_json::json!({ "lanes": { "hot": 1 } }), "lanes"),
            (serde_json::json!({ "project": project, "nudge_idle_mins": 30, "reclaim_mins": 60 }), "reclaim_mins"),
            (serde_json::json!({ "max_dispatch_per_tick": 16 }), "max_dispatch_per_tick"),
            (serde_json::json!({ "commitments": null }), "commitments"),
        ] {
            let direct = serde_json::from_value::<ProjectSetCheckInPolicy>(args.clone()).expect_err(unknown).to_string();
            for error in [read(args).expect_err(unknown).to_string(), direct] {
                assert!(error.contains(&format!("unknown field `{unknown}`")), "{error}");
                for key in &keys {
                    assert!(error.contains(&format!("`{key}`")), "{key} named: {error}");
                }
            }
        }

        let taken = |args: &Value| match read(args.clone()) {
            Ok(Command::ProjectSetCheckInPolicy(a)) => a,
            other => panic!("{args}: {other:?}"),
        };
        // Each key set, all together and alone, is written back as sent.
        assert_eq!(serde_json::to_value(taken(&every)).unwrap(), every);
        for (key, value) in every.as_object().unwrap() {
            let alone = serde_json::json!({ key.as_str(): value });
            assert_eq!(serde_json::to_value(taken(&alone)).unwrap(), alone, "{key}");
            let null = serde_json::json!({ key.as_str(): null });
            assert_eq!(taken(&null), ProjectSetCheckInPolicy::default(), "{key}: `null` is left out");
        }
        let cleared = serde_json::json!({ "lane_limits": {}, "nudge_idle_mins": 0, "micro_check_ins": false, "path_conflict_exempt_roles": [] });
        assert_eq!(serde_json::to_value(taken(&cleared)).unwrap(), cleared, "a clearing value is kept: it names its field");
        assert_eq!(taken(&serde_json::json!({})), ProjectSetCheckInPolicy::default(), "left to the record to refuse");
    }

    /// A ledger row sent back as it was read is taken: what the hub alone
    /// sets of it is dropped, whatever it holds, and never written on. A key
    /// neither side knows is still refused, and the schema names none of
    /// the dropped ones.
    #[test]
    fn a_check_in_ledger_row_read_is_sent_back_as_it_is() {
        fn back<T: serde::de::DeserializeOwned + Serialize>(row: Value, dropped: &[&str]) {
            let sent = |row: &Value| serde_json::from_value::<T>(row.clone());
            let mut bare = row.clone();
            for key in dropped {
                bare.as_object_mut().unwrap().remove(*key).unwrap_or_else(|| panic!("the premise: the row read says `{key}`: {row}"));
            }
            let taken = sent(&row).unwrap_or_else(|why| panic!("{row}: {why}"));
            assert_eq!(serde_json::to_value(&taken).unwrap(), bare, "what the hub sets is not written on");
            for key in dropped {
                for value in [Value::Null, serde_json::json!("soon"), serde_json::json!(-1), serde_json::json!({ "at": [1, null] })] {
                    let mut odd = row.clone();
                    odd[*key] = value;
                    let taken = sent(&odd).unwrap_or_else(|why| panic!("{odd}: {why}"));
                    assert_eq!(serde_json::to_value(&taken).unwrap(), bare, "{odd}");
                }
            }
            let mut unknown = row.clone();
            unknown["why"] = serde_json::json!("x");
            let why = sent(&unknown).err().expect("`why` is no key").to_string();
            assert!(why.contains("unknown field `why`"), "{why}");
        }
        let item: ItemId = "itm_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        let release: ItemId = "itm_01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap();
        let ask: AskId = "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        let mark = CheckInEfficiencyMark { key: "review.queue".into(), status: CheckInEfficiencyStatus::Applied, note: "one per three".into(), expires_at: Some(9), updated_at: 7 };
        back::<CheckInEfficiencyMarkInput>(serde_json::to_value(&mark).unwrap(), &["expires_at", "updated_at"]);
        let hold = CheckInHold { item, reason: "proofs".into(), recheck_condition: "back".into(), remaining_check_ins: 1, updated_at: 7, release_item: Some(release) };
        back::<CheckInHoldInput>(serde_json::to_value(&hold).unwrap(), &["remaining_check_ins", "updated_at"]);
        let pending = CheckInPendingAsk { ask, note: "the printer".into(), recorded_at: 7 };
        back::<CheckInPendingAskInput>(serde_json::to_value(&pending).unwrap(), &["recorded_at"]);

        // The hub's own fields never swap in for one of another row's.
        let error = serde_json::from_value::<CheckInPendingAskInput>(serde_json::json!({ "ask": pending.ask, "expires_at": 9 })).unwrap_err().to_string();
        assert!(error.contains("unknown field `expires_at`"), "{error}");

        // The schema is the one a caller had before: only what it may set.
        let spec = registry().into_iter().find(|spec| spec.name == "project.set_check_in_ledger").expect("the command");
        let schema = spec.args.to_string();
        for hidden in ["expires_at", "updated_at", "recorded_at", "remaining_check_ins"] {
            assert!(!schema.contains(hidden), "`{hidden}` in {schema}");
        }
        for (list, keys) in [
            ("upsert_holds", &["item", "reason", "recheck_condition", "release_item"][..]),
            ("pending_asks", &["ask", "note"]),
            ("efficiency_marks", &["key", "note", "status"]),
        ] {
            let of = spec.args["properties"][list]["items"]["properties"].as_object().unwrap_or_else(|| panic!("{list}: {schema}"));
            let (mut named, mut wanted): (Vec<&str>, Vec<&str>) = (of.keys().map(String::as_str).collect(), keys.to_vec());
            named.sort_unstable();
            wanted.sort_unstable();
            assert_eq!(named, wanted, "{list}");
        }
    }

    /// `thread.remove`'s `only_if_empty` is left out as false, as every
    /// removal before it was; true is kept as true, and false is never
    /// written, so an older reader reads the same removal it always did.
    #[test]
    fn thread_remove_reads_only_if_empty_left_out_as_false() {
        let thread = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let read = |args: Value| match command("thread.remove", args) {
            Ok(Command::ThreadRemove(a)) => a,
            other => panic!("{other:?}"),
        };
        let left_out = read(serde_json::json!({ "thread": thread }));
        assert!(!left_out.only_if_empty);
        assert_eq!(left_out.thread.as_str(), thread);
        assert!(!read(serde_json::json!({ "thread": thread, "only_if_empty": false })).only_if_empty);
        assert!(!read(serde_json::json!({ "thread": thread, "only_if_empty": null })).only_if_empty, "null reads as left out");
        let only = read(serde_json::json!({ "thread": thread, "only_if_empty": true }));
        assert!(only.only_if_empty);
        assert_eq!(serde_json::to_value(&only).unwrap(), serde_json::json!({ "thread": thread, "only_if_empty": true }));
        assert_eq!(serde_json::to_value(&left_out).unwrap(), serde_json::json!({ "thread": thread }));
        let back: ThreadRemove = serde_json::from_value(serde_json::to_value(&only).unwrap()).unwrap();
        assert_eq!(back, only);
        // The removal every caller made before it: whatever the thread holds.
        let on: ThreadRemove = OnThread { thread: left_out.thread.clone() }.into();
        assert_eq!(on, left_out);
        assert!(command("thread.remove", serde_json::json!({ "thread": thread, "only_if_empty": "yes" })).is_err());
        let spec = registry().into_iter().find(|spec| spec.name == "thread.remove").expect("thread.remove");
        let required = spec.args["required"].as_array().cloned().unwrap_or_default();
        assert_eq!(required, vec![serde_json::json!("thread")], "{}", spec.args);
        assert_eq!(spec.args["properties"]["only_if_empty"]["type"], "boolean", "{}", spec.args);
    }

    /// B118: `item.claim` and `item.renew` read `lease` left out or `null`
    /// as 30 minutes; one named is kept as named (the record still refuses
    /// one that lasts nothing). The schema no longer requires it.
    #[test]
    fn item_claim_reads_a_lease_left_out_as_thirty_minutes() {
        let item = "itm_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        for name in ["item.claim", "item.renew"] {
            let read = |args: Value| match (name, command(name, args)) {
                ("item.claim", Ok(Command::ItemClaim(claim))) | ("item.renew", Ok(Command::ItemRenew(claim))) => claim,
                (_, Ok(other)) => panic!("{name}: {other:?}"),
                (_, Err(error)) => panic!("{name}: {error}"),
            };
            let left_out = read(serde_json::json!({ "item": item }));
            assert_eq!(left_out.lease, DEFAULT_ITEM_LEASE_MS, "{name}");
            assert_eq!(DEFAULT_ITEM_LEASE_MS, 1_800_000);
            assert_eq!(read(serde_json::json!({ "item": item, "lease": null })), left_out, "{name}");
            assert_eq!(read(serde_json::json!({ "item": item, "lease": 7_200_000 })).lease, 7_200_000, "{name}");
            assert_eq!(read(serde_json::json!({ "item": item, "lease": 0 })).lease, 0, "{name}: left to the record to refuse");
            assert!(command(name, serde_json::json!({ "item": item, "lease": "soon" })).is_err(), "{name}");

            let spec = registry().into_iter().find(|spec| spec.name == name).expect(name);
            let required = spec.args["required"].as_array().cloned().unwrap_or_default();
            assert!(!required.contains(&serde_json::json!("lease")), "{name}: {}", spec.args);
            assert!(required.contains(&serde_json::json!("item")), "{name}: {}", spec.args);
            let lease = &spec.args["properties"]["lease"];
            assert_eq!(lease["default"], serde_json::json!(DEFAULT_ITEM_LEASE_MS), "{name}: {lease}");
            assert!(lease["description"].as_str().is_some_and(|d| d.contains("30 minutes")), "{name}: {lease}");
        }
    }

    /// B118: `item.close`'s `proof` offers `manual` first and says it is
    /// the usual one, `answer` only for an item that closes on an answer.
    #[test]
    fn item_close_offers_a_manual_proof_first() {
        let spec = registry().into_iter().find(|spec| spec.name == "item.close").expect("item.close");
        let proof = &spec.args["properties"]["proof"];
        let description = proof["description"].as_str().unwrap_or_else(|| panic!("described: {proof}"));
        assert!(description.contains(r#"{"kind": "manual", "note": "..."}"#), "{description}");
        assert!(description.contains("`answer` only if it closes on an answer"), "{description}");
        let first = description.split("\n\n").next().unwrap_or(description);
        assert!(first.chars().count() <= 160, "fits a field description uncut: {first}");
        let proof_of = &spec.args["$defs"]["ProofOf"];
        let kinds: Vec<&str> = proof_of["oneOf"]
            .as_array()
            .unwrap_or_else(|| panic!("ProofOf is a oneOf: {proof_of}"))
            .iter()
            .map(|variant| variant["properties"]["kind"]["const"].as_str().unwrap_or_else(|| panic!("a kind: {variant}")))
            .collect();
        assert_eq!(kinds, ["manual", "answer", "event", "check"], "{proof_of}");

        // Order is the schema's alone: every kind still reads by its tag.
        let close: ItemClose = serde_json::from_value(serde_json::json!({
            "item": "itm_01ARZ3NDEKTSV4RRFFQ69G5FAV",
            "proof": { "kind": "manual", "note": "Done" },
        }))
        .expect("manual");
        assert_eq!(close.proof, ProofOf::Manual { note: "Done".into() });
        let answer: ItemClose = serde_json::from_value(serde_json::json!({
            "item": "itm_01ARZ3NDEKTSV4RRFFQ69G5FAV",
            "proof": { "kind": "answer", "ask": "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV" },
        }))
        .expect("answer");
        assert!(matches!(answer.proof, ProofOf::Answer { .. }));
    }

    /// B118 follow-up: a bare string for `item.close`'s `proof` is refused
    /// with the object it takes named, as the command the hub decodes; a
    /// wrong object is still serde's word on it. The schema is unchanged:
    /// `proof` is still `ProofOf` and required.
    #[test]
    fn item_close_refuses_a_bare_string_proof_with_the_object_it_takes() {
        let item = "itm_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        for bare in ["Done, tests pass", "manual", ""] {
            let error = command("item.close", serde_json::json!({ "item": item, "proof": bare })).expect_err(bare).to_string();
            assert!(error.contains("`proof` is an object, not a bare string"), "{bare}: {error}");
            assert!(error.contains(r#"{"kind":"manual","note":"..."}"#), "{bare}: {error}");
        }
        let error = command("item.close", serde_json::json!({ "item": item, "proof": { "kind": "shipped" } })).expect_err("unknown kind").to_string();
        assert!(error.contains("shipped") && !error.contains("bare string"), "{error}");
        assert!(command("item.close", serde_json::json!({ "item": item })).is_err(), "still required");
        let Ok(Command::ItemClose(close)) = command("item.close", serde_json::json!({ "item": item, "proof": { "kind": "manual", "note": "Done" } })) else {
            panic!("an object still reads");
        };
        assert_eq!(close.proof, ProofOf::Manual { note: "Done".into() });

        let spec = registry().into_iter().find(|spec| spec.name == "item.close").expect("item.close");
        assert!(spec.args["required"].as_array().is_some_and(|r| r.contains(&serde_json::json!("proof"))), "{}", spec.args);
        let proof = &schema_of::<ItemClose>()["properties"]["proof"];
        assert!(proof.to_string().contains("ProofOf") && proof.get("type").is_none(), "still `ProofOf`'s schema: {proof}");
    }

    /// B118 follow-up: `item.file`'s `claim` reads `lease` left out or
    /// `null` as 30 minutes, as `item.claim` does; one named is kept.
    #[test]
    fn item_file_claim_reads_a_lease_left_out_as_thirty_minutes() {
        let read = |claim: Value| -> NewClaim { serde_json::from_value(claim).expect("a claim") };
        assert_eq!(read(serde_json::json!({})).lease, DEFAULT_ITEM_LEASE_MS);
        assert_eq!(read(serde_json::json!({ "lease": null })).lease, DEFAULT_ITEM_LEASE_MS);
        assert_eq!(read(serde_json::json!({ "lease": 7_200_000 })).lease, 7_200_000);
        let schema = schema_of::<NewClaim>();
        let required = schema["required"].as_array().cloned().unwrap_or_default();
        assert!(!required.contains(&serde_json::json!("lease")), "{schema}");
        assert_eq!(schema["properties"]["lease"]["default"], serde_json::json!(DEFAULT_ITEM_LEASE_MS), "{schema}");
    }

    /// Review 1 M5: `thread_set_target`'s `continue_with` says its ceiling
    /// as `maxLength`, so a model knows it before a call.
    #[test]
    fn thread_set_target_schema_says_continue_withs_ceiling() {
        let schema = schema_of::<ThreadSetTarget>();
        let said = &schema["properties"]["continue_with"];
        assert_eq!(said["maxLength"], serde_json::json!(crate::targets::CONTINUE_WITH_MOST), "{schema}");
    }

    /// B116: `job_start`'s schema says the record's ceiling on a command,
    /// as `maxLength` and in its words, so a model knows it before a call.
    #[test]
    fn job_start_schema_says_the_commands_ceiling() {
        let schema = schema_of::<JobStart>();
        let command = &schema["properties"]["command"];
        assert_eq!(command["type"], "string");
        assert_eq!(command["maxLength"], serde_json::json!(JOB_COMMAND_MOST));
        let words = command["description"].as_str().expect("a description");
        let ceiling = JOB_COMMAND_MOST.to_string();
        let (thousands, rest) = ceiling.split_at(ceiling.len() - 3);
        assert!(words.contains(&format!("{thousands},{rest} characters")), "{words}");
    }

    /// B100: `item.file` reads `closes_on` left out, `null`, `"manual"` and
    /// `{"kind": "manual"}` all as `Manual`; a value it cannot read is
    /// still refused.
    #[test]
    fn item_file_reads_null_closes_on_as_manual() {
        let read = |args: Value| match command("item.file", args) {
            Ok(Command::ItemFile(file)) => Ok(file),
            Ok(other) => panic!("item.file: {other:?}"),
            Err(error) => Err(error),
        };
        let left_out = read(serde_json::json!({ "title": "t" })).expect("left out");
        let null = read(serde_json::json!({ "title": "t", "closes_on": null })).expect("null");
        let manual = read(serde_json::json!({ "title": "t", "closes_on": { "kind": "manual" } })).expect("manual");
        assert_eq!(left_out.closes_on, ClosesOn::Manual);
        assert_eq!(left_out, null);
        assert_eq!(left_out, manual);
        assert_eq!(left_out, read(serde_json::json!({ "title": "t", "closes_on": "manual" })).expect("in words"));
        let check = read(serde_json::json!({ "title": "t", "closes_on": { "kind": "check", "name": "ci" } })).expect("check");
        assert_eq!(check.closes_on, ClosesOn::Check { name: "ci".into(), version: None });

        for bad in [serde_json::json!({ "kind": "nope" }), serde_json::json!("done"), serde_json::json!(7), serde_json::json!({ "kind": "event" })] {
            let error = read(serde_json::json!({ "title": "t", "closes_on": bad })).expect_err("refused");
            assert!(!error.to_string().contains("invalid type: null"), "{bad}: {error}");
        }

        // A struct read on its own, outside a command, reads the same way.
        let direct: ItemFile = serde_json::from_value(serde_json::json!({ "title": "t", "closes_on": null })).expect("direct");
        assert_eq!(direct, left_out);

        // The schema offers a `ClosesOn` (its four kinds) or `null`, as it
        // reads them, so a strict client validator sends `null` too; it does
        // not require it.
        let spec = registry().into_iter().find(|spec| spec.name == "item.file").expect("item.file");
        let field = &spec.args["properties"]["closes_on"];
        let branches = field["anyOf"].as_array().unwrap_or_else(|| panic!("an anyOf: {field}"));
        assert!(branches.contains(&serde_json::json!({ "$ref": "#/$defs/ClosesOn" })), "{field}");
        assert!(branches.contains(&serde_json::json!({ "type": "null" })), "{field}");
        assert_eq!(branches.len(), 2, "{field}");
        let closes_on = &spec.args["$defs"]["ClosesOn"];
        let kinds: Vec<&str> = closes_on["oneOf"]
            .as_array()
            .unwrap_or_else(|| panic!("ClosesOn is a oneOf: {closes_on}"))
            .iter()
            .map(|variant| variant["properties"]["kind"]["const"].as_str().unwrap_or_else(|| panic!("a kind: {variant}")))
            .collect();
        assert_eq!(kinds, ["answer", "event", "check", "manual"], "{closes_on}");
        let required = spec.args["required"].as_array().cloned().unwrap_or_default();
        assert!(!required.contains(&serde_json::json!("closes_on")), "{}", spec.args);
    }

    /// `item.file` takes a bare role ID for `holder` (an agent of that
    /// role), as well as a `Holder` object or `null`; a string that says no
    /// holder is refused, naming the words that do. `Holder` is written as ever, and the
    /// schema offers no string, so the hub still unwraps a `Holder` sent as
    /// a JSON string.
    #[test]
    fn item_file_reads_a_bare_role_id_as_its_holder() {
        const ROLE: &str = "rol_01M97EWDP5QCEZDEZM20FGYDE1";
        let read = |holder: Value| match command("item.file", serde_json::json!({ "title": "t", "holder": holder, "closes_on": null })) {
            Ok(Command::ItemFile(file)) => Ok(file),
            Ok(other) => panic!("item.file: {other:?}"),
            Err(error) => Err(error),
        };
        let agent = Some(Holder::Agent { role: Some(RoleId::parse(ROLE).unwrap()) });
        let bare = read(serde_json::json!(ROLE)).expect("a bare role ID");
        assert_eq!(bare.holder, agent);
        assert_eq!(bare.closes_on, ClosesOn::Manual);
        assert_eq!(read(serde_json::json!({ "kind": "agent", "role": ROLE })).expect("an object").holder, agent);
        assert_eq!(read(serde_json::json!({ "kind": "none" })).expect("none").holder, Some(Holder::None));
        assert_eq!(read(serde_json::json!({ "kind": "agent" })).expect("any agent").holder, Some(Holder::Agent { role: None }));
        assert_eq!(read(Value::Null).expect("null").holder, None);
        let left_out: ItemFile = serde_json::from_value(serde_json::json!({ "title": "t" })).expect("left out");
        assert_eq!(left_out.holder, None);

        for bad in [serde_json::json!("hive"), serde_json::json!("rol_1"), serde_json::json!({ "kind": "nope" }), serde_json::json!(7)] {
            let error = read(bad.clone()).expect_err("refused").to_string();
            if bad == "hive" {
                assert!(error.contains(crate::rows::HOLDER_WORDS), "{bad}: {error}");
            }
        }

        // Written as a `Holder` object, and read back the same.
        let written = serde_json::to_value(&bare).unwrap();
        assert_eq!(written["holder"], serde_json::json!({ "kind": "agent", "role": ROLE }));
        assert_eq!(serde_json::from_value::<ItemFile>(written).unwrap(), bare);

        let spec = registry().into_iter().find(|spec| spec.name == "item.file").expect("item.file");
        let field = spec.args["properties"]["holder"].to_string();
        assert!(!field.contains("\"string\""), "no string offered beside `Holder`: {field}");
        assert!(field.contains("rol_"), "the bare form is said: {field}");
    }

    /// B100 review: `ask.raise` flattens its `brief`. A `null` brief field
    /// reads as left out and keeps the rest of the brief; a brief field it
    /// cannot read is still refused with its own error, never turned into
    /// an empty brief.
    #[test]
    fn ask_raise_reads_null_brief_fields_and_still_refuses_bad_ones() {
        let raise = |extra: Value| {
            let mut args = serde_json::json!({ "title": "Ship it?", "parts": [{ "kind": "text", "question": "Where?" }] });
            for (key, value) in extra.as_object().expect("an object") {
                args[key] = value.clone();
            }
            match command("ask.raise", args) {
                Ok(Command::AskRaise(raise)) => Ok(raise),
                Ok(other) => panic!("ask.raise: {other:?}"),
                Err(error) => Err(error),
            }
        };
        let context = "The deploy waits on this answer.";

        let null = raise(serde_json::json!({ "context": context, "figures": null, "plan": null, "not_measured": null })).expect("null brief fields");
        assert_eq!(null.brief.context, context, "a null beside it keeps `context`");
        assert!(null.brief.figures.is_empty() && null.brief.plan.is_empty() && null.brief.not_measured.is_empty());
        assert_eq!(null, raise(serde_json::json!({ "context": context })).expect("left out"));
        let all_null = raise(serde_json::json!({ "context": null, "figures": null })).expect("all null");
        assert_eq!(all_null.brief, crate::ask::Brief::default());

        let inner = raise(serde_json::json!({
            "context": context,
            "figures": [{ "label": "p95", "value": "120 ms", "note": null }],
            "plan": [{ "text": "Roll out", "stops_if": null }],
        }))
        .expect("null inside a figure and a step");
        assert_eq!(inner.brief.figures, [crate::ask::Figure { label: "p95".into(), value: "120 ms".into(), note: String::new() }]);
        assert_eq!(inner.brief.plan, [crate::ask::PlanStep { text: "Roll out".into(), stops_if: String::new() }]);

        for (bad, says) in [
            (serde_json::json!({ "context": context, "figures": [{ "label": "x" }] }), "value"),
            (serde_json::json!({ "context": context, "not_measured": [{ "kind": "guess", "text": "t" }] }), "guess"),
            (serde_json::json!({ "context": 42 }), "integer"),
            (serde_json::json!({ "context": context, "plan": "roll out" }), "string"),
        ] {
            let error = raise(bad.clone()).expect_err("refused, never an empty brief");
            assert!(error.to_string().contains(says), "{bad}: {error}");
        }
    }

    /// `ask.raise` names its gate in `gate`, or several in `gates`: left out
    /// of what is sent where there are none, and read each once, in order.
    #[test]
    fn an_ask_raise_names_one_gate_or_several() {
        let raise = |gates: Value| {
            let mut args = serde_json::json!({ "title": "Ship it?", "parts": [], "context": "" });
            args.as_object_mut().unwrap().extend(gates.as_object().unwrap().clone());
            let Command::AskRaise(raise) = command("ask.raise", args).expect("an ask") else { unreachable!() };
            let sent = serde_json::to_value(&raise).unwrap();
            assert_eq!(serde_json::from_value::<AskRaise>(sent.clone()).unwrap(), raise, "{sent}");
            (raise, sent)
        };
        for (sent, wanted, written) in [
            (serde_json::json!({}), vec![], false),
            (serde_json::json!({ "gates": null }), vec![], false),
            (serde_json::json!({ "gate": "outside" }), vec!["outside"], false),
            (serde_json::json!({ "gates": ["outside", "irreversible"] }), vec!["outside", "irreversible"], true),
            (serde_json::json!({ "gate": "spends", "gates": ["outside", "spends", "outside"] }), vec!["spends", "outside"], true),
        ] {
            let (raise, kept) = raise(sent.clone());
            assert_eq!(raise.all_gates(), wanted, "{sent}");
            assert_eq!(raise.has_gate(), !wanted.is_empty(), "{sent}");
            assert_eq!(kept.get("gates").is_some(), written, "{sent}: {kept}");
        }
    }

    /// B100: every other field with a default reads `null` as left out too:
    /// lists, text, flags, maps and enums, and those with a default of
    /// their own. `Option` fields keep `null`; required fields still are.
    #[test]
    fn null_reads_as_left_out_for_fields_with_defaults() {
        let same = |name: &str, base: Value, nulls: &[&str]| {
            let mut with_nulls = base.clone();
            for field in nulls {
                with_nulls[*field] = Value::Null;
            }
            let left_out = command(name, base).unwrap_or_else(|e| panic!("{name} left out: {e}"));
            let null = command(name, with_nulls).unwrap_or_else(|e| panic!("{name} null: {e}"));
            assert_eq!(left_out, null, "{name}");
            left_out
        };

        let file = same("item.file", serde_json::json!({ "title": "t" }), &["body", "waits_on", "gate", "things", "closes_on"]);
        let Command::ItemFile(file) = file else { unreachable!() };
        assert!(file.body.is_empty() && file.waits_on.is_empty() && file.gate.is_empty() && file.things.is_empty());

        let rule = same("rule.add", serde_json::json!({ "scope": { "kind": "workspace" }, "text": "x" }), &["kind", "private", "answers"]);
        let Command::RuleAdd(rule) = rule else { unreachable!() };
        assert_eq!(rule.kind, RuleKind::Way);
        assert!(!rule.private && rule.answers.is_empty());

        let pin = same("thread.pin", serde_json::json!({ "thread": "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1" }), &["on"]);
        let Command::ThreadPin(pin) = pin else { unreachable!() };
        assert!(pin.on, "`on` left out or null still pins");

        let update = same("ask.update", serde_json::json!({ "ask": "ask_01ARZ3NDEKTSV4RRFFQ69G5FA1", "reason": "r" }), &["add_parts", "replace_parts", "remove_parts"]);
        let Command::AskUpdate(update) = update else { unreachable!() };
        assert!(update.add_parts.is_empty() && update.replace_parts.is_empty() && update.remove_parts.is_empty());

        let end: TurnEnd = serde_json::from_value(serde_json::json!({ "thread": "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1", "how": null })).expect("turn end");
        assert_eq!(end.how, HowEnded::Completed);

        // An explicit value still wins over the default.
        let unpin = command("thread.pin", serde_json::json!({ "thread": "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1", "on": false })).expect("unpin");
        assert!(matches!(unpin, Command::ThreadPin(ThreadPin { on: false, .. })));
        // A wrong type is still refused, and a required field is still required.
        assert!(command("thread.pin", serde_json::json!({ "thread": "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1", "on": "yes" })).is_err());
        // `Don't auto settle` says which way it goes: `auto_settle` is required, a boolean.
        let off = command("thread.set_auto_settle", serde_json::json!({ "thread": "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1", "auto_settle": false })).expect("off");
        assert!(matches!(off, Command::ThreadSetAutoSettle(ThreadSetAutoSettle { auto_settle: false, .. })));
        assert!(command("thread.set_auto_settle", serde_json::json!({ "thread": "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1" })).is_err());
        assert!(command("thread.set_auto_settle", serde_json::json!({ "thread": "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1", "auto_settle": "no" })).is_err());
        assert!(command("item.file", serde_json::json!({ "title": null })).is_err(), "title is required");
        assert!(command("item.file", serde_json::json!({ "title": "t", "gate": "deploy" })).is_err());

        // The helpers with a default of their own: `null` gives that default.
        let thread = "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1";
        let mark = same("rule.mark", serde_json::json!({ "rule": "rul_01ARZ3NDEKTSV4RRFFQ69G5FA1", "use": 3 }), &["wrong"]);
        assert!(matches!(mark, Command::RuleMark(RuleMark { wrong: true, .. })), "{mark:?}");
        let link = same("thread.link", serde_json::json!({ "thread": thread, "outcome": "out_01ARZ3NDEKTSV4RRFFQ69G5FA1" }), &["on"]);
        assert!(matches!(link, Command::ThreadLink(ThreadLink { on: true, .. })), "{link:?}");
        let spend = same("account.spend_when_best", serde_json::json!({ "account": "a" }), &["on", "clears"]);
        assert!(matches!(&spend, Command::AccountSpendWhenBest(AccountSpendWhenBest { on: true, clears, .. }) if clears.is_empty()), "{spend:?}");
        let provider = same("api_provider.add", serde_json::json!({ "name": "p" }), &["verify", "models", "credential"]);
        assert!(matches!(provider, Command::ApiProviderAdd(ApiProviderAdd { verify: true, .. })), "{provider:?}");
        let router = same("pill_router.connect", serde_json::json!({ "url": "https://r" }), &["verify", "has_key"]);
        assert!(matches!(router, Command::PillRouterConnect(PillRouterConnect { verify: true, has_key: false, .. })), "{router:?}");
        let plugin = serde_json::json!({ "id": "x", "name": "X", "version": "1", "manifest_hash": "h", "source": { "kind": "built_in" }, "package": "p" });
        let plugin = same("plugin.install", plugin, &["kind", "permissions", "offers"]);
        let Command::PluginInstall(plugin) = plugin else { unreachable!() };
        assert_eq!(plugin.kind, "channel");
    }

    /// Hill-Climb 8C: a `null` among `item.file`'s `things` is left out, as
    /// one among its `waits_on` is; a thing it cannot read is still refused.
    #[test]
    fn item_file_leaves_out_nulls_among_things() {
        let keys = |things: Value| match command("item.file", serde_json::json!({ "title": "t", "things": things })) {
            Ok(Command::ItemFile(file)) => Ok(file.things.into_iter().map(|thing| thing.key).collect::<Vec<_>>()),
            Ok(other) => panic!("item.file: {other:?}"),
            Err(error) => Err(error.to_string()),
        };
        for none in [serde_json::json!(null), serde_json::json!([]), serde_json::json!([null]), serde_json::json!([null, null])] {
            assert_eq!(keys(none.clone()), Ok(Vec::new()), "{none}");
        }
        assert_eq!(keys(serde_json::json!([null, { "key": "pr:1", "kind": null }, null, { "key": "pr:2" }])), Ok(vec!["pr:1".into(), "pr:2".into()]));
        for bad in [serde_json::json!([null, {}]), serde_json::json!([null, "pr:1"]), serde_json::json!([7]), serde_json::json!("pr:1")] {
            assert!(keys(bad.clone()).is_err(), "{bad}");
        }

        // The schema offers the list of things it did, with no `null` in it.
        let spec = registry().into_iter().find(|spec| spec.name == "item.file").expect("item.file");
        assert_eq!(spec.args["properties"]["things"]["items"], serde_json::json!({ "$ref": "#/$defs/ThingName" }), "{}", spec.args["properties"]["things"]);
    }

    /// The fields `scan` reads: each field line with the attributes above it.
    struct Field {
        /// The struct or enum it is in.
        owner: String,
        name: String,
        ty: String,
        attrs: String,
    }

    /// Every field of the structs in `source` (its tests left out), with
    /// its attributes, read line by line: every `#[serde(…)]` here is one
    /// line, and a field is `name: Type,` on one line.
    fn scan(source: &str) -> Vec<Field> {
        let source = source.split("\n#[cfg(test)]\nmod tests {").next().unwrap_or(source);
        let (mut fields, mut attrs, mut owner) = (Vec::new(), String::new(), String::new());
        for line in source.lines().map(str::trim) {
            if line.starts_with("#[") {
                assert!(line.ends_with(']'), "an attribute on one line: {line}");
                attrs.push_str(line);
                continue;
            }
            if line.starts_with("//") || line.is_empty() {
                continue;
            }
            for item in ["pub struct ", "pub enum ", "struct ", "enum "] {
                if let Some(rest) = line.strip_prefix(item) {
                    owner = rest.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or("").to_string();
                }
            }
            let field = line.strip_prefix("pub(crate) ").or_else(|| line.strip_prefix("pub ")).unwrap_or(line);
            if let (Some((name, ty)), true) = (field.split_once(": "), field.ends_with(',')) {
                if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                    fields.push(Field { owner: owner.clone(), name: name.into(), ty: ty.trim_end_matches(',').trim().into(), attrs: std::mem::take(&mut attrs) });
                    continue;
                }
            }
            attrs.clear();
        }
        fields
    }

    /// What a field's `#[serde(…)]` attributes say, quoted values aside:
    /// `(defaulted, flattened, names a null_as_* helper)`.
    fn serde_says(attrs: &str) -> (bool, bool, bool) {
        let mut unquoted = String::new();
        for (i, piece) in attrs.split('"').enumerate() {
            if i % 2 == 0 { unquoted.push_str(piece) } else { unquoted.push_str("\"\"") }
        }
        let serde: Vec<&str> = unquoted.split("#[serde(").skip(1).flat_map(|a| a.split([',', ')'])).map(str::trim).collect();
        let defaulted = serde.iter().any(|t| *t == "default" || t.starts_with("default =") || t.starts_with("default="));
        let flattened = serde.contains(&"flatten");
        let helper = attrs.contains("deserialize_with = \"null_as_") || attrs.contains("deserialize_with = \"crate::command::null_as_");
        (defaulted, flattened, helper)
    }

    /// Fields that should read `null` as left out and do not, and
    /// flattened fields that name a `null_as_*` helper.
    fn null_problems(fields: &[Field], owners: Option<&[&str]>) -> (Vec<String>, Vec<String>) {
        let (mut missing, mut flattened_with_helper) = (Vec::new(), Vec::new());
        for field in fields {
            let (defaulted, flattened, helper) = serde_says(&field.attrs);
            let label = format!("{}.{}: {}", field.owner, field.name, field.ty);
            if flattened && helper {
                flattened_with_helper.push(label.clone());
            }
            let checked = owners.is_none_or(|owners| owners.contains(&field.owner.as_str()));
            let strict = field.ty.starts_with("Option<") || field.ty == "Value" || field.ty == "serde_json::Value";
            if checked && defaulted && !flattened && !strict && !helper {
                missing.push(label);
            }
        }
        (missing, flattened_with_helper)
    }

    /// B100: every defaulted field of a command (not an `Option`, not a
    /// `Value`, not flattened) names a `null_as_*` helper, and so do the
    /// fields `ask.raise` flattens in from `ask::Brief`; no flattened field
    /// ever names one (it would swallow the flattened type's errors).
    #[test]
    fn every_defaulted_field_reads_null_and_no_flatten_field_does() {
        // The scan finds what it must, on a sample, so a clean result means something.
        let sample = "pub struct S {\n    #[serde(default)]\n    pub a: Vec<String>,\n    #[serde(default, flatten, deserialize_with = \"null_as_default\")]\n    pub b: B,\n    #[serde(default, skip_serializing_if = \"Option::is_none\")]\n    pub c: Option<u32>,\n    #[serde(default = \"on\", deserialize_with = \"null_as_on\")]\n    pub d: bool,\n}\n";
        let (missing, flattened) = null_problems(&scan(sample), None);
        assert_eq!(missing, ["S.a: Vec<String>"]);
        assert_eq!(flattened, ["S.b: B"]);

        let commands = scan(include_str!("command.rs"));
        let helpers = commands.iter().filter(|f| serde_says(&f.attrs).2).count();
        let flattens = commands.iter().filter(|f| serde_says(&f.attrs).1).count();
        assert!(helpers >= 180 && flattens >= 4, "the scan reads command.rs: {helpers} helpers, {flattens} flattened");
        let (missing, flattened) = null_problems(&commands, None);
        assert!(missing.is_empty(), "defaulted fields with no null_as_* helper in command.rs: {missing:#?}");
        assert!(flattened.is_empty(), "flattened fields with a null_as_* helper in command.rs: {flattened:#?}");

        let asks = scan(include_str!("ask.rs"));
        let brief = ["Brief", "Figure", "PlanStep"];
        assert_eq!(asks.iter().filter(|f| brief.contains(&f.owner.as_str())).count(), 9, "the scan reads ask::Brief, Figure and PlanStep");
        let (missing, flattened) = null_problems(&asks, Some(&brief));
        assert!(missing.is_empty(), "brief fields with no null_as_* helper in ask.rs: {missing:#?}");
        assert!(flattened.is_empty(), "flattened fields with a null_as_* helper in ask.rs: {flattened:#?}");
    }

    /// A blank `attachment` beside another source is none, wherever a file is
    /// given one of several ways; one that is no id is refused as it was,
    /// and the schema still asks for an id.
    #[test]
    fn a_blank_attachment_reads_as_left_out() {
        let att = "att_01M9A5T4XQ0S44Q5BAK8ENDVZC";
        for (name, base) in [
            ("sidebar_page.dataset_put", serde_json::json!({ "page": "spg_01JD0000000000000000000001", "name": "prs", "data": [1] })),
            ("wiki.asset_upload", serde_json::json!({ "path": "shots/a.png" })),
        ] {
            let with = |attachment: Value| {
                let mut args = base.clone();
                args["attachment"] = attachment;
                command(name, args)
            };
            let left_out = command(name, base.clone()).unwrap_or_else(|e| panic!("{name} left out: {e}"));
            for blank in [serde_json::json!(""), serde_json::json!(" \n"), Value::Null] {
                assert_eq!(with(blank.clone()).unwrap_or_else(|e| panic!("{name} {blank}: {e}")), left_out, "{name} {blank}");
            }
            let named = with(serde_json::json!(att)).unwrap_or_else(|e| panic!("{name} named: {e}"));
            assert_eq!(serde_json::to_value(&named).unwrap()["args"]["attachment"], att, "{name}");
            let own_words = serde_json::from_value::<AttachmentId>(serde_json::json!("report.json")).unwrap_err().to_string();
            assert!(with(serde_json::json!("report.json")).unwrap_err().to_string().contains(&own_words), "{name}: {own_words}");
            assert!(with(serde_json::json!(5)).is_err(), "{name}: a number is no id");
            let spec = registry().into_iter().find(|spec| spec.name == name).expect(name);
            assert!(spec.args["properties"]["attachment"].to_string().contains("AttachmentId") || spec.args["properties"]["attachment"].to_string().contains("^att_"), "{name}: {}", spec.args["properties"]["attachment"]);
        }
    }

    /// B95: `page.add_version` takes the `id` that `page_create` answers
    /// with, as well as `page`; its schema keeps naming only `page`, and it
    /// is written back as `page`.
    #[test]
    fn page_add_version_takes_id_as_well_as_page() {
        let page = "pag_01M9D1C1B0AAH8K71QE6PTNPP8";
        let canonical: Command = serde_json::from_value(serde_json::json!({ "name": "page.add_version", "args": { "page": page, "content": "v2" } })).expect("page");
        let aliased: Command = serde_json::from_value(serde_json::json!({ "name": "page.add_version", "args": { "id": page, "content": "v2" } })).expect("id");
        assert_eq!(canonical, aliased);
        let Command::PageAddVersion(add) = &aliased else { panic!("page.add_version: {aliased:?}") };
        assert_eq!(add.page.as_str(), page);
        assert_eq!(serde_json::to_value(&aliased).unwrap(), serde_json::json!({ "name": "page.add_version", "args": { "page": page, "content": "v2", "blob": "" } }));
        assert!(serde_json::from_value::<PageAddVersion>(serde_json::json!({ "page": page, "id": page, "content": "v2" })).is_err(), "both keys at once are refused");
        assert!(serde_json::from_value::<PageAddVersion>(serde_json::json!({ "content": "v2" })).is_err(), "neither key is still refused");

        let spec = registry().into_iter().find(|spec| spec.name == "page.add_version").expect("page.add_version");
        let properties = spec.args["properties"].as_object().expect("properties");
        assert!(properties.contains_key("page") && !properties.contains_key("id"), "{}", spec.args);
        assert_eq!(spec.args["required"], serde_json::json!(["page"]));
    }

    /// `job.start` with `if_allowed` left out, `false` or `null` is one and
    /// the same, written without the key: as an ask kept it before the field
    /// was, so a yes to one still finds the job it kept. Only `true` is
    /// written, and only a boolean is read.
    #[test]
    fn a_job_start_writes_if_allowed_only_when_it_is_on() {
        let args = |more: serde_json::Value| {
            let mut args = serde_json::json!({ "thread": "thr_01M9D1C1B0AAH8K71QE6PTNPP8", "command": "make" });
            args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            args
        };
        let read = |more: serde_json::Value| serde_json::from_value::<JobStart>(args(more));
        let plain = read(serde_json::json!({})).expect("left out");
        assert!(!plain.if_allowed);
        let written = serde_json::to_string(&plain).unwrap();
        assert!(!written.contains("if_allowed"), "{written}");
        for off in [serde_json::json!(false), serde_json::Value::Null] {
            let start = read(serde_json::json!({ "if_allowed": off })).unwrap_or_else(|err| panic!("{off}: {err}"));
            assert_eq!(start, plain, "{off}");
            assert_eq!(serde_json::to_string(&start).unwrap(), written, "{off}: byte for byte");
        }
        let on = read(serde_json::json!({ "if_allowed": true })).expect("on");
        assert!(on.if_allowed && on != plain);
        assert_eq!(serde_json::to_value(&on).unwrap()["if_allowed"], true);
        assert_eq!(serde_json::from_value::<JobStart>(serde_json::to_value(&on).unwrap()).unwrap(), on);
        assert!(read(serde_json::json!({ "if_allowed": "yes" })).is_err());
    }

    /// B95: `job.stop` takes the `id` that `job_start` answers with, as well
    /// as `job`; its schema keeps naming only `job`, and it is written back
    /// as `job`.
    #[test]
    fn job_stop_takes_id_as_well_as_job() {
        let job = "job_01M9D1C1B0AAH8K71QE6PTNPP8";
        let canonical: Command = serde_json::from_value(serde_json::json!({ "name": "job.stop", "args": { "job": job } })).expect("job");
        let aliased: Command = serde_json::from_value(serde_json::json!({ "name": "job.stop", "args": { "id": job } })).expect("id");
        assert_eq!(canonical, aliased);
        let Command::JobStop(on) = &aliased else { panic!("job.stop: {aliased:?}") };
        assert_eq!(on.job.as_str(), job);
        assert_eq!(serde_json::to_value(&aliased).unwrap(), serde_json::json!({ "name": "job.stop", "args": { "job": job } }));
        assert!(serde_json::from_value::<OnJob>(serde_json::json!({ "job": job, "id": job })).is_err(), "both keys at once are refused");
        assert!(serde_json::from_value::<OnJob>(serde_json::json!({})).is_err(), "neither key is still refused");

        let spec = registry().into_iter().find(|spec| spec.name == "job.stop").expect("job.stop");
        let properties = spec.args["properties"].as_object().expect("properties");
        assert!(properties.contains_key("job") && !properties.contains_key("id"), "{}", spec.args);
        assert_eq!(spec.args["required"], serde_json::json!(["job"]));
    }

    /// `consult.cancel` takes the id `consult_model` answers with as
    /// `consult_id`, `id` or `consult`, writes it back as `consult_id`, and
    /// refuses two of them at once; `thread` alone, or nothing, reads too
    /// (the hub says which is wanted). Its schema names `consult_id` and
    /// `thread` alone, neither required.
    #[test]
    fn consult_cancel_takes_its_id_under_three_names() {
        let id = "cst_0123456789abcdef";
        let thread = "thr_01M9D1C1B0AAH8K71QE6PTNPP8";
        let canonical: Command = serde_json::from_value(serde_json::json!({ "name": "consult.cancel", "args": { "consult_id": id } })).expect("consult_id");
        for alias in ["id", "consult"] {
            let aliased: Command = serde_json::from_value(serde_json::json!({ "name": "consult.cancel", "args": { alias: id } })).expect(alias);
            assert_eq!(aliased, canonical, "{alias}");
        }
        assert_eq!(serde_json::to_value(&canonical).unwrap(), serde_json::json!({ "name": "consult.cancel", "args": { "consult_id": id } }));
        assert!(serde_json::from_value::<ConsultCancel>(serde_json::json!({ "consult_id": id, "id": id })).is_err(), "two names at once are refused");
        assert!(serde_json::from_value::<ConsultCancel>(serde_json::json!({ "id": id, "consult": id })).is_err(), "two names at once are refused");
        let by_thread: ConsultCancel = serde_json::from_value(serde_json::json!({ "thread": thread })).unwrap();
        assert_eq!((by_thread.consult_id, by_thread.thread.as_ref().map(ThreadId::as_str)), (None, Some(thread)));
        assert_eq!(serde_json::from_value::<ConsultCancel>(serde_json::json!({})).unwrap(), ConsultCancel::default());
        assert!(serde_json::from_value::<ConsultCancel>(serde_json::json!({ "thread": "not-a-thread" })).is_err());

        let spec = registry().into_iter().find(|spec| spec.name == "consult.cancel").expect("consult.cancel");
        assert_eq!(spec.caller, Caller::Anyone);
        assert!(command_core("consult.cancel").is_none(), "deferred: never in a tier's core list");
        let properties = spec.args["properties"].as_object().expect("properties");
        let mut names: Vec<&str> = properties.keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, ["consult_id", "thread"], "{}", spec.args);
        assert!(spec.args.get("required").is_none_or(|required| required.as_array().is_some_and(Vec::is_empty)), "{}", spec.args);

        let output = crate::Output::ConsultCancelled { cancelled: vec![id.to_owned()] };
        let said = serde_json::to_value(&output).unwrap();
        assert_eq!(said, serde_json::json!({ "kind": "consult_cancelled", "cancelled": [id] }));
        assert_eq!(serde_json::from_value::<crate::Output>(said).unwrap(), output);
    }

    /// `consult.pause` is its own command, never `consult.cancel` with a
    /// flag (an older hub reads a cancel's unknown fields as nothing and
    /// would cancel): it takes the id under the same three names, writes it
    /// back as `consult_id`, refuses two at once or none, and is deferred,
    /// never core, and no thread's tool (a thread pauses its own with
    /// `consult_model`'s `action: "pause"`).
    #[test]
    fn consult_pause_is_its_own_command_and_takes_its_id_under_three_names() {
        let id = "cst_0123456789abcdef";
        let canonical: Command = serde_json::from_value(serde_json::json!({ "name": "consult.pause", "args": { "consult_id": id } })).expect("consult_id");
        assert_eq!(canonical, Command::ConsultPause(ConsultPause { consult_id: id.to_owned(), turn: None }));
        for alias in ["id", "consult"] {
            let aliased: Command = serde_json::from_value(serde_json::json!({ "name": "consult.pause", "args": { alias: id } })).expect(alias);
            assert_eq!(aliased, canonical, "{alias}");
        }
        assert_eq!(serde_json::to_value(&canonical).unwrap(), serde_json::json!({ "name": "consult.pause", "args": { "consult_id": id } }), "no turn named: none said");
        // A turn named is kept and said back; `null` reads as none.
        let second: Command = serde_json::from_value(serde_json::json!({ "name": "consult.pause", "args": { "id": id, "turn": 2 } })).expect("a turn");
        assert_eq!(second, Command::ConsultPause(ConsultPause { consult_id: id.to_owned(), turn: Some(2) }));
        assert_eq!(serde_json::to_value(&second).unwrap(), serde_json::json!({ "name": "consult.pause", "args": { "consult_id": id, "turn": 2 } }));
        assert_eq!(serde_json::from_value::<ConsultPause>(serde_json::json!({ "consult_id": id, "turn": null })).unwrap().turn, None);
        assert!(serde_json::from_value::<ConsultPause>(serde_json::json!({ "consult_id": id, "turn": -1 })).is_err());
        assert!(serde_json::from_value::<ConsultPause>(serde_json::json!({ "consult_id": id, "id": id })).is_err(), "two names at once are refused");
        assert!(serde_json::from_value::<ConsultPause>(serde_json::json!({})).is_err(), "an id is wanted");
        assert!(!matches!(canonical, Command::ConsultCancel(_)), "never read as a cancel");

        let spec = registry().into_iter().find(|spec| spec.name == "consult.pause").expect("consult.pause");
        assert_eq!(spec.caller, Caller::Anyone);
        assert!(command_core("consult.pause").is_none(), "deferred: never in a tier's core list");
        assert!(!crate::offered_to_threads("consult.pause", spec.caller), "no thread's tool");
        let properties = spec.args["properties"].as_object().expect("properties");
        let mut names: Vec<&str> = properties.keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, ["consult_id", "turn"], "{}", spec.args);
        assert_eq!(spec.args["required"], serde_json::json!(["consult_id"]));

        let output = crate::Output::ConsultPaused { consult_id: id.to_owned() };
        let said = serde_json::to_value(&output).unwrap();
        assert_eq!(said, serde_json::json!({ "kind": "consult_paused", "consult_id": id }));
        assert_eq!(serde_json::from_value::<crate::Output>(said).unwrap(), output);
    }

    /// A fold from before channels said nothing of one: it reads as a plain
    /// fold, and a plain fold is written as it was. One from a channel keeps
    /// where it came from and its files.
    #[test]
    fn a_folded_steer_keeps_its_channel_and_files_and_reads_old_json() {
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap();
        let legacy = serde_json::json!({ "thread": thread, "text": "Use March", "by": { "kind": "hub" } });
        let read: SteerFolded = serde_json::from_value(legacy.clone()).expect("an old fold reads");
        assert_eq!(read, SteerFolded::plain(thread.clone(), "Use March".into(), Actor::Hub, Vec::new(), None));
        assert_eq!(serde_json::to_value(&read).unwrap(), legacy, "a plain fold is written as before");
        // One the transcript shows already says so; an older hub never does.
        assert!(!read.in_transcript);
        let shown = SteerFolded { in_transcript: true, ..read.clone() };
        let json = serde_json::to_value(&shown).unwrap();
        assert_eq!(json["in_transcript"], true);
        assert_eq!(serde_json::from_value::<SteerFolded>(json).unwrap(), shown);

        let file = crate::assistant::AttachmentMeta { pages: None, encrypted: false,
            id: "att_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap(),
            sha256: "9f3a".repeat(16),
            size: 3,
            mime: "image/png".into(),
            declared_mime: None,
            name: "photo.png".into(),
            class: crate::assistant::AttachmentClass::Image,
            dims: Some((4, 4)),
            runs_at: None,
            path: "/p/photo.png".into(),
            derivatives: Vec::new(),
        };
        let channel = SteerFolded {
            via: Some("custom_chat".into()),
            via_id: Some("m-9".into()),
            via_from: Some(ChannelAddress { kind: "user_id".into(), address: "ana".into() }),
            via_group: Some("g-1".into()),
            via_event: crate::assistant::InboundEvent::Reaction,
            attachments: vec![file],
            ..SteerFolded::plain(thread, String::new(), Actor::Outside { name: "Ana".into() }, Vec::new(), Some("q-1".into()))
        };
        let json = serde_json::to_value(&channel).unwrap();
        assert_eq!(json["via"], "custom_chat");
        assert_eq!(json["via_event"], "reaction");
        let back: SteerFolded = serde_json::from_value(json).unwrap();
        assert_eq!(back, channel);
        // A message is the default, and is left out.
        let message = SteerFolded { via_event: crate::assistant::InboundEvent::Message, ..channel };
        assert!(serde_json::to_value(&message).unwrap().get("via_event").is_none());
        let command: Command = serde_json::from_value(serde_json::json!({ "name": "hub.steer_folded", "args": message })).expect("the command reads");
        assert!(matches!(command, Command::HubSteerFolded(folded) if folded.attachments.len() == 1 && folded.via.as_deref() == Some("custom_chat")));
    }

    #[test]
    fn an_accounts_pasted_key_is_read_but_never_written_shown_or_offered() {
        let args = serde_json::json!({ "name": "Lab", "kind": "key", "format": "openai", "address": "http://127.0.0.1:9", "key": "sk-secret-123" });
        let command: Command = serde_json::from_value(serde_json::json!({ "name": "account.add", "args": args })).expect("it reads");
        let Command::AccountAdd(add) = &command else { panic!("{command:?}") };
        assert_eq!(add.key.as_ref().map(|k| k.0.as_str()), Some("sk-secret-123"));
        assert!(!serde_json::to_string(&command).unwrap().contains("sk-secret-123"), "not written");
        assert!(!format!("{command:?}").contains("sk-secret-123"), "not shown");
        let schema = schema_of::<AccountAdd>();
        assert!(schema.pointer("/properties/name").is_some() && schema.pointer("/properties/key").is_none(), "not offered to a tool: {schema}");
    }

    #[test]
    fn pasted_channel_git_and_sandbox_secrets_are_read_but_never_written_shown_or_offered() {
        let cases = [
            ("channel.add", serde_json::json!({ "name": "line", "plugin": "p", "secrets": [{ "name": "api_key", "value": "chan-secret-1" }] }), "chan-secret-1"),
            ("channel.update", serde_json::json!({ "channel": "line", "secrets": [{ "name": "api_key", "secret_ref": "kept", "value": "chan-secret-2" }] }), "chan-secret-2"),
            ("git_account.add", serde_json::json!({ "forge": "github", "login": "ana", "sign_in": { "kind": "app", "secret_ref": "" }, "token": "ghp-secret-3" }), "ghp-secret-3"),
            ("git_account.update", serde_json::json!({ "git_account": "gac_01ARZ3NDEKTSV4RRFFQ69G5FAV", "token": "ghp-secret-4" }), "ghp-secret-4"),
            ("sandbox_provider.add", serde_json::json!({ "kind": "integrated", "plugin": "boat.dev", "key": "boat-secret-5" }), "boat-secret-5"),
            ("sandbox_provider.update", serde_json::json!({ "provider": "sbx_01ARZ3NDEKTSV4RRFFQ69G5FAV", "key": "boat-secret-6" }), "boat-secret-6"),
            ("plugin.attach", serde_json::json!({ "kind": "sandbox", "path": "/opt/p", "key": "plug-secret-7" }), "plug-secret-7"),
            ("channel.check", serde_json::json!({ "plugin": "p", "channel": "line", "secrets": [{ "name": "api_key", "value": "chan-secret-8" }] }), "chan-secret-8"),
        ];
        for (name, args, secret) in cases {
            let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name} reads: {err}"));
            let read = match &command {
                Command::ChannelAdd(a) => a.secrets[0].value.clone(),
                Command::ChannelUpdate(a) => a.secrets.as_ref().unwrap()[0].value.clone(),
                Command::GitAccountAdd(a) => a.token.clone(),
                Command::GitAccountUpdate(a) => a.token.clone(),
                Command::SandboxProviderAdd(a) => a.key.clone(),
                Command::SandboxProviderUpdate(a) => a.key.clone(),
                Command::PluginAttach(a) => a.key.clone(),
                Command::ChannelCheck(a) => a.secrets[0].value.clone(),
                other => panic!("{other:?}"),
            };
            assert_eq!(read.map(|k| k.0.clone()), Some(secret.to_owned()), "{name} reads its secret");
            assert!(!serde_json::to_string(&command).unwrap().contains(secret), "{name}: not written");
            assert!(!format!("{command:?}").contains(secret), "{name}: not shown");
        }
        let channel = schema_of::<ChannelAdd>().to_string();
        assert!(channel.contains("secret_ref") && !channel.contains("\"value\""), "not offered to a tool: {channel}");
        let update = schema_of::<ChannelUpdate>().to_string();
        assert!(update.contains("secret_ref") && !update.contains("\"value\""), "not offered to a tool: {update}");
        // A place is refused, so none is offered; emptying one is.
        for schema in [schema_of::<ChannelAdd>(), schema_of::<ChannelUpdate>()] {
            assert!(schema.pointer("/properties/place").is_none(), "not offered to a tool: {schema}");
        }
        assert!(schema_of::<ChannelUpdate>().pointer("/properties/clear_place").is_some(), "{update}");
        let check = schema_of::<ChannelCheck>().to_string();
        assert!(check.contains("secret_ref") && !check.contains("\"value\""), "not offered to a tool: {check}");
        for schema in [schema_of::<GitAccountAdd>(), schema_of::<GitAccountUpdate>()] {
            assert!(schema.pointer("/properties/token").is_none(), "not offered to a tool: {schema}");
        }
        let sandbox = schema_of::<SandboxProviderAdd>();
        assert!(sandbox.pointer("/properties/plugin").is_some() && sandbox.pointer("/properties/key").is_none(), "not offered to a tool: {sandbox}");
        for schema in [schema_of::<SandboxProviderUpdate>(), schema_of::<PluginAttach>()] {
            assert!(schema.pointer("/properties/key").is_none(), "not offered to a tool: {schema}");
        }
    }

    /// A provider's Linux ceilings are offered to a tool, each saying what
    /// clears it; its key, GPUs and macOS are the member's, from Settings.
    #[test]
    fn a_sandbox_providers_linux_ceilings_are_offered_and_its_gpus_macos_and_key_are_not() {
        let schema = schema_of::<SandboxProviderUpdate>();
        for (field, clears) in [("max_size", "\"\": default"), ("max_vcpu", "0: default"), ("max_ram_gb", "0: default")] {
            let said = schema.pointer(&format!("/properties/{field}/description")).and_then(serde_json::Value::as_str).unwrap_or_else(|| panic!("{field} is not offered: {schema}"));
            assert!(said.contains(clears), "{field}: {said}");
        }
        for field in ["key", "allow_gpu", "max_gpu", "allow_macos", "allow_windows"] {
            assert!(schema.pointer(&format!("/properties/{field}")).is_none(), "{field} is offered to a tool: {schema}");
        }
        let update = |args: serde_json::Value| -> SandboxProviderUpdate {
            let mut args = args;
            args["provider"] = serde_json::json!("sbx_01ARZ3NDEKTSV4RRFFQ69G5FAV");
            serde_json::from_value(args).unwrap()
        };
        for sizing in [serde_json::json!({ "max_size": "" }), serde_json::json!({ "max_vcpu": 0 }), serde_json::json!({ "max_ram_gb": 32 })] {
            assert!(update(sizing.clone()).sets_linux_sizing(), "{sizing}");
        }
        for other in [serde_json::json!({}), serde_json::json!({ "use_for_heavy_jobs": true, "max_jobs": 4 }), serde_json::json!({ "allow_gpu": true, "max_gpu": "L4", "allow_macos": true, "allow_windows": true })] {
            assert!(!update(other.clone()).sets_linux_sizing(), "{other}");
        }
    }

    #[test]
    fn a_role_sent_with_both_text_and_when_to_use_reads_as_one() {
        let read = |args: serde_json::Value| -> Command {
            let mut args = args;
            fold_role_text("role.create", &mut args);
            serde_json::from_value(serde_json::json!({ "name": "role.create", "args": args })).expect("it reads")
        };
        let base = serde_json::json!({ "scope": { "kind": "workspace" }, "name": "Review" });
        let with = |extra: serde_json::Value| {
            let mut args = base.clone();
            args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            args
        };
        let text_of = |command: Command| match command {
            Command::RoleCreate(role) => role.text,
            other => panic!("{other:?}"),
        };
        assert_eq!(text_of(read(with(serde_json::json!({ "text": "For reviews", "when_to_use": "Older words" })))), "For reviews");
        assert_eq!(text_of(read(with(serde_json::json!({ "text": "", "when_to_use": "When a diff needs eyes" })))), "When a diff needs eyes");
        assert_eq!(text_of(read(with(serde_json::json!({ "when_to_use": "Alone" })))), "Alone");
        assert_eq!(text_of(read(with(serde_json::json!({ "text": "Only text" })))), "Only text");
        // Unfolded, both at once is the duplicate serde refuses.
        assert!(serde_json::from_value::<Command>(serde_json::json!({ "name": "role.create", "args": with(serde_json::json!({ "text": "a", "when_to_use": "b" })) })).is_err());
    }
    use std::collections::BTreeMap;

    fn harness(name: &str, state: HarnessStatus, default: Option<&str>, rev: u64) -> Harness {
        Harness {
            name: name.into(),
            state,
            icon: None,
            version: "1".into(),
            from: String::new(),
            settings: default
                .map(|model| BTreeMap::from([("models.default".to_owned(), model.to_owned())]))
                .unwrap_or_default(),
            retire_failed: None,
            rev: Revision(rev),
            created_rev: Revision(rev),
        }
    }

    fn model(name: &str, harnesses: &[&str], up: bool, rev: u64) -> Model {
        Model {
            input: None,
            efforts_by: None,
            speeds_by: None,
            from_pill_router: false,
            member_off: false,
            off_since: None,
            from_harness: None,
            listed_by: Vec::new(),
            context_window: None,
            max_output_tokens: None,
            name: name.into(),
            names: ModelNames {
                harnesses: harnesses
                    .iter()
                    .map(|h| HarnessName {
                        harness: (*h).into(),
                        name: name.into(),
                    })
                    .collect(),
                ..ModelNames::default()
            },
            efforts: Vec::new(),
            accounts: Vec::new(),
            state: if up {
                ModelState::Up
            } else {
                ModelState::Down { since: 1 }
            },
            rev: Revision(rev),
            created_rev: Revision(rev),
            speeds: Vec::new(),
        }
    }

    /// The default for what is made with none: the member's; else the
    /// default the earliest added harness names (not one only available,
    /// not an empty one); else the earliest model up, in its harness only
    /// where it has one.
    #[test]
    fn the_workspace_default_model_is_the_members_then_a_harnesss_then_one_up() {
        let pick = |w: Option<&Workspace>, h: &[Harness], m: &[Model]| {
            RoleModel::workspace_default(w, h, m).map(|r| (r.model, r.harness))
        };
        let some = |m: &str, h: Option<&str>| Some((m.to_owned(), h.map(str::to_owned)));
        let harnesses = [
            harness(
                "shipped",
                HarnessStatus::Available,
                Some("shipped-model"),
                1,
            ),
            harness("blank", HarnessStatus::Added, Some("  "), 2),
            harness("later", HarnessStatus::Added, Some("later-model"), 4),
            harness("first", HarnessStatus::Added, Some("first-model"), 3),
        ];
        assert_eq!(
            pick(None, &harnesses, &[]),
            some("first-model", Some("first"))
        );
        let models = [
            model("down", &["one"], false, 1),
            model("two-ways", &["one", "two"], true, 3),
            model("single", &["one"], true, 2),
        ];
        assert_eq!(
            pick(None, &harnesses[..2], &models),
            some("single", Some("one"))
        );
        assert_eq!(pick(None, &[], &models[1..2]), some("two-ways", None));
        assert_eq!(pick(None, &[], &models[..1]), None);
        let mut workspace: Workspace = serde_json::from_value(serde_json::json!({
            "name": "A workspace", "rev": 1, "created_rev": 1
        }))
        .unwrap_or_else(|_| panic!("a workspace from its fields"));
        workspace.default_model = Some(DefaultModel {
            model: "chosen".into(),
            harness: Some("first".into()),
            effort: Some("high".into()),
            speed: None,
        });
        assert_eq!(
            pick(Some(&workspace), &harnesses, &models),
            some("chosen", Some("first"))
        );
        // The Assistant's: its own, else the default model, else the hub's.
        let assistant = |w: Option<&Workspace>| RoleModel::assistant_default(w, &harnesses, &models).map(|r| (r.model, r.harness, r.effort));
        assert_eq!(assistant(Some(&workspace)), Some(("chosen".into(), Some("first".into()), Some("high".into()))));
        assert_eq!(assistant(None), Some(("first-model".into(), Some("first".into()), None)));
        workspace.assistant_model = Some(DefaultModel { model: "helper".into(), harness: None, effort: Some("low".into()), speed: None });
        assert_eq!(assistant(Some(&workspace)), Some(("helper".into(), None, Some("low".into()))));
        assert_eq!(pick(Some(&workspace), &harnesses, &models), some("chosen", Some("first")));
        // An old row, without it, inherits.
        let old: Workspace = serde_json::from_value(serde_json::json!({ "name": "A workspace", "rev": 1, "created_rev": 1 })).unwrap();
        assert!(old.assistant_model.is_none());
    }

    /// The hub's own pick is a chat model: one that only makes pictures,
    /// embeddings or speech is passed over however early it came up (an
    /// Antigravity grant broker's `gemini-3.1-flash-image` first among its
    /// models, by name), for the next chat model up; with none, none.
    #[test]
    fn the_workspace_default_passes_over_models_that_do_not_chat() {
        let pick = |m: &[Model]| RoleModel::workspace_default(None, &[], m).map(|r| (r.model, r.harness));
        let models = [
            model("gemini-3.1-flash-image", &[], true, 1),
            model("text-embedding-3-large", &["one"], true, 2),
            model("whisper-1", &["one"], true, 3),
            model("gemini-3.1-pro", &[], true, 4),
            model("gemini-4-neon", &[], true, 5),
        ];
        assert_eq!(pick(&models), Some(("gemini-3.1-pro".into(), None)));
        assert_eq!(pick(&models[..3]), None, "only models that do not chat: none");
        // The Assistant's falls back on the same pick.
        assert_eq!(
            RoleModel::assistant_default(None, &[], &models).map(|r| r.model),
            Some("gemini-3.1-pro".into())
        );
    }

    /// Of what runs: the member's choice where it runs, else none (never
    /// another model in its place); the hub's own pick passes over a
    /// harness's default or a model up that does not run, for the next
    /// that does.
    #[test]
    fn the_workspace_default_with_runs_keeps_the_members_choice_or_none_and_picks_what_runs() {
        let harnesses = [
            harness("first", HarnessStatus::Added, Some("first-model"), 1),
            harness("second", HarnessStatus::Added, Some("second-model"), 2),
        ];
        let models = [
            model("broker-only", &[], true, 1),
            model("single", &["one"], true, 2),
            model("two-ways", &["one", "two"], true, 3),
        ];
        let pick = |w: Option<&Workspace>, h: &[Harness], runs: &dyn Fn(&str, Option<&str>) -> bool| {
            RoleModel::workspace_default_with(w, h, &models, &[], |m, h| runs(m, h)).map(|r| (r.model, r.harness))
        };
        let some = |m: &str, h: Option<&str>| Some((m.to_owned(), h.map(str::to_owned)));
        // Everything runs: as `workspace_default`.
        assert_eq!(pick(None, &harnesses, &|_, _| true), some("first-model", Some("first")));
        // The first harness's default does not run: the next harness's.
        assert_eq!(
            pick(None, &harnesses, &|m, h| !(m == "first-model" && h == Some("first"))),
            some("second-model", Some("second"))
        );
        // No harness's default runs: the first model up that does, in its
        // only harness; a model up that does not run is passed over.
        let not_defaults = |m: &str, _: Option<&str>| !m.ends_with("-model");
        assert_eq!(pick(None, &harnesses, &|m, h| not_defaults(m, h) && m != "broker-only"), some("single", Some("one")));
        assert_eq!(pick(None, &[], &|m, h| m == "two-ways" && h.is_none()), some("two-ways", None));
        assert_eq!(pick(None, &harnesses, &|_, _| false), None);
        // The member's choice: kept where it runs, else none.
        let mut workspace: Workspace = serde_json::from_value(serde_json::json!({
            "name": "A workspace", "rev": 1, "created_rev": 1
        }))
        .unwrap_or_else(|_| panic!("a workspace from its fields"));
        workspace.default_model = Some(DefaultModel {
            model: "chosen".into(),
            harness: Some("gone".into()),
            effort: Some("high".into()),
            speed: None,
        });
        let mut asked = Vec::new();
        let chosen = RoleModel::workspace_default_with(Some(&workspace), &harnesses, &models, &[], |m, h| {
            asked.push((m.to_owned(), h.map(str::to_owned)));
            true
        });
        assert_eq!(chosen.map(|r| (r.model, r.harness, r.effort)), Some(("chosen".into(), Some("gone".into()), Some("high".into()))));
        assert_eq!(asked, vec![("chosen".to_owned(), Some("gone".to_owned()))], "asked of the member's choice, as it is");
        assert_eq!(pick(Some(&workspace), &harnesses, &|m, _| m != "chosen"), None, "never another in its place");
        // The Assistant's: its own where it runs, else none, never the
        // default model nor the hub's pick in its place.
        let assistant = |w: &Workspace, runs: &dyn Fn(&str, Option<&str>) -> bool| {
            RoleModel::assistant_default_with(Some(w), &harnesses, &models, &[], |m, h| runs(m, h)).map(|r| r.model)
        };
        assert_eq!(assistant(&workspace, &|_, _| true), Some("chosen".into()));
        assert_eq!(assistant(&workspace, &|m, _| m != "chosen"), None);
        workspace.assistant_model = Some(DefaultModel { model: "helper".into(), harness: None, effort: None, speed: None });
        assert_eq!(assistant(&workspace, &|_, _| true), Some("helper".into()));
        assert_eq!(assistant(&workspace, &|m, _| m != "helper"), None);
        // With no choice of the member's, the hub's pick of what runs.
        workspace.assistant_model = None;
        workspace.default_model = None;
        assert_eq!(assistant(&workspace, &|m, h| m == "single" && h == Some("one")), Some("single".into()));
    }

    /// With no choice of the member's, the model last used goes before the
    /// hub's own pick: the newest that runs, with its harness and effort and
    /// never its speed; one that no longer runs, or that does not chat, is
    /// passed over. A choice of the member's, run or not, always goes first.
    #[test]
    fn the_model_last_used_goes_before_the_hubs_pick_and_after_the_members_choice() {
        let harnesses = [harness("first", HarnessStatus::Added, Some("first-model"), 1)];
        let used = |model: &str, effort: Option<&str>| RoleModel { model: model.into(), harness: Some("one".into()), effort: effort.map(str::to_owned), speed: Some("fast".into()), source: None };
        let last = [used("newest", Some("high")), used("older", None)];
        let pick = |w: Option<&Workspace>, last: &[RoleModel], runs: &dyn Fn(&str) -> bool| RoleModel::workspace_default_with(w, &harnesses, &[], last, |m, _| runs(m));
        assert_eq!(pick(None, &last, &|_| true), Some(RoleModel { speed: None, ..used("newest", Some("high")) }));
        assert_eq!(pick(None, &last, &|m| m != "newest").map(|r| r.model).as_deref(), Some("older"));
        assert_eq!(pick(None, &last, &|m| m == "first-model").map(|r| r.model).as_deref(), Some("first-model"), "none of them runs: the hub's pick");
        assert_eq!(pick(None, &[], &|_| true).map(|r| r.model).as_deref(), Some("first-model"), "none used yet");
        assert_eq!(pick(None, &[used("gpt-image-2", None)], &|_| true).map(|r| r.model).as_deref(), Some("first-model"), "a model that only makes pictures is no default");
        let mut workspace: Workspace = serde_json::from_value(serde_json::json!({ "name": "A workspace", "rev": 1, "created_rev": 1 })).unwrap_or_else(|_| panic!("a workspace from its fields"));
        workspace.default_model = Some(DefaultModel { model: "chosen".into(), harness: None, effort: None, speed: None });
        assert_eq!(pick(Some(&workspace), &last, &|_| true).map(|r| r.model).as_deref(), Some("chosen"));
        assert_eq!(pick(Some(&workspace), &last, &|m| m != "chosen"), None, "never the last used in its place");
        // The Assistant's own choice, then the default's, then the last used.
        let assistant = |w: &Workspace| RoleModel::assistant_default_with(Some(w), &harnesses, &[], &last, |_, _| true).map(|r| r.model);
        assert_eq!(assistant(&workspace).as_deref(), Some("chosen"));
        workspace.default_model = None;
        assert_eq!(assistant(&workspace).as_deref(), Some("newest"));
        workspace.assistant_model = Some(DefaultModel { model: "helper".into(), harness: None, effort: None, speed: None });
        assert_eq!(assistant(&workspace).as_deref(), Some("helper"));
    }

    /// The command list of `docs/record.md`, by group, as written there.
    fn record_md() -> Vec<(&'static str, Vec<&'static str>)> {
        vec![
            (
                "project",
                vec![
                    "create",
                    // `project.propose` added (Interactive Asks, slice 1).
                    "propose",
                    "rename",
                    "set_icon",
                    "set_description",
                    "rank",
                    "set_places",
                    "set_discussion_target",
                    "set_rule",
                    "set_sent",
                    "set_folder_access",
                    "set_gates",
                    "set_stuck_if_silent",
                    "set_hive_heartbeat",
                    "set_repos",
                    "set_compartment",
                    "set_memory",
                    "set_memory_filters",
                    "pause",
                    "resume",
                    "stop",
                    "start",
                    "archive",
                    "set_target",
                    "set_vm_network",
                    "set_check_in_ledger",
                    "set_check_in_policy",
                    "set_notifications",
                ],
            ),
            ("card", vec!["set_public_links"]),
            ("picture", vec!["upload"]),
            ("attachment", vec!["upload"]),
            (
                "outcome",
                vec![
                    "propose",
                    "create",
                    "rename",
                    "rank",
                    "reorder",
                    "hand_over",
                    "move",
                    "park",
                    "resume",
                    "state",
                    "close",
                ],
            ),
            (
                "item",
                vec![
                    "file", "claim", "renew", "release", "hold", "wait", "stuck", "update", "rank", "park", "resume",
                    "close", "reopen", "drop", "move", "set_scope", "batch", "decide_overlap",
                ],
            ),
            (
                "playbook",
                vec!["create", "update", "remove", "copy", "file"],
            ),
            ("hold", vec!["set", "release"]),
            ("wait", vec!["add", "remove"]),
            ("thing", vec!["upsert", "link", "unlink", "report"]),
            (
                "ask",
                vec![
                    "raise",
                    "answer",
                    "answer_many",
                    "take_back",
                    "update",
                    "combine",
                    "edit",
                    "split",
                    "escalate",
                    "withdraw",
                ],
            ),
            ("notice", vec!["post", "dismiss", "withdraw"]),
            ("rule", vec!["add", "edit", "remove", "mark", "used"]),
            ("role", vec!["create", "update", "remove"]),
            ("model", vec!["add", "update", "remove"]),
            (
                "account",
                vec![
                    "add",
                    "sign_in",
                    "finish_sign_in",
                    "turn_off",
                    "turn_on",
                    "spend_reset",
                    "spend_when_best",
                    "warm_up",
                    "remove",
                    "update",
                    "cancel_sign_in",
                    "discover_models",
                    "set_model",
                    "remove_model",
                ],
            ),
            ("api_provider", vec!["add", "update", "set_model", "remove_model", "test", "remove"]),
            ("pill_router", vec!["connect", "update", "sync", "set_model", "disconnect"]),
            (
                "harness",
                vec!["add", "set", "set_icon", "set_version", "remove", "set_auth", "set_sources", "set_model", "set_models", "sign_in", "update"],
            ),
            (
                "thread",
                vec![
                    "create",
                    "send",
                    "send_attached",
                    "steer",
                    "interrupt",
                    "respond",
                    "ask_peer",
                    "answer_peer",
                    "rename",
                    "link",
                    "move",
                    "handoff",
                    "compact",
                    "rotate",
                    "restore",
                    "pin_place",
                    "allow_paths",
                    "pin",
                    "set_auto_settle",
                    "set_prompt_cache_ttl",
                    "reorder",
                    "snooze",
                    "wait_helpers",
                    "fork",
                    "rewind",
                    "edit",
                    "queued_edit",
                    "queued_move",
                    "queued_cancel",
                    "queued_clear",
                    "archive",
                    "unarchive",
                    "remove",
                    "seen",
                    "integration_choose",
                    "register",
                    "set_target",
                    "set_vm_network",
                    "cua_stop",
                ],
            ),
            ("threads", vec!["settle_idle"]),
            ("discussion", vec!["create"]),
            ("wake", vec!["set", "cancel"]),
            (
                "routine",
                vec![
                    "propose",
                    "create",
                    "update",
                    "turn_on",
                    "turn_off",
                    "test",
                    "run_now",
                    "reset_position",
                    "remove",
                ],
            ),
            // `settings.propose` added (Interactive Asks, slice 1).
            ("settings", vec!["propose"]),
            (
                "connection",
                vec!["make", "update", "test", "sign_in", "remove"],
            ),
            ("git_account", vec!["add", "update", "remove"]),
            ("pr", vec!["link", "unlink"]),
            ("source", vec!["add", "remove", "rescan"]),
            (
                "resource",
                vec!["add", "update", "remove", "take", "give_back"],
            ),
            ("place", vec!["add", "update", "remove"]),
            ("provider", vec!["install", "add", "remove"]),
            ("queue", vec!["run_next", "move", "cancel"]),
            ("job", vec!["start", "stop"]),
            ("consult", vec!["cancel", "pause"]),
            ("page", vec!["create", "add_version", "sign_off"]),
            ("note", vec!["add", "address"]),
            (
                "board",
                vec![
                    "create_channel",
                    "channel_update",
                    "post",
                    "reply",
                    "post_many",
                    "edit",
                    "delete",
                    "label",
                    "react",
                    "task_create",
                    "task_plan",
                    "task_claim",
                    "task_renew",
                    "task_complete",
                    "task_fail",
                    "task_block",
                    "task_release",
                    "task_unblock",
                    "task_cancel",
                    "task_reopen",
                    "task_move",
                    "task_assign",
                    "schedule",
                    "schedule_cancel",
                    "watch",
                    "unwatch",
                    "mark_read",
                    "channel_pref",
                    "grant_set",
                    "schema_register",
                ],
            ),
            (
                "wiki",
                vec![
                    "write",
                    "flag_stale",
                    "verify",
                    "pin",
                    "archive",
                    "unarchive",
                    "review_start",
                    "review_schedule_set",
                    "check_watch_paths",
                    "clear_review",
                    "move",
                    "asset_upload",
                    "split",
                ],
            ),
            ("outward", vec!["record"]),
            ("decision", vec!["record", "retract"]),
            ("snippet", vec!["save", "remove"]),
            ("composer_draft", vec!["put", "clear", "transfer"]),
            (
                "sidebar_page",
                vec!["upsert", "update_meta", "archive", "unarchive", "delete", "revert", "ready_ack", "report_error", "store_set", "dataset_put", "badge_set", "customize", "action_approve", "allow_paths", "auth_disconnect"],
            ),
            ("deliverable", vec!["register", "commit_revision", "resolve_proposal", "note_add", "note_update", "note_send_batch", "note_discard", "archive", "promote", "pin", "answer_review"]),
            (
                "channel",
                vec!["add", "update", "check", "remove", "style_set", "send", "edit", "unsend", "pair_start", "pair_finish", "pair_cancel", "in_app_send", "in_app_react", "react", "location_request", "rule_set"],
            ),
            ("contact", vec!["add", "update", "remove"]),
            ("contact_channel", vec!["style_set", "voice_set", "cards_set"]),
            ("plugin", vec!["install", "attach", "update", "remove"]),
            ("compartment", vec!["create", "update", "remove"]),
            ("reach", vec!["set"]),
            (
                "workspace",
                vec![
                    "rename",
                    "name_assistant",
                    "set_assistant_picture",
                    "set_read_aloud",
                    "set_timezone",
                    "set_rules_budget",
                    "set_asks_first",
                    "set_decision_model",
                    "set_drafts_window",
                    "set_auto_settle",
                    "set_idle_compact",
                    "set_session_rotation",
                    "move_hub",
                    "set_hub_node",
                    "set_default_model",
                    "set_assistant_model",
                    "pause_hub",
                    "resume_hub",
                    "turn_off_hub",
                    "set_connection",
                    "set_release_channel",
                    "set_auto_update",
                    "set_folder_access",
                    "set_target",
                ],
            ),
            ("fleet", vec!["update_start", "update_pause", "update_resume", "update_cancel", "desktop_restart", "desktop_update", "desktop_cancel_restart"]),
            ("usage", vec!["set_settings"]),
            ("member", vec!["rename", "seen", "whats_new_seen", "mark_in_app_read", "set_ui_prefs", "set_notification_prefs"]),
            ("device", vec!["pair", "rename", "set_node", "revoke", "pair_link", "approve_pairing", "deny_pairing", "set_push_meta"]),
            // The vault (VC-1): typed secrets, card grants, safe use and
            // one-use secret forms.
            ("secret", vec!["save", "delete", "set_policy", "store", "restore_version", "set_owner", "intake_link", "totp_code", "card_fill", "login_fill"]),
            // Password manager sync (VS-1): the owner's sources.
            ("vault", vec!["source_probe", "source_add", "source_update", "source_delete", "source_sync", "conflict_resolve", "lock_status", "password_enable", "password_change", "password_disable", "password_set_options", "settings_unlock", "settings_lock", "unlock_for_ask", "replace_secret_for_ask"]),
            ("notifications", vec!["test"]),
            (
                "node",
                vec![
                    "pair",
                    "rename",
                    "revoke",
                    "set_skills",
                    "set_mcp_servers",
                    "pause",
                    "resume",
                    "turn_off",
                    "enable_on_hub",
                    "disable_on_hub",
                    "vm_configure",
                    "vm_stop",
                    "cua_configure",
                    "remote_commands_configure",
                    "set_folder_access",
                    "cua_restart",
                    "cua_release_lease",
                    "cua_refresh",
                    "cua_permission_open",
                    "cua_permission_request",
                    "retention_configure",
                    "storage_refresh",
                    "gc_run",
                    "spotlight_configure",
                    "spotlight_refresh",
                    "join_token",
                    "detach_agent_managed",
                ],
            ),
            ("agent_node", vec!["attach", "detach"]),
            ("skill", vec!["create", "update", "put_files", "set_access", "delete"]),
            ("mcp_server", vec!["add", "update", "set_access", "remove", "test"]),
            (
                "integration",
                vec!["connect", "update", "disconnect", "profile_add", "profile_update", "profile_remove", "set_access", "revoke_once", "install", "profile_secret_set", "profile_secret_clear", "plugin_add", "plugin_approve", "plugin_remove", "resolve_access_request", "session_stop"],
            ),
            ("token", vec!["revoke"]),
            ("sandbox_provider", vec!["add", "update", "reorder", "remove"]),
            ("sandbox", vec!["stop", "wake"]),
            ("assistant.contact", vec!["approve", "set_tier", "update", "block", "add_owner_line", "remove_owner_line", "preapprove", "update_preapproval", "revoke_preapproval"]),
            ("assistant.request", vec!["reply_once", "dismiss_match", "reveal"]),
            ("assistant.policy", vec!["set_unknown"]),
            ("assistant.line", vec!["update"]),
            ("assistant.routine", vec!["upsert", "toggle"]),
            ("assistant.a2a", vec!["send", "reply"]),
            ("assistant.subscription", vec!["upsert", "remove"]),
            ("assistant.audit", vec!["undo"]),
            ("assistant.note", vec!["write", "resolve"]),
            (
                "dictation",
                vec![
                    "set_transcription",
                    "set_cleanup",
                    "vocab_add",
                    "vocab_remove",
                    "vocab_import_csv",
                    "local_model_download",
                    "local_model_remove",
                ],
            ),
            ("tts", vec!["set_config", "local_model_download", "local_model_remove"]),
        ]
    }

    #[test]
    fn the_list_holds_every_command_in_the_record_and_no_other() {
        let mut wanted: Vec<String> = Vec::new();
        for (group, verbs) in record_md() {
            for verb in verbs {
                wanted.push(format!("{group}.{verb}"));
            }
        }
        // R4B: 11 API provider / catalog verbs; R4C: `sandbox_provider.update` and `plugin.attach`.
        // Wave E: five routing and pool verbs gone, `harness.set_auth` added.
        // `source.rescan` added; networking: `project.set_vm_network` and `thread.set_vm_network`.
        // `workspace.set_asks_first` added (System, Approvals).
        // `project.set_hive_heartbeat` added (Project, Hive check-in).
        // `channel.react` added (Wave C1, reactions on a channel).
        // `channel.edit`, `channel.unsend`, `channel.pair_start` and
        // `channel.pair_finish` added (Wave P4a, channels).
        // `channel.pair_cancel` added (P4b follow-up, pairing cancelled).
        // `attachment.upload` added (Wave 2, inline chips).
        // `member.whats_new_seen` added (Redpill track, What's New).
        // `ask.update` added (Asks v2, slice 3b).
        // Five `pill_router.*` verbs added (pill-router, Slice 1).
        // `wiki.move` added (Spec Wiki S1, subwikis).
        // `sandbox_provider.reorder` added (Wave A, provider failover).
        // `wiki.asset_upload` added (Spec Wiki S2, wiki assets).
        // `sandbox.wake` added (Wave S4, thread sandboxes woken from Settings).
        // `channel.check` added (Channels wizard, pasted keys tried unkept).
        // `node.cua_configure`, `node.cua_restart`, `node.cua_release_lease`
        // and `thread.cua_stop` added (first-party computer use).
        // `board.task_move` (+1, MCP Surface Phase 3), `node.cua_refresh` /
        // `node.cua_permission_open` / `node.cua_permission_request` (+3, CUA Slice 3),
        // `notice.dismiss` (+1, Agent-Mediated Channel Asks, Slice 2), and
        // `workspace.set_auto_settle` (+1, Auto-settle).
        // `outward.record` (+1, Assistant Cross-Project Context Slice 2).
        // `ask.escalate` added (B52 follow-up, Hive passes an ask on to the member).
        // `project.set_check_in_ledger` (+1, Hive Check-In v2 Slice 2).
        // `item.set_scope`, `item.batch` and `project.set_check_in_policy`
        // (+3, Hive Check-In v2 Slice 3).
        // `skill.*` (+5) and `mcp_server.*` (+5) added (hub skills and MCP
        // servers, Slice 1).
        // `thread.wait_helpers` (+1, helper wake as each ends / indefinite wait).
        // `member.set_ui_prefs` (+1, Search & Sidebar prefs).
        // `channel.location_request` (+1, Sendblue live location).
        // Ten `sidebar_page.*` verbs (+10, Sidebar Pages S1).
        // `integration.*` (+9, Integrations Wave A2: profiles, access,
        // Allow once and access requests).
        // `deliverable.*` (+10, Deliverable Layer DL-1C); `sidebar_page.action_approve` (+1, Sidebar Pages S2).
        // `consult.cancel` (+1, a direct cancel of an in-flight consult).
        // `consult.pause` (+1, Phase 2.5: a client's Pause of a running consult).
        // `member.set_notification_prefs`, `project.set_notifications`,
        // `device.set_push_meta` and `notifications.test` (+4, Mobile M3
        // notifications).
        // `decision.record` and `decision.retract` (+2, Wave HM-5).
        // `project.set_description` (+1, HM-10 cross-project awareness).
        // `notice.withdraw` (+1, Proactive Stale-Notice Withdrawal).
        // `thread.rotate` and `workspace.set_session_rotation` (+2, channel
        // session rotation).
        // `integration.set_routing` (+1, First-Class Stripe Link UX), then
        // gone (-1): built-in routing removed (ask_01MAEVZ66A72XBWT3GDZJCTFD4).
        // `integration.install`, `.profile_secret_set`, `.profile_secret_clear`
        // and `.plugin_add`, `.plugin_approve`, `.plugin_remove` (+6, MCP tool
        // parity Wave 1: a thread's ask for the owner's setup steps).
        // `node.detach_agent_managed`, `agent_node.attach` and
        // `agent_node.detach` (+3, Wave AMN-2 Agent-Managed nodes).
        // `harness.sign_in`, `harness.update` and
        // `sidebar_page.auth_disconnect` (+3, TP-2 MCP tool parity).
        // `card.set_public_links` (+1, pill.link cards PC-2: blanket
        // approval for public card shares).
        // `thread.fork` (+1, Wave J: a thread forked from a message, a
        // reply or whole); `project.propose` and `settings.propose` (+2,
        // Interactive Asks slice 1).
        // `harness.set_model` and `harness.set_models` (+2, per-harness model toggles).
        // `channel.in_app_send` and `channel.in_app_react` (+2, In-app chat).
        // `integration.session_stop` (+1, NI-P4: the member's Stop on a
        // metered session's chip).
        // `item.resume` (+1, a parked item brought back early).
        // `node.remote_commands_configure` (+1, RC-1 remote commands).
        // `workspace.set_auto_update` (+1, fleet auto-update).
        // `secret.save`, `.delete`, `.set_policy`, `.intake_link`,
        // `.totp_code` and `.card_fill` (+6, VC-1 vault).
        // `threads.settle_idle` (+1, Wave N10: the palette's Settle idle
        // threads, the hub deciding which).
        // `thread.set_auto_settle` (+1, a thread's `Don't auto settle`).
        // `member.mark_in_app_read` (+1, In-App Messaging Mode IM-1: the
        // member's synced In-app read mark).
        // `wiki.split` (+1, a page split into subpages in one step).
        // `item.decide_overlap` (+1, an undecided overlap settled by Hive).
        // `secret.login_fill` and `vault.source_probe`, `.source_add`,
        // `.source_update`, `.source_delete`, `.source_sync` and
        // `.conflict_resolve` (+7, VS-1 password manager sync).
        // `assistant.note.write` and `assistant.note.resolve` (+2, Assistant
        // Hive Mind S1: shared assistant notes).
        // `card.set_public_links` (+1, PC-2 pill.link cards).
        // `harness.set_sources` (+1, multi-source harnesses: OpenCode and Pi).
        // `workspace.set_assistant_picture` (+1, the assistant's optional
        // picture, beside its name).
        // `deliverable.promote` (+1, NI-W7: a working asset promoted).
        // `node.retention_configure`, `node.storage_refresh` and
        // `node.gc_run` (+3, GC-2 node disk retention).
        // `integration.set_routing` removed (-1, Built-in Integration Routing removed).
        // `contact_channel.cards_set` (+1, PC-4: how cards reach a contact).
        // `vault.lock_status`, `.password_enable`, `.password_change`,
        // `.password_disable`, `.password_set_options`, `.settings_unlock`,
        // `.settings_lock` and `.unlock_for_ask` (+8, VP-1 Vault password).
        // `thread.rewind` (+1, Track 1A: a thread rewound to a message,
        // its files put back from per-turn git checkpoints).
        // `thread.set_prompt_cache_ttl` and `workspace.set_idle_compact`
        // (+2, opt-in 1h prompt cache and pre-expiry idle compaction).
        // `secret.store`, `.restore_version` and `.set_owner` (+3, AVW-1
        // agent vault writes).
        // `workspace.`, `node.` and `project.set_folder_access` (+3, the
        // folder access policy).
        // `snippet.save`, `snippet.remove`, `composer_draft.put`, `.clear`
        // and `.transfer` (+5, C12 and C13: the composer's snippets and
        // drafts on every screen).
        // `sidebar_page.badge_set` (+1, a View's status badge).
        // `node.spotlight_configure` and `node.spotlight_refresh` (+2, a
        // Mac's Spotlight exclusions).
        // `thread.queued_clear` (+1, several queued messages cancelled at once).
        // `device.set_node` (+1, a device linked to the machine it runs on).
        // `vault.replace_secret_for_ask` (+1, a locked login written over from
        // its ask with the Vault password).
        // `sidebar_page.allow_paths` (+1, folders a View may read).
        // `wiki.clear_review` (+1, a mistaken review mark withdrawn).
        // `sidebar_page.customize` (+1, a View's settings).
        // `item.update` (+1, an open item's title or body edited in place).
        // `fleet.desktop_restart`, `fleet.desktop_update` and
        // `fleet.desktop_cancel_restart` (+3, the desktop app's update taken,
        // restarted into and held back from another device).
        // `tts.set_config`, `tts.local_model_download` and
        // `tts.local_model_remove` (+3, Hub-Served TTS Wave TTS-1).
        assert_eq!(wanted.len(), 496);
        let have: Vec<String> = registry()
            .iter()
            .filter(|spec| !spec.name.starts_with("hub."))
            .map(|spec| spec.name.to_owned())
            .collect();
        assert_eq!(have, wanted);
        // A use of a standing rule is in the record's list, and only the
        // hub logs one.
        let hubs: Vec<&str> = registry()
            .iter()
            .filter(|spec| spec.caller == Caller::Hub && !spec.name.starts_with("hub."))
            .map(|spec| spec.name)
            .collect();
        assert_eq!(hubs, ["rule.used"]);
    }

    /// `thread.register`'s `title` may be left out, `null` or blank (an
    /// update keeps the registered title); the schema does not require it,
    /// and it stays a plain string, so every caller that names one is as it was.
    #[test]
    fn thread_register_title_may_be_left_out() {
        for args in [serde_json::json!({ "short_desc": "d" }), serde_json::json!({ "short_desc": "d", "title": null })] {
            let Ok(Command::ThreadRegister(a)) = command("thread.register", args.clone()) else { panic!("{args}") };
            assert_eq!(a.title, "", "{args}");
        }
        let Ok(Command::ThreadRegister(a)) = command("thread.register", serde_json::json!({ "short_desc": "d", "title": "T" })) else { panic!() };
        assert_eq!(a.title, "T");
        let spec = registry().into_iter().find(|spec| spec.name == "thread.register").expect("thread.register");
        assert!(spec.args.get("required").is_none(), "{}", spec.args);
        // Hill-Climb 7D: the record cuts a long `short_desc`, so the schema
        // says no `maxLength` to refuse it by.
        assert_eq!(spec.args["properties"]["short_desc"]["type"], "string", "{}", spec.args);
        assert!(spec.args["properties"]["short_desc"].get("maxLength").is_none(), "{}", spec.args);
    }

    /// HM-11b follow-up: `thread.register`'s `focus_paths` left out (or
    /// `null`) is `None`, so the record keeps the paths registered; `[]` is
    /// `Some([])`, clearing them; a list replaces them. Never required, and
    /// the tool's description says which is which.
    #[test]
    fn thread_register_focus_paths_left_out_is_none_and_empty_clears() {
        let paths = |args: serde_json::Value| {
            let Ok(Command::ThreadRegister(a)) = command("thread.register", args.clone()) else { panic!("{args}") };
            a.focus_paths
        };
        assert_eq!(paths(serde_json::json!({ "short_desc": "d" })), None);
        assert_eq!(paths(serde_json::json!({ "short_desc": "d", "focus_paths": null })), None);
        assert_eq!(paths(serde_json::json!({ "short_desc": "d", "focus_paths": [] })), Some(Vec::new()));
        assert_eq!(paths(serde_json::json!({ "short_desc": "d", "focus_paths": ["src/a.rs"] })), Some(vec!["src/a.rs".to_owned()]));
        let spec = registry().into_iter().find(|spec| spec.name == "thread.register").expect("thread.register");
        assert!(spec.args.get("required").is_none(), "{}", spec.args);
        assert!(spec.args["properties"]["focus_paths"].is_object(), "{}", spec.args);
        assert!(spec.description.contains("A field left out is kept."), "{}", spec.description);
        let said = spec.args["properties"]["focus_paths"]["description"].as_str().unwrap_or_default();
        let first = said.split("\n\n").next().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(first.contains("Left out, kept; `[]` clears (read-only work); a list replaces."), "{first}");
        // Hill-Climb Wave 17: how deep a folder is, said as
        // `thread_create` says it.
        assert!(first.starts_with("Files or folders 4+ levels deep ("), "{first}");
        let create = registry().into_iter().find(|spec| spec.name == "thread.create").expect("thread.create");
        let said = create.args["properties"]["focus_paths"]["description"].as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(said, "With `short_desc`: files or folders 4+ levels deep (max 12, 120 chars).");
        // Its first paragraph is all a model is shown, at most 160
        // characters of it (the hub's `FIELD_DESCRIPTION_CHARS`).
        assert!(first.chars().count() <= 160, "{} characters: {first}", first.chars().count());
    }

    /// `board.reply` advertises a schema of its own, `thread` and `body`
    /// required and the rest said once ("other fields as `board_post`"),
    /// while it reads every field `board_post` takes.
    #[test]
    fn board_reply_advertises_thread_and_body_and_reads_every_post_field() {
        let spec = registry().into_iter().find(|spec| spec.name == "board.reply").expect("board.reply");
        assert_eq!(spec.args["required"], serde_json::json!(["thread", "body"]), "{}", spec.args);
        let shown: Vec<&str> = spec.args["properties"].as_object().expect("properties").keys().map(String::as_str).collect();
        assert_eq!(shown.len(), BOARD_REPLY_SHOWN.len(), "{shown:?}");
        assert!(BOARD_REPLY_SHOWN.iter().all(|name| shown.contains(name)), "{shown:?}");
        assert_eq!(spec.args["properties"]["thread"]["type"], "integer", "{}", spec.args);
        let attachments = &spec.args["properties"]["attachments"];
        assert_eq!(attachments["type"], "array", "{attachments}");
        assert_eq!(attachments["items"]["required"], serde_json::json!(["name"]), "each names itself: {attachments}");
        for field in ["page", "file", "size"] {
            assert!(attachments["items"]["properties"].get(field).is_some(), "{field}: {attachments}");
        }
        assert!(!spec.args.to_string().contains("$ref"), "every type in place: {}", spec.args);
        assert!(spec.args.get("$defs").is_none(), "no definitions it does not use: {}", spec.args);
        let size = spec.args.to_string().len();
        assert!(size <= 1_200, "board.reply's schema is {size} B: {}", spec.args);
        assert!(spec.description.contains("Other fields as `board_post`"), "{}", spec.description);

        let post = registry().into_iter().find(|spec| spec.name == "board.post").expect("board.post");
        assert!(post.args["properties"].as_object().expect("properties").len() > shown.len(), "board.post still shows every field");

        let all = serde_json::json!({
            "id": "bpo_01M9FEN5M7C5G0QZ0KH8H9GZYJ", "project": "prj_01M97EWDP5QCEZDEZM20FGYDE0", "channel": "waves/active",
            "thread": 7, "reply_to": 9, "after": 9, "body": "hi", "labels": { "kind": "bug" }, "data": { "a": 1 },
            "schema": "bench@1", "attachments": [{ "name": "log", "file": "/tmp/log" }],
        });
        let Ok(Command::BoardReply(reply)) = command("board.reply", all) else { panic!("board.reply reads every board_post field") };
        assert_eq!((reply.thread, reply.reply_to, reply.after), (Some(7), Some(9), Some(9)));
        assert_eq!((reply.channel.as_deref(), reply.schema.as_deref(), reply.attachments.len()), (Some("waves/active"), Some("bench@1"), 1));
        assert!(reply.id.is_some() && reply.project.is_some() && reply.data.is_some() && reply.labels.contains_key("kind"));
        // Written as `board_post`'s arguments, as ever.
        let written = serde_json::to_value(Command::BoardReply(reply.clone())).unwrap();
        assert_eq!(written["args"]["thread"], 7);
        assert_eq!(serde_json::from_value::<Command>(written).unwrap(), Command::BoardReply(reply));
    }

    /// B62: what a tool's schema and description say matches what the hub
    /// takes: `labels` to post is a JSON object, and `change_summary` is
    /// needed to rewrite a wiki page.
    #[test]
    fn board_post_labels_and_wiki_write_change_summary_say_what_the_hub_takes() {
        let spec = |name: &str| registry().into_iter().find(|spec| spec.name == name).unwrap_or_else(|| panic!("{name}"));
        for name in ["board.post", "board.reply"] {
            let spec = spec(name);
            let labels = &spec.args["properties"]["labels"];
            assert_eq!(labels["type"], "object", "{name}: {labels}");
            let said = labels["description"].as_str().unwrap_or_default().replace('\n', " ");
            assert!(said.contains("JSON object") && said.contains(r#"{"kind": "bug""#) && said.contains("Not a list of `key=value`"), "{name}: {said}");
            assert!(spec.description.contains("a JSON object of key to value") && !spec.description.contains("Labels (`key=value`)"), "{name}: {}", spec.description);
        }
        let labels: BoardPostArgs = serde_json::from_value(serde_json::json!({ "body": "x", "labels": { "kind": "bug" } })).expect("an object");
        assert_eq!(labels.labels.get("kind").map(String::as_str), Some("bug"));
        for wrong in [serde_json::json!(["kind=bug"]), serde_json::json!("kind=bug")] {
            let no = serde_json::from_value::<BoardPostArgs>(serde_json::json!({ "body": "x", "labels": wrong })).unwrap_err();
            assert!(no.to_string().contains("expected a map"), "{no}");
        }

        let wiki = spec("wiki.write");
        let change = wiki.args["properties"]["change_summary"]["description"].as_str().unwrap_or_default().replace('\n', " ");
        assert!(change.contains("Required, not empty, to rewrite") && change.contains("new page may leave it out"), "{change}");
        assert!(wiki.description.contains("required, not empty, to rewrite a page"), "{}", wiki.description);
        assert!(wiki.description.contains("needs `expected_version`, the version you read: if the page moved on"), "{}", wiki.description);
        assert_eq!(wiki.description.matches("`change_summary`").count(), 1, "{}", wiki.description);

        // The other maps of labels a thread writes say so too.
        let task = spec("board.task_create");
        assert!(task.description.contains("`labels` (a JSON object of key to value)"), "{}", task.description);
        for name in ["board.task_create", "board.schedule"] {
            let labels = &spec(name).args["properties"]["labels"];
            assert_eq!(labels["type"], "object", "{name}: {labels}");
            let said = labels["description"].as_str().unwrap_or_default();
            assert!(said.contains("JSON object of key to value") && said.contains("not a list of `key=value` strings"), "{name}: {said}");
        }
        let plan = spec("board.task_plan").args.to_string();
        assert!(plan.contains("not a list of `key=value` strings"), "{plan}");
    }

    /// B120: `board_post`'s and `board_reply`'s `labels` name the keys the
    /// hub refuses (`reserved_label`) and the tools that set them, in one
    /// paragraph short enough that the hub's field cap keeps it whole.
    #[test]
    fn board_post_labels_name_the_reserved_keys() {
        for name in ["board.post", "board.reply"] {
            let spec = registry().into_iter().find(|spec| spec.name == name).unwrap_or_else(|| panic!("{name}"));
            let said = spec.args["properties"]["labels"]["description"].as_str().unwrap_or_default();
            assert!(!said.contains("\n\n"), "{name}: one paragraph: {said:?}");
            let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(said.chars().count() <= 160, "{name}: {} characters, over the hub's field cap: {said}", said.chars().count());
            for key in RESERVED_LABEL_KEYS {
                assert!(said.contains(&format!("`{key}`")), "{name}: `{key}` unnamed: {said}");
            }
            assert!(said.contains("are the hub's: use `board_task_*`"), "{name}: {said}");
        }
    }

    /// B120 follow-up: every tool that takes labels a thread writes names
    /// each of [`RESERVED_LABEL_KEYS`], so a key added there fails here until
    /// the tools say it too; a field's words stay within the hub's cap and
    /// keep B62's.
    #[test]
    fn every_labels_tool_names_every_reserved_key() {
        let spec = |name: &str| registry().into_iter().find(|spec| spec.name == name).unwrap_or_else(|| panic!("{name}"));
        let flat = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        for name in ["board.post", "board.reply", "board.task_create", "board.schedule"] {
            let said = flat(spec(name).args["properties"]["labels"]["description"].as_str().unwrap_or_default());
            assert!(said.chars().count() <= 160, "{name}: {} characters, over the hub's field cap: {said}", said.chars().count());
            for key in RESERVED_LABEL_KEYS {
                assert!(said.contains(&format!("`{key}`")), "{name}: `{key}` unnamed: {said}");
            }
        }
        for name in ["board.task_create", "board.schedule"] {
            let said = flat(spec(name).args["properties"]["labels"]["description"].as_str().unwrap_or_default());
            assert!(said.contains("JSON object of key to value") && said.contains("not a list of `key=value` strings"), "{name}: {said}");
            assert!(said.contains("are the hub's"), "{name}: {said}");
        }
        // `board_task_plan` takes its tasks' labels inside `tasks`.
        let plan = flat(&spec("board.task_plan").args.to_string());
        for key in RESERVED_LABEL_KEYS {
            assert!(plan.contains(&format!("`{key}`")), "board.task_plan: `{key}` unnamed: {plan}");
        }
        let label = spec("board.label").description;
        for key in RESERVED_LABEL_KEYS {
            assert!(label.contains(&format!("`{key}`")), "board.label: `{key}` unnamed: {label}");
        }
    }

    /// B124: the tools that make a channel say how long one segment of its
    /// path may be, before the hub refuses it.
    #[test]
    fn board_channel_paths_say_the_segment_limit() {
        let spec = |name: &str| registry().into_iter().find(|spec| spec.name == name).unwrap_or_else(|| panic!("{name}"));
        let most = format!("each at most {} characters", crate::board::BOARD_SEGMENT_MOST);
        let make = spec("board.create_channel");
        assert!(make.description.contains(&most), "{}", make.description);
        for (name, field) in [
            ("board.create_channel", "path"),
            ("board.post", "channel"),
            ("board.task_create", "channel"),
            ("board.task_plan", "channel"),
            ("board.schedule", "channel"),
        ] {
            let said = spec(name).args["properties"][field]["description"].as_str().unwrap_or_default().to_owned();
            assert!(!said.contains("\n\n"), "{name}.{field}: one paragraph: {said:?}");
            let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(said.contains(&most), "{name}.{field}: {said}");
            assert!(said.chars().count() <= 160, "{name}.{field}: {} characters, over the hub's field cap: {said}", said.chars().count());
        }
    }

    #[test]
    fn every_command_has_a_name_a_description_and_a_schema_of_its_arguments() {
        let mut names = std::collections::HashSet::new();
        for spec in registry() {
            assert!(names.insert(spec.name), "{} is listed twice", spec.name);
            // Assistant tools are named as the spec names them, three parts.
            let parts = if spec.name.starts_with("assistant.") { 3 } else { 2 };
            assert_eq!(spec.name.split('.').count(), parts, "{}", spec.name);
            assert!(spec.description.ends_with('.'), "{}", spec.name);
            assert!(spec.description.len() > 10, "{}", spec.name);
            assert_eq!(
                spec.args["type"], "object",
                "{} has no object schema",
                spec.name
            );
            assert_eq!(spec.member_only, spec.caller == Caller::Member);
        }
    }

    #[test]
    fn the_commands_that_are_a_members_alone_are_marked() {
        let specs: BTreeMap<&str, CommandSpec> =
            registry().into_iter().map(|s| (s.name, s)).collect();
        // Limits on places, a role's model and `at_once`, accounts, agent
        // harnesses, a project's gates, standing approvals, removing any
        // rule, marking a rule's use wrong, stopping a project, and pairing.
        for name in [
            "account.add",
            "account.sign_in",
            "account.turn_off",
            "account.turn_on",
            "account.spend_reset",
            "account.spend_when_best",
            "account.warm_up",
            "account.remove",
            "harness.add",
            "harness.set",
            "harness.set_icon",
            "harness.set_version",
            "harness.remove",
            "harness.set_auth",
            "harness.set_sources",
            "place.add",
            "place.update",
            "project.set_gates",
            "project.stop",
            "rule.remove",
            "rule.mark",
            "workspace.set_timezone",
            "workspace.set_rules_budget",
            "workspace.set_asks_first",
            "workspace.set_auto_settle",
            "workspace.set_idle_compact",
            "workspace.set_default_model",
            "device.pair",
            "device.rename",
            "device.set_node",
            "device.revoke",
            "device.approve_pairing",
            "device.deny_pairing",
            "node.pair",
            "node.rename",
            "node.revoke",
            "thread.remove",
            "thread.respond",
            "routine.create",
            "routine.update",
            "routine.turn_on",
            "routine.turn_off",
            "routine.reset_position",
            "routine.remove",
            "connection.sign_in",
            "connection.remove",
            "playbook.remove",
            "reach.set",
            "compartment.create",
            "compartment.update",
            "compartment.remove",
            "project.set_compartment",
        ] {
            assert!(specs[name].member_only, "{name} should be a member's alone");
        }
        for name in ["rule.add", "rule.edit"] {
            assert_eq!(
                specs[name].member_only_when,
                Some("the rule is a standing approval")
            );
        }
        for name in ["role.create", "role.update"] {
            assert!(
                specs[name].member_only_when.is_some(),
                "{name} is a member's when it sets a model or a limit"
            );
        }
        // A member finishes a sign-in, or the hub for the helper named in
        // it: a helper is not a caller of its own.
        assert!(!specs["account.finish_sign_in"].member_only);
        assert!(specs["account.finish_sign_in"].member_only_when.is_some());
        for name in [
            "item.file",
            "item.claim",
            "ask.raise",
            "thing.report",
            "project.pause",
        ] {
            assert!(!specs[name].member_only, "{name} is open to agents");
        }
        // Section 10: agents keep their project's ways of working themselves
        // (playbooks as wiki pages; the legacy playbook rows stay open to
        // whoever the hub offers them), and propose routines through the
        // Inbox, whatever they say.
        for name in ["playbook.create", "playbook.update", "routine.propose", "wiki.write"] {
            assert!(!specs[name].member_only, "{name} is open to agents");
            assert!(specs[name].member_only_when.is_none(), "{name} is open to agents whatever it says");
        }
    }

    /// On demand, where the choice is made: a role's model is proposed as
    /// a connected frontier one only where a thread may propose it
    /// (`role.update`, which asks the member), never on a member's-alone
    /// field a thread is refused (`role.create`, `project.create`'s `hive`
    /// and `workhorse`); an integration prefers a CLI and audited open
    /// source; a routine reports where the member reads.
    #[test]
    fn the_tools_nudge_toward_frontier_models_clis_and_reported_routines() {
        let specs: BTreeMap<&str, CommandSpec> =
            registry().into_iter().map(|s| (s.name, s)).collect();
        let property = |name: &str, field: &str| specs[name].args["properties"][field].clone();
        let said = |name: &str, field: &str| {
            let words = property(name, field)["description"].as_str().unwrap_or_default().to_owned();
            assert!(!words.is_empty(), "{name}.{field} says nothing");
            words
        };
        assert!(said("role.update", "model").ends_with("propose a connected frontier one."));
        assert!(said("connection.make", "backend").contains("a CLI (preferred)"));
        for (name, field) in [("role.create", "model"), ("project.create", "hive"), ("project.create", "workhorse")] {
            let schema = property(name, field);
            assert!(!schema.is_null(), "{name}.{field} is an argument");
            assert!(!schema.to_string().contains("frontier"), "{name}.{field} is a member's alone: no cue");
        }
        assert!(specs["role.update"].description.ends_with("their yes applies it."));
        assert!(specs["connection.make"]
            .description
            .contains("Audit open source before building one. It runs in test first."));
        assert!(!specs["connection.make"].description.contains("by a thread or the member"));
        assert!(specs["routine.propose"]
            .description
            .ends_with("Report updates where the member reads them."));
    }

    /// The shapes the routine tools' descriptions spell out (all that
    /// `tool_find` shows of them beside a schema bared of its words) are
    /// the ones the record reads.
    #[test]
    fn the_shapes_the_routine_tools_spell_out_are_read() {
        let specs: BTreeMap<&str, CommandSpec> = registry().into_iter().map(|s| (s.name, s)).collect();
        for name in ["routine.propose", "routine.create"] {
            for shape in [r#"{kind:"at",at:{times:[540],days:["mon"]}}"#, r#"{kind:"turn",text}"#, r#"{kind:"same_thread"}"#] {
                assert!(specs[name].description.contains(shape), "{name} says {shape}");
            }
            // A project's routine runs as its Hive: any other role is refused.
            assert!(specs[name].description.contains("outside a project only, `role`"), "{name}");
        }
        let at: RoutineWhen = serde_json::from_value(serde_json::json!({ "kind": "at", "at": { "times": [540], "days": ["mon"] } })).unwrap();
        assert!(matches!(at, RoutineWhen::At { .. }));
        let every: RoutineWhen = serde_json::from_value(serde_json::json!({ "kind": "every", "interval": 3_600_000 })).unwrap();
        assert!(matches!(every, RoutineWhen::Every { .. }));
        let does: RoutineDoes = serde_json::from_value(serde_json::json!({ "kind": "turn", "text": "Sum up", "to": { "kind": "same_thread" } })).unwrap();
        assert!(matches!(does, RoutineDoes::Turn { role: None, to: crate::RoutineTarget::SameThread, .. }));
    }

    #[test]
    fn a_command_reads_from_json_by_its_name() {
        let json = serde_json::json!({
            "id": "c-1",
            "actor": {"kind": "hub"},
            "name": "workspace.rename",
            "args": {"name": "Spring launch"}
        });
        let envelope: Envelope = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(envelope.command.name(), "workspace.rename");
        assert_eq!(
            envelope.command,
            Command::WorkspaceRename(Named {
                name: "Spring launch".into()
            })
        );
        assert_eq!(serde_json::to_value(&envelope).unwrap(), json);
    }

    #[test]
    fn every_name_in_the_list_is_a_command() {
        assert_eq!(COMMAND_NAMES.len(), registry().len());
        for spec in registry() {
            assert!(COMMAND_NAMES.contains(&spec.name));
        }
    }

    /// B114: `Command::read_with` reads every command as the tagged
    /// `Command` does, by its arguments' own type; an unknown name is none.
    #[test]
    fn read_with_reads_a_command_as_the_tagged_command_does() {
        struct Plain;
        impl ReadArgs for Plain {
            type Error = serde_json::Error;
            fn read<T: serde::de::DeserializeOwned>(&mut self, args: Value) -> Result<T, serde_json::Error> {
                T::deserialize(args)
            }
        }
        let calls = [
            ("ask.raise", serde_json::json!({ "title": "Ship it?", "parts": [{ "kind": "text", "question": "Where?" }] })),
            ("item.file", serde_json::json!({ "title": "t", "closes_on": null })),
            ("item.release", serde_json::json!({ "item": "itm_01M9FYRGSXMNG27M74A6H7V4HD" })),
        ];
        for (name, args) in calls {
            let tagged = command(name, args.clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
            let read = Command::read_with(name, args, &mut Plain).expect("a command").unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(read, tagged);
        }
        assert!(Command::read_with("no.such", serde_json::json!({}), &mut Plain).is_none());
        let wrong = Command::read_with("ask.raise", serde_json::json!({ "title": "t", "parts": [{ "question": "q" }] }), &mut Plain).expect("a command");
        assert!(wrong.expect_err("no kind").to_string().contains("missing field `kind`"));
    }

    /// What the hub fills in of a plugin added or approved is its own: taken
    /// out as sent, so a call told again once the plugin changed is still
    /// that call. The hash a caller checked before an add is the caller's.
    #[test]
    fn a_plugins_add_and_approval_are_as_sent_without_what_the_hub_read() {
        use crate::{IntegrationPluginAdd, IntegrationPluginApprove, PluginAskPreview, PluginExecution};
        let node: NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        let preview = || Some(Box::new(PluginAskPreview { name: "Weather".into(), id: "acme.weather".into(), node: node.clone(), file: "/w/pill-plugin.json".into(), manifest_sha256: "sha256:00".into(), level: None, hosts: Vec::new(), execution: PluginExecution::default() }));
        let bare = IntegrationPluginApprove { plugin: "acme.weather".into(), ..Default::default() };
        for filled in [
            IntegrationPluginApprove { manifest_sha256: Some("sha256:00".into()), ..bare.clone() },
            IntegrationPluginApprove { node: Some(node.clone()), ..bare.clone() },
            IntegrationPluginApprove { file: Some("/w/pill-plugin.json".into()), ..bare.clone() },
            IntegrationPluginApprove { preview: preview(), ..bare.clone() },
        ] {
            assert_eq!(*Command::IntegrationPluginApprove(filled).as_sent(), Command::IntegrationPluginApprove(bare.clone()));
        }
        assert!(matches!(Command::IntegrationPluginApprove(bare).as_sent(), std::borrow::Cow::Borrowed(_)));
        for checked in [None, Some("sha256:11".to_owned())] {
            let bare = IntegrationPluginAdd { file: "~/w/pill-plugin.json".into(), node: node.clone(), manifest_sha256: checked, from: None, written_by: None, canonical_file: None, pinned_sha256: None, preview: None };
            for filled in [
                IntegrationPluginAdd { canonical_file: Some("/w/pill-plugin.json".into()), ..bare.clone() },
                IntegrationPluginAdd { pinned_sha256: Some("sha256:00".into()), ..bare.clone() },
                IntegrationPluginAdd { preview: preview(), ..bare.clone() },
            ] {
                assert_eq!(*Command::IntegrationPluginAdd(filled).as_sent(), Command::IntegrationPluginAdd(bare.clone()));
            }
            assert!(matches!(Command::IntegrationPluginAdd(bare).as_sent(), std::borrow::Cow::Borrowed(_)));
        }
    }

    /// Where the hub pinned a profile's secrets step is its own: taken out as
    /// sent, so a call told again once the profile has moved is still that
    /// call. All the caller said stays.
    #[test]
    fn a_profiles_secrets_steps_are_as_sent_without_where_the_hub_pinned_them() {
        use crate::{IntegrationProfileSecretClear, IntegrationProfileSecretSet};
        let node: NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        let set = |node_id: Option<NodeId>, hub_keyed| {
            Command::IntegrationProfileSecretSet(IntegrationProfileSecretSet { integration_id: "github".into(), profile_id: "work".into(), field: "GITHUB_TOKEN".into(), secret_ref: "GH_KEPT".into(), node_id, hub_keyed })
        };
        let clear = |node_id: Option<NodeId>, hub_keyed| {
            Command::IntegrationProfileSecretClear(IntegrationProfileSecretClear { integration_id: "github".into(), profile_id: "work".into(), keys: vec!["GITHUB_TOKEN".into()], node_id, hub_keyed })
        };
        for (pinned_node, hub_keyed) in [(Some(node.clone()), false), (None, true), (Some(node), true)] {
            assert_eq!(*set(pinned_node.clone(), hub_keyed).as_sent(), set(None, false));
            assert_eq!(*clear(pinned_node, hub_keyed).as_sent(), clear(None, false));
        }
        for bare in [set(None, false), clear(None, false)] {
            assert!(matches!(bare.as_sent(), std::borrow::Cow::Borrowed(_)));
        }
    }

    /// The files the hub filled into an In-app message are its own: taken
    /// out as sent, as a thread message's are.
    #[test]
    fn an_in_app_messages_stored_files_are_taken_out_as_sent() {
        use crate::ids::TypedId;
        let id = AttachmentId::from_ulid(ulid::Ulid::new());
        let meta = crate::AttachmentMeta { pages: None, encrypted: false,
            id: id.clone(),
            sha256: "cd".repeat(32),
            size: 1_024,
            mime: "image/png".into(),
            declared_mime: None,
            name: "spot.png".into(),
            class: crate::AttachmentClass::Image,
            dims: None,
            runs_at: None,
            path: format!("attachments/{id}/spot.png"),
            derivatives: Vec::new(),
        };
        let send = |stored: Vec<crate::AttachmentMeta>| Command::ChannelInAppSend(ChannelInAppSend { channel: "In-app".into(), text: "Look".into(), attachments: vec![id.clone()], reply_to: None, client_msg_id: Some("c1".into()), stored });
        // What the hub filled in is its own: a replay matched on what was sent.
        assert!(matches!(send(Vec::new()).as_sent(), std::borrow::Cow::Borrowed(_)));
        assert_eq!(*send(vec![meta]).as_sent(), send(Vec::new()));
    }

    /// The files the hub read where a sending thread runs and kept for its
    /// message (`promoted_files`), and those it filled in by id (`stored`),
    /// are its own: taken out as sent, so a retry under the same id is the
    /// same command, and one naming other files is not.
    #[test]
    fn a_messages_promoted_files_are_taken_out_as_sent() {
        use crate::attach::{FileRef, PromotedFile, SendAttached};
        use crate::ids::TypedId;
        let id = AttachmentId::from_ulid(ulid::Ulid::new());
        let meta = crate::AttachmentMeta { pages: None, encrypted: false,
            id: id.clone(),
            sha256: "ab".repeat(32),
            size: 2_048,
            mime: "image/png".into(),
            declared_mime: None,
            name: "shot.png".into(),
            class: crate::AttachmentClass::Image,
            dims: Some((4, 3)),
            runs_at: None,
            path: format!("attachments/{id}/shot.png"),
            derivatives: Vec::new(),
        };
        let file = FileRef { node: None, path: "/workspace/out/shot.png".into(), name: String::new() };
        let send = |files: Vec<FileRef>, stored: Vec<crate::AttachmentMeta>, promoted_files: Vec<PromotedFile>| {
            Command::ThreadSendAttached(SendAttached {
                thread: crate::ThreadId::parse("thr_01JD0000000000000000000001").unwrap(),
                text: "Here".into(),
                notes: Vec::new(),
                refs: Vec::new(),
                events: Vec::new(),
                steer: false,
                mentions: Vec::new(),
                attachments: Vec::new(),
                files,
                stored,
                promoted_files,
                execution_target: None,
                draft: None,
            })
        };
        let caller = send(vec![file.clone()], Vec::new(), Vec::new());
        assert!(matches!(caller.as_sent(), std::borrow::Cow::Borrowed(_)), "nothing of the hub's: as it came");
        let promoted = vec![PromotedFile { file: file.clone(), meta: meta.clone() }];
        let filled = send(vec![file.clone()], Vec::new(), promoted.clone());
        assert_eq!(*filled.as_sent(), caller, "what the hub kept is its own");
        assert_eq!(*send(vec![file.clone()], vec![meta.clone()], promoted).as_sent(), caller);
        // Another file under the same id is another command.
        let other = send(vec![FileRef { path: "/workspace/out/other.png".into(), ..file }], Vec::new(), Vec::new());
        assert_ne!(*other.as_sent(), *filled.as_sent());
        // Never in what a caller is shown it may send.
        let schema = serde_json::to_string(&schemars::schema_for!(SendAttached)).unwrap();
        assert!(!schema.contains("promoted_files"), "{schema}");
    }

    /// Slice 5a: what the hub keeps of an answer's uploaded files is its
    /// own: a replay matches the caller's command whether or not the hub
    /// filled it in.
    #[test]
    fn an_answers_stored_files_are_taken_out_as_sent() {
        use crate::ids::TypedId;
        let id = AttachmentId::from_ulid(ulid::Ulid::new());
        let meta = crate::AttachmentMeta { pages: None, encrypted: false,
            id: id.clone(),
            sha256: "ab".repeat(32),
            size: 248_000,
            mime: "application/pdf".into(),
            declared_mime: None,
            name: "statement.pdf".into(),
            class: crate::AttachmentClass::Pdf,
            dims: None,
            runs_at: None,
            path: format!("attachments/{id}/statement.pdf"),
            derivatives: Vec::new(),
        };
        // The ask keeps only what shows the file; the asker is handed the
        // hub's whole record of it, carried beside the answer.
        let value = |kept: &[crate::AttachmentMeta]| AnswerValue::Files { files: vec![id.clone()], stored: kept.iter().map(crate::StoredFile::from).collect() };
        let ask = AskId::from_ulid(ulid::Ulid::new());
        let one = |kept: Vec<crate::AttachmentMeta>| Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), value: value(&kept), kept_files: kept, ask: ask.clone(), part: "p1".into(), note: String::new(), through: "app".into(), expect_rev: None });
        assert!(matches!(one(Vec::new()).as_sent(), std::borrow::Cow::Borrowed(_)));
        assert_eq!(*one(vec![meta.clone()]).as_sent(), one(Vec::new()));
        let many = |kept: Vec<crate::AttachmentMeta>| {
            Command::AskAnswerMany(AskAnswerMany {
                retention_sources: Default::default(),
                answers: vec![
                    OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.clone(), part: "p0".into(), value: AnswerValue::Yes, note: String::new(), expect_rev: None },
                    OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.clone(), part: "p1".into(), value: value(&kept), note: String::new(), expect_rev: None },
                ],
                kept_files: kept,
                through: "app".into(),
            })
        };
        assert!(matches!(many(Vec::new()).as_sent(), std::borrow::Cow::Borrowed(_)));
        assert_eq!(*many(vec![meta.clone()]).as_sent(), many(Vec::new()));
        // Files of parts answered before, carried alone, are the hub's too.
        let earlier = |kept: Vec<crate::AttachmentMeta>| Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: kept, ask: ask.clone(), part: "p2".into(), value: AnswerValue::Yes, note: String::new(), through: "app".into(), expect_rev: None });
        assert_eq!(*earlier(vec![meta.clone()]).as_sent(), earlier(Vec::new()));
        let respond = |kept: Vec<crate::AttachmentMeta>| Command::ThreadRespond(ThreadRespond { kept_files: kept, thread: ThreadId::from_ulid(ulid::Ulid::new()), request: ask.to_string(), response: serde_json::json!("yes") });
        let filled = respond(vec![meta.clone()]);
        let Command::ThreadRespond(sent) = filled.as_sent().into_owned() else { unreachable!() };
        assert!(sent.kept_files.is_empty());
        assert!(matches!(respond(Vec::new()).as_sent(), std::borrow::Cow::Borrowed(_)));
        // Never on a command's schema; never written when there are none;
        // a null reads as none.
        for schema in [schemars::schema_for!(AskAnswer), schemars::schema_for!(AskAnswerMany), schemars::schema_for!(ThreadRespond)] {
            let schema = serde_json::to_string(&schema).unwrap();
            assert!(!schema.contains("kept_files") && !schema.contains("sha256"), "{schema}");
        }
        let json = serde_json::to_value(one(Vec::new())).unwrap();
        assert!(json["args"].get("kept_files").is_none(), "{json}");
        let mut legacy = serde_json::to_value(one(vec![meta])).unwrap();
        assert!(legacy["args"].get("kept_files").is_some(), "{legacy}");
        legacy["args"]["kept_files"] = serde_json::Value::Null;
        let Command::AskAnswer(read) = serde_json::from_value::<Command>(legacy).unwrap() else { unreachable!() };
        assert!(read.kept_files.is_empty());
    }

    /// `ask.edit` as a draft's callers always sent it (`messages` alone)
    /// still reads, with no patch and no revision; a typed patch reads
    /// beside it, and a proposal's patch names only fields a person reads.
    #[test]
    fn ask_edit_reads_old_drafts_and_typed_patches() {
        let ask = "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let old: AskEdit = serde_json::from_value(serde_json::json!({ "ask": ask, "part": "d", "messages": ["Hi"] })).unwrap();
        assert_eq!(old.messages, vec!["Hi".to_owned()]);
        assert!(old.patch.is_none() && old.expect_rev.is_none());
        let wire = serde_json::to_value(&old).unwrap();
        assert!(wire.get("patch").is_none() && wire.get("expect_rev").is_none(), "{wire}");
        let typed: AskEdit = serde_json::from_value(serde_json::json!({
            "ask": ask, "part": "p1", "messages": null, "expect_rev": 7,
            "patch": { "kind": "change", "proposal": { "kind": "role", "name": "Research", "model": { "model": "m" }, "clear_at_once": true } }
        }))
        .unwrap();
        assert!(typed.messages.is_empty());
        assert_eq!(typed.expect_rev, Some(Revision(7)));
        let Some(AskEditPatch::Change { after: None, proposal: Some(ProposalPatch::Role { name, model, clear_at_once, clear_model, .. }) }) = typed.patch else { panic!("{:?}", typed.patch) };
        assert_eq!(name.as_deref(), Some("Research"));
        assert_eq!(model.map(|m| m.model).as_deref(), Some("m"));
        assert!(clear_at_once && !clear_model);
        // A routine's patch has no field for its programs, and a role's none
        // for its id, scope, what it picks up or may use: each is refused as
        // unknown only where the type says so, so check the schema instead.
        let schema = serde_json::to_string(&schemars::schema_for!(ProposalPatch)).unwrap();
        for never in ["\"program\"", "\"gate\"", "\"does\"", "\"picks_up\"", "\"may_use\"", "\"scope\"", "\"command\""] {
            assert!(!schema.contains(never), "{never} in {schema}");
        }
        // A project's setup patch: an icon cleared reads apart from one left out.
        let cleared: ProposalPatch = serde_json::from_value(serde_json::json!({ "kind": "project_setup", "icon": null, "hive": null })).unwrap();
        let ProposalPatch::ProjectSetup(patch) = cleared else { panic!() };
        assert_eq!(patch.icon, Some(None));
        assert_eq!(patch.hive, Some(None));
        assert!(patch.name.is_none() && patch.workhorse.is_none());
    }

    /// A setup patch replaces each field it gives, whole, and keeps the
    /// rest, what the agent hands the setup discussion among them.
    #[test]
    fn a_setup_patch_replaces_what_it_gives() {
        let setup: ProjectSetup = serde_json::from_value(serde_json::json!({
            "name": "Books", "icon": { "kind": "glyph", "glyph": "book" },
            "hive": { "model": { "model": "m" }, "at_once": 2 }, "metadata": { "goals": ["Close March"] }
        }))
        .unwrap();
        let patch = ProjectSetupPatch { name: Some("Bookkeeping".into()), icon: Some(None), ..Default::default() };
        let next = patch.applied_to(&setup);
        assert_eq!(next.name, "Bookkeeping");
        assert!(next.icon.is_none());
        assert_eq!((&next.hive, &next.metadata), (&setup.hive, &setup.metadata));
        // What is left out stays out of the wire.
        let wire = serde_json::to_value(ProjectSetup { name: "Books".into(), ..Default::default() }).unwrap();
        assert_eq!(wire, serde_json::json!({ "name": "Books" }));
        // `project.propose` takes the setup flat, beside its context.
        let propose: ProjectPropose = serde_json::from_value(serde_json::json!({ "name": "Books", "context": "Asked in Home", "metadata": "Receipts by the 5th" })).unwrap();
        assert_eq!(propose.setup.name, "Books");
        assert_eq!(propose.setup.metadata, Some(serde_json::json!("Receipts by the 5th")));
        assert_eq!(propose.context, "Asked in Home");
    }

    /// A setup, a patch and a `project.propose` kept from when they held
    /// more sections still read, those sections left out: the rows and
    /// events of a hub updated since are never refused for them.
    #[test]
    fn a_setup_kept_from_before_still_reads() {
        let sections = serde_json::json!({
            "name": "Books", "summary": "Monthly close", "hive": { "model": { "model": "m" } },
            "roles": [{ "name": "Research", "when_to_use": "Reading", "reads_only": true }], "folders": ["~/books"],
            "places": { "threads": [{ "place": "plc_01ARZ3NDEKTSV4RRFFQ69G5FAV", "on": true }], "placement_rule": "Studio" },
            "repos": [{ "repo": "acme/books" }], "gates": [{ "name": "deploy", "decides": "auto" }], "memory": false,
            "rules": ["Keep receipts"], "outcomes": [{ "title": "Close March", "statement": "Done" }],
            "first_discussion": { "title": "Kickoff", "opening": "Hello" }
        });
        let setup: ProjectSetup = serde_json::from_value(sections.clone()).expect("a kept setup reads");
        assert_eq!(setup.name, "Books");
        assert_eq!(setup.hive.as_ref().map(|h| h.model.model.as_str()), Some("m"));
        assert!(setup.metadata.is_none());
        let of: crate::ask::ChangeOf = serde_json::from_value(serde_json::json!({ "kind": "project_setup", "setup": sections, "made": "prj_01ARZ3NDEKTSV4RRFFQ69G5FAV" })).expect("a kept ask's part reads");
        let crate::ask::ChangeOf::ProjectSetup { made, setup_thread, .. } = &of else { panic!("{of:?}") };
        assert!(made.is_some() && setup_thread.is_none(), "no setup discussion was kept then");
        assert!(serde_json::to_value(&of).unwrap().get("setup_thread").is_none());
        let mut patch = sections.clone();
        patch["kind"] = serde_json::json!("project_setup");
        let ProposalPatch::ProjectSetup(patch) = serde_json::from_value(patch).expect("an older client's patch reads") else { panic!() };
        assert_eq!(patch.name.as_deref(), Some("Books"));
        let mut args = sections;
        args["context"] = serde_json::json!("Asked in Home");
        let command: Command = serde_json::from_value(serde_json::json!({ "name": "project.propose", "args": args })).expect("a kept command reads");
        assert!(matches!(command, Command::ProjectPropose(p) if p.setup.name == "Books"));
    }

    /// Every change a bundle may propose is one the record makes alone:
    /// none the hub acts on first or finishes, none minted once, and none
    /// a member's alone by nature (a secret, a job, a removal).
    #[test]
    fn every_bundled_change_is_the_records_alone() {
        let project = "prj_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let role = "rol_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let rule = "rul_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let scope = serde_json::json!({ "kind": "project", "project": project });
        let samples = [
            serde_json::json!({ "name": "role.create", "args": { "scope": scope, "name": "Research" } }),
            serde_json::json!({ "name": "role.update", "args": { "role": role, "name": "Research" } }),
            serde_json::json!({ "name": "rule.add", "args": { "scope": scope, "text": "Keep receipts" } }),
            serde_json::json!({ "name": "rule.edit", "args": { "rule": rule, "text": "Keep every receipt" } }),
            serde_json::json!({ "name": "project.rename", "args": { "project": project, "name": "Books" } }),
            serde_json::json!({ "name": "project.set_icon", "args": { "project": project } }),
            serde_json::json!({ "name": "project.set_gates", "args": { "project": project, "gates": [] } }),
            serde_json::json!({ "name": "project.set_places", "args": { "project": project } }),
            serde_json::json!({ "name": "project.set_repos", "args": { "project": project, "repos": [] } }),
            serde_json::json!({ "name": "project.set_sent", "args": { "project": project, "sent": {} } }),
            serde_json::json!({ "name": "project.set_target", "args": { "project": project } }),
            serde_json::json!({ "name": "project.set_discussion_target", "args": { "project": project } }),
            serde_json::json!({ "name": "project.set_rule", "args": { "project": project, "text": "Prefer a sandbox" } }),
            serde_json::json!({ "name": "project.set_memory", "args": { "project": project, "on": false } }),
            serde_json::json!({ "name": "project.set_hive_heartbeat", "args": { "project": project, "minutes": 30 } }),
            serde_json::json!({ "name": "project.set_stuck_if_silent", "args": { "project": project, "minutes": 20 } }),
            serde_json::json!({ "name": "routine.propose", "args": { "scope": scope, "name": "Daily digest", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Sum up the day" } } }),
            serde_json::json!({ "name": "outcome.propose", "args": { "project": project, "title": "Close March" } }),
        ];
        let mut seen = std::collections::HashSet::new();
        for sample in samples {
            let change: ProposedChange = serde_json::from_value(sample.clone()).unwrap_or_else(|err| panic!("{sample}: {err}"));
            let command = change.command();
            assert!(!crate::hub_finishes(&command), "{}", command.name());
            assert!(!crate::hub_acts_first(&command), "{}", command.name());
            assert!(!crate::mints_once(&command), "{}", command.name());
            assert!(!command.name().ends_with(".remove") && !matches!(command, Command::JobStart(_)), "{}", command.name());
            seen.insert(std::mem::discriminant(&change));
        }
        assert_eq!(seen.len(), 18, "every kind of bundled change is sampled");
    }

    /// Files and references attached to an answer's note: the caller names
    /// the files and the references; what the hub keeps of each file is the
    /// hub's alone, never on a schema, and taken out of what was sent. An
    /// answer of before, with none of them, reads as before; a null reads
    /// as none.
    #[test]
    fn a_notes_attachments_are_named_by_the_caller_and_filled_by_the_hub() {
        let id = crate::AttachmentId::from_ulid(ulid::Ulid::new());
        let ask = AskId::from_ulid(ulid::Ulid::new());
        let shown = crate::StoredFile { id: id.clone(), name: "shot.png".into(), mime: "image/png".into(), size: 10 };
        let reference = crate::attach::Reference { kind: crate::attach::RefKind::Project, id: "prj_01JD0000000000000000000000".into() };
        let one = |stored: Vec<crate::StoredFile>| Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: vec![id.clone()], note_stored: stored, note_refs: vec![reference.clone()], kept_files: Vec::new(), ask: ask.clone(), part: "p1".into(), value: AnswerValue::Yes, note: String::new(), through: "app".into(), expect_rev: None });
        assert!(matches!(one(Vec::new()).as_sent(), std::borrow::Cow::Borrowed(_)));
        assert_eq!(*one(vec![shown.clone()]).as_sent(), one(Vec::new()));
        let many = |stored: Vec<crate::StoredFile>| {
            Command::AskAnswerMany(AskAnswerMany {
                retention_sources: Default::default(),
                answers: vec![OneAnswer { note_files: vec![id.clone()], note_stored: stored, note_refs: vec![reference.clone()], ask: ask.clone(), part: "p1".into(), value: AnswerValue::Yes, note: String::new(), expect_rev: None }],
                kept_files: Vec::new(),
                through: "app".into(),
            })
        };
        assert!(matches!(many(Vec::new()).as_sent(), std::borrow::Cow::Borrowed(_)));
        assert_eq!(*many(vec![shown]).as_sent(), many(Vec::new()));
        for schema in [schemars::schema_for!(AskAnswer), schemars::schema_for!(AskAnswerMany)] {
            let schema = serde_json::to_string(&schema).unwrap();
            assert!(schema.contains("note_files") && schema.contains("note_refs"), "{schema}");
            assert!(!schema.contains("note_stored"), "{schema}");
        }
        let json = serde_json::to_value(one(Vec::new())).unwrap();
        assert_eq!(json["args"]["note_files"], serde_json::json!([id]));
        assert_eq!(json["args"]["note_refs"], serde_json::json!([{ "kind": "project", "id": "prj_01JD0000000000000000000000" }]));
        let before = serde_json::json!({ "name": "ask.answer", "args": { "ask": ask, "part": "p1", "value": { "kind": "yes" }, "note_files": null, "note_refs": null, "note_stored": null } });
        let Command::AskAnswer(read) = serde_json::from_value::<Command>(before).unwrap() else { unreachable!() };
        assert!(read.note_files.is_empty() && read.note_refs.is_empty() && read.note_stored.is_empty());
        let plain = serde_json::to_value(Command::AskAnswer(AskAnswer { note_files: Vec::new(), note_refs: Vec::new(), ..read })).unwrap();
        for field in ["note_files", "note_stored", "note_refs"] {
            assert!(plain["args"].get(field).is_none(), "{plain}");
        }
    }

    /// A dismissal's note carries files and references as an answer's does
    /// (`ask.withdraw`): named by the caller, filled by the hub, never on a
    /// schema, and taken out of what was sent. One of before reads as
    /// before, and one with none is written as before.
    #[test]
    fn a_dismissals_attachments_are_named_by_the_caller_and_filled_by_the_hub() {
        let id = crate::AttachmentId::from_ulid(ulid::Ulid::new());
        let ask = AskId::from_ulid(ulid::Ulid::new());
        let meta = crate::AttachmentMeta { pages: None, encrypted: false,
            id: id.clone(),
            sha256: "ab".repeat(32),
            size: 10,
            mime: "image/png".into(),
            declared_mime: None,
            name: "shot.png".into(),
            class: crate::AttachmentClass::Image,
            dims: None,
            runs_at: None,
            path: format!("attachments/{id}/shot.png"),
            derivatives: Vec::new(),
        };
        let shown = crate::StoredFile::from(&meta);
        let reference = crate::attach::Reference { kind: crate::attach::RefKind::Project, id: "prj_01JD0000000000000000000000".into() };
        let one = |stored: Vec<crate::StoredFile>, kept: Vec<crate::AttachmentMeta>| Command::AskWithdraw(AskWithdraw { retention_sources: Default::default(), note_files: vec![id.clone()], note_stored: stored, note_refs: vec![reference.clone()], kept_files: kept, ask: ask.clone(), note: "Not now.".into() });
        let sent = one(Vec::new(), Vec::new());
        assert!(matches!(sent.as_sent(), std::borrow::Cow::Borrowed(_)));
        assert_eq!(*one(vec![shown.clone()], vec![meta.clone()]).as_sent(), sent);
        assert_eq!(*one(vec![shown], Vec::new()).as_sent(), sent);
        assert_eq!(*one(Vec::new(), vec![meta]).as_sent(), sent);
        let schema = serde_json::to_string(&schemars::schema_for!(AskWithdraw)).unwrap();
        assert!(schema.contains("note_files") && schema.contains("note_refs"), "{schema}");
        assert!(!schema.contains("note_stored") && !schema.contains("kept_files") && !schema.contains("sha256"), "{schema}");
        let json = serde_json::to_value(&sent).unwrap();
        assert_eq!(json["args"]["note_files"], serde_json::json!([id]));
        assert_eq!(json["args"]["note_refs"], serde_json::json!([{ "kind": "project", "id": "prj_01JD0000000000000000000000" }]));
        assert_eq!(serde_json::from_value::<Command>(json).unwrap(), sent);
        for before in [
            serde_json::json!({ "name": "ask.withdraw", "args": { "ask": ask, "note": "Not now." } }),
            serde_json::json!({ "name": "ask.withdraw", "args": { "ask": ask, "note": "Not now.", "note_files": null, "note_refs": null, "note_stored": null, "kept_files": null } }),
        ] {
            let read = serde_json::from_value::<Command>(before).unwrap();
            let Command::AskWithdraw(a) = &read else { unreachable!() };
            assert!(a.note_files.is_empty() && a.note_refs.is_empty() && a.note_stored.is_empty() && a.kept_files.is_empty());
            let plain = serde_json::to_value(&read).unwrap();
            for field in ["note_files", "note_stored", "note_refs", "kept_files"] {
                assert!(plain["args"].get(field).is_none(), "{plain}");
            }
        }
    }

    /// A batch's or an answer's replies carry what the hub kept of their
    /// files too: taken out of what was sent, each reply's, so the command
    /// told again is the same; one with none is as it came.
    #[test]
    fn a_batch_replys_stored_files_are_taken_out_as_sent() {
        let id = crate::AttachmentId::from_ulid(ulid::Ulid::new());
        let note = crate::DeliverableNoteId::from_ulid(ulid::Ulid::new());
        let shown = crate::StoredFile { id: id.clone(), name: "shot.png".into(), mime: "image/png".into(), size: 10 };
        let replies = serde_json::json!([{ "note": note, "body": "", "files": [id] }, { "note": note, "body": "plain" }]);
        let batch = serde_json::json!({ "name": "deliverable.note_send_batch", "args": { "deliverable": crate::DeliverableId::from_ulid(ulid::Ulid::new()), "replies": replies } });
        let answer = serde_json::json!({ "name": "deliverable.answer_review", "args": { "ask": crate::AskId::from_ulid(ulid::Ulid::new()), "replies": replies } });
        for caller in [serde_json::from_value::<Command>(batch).unwrap(), serde_json::from_value::<Command>(answer).unwrap()] {
            assert!(matches!(caller.as_sent(), std::borrow::Cow::Borrowed(_)), "nothing of the hub's: as it came");
            let mut filled = caller.clone();
            match &mut filled {
                Command::DeliverableNoteSendBatch(a) => a.replies[0].stored = vec![shown.clone()],
                Command::DeliverableAnswerReview(a) => a.replies[0].stored = vec![shown.clone()],
                _ => unreachable!(),
            }
            assert_ne!(filled, caller);
            assert!(matches!(filled.as_sent(), std::borrow::Cow::Owned(_)));
            assert_eq!(*filled.as_sent(), caller, "what the hub kept is its own");
        }
    }

    /// Files and references on a deliverable's note or reply: the caller
    /// names them; what the hub keeps of each file is the hub's alone, never
    /// on a schema, and taken out of what was sent (a command told again is
    /// the same command). A note of before, with none of them, reads and
    /// is written as before.
    #[test]
    fn a_deliverable_notes_attachments_are_named_by_the_caller_and_filled_by_the_hub() {
        use crate::deliverable::{DeliverableNoteAdd, DeliverableNoteUpdate, DeliverableSelector};
        let id = crate::AttachmentId::from_ulid(ulid::Ulid::new());
        let deliverable = crate::DeliverableId::from_ulid(ulid::Ulid::new());
        let note = crate::DeliverableNoteId::from_ulid(ulid::Ulid::new());
        let shown = crate::StoredFile { id: id.clone(), name: "shot.png".into(), mime: "image/png".into(), size: 10 };
        let reference = crate::attach::Reference { kind: crate::attach::RefKind::Project, id: "prj_01JD0000000000000000000000".into() };
        let add = |stored: Vec<crate::StoredFile>| {
            Command::DeliverableNoteAdd(DeliverableNoteAdd { deliverable: deliverable.clone(), revision: None, selector: DeliverableSelector::Whole, body: String::new(), send: false, thread: None, voice: false, files: vec![id.clone()], stored, refs: vec![reference.clone()] })
        };
        let update = |stored: Vec<crate::StoredFile>| {
            Command::DeliverableNoteUpdate(DeliverableNoteUpdate { note: note.clone(), body: None, status: None, remap: None, reply: Some(String::new()), voice: false, files: Some(vec![id.clone()]), stored, refs: Some(vec![reference.clone()]) })
        };
        assert!(matches!(add(Vec::new()).as_sent(), std::borrow::Cow::Borrowed(_)));
        assert_eq!(*add(vec![shown.clone()]).as_sent(), add(Vec::new()));
        assert!(matches!(update(Vec::new()).as_sent(), std::borrow::Cow::Borrowed(_)));
        assert_eq!(*update(vec![shown]).as_sent(), update(Vec::new()));
        for schema in [serde_json::to_value(schemars::schema_for!(DeliverableNoteAdd)).unwrap(), serde_json::to_value(schemars::schema_for!(DeliverableNoteUpdate)).unwrap()] {
            let props = &schema["properties"];
            assert!(props.get("files").is_some() && props.get("refs").is_some(), "{schema}");
            assert!(props.get("stored").is_none() && props.get("voice").is_none(), "{schema}");
        }
        let json = serde_json::to_value(add(Vec::new())).unwrap();
        assert_eq!(json["args"]["files"], serde_json::json!([id]));
        assert_eq!(json["args"]["refs"], serde_json::json!([{ "kind": "project", "id": "prj_01JD0000000000000000000000" }]));
        // Before attachments: no field, or a null, reads as none; none is never written.
        let before = serde_json::json!({ "name": "deliverable.note_add", "args": { "deliverable": deliverable, "selector": { "kind": "whole" }, "body": "Round", "files": null, "stored": null, "refs": null } });
        let Command::DeliverableNoteAdd(read) = serde_json::from_value::<Command>(before).unwrap() else { unreachable!() };
        assert!(read.files.is_empty() && read.stored.is_empty() && read.refs.is_empty());
        let plain = serde_json::to_value(Command::DeliverableNoteAdd(read)).unwrap();
        for field in ["files", "stored", "refs"] {
            assert!(plain["args"].get(field).is_none(), "{plain}");
        }
        let before = serde_json::json!({ "name": "deliverable.note_update", "args": { "note": note, "reply": "Seen" } });
        let Command::DeliverableNoteUpdate(read) = serde_json::from_value::<Command>(before).unwrap() else { unreachable!() };
        assert!(read.files.is_none() && read.stored.is_empty() && read.refs.is_none());
        // A draft's files taken off whole: an empty list, said as one.
        let cleared = DeliverableNoteUpdate { files: Some(Vec::new()), refs: Some(Vec::new()), reply: None, ..read };
        let json = serde_json::to_value(Command::DeliverableNoteUpdate(cleared)).unwrap();
        assert_eq!((json["args"]["files"].clone(), json["args"]["refs"].clone()), (serde_json::json!([]), serde_json::json!([])), "{json}");
    }
}

#[cfg(test)]
mod kept_ask_media {
    use super::*;
    use crate::ask::{Attachment, PartSpec};
    use crate::blocks::{ReviewBlock, ReviewMediaKind};
    use serde_json::json;

    fn kept(path: &str, page: bool, id: &str, name: &str, mime: &str) -> KeptAskMedia {
        KeptAskMedia { path: path.into(), page, attachment: id.parse().unwrap(), name: name.into(), mime: mime.into() }
    }

    /// Each path the hub kept is named as its attachment: its kind told
    /// while its name says it, its type filled where it said none, its
    /// file's name its title when it has no title and no caption (two
    /// untitled screenshots are never called the same), a picture it brings
    /// the file it is, by its name; nothing else changes.
    #[test]
    fn what_the_hub_kept_is_named_as_kept() {
        let hash = format!("sha256:{}", "ab".repeat(32));
        let mut raise: AskRaise = serde_json::from_value(json!({
            "title": "Pick the hero",
            "blocks": [
                { "kind": "media", "src": "shots/hero.png", "caption": "The bold one" },
                { "kind": "gallery", "items": [{ "src": "shots/001.png" }, { "src": "shots/002.png" }, { "src": hash }, { "src": "clips/walk", "mime": "video/mp4", "title": "Walk" }] },
                { "kind": "compare", "items": [
                    { "label": "A", "block": { "kind": "media", "src": "/workspace/a.svg" } },
                    { "label": "B", "block": { "kind": "html_view", "path": "mock/b.html" } },
                ] },
                { "kind": "html_view", "html": "<p>inline</p>" },
            ],
            "parts": [{ "kind": "choice", "question": "Which?", "blocks": [{ "kind": "media", "src": "rec/take.m4a" }], "options": [
                { "id": "a", "label": "A", "consequence": "Ships.", "blocks": [{ "kind": "media", "src": "/workspace/a.svg" }] },
            ] }],
            "attachments": [
                { "kind": "picture", "at": "shots/hero.png" },
                { "kind": "file", "at": "out/report", "note": "The report" },
                { "kind": "file", "at": "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FAV", "title": "Kept" },
                { "kind": "file", "at": "file:///etc/hosts" },
            ],
        }))
        .unwrap();
        // Named once each, as the hub reads them.
        let named: Vec<(String, bool)> = raise.files_mut().named().into_iter().map(|(p, page, _)| (p, page)).collect();
        assert!(named.contains(&("mock/b.html".into(), true)) && !named.iter().any(|(p, _)| p.starts_with("sha256:") || p.starts_with("pill-att:") || p.starts_with("file:")), "{named:?}");
        let original = raise.clone();
        raise.kept_media = vec![
            kept("shots/hero.png", false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA1", "hero.png", "image/png"),
            kept("shots/001.png", false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA2", "001.png", "image/png"),
            kept("shots/002.png", false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA3", "002.png", "image/png"),
            kept("clips/walk", false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA4", "walk", "video/mp4"),
            kept("/workspace/a.svg", false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA5", "a.svg", "image/svg+xml"),
            kept("mock/b.html", true, "att_01ARZ3NDEKTSV4RRFFQ69G5FA6", "b.html", "text/html"),
            kept("out/report", false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA7", "report", "application/pdf"),
        ];
        // As sent, the command is its caller's: what the hub kept left out.
        assert_eq!(*Command::AskRaise(raise.clone()).as_sent(), Command::AskRaise(original));
        let named = raise.with_kept_media().into_owned();
        assert!(named.kept_media.is_empty());
        let ReviewBlock::Media(hero) = &named.blocks[0] else { panic!() };
        assert_eq!((hero.src.as_str(), hero.media_kind, hero.mime.as_str(), hero.caption.as_str(), hero.title.as_str()), ("pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA1", Some(ReviewMediaKind::Image), "image/png", "The bold one", ""), "a caption is never joined by a title");
        let ReviewBlock::Gallery(gallery) = &named.blocks[1] else { panic!() };
        let titles: Vec<&str> = gallery.items.iter().map(|m| m.title.as_str()).collect();
        assert_eq!(titles, ["001.png", "002.png", "", "Walk"], "untitled ones named by their files, never alike");
        assert_eq!(gallery.items[2].src, hash);
        assert_eq!((gallery.items[3].src.as_str(), gallery.items[3].media_kind), ("pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA4", Some(ReviewMediaKind::Video)));
        let ReviewBlock::Compare(compare) = &named.blocks[2] else { panic!() };
        let ReviewBlock::Media(svg) = &*compare.items[0].block else { panic!() };
        assert_eq!((svg.mime.as_str(), svg.media_kind, svg.title.as_str()), ("image/svg+xml", Some(ReviewMediaKind::Image), "a.svg"));
        let ReviewBlock::HtmlView(page) = &*compare.items[1].block else { panic!() };
        assert_eq!((page.path.as_str(), page.html.as_str()), ("pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA6", ""));
        let ReviewBlock::HtmlView(inline) = &named.blocks[3] else { panic!() };
        assert_eq!(inline.html, "<p>inline</p>");
        let PartSpec::Choice { options, .. } = &named.parts[0].spec else { panic!() };
        let ReviewBlock::Media(option) = &options[0].blocks[0] else { panic!() };
        assert_eq!(option.src, "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA5");
        // Not kept (its machine away): left as it was.
        let ReviewBlock::Media(take) = &named.parts[0].blocks[0] else { panic!() };
        assert_eq!((take.src.as_str(), take.media_kind, take.title.as_str()), ("rec/take.m4a", None, ""));
        assert_eq!(named.attachments[0], Attachment::File { at: "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA1".into(), title: "hero.png".into(), note: String::new(), media_type: Some("image/png".into()) }, "a picture, the file it is, by its name");
        assert_eq!(named.attachments[1], Attachment::File { at: "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA7".into(), title: "report".into(), note: "The report".into(), media_type: Some("application/pdf".into()) });
        assert_eq!(named.attachments[2], Attachment::File { at: "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FAV".into(), title: "Kept".into(), note: String::new(), media_type: None });
        assert_eq!(named.attachments[3], Attachment::File { at: "file:///etc/hosts".into(), title: String::new(), note: String::new(), media_type: None });
        // Still an ask the record takes.
        for block in &named.blocks {
            block.check().unwrap();
        }
        for attachment in &named.attachments[..3] {
            attachment.check().unwrap();
        }
        // Nothing kept: the command as it is.
        let plain: AskRaise = serde_json::from_value(json!({ "title": "Plain", "parts": [] })).unwrap();
        assert!(matches!(plain.with_kept_media(), std::borrow::Cow::Borrowed(_)));
    }

    /// What an ask names of what the hub keeps is found wherever it names a
    /// file, each once; a wiki's picture kept with it is named as its
    /// attachment in every one of those places, and the command as sent is
    /// its caller's still.
    #[test]
    fn what_the_hub_keeps_is_found_everywhere_and_a_wikis_picture_named_as_kept() {
        let hash = format!("sha256:{}", "ab".repeat(32));
        let other = format!("sha256:{}", "cd".repeat(32));
        let att = "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let was = "pill-wiki-asset://was_01ARZ3NDEKTSV4RRFFQ69G5FA1";
        let bare = "was_01ARZ3NDEKTSV4RRFFQ69G5FA2";
        let mut raise: AskRaise = serde_json::from_value(json!({
            "title": "Pick",
            "blocks": [
                { "kind": "media", "src": format!(" {was} ") },
                { "kind": "gallery", "items": [{ "src": hash }, { "src": was, "title": "Mine", "alt": "A chart" }, { "src": "shots/a.png" }] },
                { "kind": "compare", "items": [
                    { "label": "A", "block": { "kind": "gallery", "items": [{ "src": was }, { "src": bare }] } },
                    { "label": "B", "block": { "kind": "html_view", "path": att } },
                ] },
            ],
            "parts": [{ "kind": "choice", "question": "Which?", "blocks": [{ "kind": "media", "src": was }], "options": [
                { "id": "a", "label": "A", "consequence": "Ships.", "blocks": [{ "kind": "media", "src": was }, { "kind": "media", "src": other }] },
            ] }],
            "attachments": [{ "kind": "picture", "at": was }, { "kind": "file", "at": was, "note": "The chart" }, { "kind": "picture", "at": hash }, { "kind": "file", "at": att }, { "kind": "link", "at": "https://example.com" }],
        }))
        .unwrap();
        let refs = raise.files_mut().kept_refs();
        assert_eq!(refs, AskKeptRefs { pictures: vec![hash.clone(), other], attachments: vec![att.into()], wiki_assets: vec![was.into(), bare.into()] });
        let paths: Vec<String> = raise.files_mut().named().into_iter().map(|(p, ..)| p).collect();
        assert_eq!(paths, ["shots/a.png"], "a wiki's picture is no file where the thread runs");
        for block in &raise.blocks {
            block.check().unwrap();
        }
        raise.attachments.iter().for_each(|a| a.check().unwrap());
        let original = raise.clone();
        raise.kept_media = vec![
            kept(was, false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA3", "chart.svg", "image/svg+xml"),
            kept(bare, false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA4", "two.png", "image/png"),
        ];
        assert_eq!(*Command::AskRaise(raise.clone()).as_sent(), Command::AskRaise(original));
        let named = raise.with_kept_media().into_owned();
        let row = serde_json::to_string(&named).unwrap();
        assert!(!row.contains("was_"), "{row}");
        assert_eq!(row.matches("att_01ARZ3NDEKTSV4RRFFQ69G5FA3").count(), 7, "{row}");
        let ReviewBlock::Media(first) = &named.blocks[0] else { panic!() };
        assert_eq!((first.media_kind, first.mime.as_str(), first.title.as_str()), (Some(ReviewMediaKind::Image), "image/svg+xml", "chart.svg"));
        let ReviewBlock::Gallery(gallery) = &named.blocks[1] else { panic!() };
        assert_eq!((gallery.items[0].src.as_str(), gallery.items[1].title.as_str(), gallery.items[1].alt.as_str()), (hash.as_str(), "Mine", "A chart"));
        let Attachment::File { title, media_type, .. } = &named.attachments[0] else { panic!("{:?}", named.attachments[0]) };
        assert_eq!((title.as_str(), media_type.as_deref()), ("chart.svg", Some("image/svg+xml")));
        let Attachment::File { note, .. } = &named.attachments[1] else { panic!() };
        assert_eq!(note, "The chart");
        // One that only starts as a wiki's picture is refused.
        for wrong in [json!({ "kind": "picture", "at": "pill-wiki-asset://nope" }), json!({ "kind": "file", "at": "Pill-Wiki-Asset://" })] {
            let wrong: Attachment = serde_json::from_value(wrong).unwrap();
            assert!(wrong.check().unwrap_err().contains("the wiki asset's id"), "{wrong:?}");
        }
    }

    /// A picture or a file an ask brings may name a kept file by its id
    /// alone, as the app shows it: found as one, never a path, and never
    /// renamed by a file of that name a block shows. A block's is a path.
    /// Anything but the id exactly as the hub writes it is a path too; one
    /// the app would trim into an id is refused.
    #[test]
    fn a_bare_kept_id_an_ask_brings_is_a_kept_file_and_a_blocks_is_a_path() {
        let id = "att_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let padded = format!(" {id} ");
        let mut raise: AskRaise = serde_json::from_value(json!({
            "title": "Pick",
            "blocks": [{ "kind": "media", "src": id }],
            "parts": [],
            "attachments": [{ "kind": "picture", "at": id }, { "kind": "file", "at": padded }, { "kind": "file", "at": id.to_lowercase() }, { "kind": "file", "at": "att_notes.txt" }, { "kind": "link", "at": id }],
        }))
        .unwrap();
        assert_eq!(raise.files_mut().kept_refs(), AskKeptRefs { attachments: vec![id.into()], ..Default::default() });
        let paths: Vec<String> = raise.files_mut().named().into_iter().map(|(p, ..)| p).collect();
        assert_eq!(paths, [id.to_owned(), id.to_lowercase(), "att_notes.txt".into()], "the block's alone, and what is no id");
        raise.kept_media = vec![kept(id, false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA1", "shot.png", "image/png")];
        let named = raise.with_kept_media().into_owned();
        let ReviewBlock::Media(shot) = &named.blocks[0] else { panic!() };
        assert_eq!(shot.src, "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA1");
        assert_eq!(named.attachments, raise.attachments, "what it brings is left as it named it");
        for at in [format!("\u{feff}{id}"), format!("{id}\u{feff}"), format!(" \u{feff}pill-att://{id}")] {
            for kind in ["picture", "file"] {
                let brought: Attachment = serde_json::from_value(json!({ "kind": kind, "at": at })).unwrap();
                assert!(brought.check().unwrap_err().contains("U+FEFF"), "{at:?}");
            }
            let block: ReviewBlock = serde_json::from_value(json!({ "kind": "media", "src": at })).unwrap();
            assert!(block.check().unwrap_err().contains("U+FEFF"), "{at:?}");
        }
    }

    /// What an ask in the record shows as files is found in every place it
    /// shows one, and in none of its words.
    #[test]
    fn an_asks_files_are_never_what_its_words_name() {
        let att = |n: u8| format!("pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA{n}");
        let words = "pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let mut ask: crate::ask::Ask = serde_json::from_value(json!({
            "id": "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV",
            "title": words,
            "state": "open",
            "raised": { "at": 1, "by": { "kind": "hub" } },
            "brief": { "context": words },
            "context": words,
            "blocks": [
                { "kind": "media", "src": att(1), "title": words, "caption": words, "alt": words },
                { "kind": "gallery", "caption": words, "items": [{ "src": att(2) }] },
                { "kind": "compare", "items": [{ "label": words, "block": { "kind": "html_view", "path": att(3) } }, { "label": "B", "block": { "kind": "html_view", "html": words } }] },
                { "kind": "quote", "text": words },
                { "kind": "code", "text": words, "path": words },
                { "kind": "diff", "path": words, "before": words, "after": words },
                { "kind": "link", "url": "https://example.com", "title": words, "note": words },
            ],
            "parts": [{ "id": "p1", "spec": { "kind": "choice", "question": words, "options": [{ "id": "a", "label": words, "consequence": words, "blocks": [{ "kind": "media", "src": att(4) }] }] }, "blocks": [{ "kind": "media", "src": att(5) }] }],
            "attachments": [{ "kind": "picture", "at": att(6) }, { "kind": "file", "at": att(7), "title": words, "note": words }, { "kind": "link", "at": words, "title": words, "note": words }],
            "rev": 1,
            "created_rev": 1,
        }))
        .unwrap();
        let mut found = ask.files_mut().kept_refs().attachments;
        found.sort_unstable();
        assert_eq!(found, (1..=7).map(att).collect::<Vec<_>>());
    }

    /// An update's blocks and the parts it adds or rewrites are named as
    /// kept too; as sent, what the hub kept is left out; a caller's
    /// `kept_media` is never in the tool's schema.
    #[test]
    fn an_update_is_named_as_kept_and_sent_as_its_caller_sent_it() {
        let mut update: AskUpdate = serde_json::from_value(json!({
            "ask": "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV",
            "reason": "New shots",
            "blocks": [{ "kind": "gallery", "items": [{ "src": "s/1.png" }] }],
            "add_parts": [{ "kind": "choice", "question": "Ship?", "options": [{ "id": "y", "label": "Yes", "consequence": "Ships." }], "blocks": [{ "kind": "media", "src": "s/2.png" }] }],
        }))
        .unwrap();
        let paths: Vec<String> = update.files_mut().named().into_iter().map(|(p, ..)| p).collect();
        assert_eq!(paths, ["s/1.png", "s/2.png"]);
        let original = update.clone();
        update.kept_media = vec![kept("s/1.png", false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA1", "1.png", "image/png")];
        assert_eq!(*Command::AskUpdate(update.clone()).as_sent(), Command::AskUpdate(original));
        let named = update.with_kept_media();
        let Some(blocks) = &named.blocks else { panic!() };
        let ReviewBlock::Gallery(gallery) = &blocks[0] else { panic!() };
        assert_eq!((gallery.items[0].src.as_str(), gallery.items[0].title.as_str()), ("pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA1", "1.png"));
        let ReviewBlock::Media(two) = &named.add_parts[0].blocks[0] else { panic!() };
        assert_eq!(two.src, "s/2.png");
        let schema = serde_json::to_string(&schemars::schema_for!(AskRaise)).unwrap() + &serde_json::to_string(&schemars::schema_for!(AskUpdate)).unwrap();
        assert!(!schema.contains("kept_media"), "the hub's alone: never offered to a caller");
    }

    /// The kind the hub stamps on a `vault_unlock` part is its own: as sent,
    /// an ask raised or updated is its caller's, stamped or not, whichever
    /// kind it was, with files kept of it or none; and nothing else of the
    /// part is left out.
    #[test]
    fn an_unlocks_stamped_kind_is_left_out_of_an_ask_as_sent() {
        use crate::vault::SecretKind;
        let unlock = |secret: &str| json!({ "id": secret, "kind": "vault_unlock", "secret": secret, "action": "secret_env", "reason": "Sign in", "target": "a-job" });
        let stamp = |part: &mut NewPart, kind: SecretKind| {
            if let crate::ask::PartSpec::VaultUnlock { secret_kind, .. } = &mut part.spec {
                *secret_kind = Some(kind);
            }
        };
        let text = json!({ "id": "why", "kind": "text", "question": "Why?" });
        let raise: AskRaise = serde_json::from_value(json!({ "title": "The vault", "parts": [text, unlock("GH_LOGIN"), unlock("DEPLOY_KEY")] })).unwrap();
        let update: AskUpdate = serde_json::from_value(json!({ "ask": "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV", "reason": "The key too", "add_parts": [unlock("DEPLOY_KEY")], "replace_parts": [unlock("GH_LOGIN")] })).unwrap();
        for command in [Command::AskRaise(raise.clone()), Command::AskUpdate(update.clone())] {
            assert!(matches!(command.as_sent(), std::borrow::Cow::Borrowed(_)), "nothing filled in: {command:?}");
        }
        let media = vec![kept("s/1.png", false, "att_01ARZ3NDEKTSV4RRFFQ69G5FA1", "1.png", "image/png")];
        for kind in SecretKind::ALL {
            for kept_media in [vec![], media.clone()] {
                // One part stamped is enough, whichever it is.
                for at in [1, 2] {
                    let mut stamped = AskRaise { kept_media: kept_media.clone(), ..raise.clone() };
                    stamp(&mut stamped.parts[at], kind);
                    assert_ne!(stamped, raise);
                    assert_eq!(*Command::AskRaise(stamped).as_sent(), Command::AskRaise(raise.clone()), "{kind:?} {at}");
                }
                for (add, replace) in [(true, false), (false, true), (true, true)] {
                    let mut stamped = AskUpdate { kept_media: kept_media.clone(), ..update.clone() };
                    for part in stamped.add_parts.iter_mut().filter(|_| add).chain(stamped.replace_parts.iter_mut().filter(|_| replace)) {
                        stamp(part, kind);
                    }
                    assert_ne!(stamped, update);
                    assert_eq!(*Command::AskUpdate(stamped).as_sent(), Command::AskUpdate(update.clone()), "{kind:?} {add} {replace}");
                }
            }
        }
    }

    /// An ask raised and a notice posted take the deliverables they arrive
    /// with, said flat and short; left out, null or empty they are the
    /// command as it was, byte for byte.
    #[test]
    fn an_ask_and_a_notice_take_deliverables_and_say_nothing_of_none() {
        let id = "del_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let ask = |extra: Value| {
            let mut args = json!({ "title": "Ship it?", "parts": [] });
            args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            serde_json::from_value::<AskRaise>(args).unwrap()
        };
        let notice = |extra: Value| {
            let mut args = json!({ "text": "Shipped" });
            args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            serde_json::from_value::<NoticePost>(args).unwrap()
        };
        for none in [json!({}), json!({ "deliverables": null }), json!({ "deliverables": [] })] {
            assert!(serde_json::to_value(ask(none.clone())).unwrap().get("deliverables").is_none(), "{none}");
            assert!(serde_json::to_value(notice(none.clone())).unwrap().get("deliverables").is_none(), "{none}");
        }
        let given = json!({ "deliverables": [{ "deliverable": id, "title": "The plan" }] });
        let (raised, posted) = (ask(given.clone()), notice(given.clone()));
        assert_eq!((&raised.deliverables, raised.deliverables[0].deliverable.as_str()), (&posted.deliverables, id));
        assert_eq!(serde_json::to_value(&raised).unwrap()["deliverables"], given["deliverables"]);
        assert_eq!(*Command::AskRaise(raised.clone()).as_sent(), Command::AskRaise(raised), "as its caller sent it");
        for name in ["ask.raise", "notice.post"] {
            let spec = registry().into_iter().find(|spec| spec.name == name).unwrap();
            let field = &spec.args["properties"]["deliverables"];
            assert_eq!((&field["type"], &field["items"]["type"]), (&json!("array"), &json!("object")), "{name}: {field}");
            let said = field["description"].as_str().unwrap();
            // Typed on a notice; in words on an ask, which is held to 4 KiB as sent.
            if name == "notice.post" {
                assert_eq!(field["items"]["required"], json!(["deliverable"]), "{field}");
                for wanted in ["deliverable", "revision", "compare_from", "title", "summary"] {
                    assert!(field["items"]["properties"].get(wanted).is_some(), "{wanted}: {field}");
                }
            } else {
                assert!(said.contains("{deliverable,revision?,compare_from?,title?,summary?}"), "{said}");
            }
            assert!(said.to_lowercase().contains(&format!("at most {}", crate::DELIVERABLE_REFS_MOST)) && said.contains("`deliverable_commit`"), "{name}: {said}");
            for never in ["$ref", "oneOf", "$defs"] {
                assert!(!field.to_string().contains(never), "{name}: {field}");
            }
        }
    }

    /// The project an ask is raised in is the hub's alone: never offered in
    /// the tool's schema, left out when none, and (the hub's same intent
    /// each try) kept as sent.
    #[test]
    fn an_asks_project_is_the_hubs_never_in_the_schema_and_kept_as_sent() {
        let schema = serde_json::to_value(schemars::schema_for!(AskRaise)).unwrap();
        let properties = schema.get("properties").and_then(serde_json::Value::as_object).expect("AskRaise's schema names its properties");
        assert!(properties.contains_key("title") && properties.contains_key("thread"), "{properties:?}");
        assert!(!properties.contains_key("project"), "the hub's alone: never offered to a caller");
        let mut raise: AskRaise = serde_json::from_value(json!({ "title": "Confirm", "parts": [] })).unwrap();
        assert_eq!(raise.project, None);
        assert!(serde_json::to_value(&raise).unwrap().get("project").is_none(), "left out when none");
        let project: ProjectId = "prj_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        raise.project = Some(project.clone());
        let wire = serde_json::to_value(&raise).unwrap();
        assert_eq!(wire.get("project"), Some(&json!(project)));
        assert_eq!(serde_json::from_value::<AskRaise>(wire).unwrap().project, Some(project));
        let command = Command::AskRaise(raise);
        assert!(matches!(command.as_sent(), std::borrow::Cow::Borrowed(_)), "the hub's same intent each try: kept as sent");
    }

    /// Where the harness that asks for a helper is, and on which machine: left
    /// out where not known, so a command kept from before reads, and is written,
    /// as it was.
    #[test]
    fn a_helper_wanted_from_before_says_nothing_of_where_it_was_asked_from() {
        let parent = "thr_01JD0000000000000000000001";
        let old = json!({ "parent": parent, "title": "Helps" });
        let wanted: HelperWanted = serde_json::from_value(old).unwrap();
        assert_eq!((wanted.caller_in_vm, &wanted.caller_node), (None, &None));
        let written = serde_json::to_value(&wanted).unwrap();
        assert!(written.get("caller_in_vm").is_none() && written.get("caller_node").is_none(), "{written}");
        let node: NodeId = "nod_01JD0000000000000000000001".parse().unwrap();
        for in_vm in [true, false] {
            let said = HelperWanted { caller_in_vm: Some(in_vm), caller_node: Some(node.clone()), ..wanted.clone() };
            let written = serde_json::to_value(&said).unwrap();
            assert_eq!((&written["caller_in_vm"], &written["caller_node"]), (&json!(in_vm), &json!(node)));
            assert_eq!(serde_json::from_value::<HelperWanted>(written).unwrap(), said);
        }
    }

    /// Where a run was asked for from is the hub's weighing of it then, another
    /// maybe when it is asked again: left out as sent, and the question is the same
    /// as one a hub from before this kept. Never where that is an Isolated VM: that
    /// and its machine stay, so nothing let start outside one answers for it.
    #[test]
    fn a_helper_wanted_is_as_sent_without_where_it_was_asked_from_but_from_a_vm() {
        let node = |n: u8| -> NodeId { format!("nod_01JD000000000000000000000{n}").parse().unwrap() };
        let wanted = |caller_in_vm: Option<bool>, caller_node: Option<NodeId>| {
            let old: HelperWanted = serde_json::from_value(json!({ "parent": "thr_01JD0000000000000000000001", "title": "Helps" })).unwrap();
            Command::HubHelperWanted(HelperWanted { caller_in_vm, caller_node, ..old })
        };
        let before = wanted(None, None);
        assert!(matches!(before.as_sent(), std::borrow::Cow::Borrowed(_)));
        for (in_vm, on) in [(None, Some(node(1))), (Some(false), Some(node(1))), (Some(false), Some(node(2))), (Some(false), None)] {
            assert_eq!(*wanted(in_vm, on.clone()).as_sent(), before, "{in_vm:?} on {on:?}");
        }
        for on in [Some(node(1)), Some(node(2)), None] {
            let from_vm = wanted(Some(true), on);
            assert!(matches!(from_vm.as_sent(), std::borrow::Cow::Borrowed(_)), "kept whole: {from_vm:?}");
            assert_ne!(*from_vm.as_sent(), before);
        }
        assert_ne!(*wanted(Some(true), Some(node(1))).as_sent(), *wanted(Some(true), Some(node(2))).as_sent());
    }
}
