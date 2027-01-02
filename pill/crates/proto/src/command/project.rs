//! Commands on projects, outcomes, items, playbooks, holds, things, rules, roles and models.

use super::*;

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

pub(super) fn manual() -> ClosesOn {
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

pub(super) fn default_lease() -> Millis {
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

// --------------------------------------------------------------------- rule

pub(super) fn plain_rule() -> RuleKind {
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
