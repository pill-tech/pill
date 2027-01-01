//! The settings that keep accounts and machines in shape: an account's
//! models and its member's caps, how the gateway routes among accounts,
//! each node's own skills and MCP servers, and the hub's own machine.
//!
//! The hub never runs a thread (`PlaceKind::takes_threads`). The machine it
//! is on runs threads only as a node of its own, a place of kind `node`
//! that is `here`, which `workspace.set_hub_node` switches on or off; `workspace.move_hub`
//! records a move of the hub to another server, under way until the new
//! hub takes over.

use std::collections::{BTreeMap, BTreeSet};

use pill_proto::command::*;
use pill_proto::*;
use rusqlite::OptionalExtension;
use serde_json::json;

use super::named;
use crate::ctx::{self, invalid, Ctx, R};

fn skipped(reason: &str) -> R<Output> {
    Ok(Output::Skipped { reason: reason.into() })
}

fn base_url(address: &str) -> R<()> {
    let base = address.trim();
    if !(base.starts_with("https://") || base.starts_with("http://")) || base.contains(char::is_whitespace) {
        return invalid("an account's address is a base URL, such as https://models.example/v1");
    }
    Ok(())
}

// ------------------------------------------------------------- accounts

/// Changes an account; a model it is now to serve that the record does not
/// have is added first, so a supported model is added in one step. One it
/// did not serve before has its efforts and speeds at once, as one turned
/// on by itself does (`account.set_model`).
pub(crate) fn account_update(ctx: &mut Ctx, a: &AccountUpdate) -> R<Output> {
    let row: Account = ctx.need(&a.account)?;
    super::account::not_leased(&row)?;
    if let Some(models) = &a.models {
        super::account::no_hand_added(&row, models.keys().map(String::as_str))?;
    }
    if row.api.is_none() {
        return apply_account_update(ctx, a);
    }
    // An API provider's address, wire and key are its own command's: there
    // they are checked against its preset, and a new key forgets how the
    // old one fared. Its models are checked as that command checks them.
    let differs = |given: &Option<String>, now: &str| given.as_deref().is_some_and(|g| g.trim() != now);
    for (given, now, what) in [(&a.address, row.address.as_str(), "base URL"), (&a.format, row.format.as_str(), "wire"), (&a.credential, row.credential.as_str(), "key")] {
        if differs(given, now) {
            return invalid(format!("`{}` is an API provider: change its {what} with api_provider.update", row.name));
        }
    }
    let models = match &a.models {
        Some(models) => {
            let only = super::account::harness_only_models(ctx, &row)?;
            Some(super::account::api_models_beside(models, &|m| only.contains(m))?)
        }
        None => None,
    };
    let update = AccountUpdate { address: None, format: None, credential: None, models, ..a.clone() };
    apply_account_update(ctx, &update)
}

/// Changes an account as asked, with no check of who it is: the command's
/// own path (`account_update`) and the API provider commands come here.
pub(crate) fn apply_account_update(ctx: &mut Ctx, a: &AccountUpdate) -> R<Output> {
    let mut row: Account = ctx.need(&a.account)?;
    let before = row.clone();
    let mut changed = serde_json::Map::new();
    if let Some(plan) = a.plan.as_deref().map(str::trim).filter(|p| *p != row.plan) {
        row.plan = plan.to_owned();
        changed.insert("plan".into(), json!(row.plan));
    }
    if let Some(format) = &a.format {
        named(format, "the format an account speaks")?;
        let format = pill_proto::request_format(format);
        if format != row.format {
            row.format = format;
            // An API provider's wire follows its format.
            if let (Some(api), Some(wire)) = (row.api.as_mut(), pill_proto::api::ApiWire::of_format(&row.format)) {
                api.wire = wire;
            }
            changed.insert("format".into(), json!(row.format));
        }
    }
    if let Some(address) = &a.address {
        base_url(address)?;
        if address.trim() != row.address {
            row.address = address.trim().to_owned();
            changed.insert("address".into(), json!(row.address));
        }
    }
    if let Some(credential) = &a.credential {
        if row.serves.own_turns() && !credential.trim().is_empty() {
            return invalid("the harness on its node holds this sign-in; the hub keeps no credential for it");
        }
        if row.kind == AccountKind::Key && credential.trim().is_empty() {
            return invalid("a key account names the credential its key is kept under");
        }
        if credential.trim() != row.credential {
            may_name(ctx, &row, credential.trim())?;
            row.credential = credential.trim().to_owned();
            changed.insert("credential".into(), json!(row.credential));
        }
    }
    if let Some(by_use) = a.billed_by_use.filter(|b| *b != row.billed_by_use) {
        row.billed_by_use = by_use;
        changed.insert("billed_by_use".into(), json!(by_use));
    }
    let mut linked = ModelsSwap::default();
    if let Some(models) = &a.models {
        // The member's own list: a model the catalog has off that is there
        // only because a harness turned it on for itself (a list read back
        // from what the account serves) is not the member's to switch on
        // for every harness, so the catalog never follows it.
        // Each name as the account keeps it (trimmed, its id there or its
        // own name) before anything is compared or followed: a name with a
        // stray space is the model it names, never a new one.
        let as_served = |list: &BTreeMap<String, String>| -> BTreeMap<String, String> {
            list.iter()
                .map(|(m, id)| {
                    let (m, id) = (m.trim(), id.trim());
                    (m.to_owned(), if id.is_empty() { m.to_owned() } else { id.to_owned() })
                })
                .collect()
        };
        // Trimmed only: an empty id stays empty, so the catalog keeps the
        // id it has for a model (`Catalog::follow`).
        let trimmed: BTreeMap<String, String> = models.iter().map(|(m, id)| (m.trim().to_owned(), id.trim().to_owned())).collect();
        let models = &trimmed;
        let wanted = super::account::harness_wanted_models(ctx, &row, &row.catalog)?;
        let harness_only = |model: &String| wanted.contains_key(model) && row.catalog.models.get(model).is_some_and(|m| !m.enabled);
        let members: BTreeMap<String, String> = models.iter().filter(|(m, _)| !harness_only(m)).map(|(m, id)| (m.clone(), id.clone())).collect();
        // Whether the member's list itself differs from what the account
        // serves for every harness: a model it leaves out may still be
        // served, for a harness that turned it on for itself, and the
        // provider's own switch must follow the member all the same.
        let members_served: BTreeMap<String, String> = row.models.iter().filter(|(m, _)| !harness_only(m)).map(|(m, id)| (m.clone(), id.clone())).collect();
        let members_changed = as_served(&members) != members_served;
        // Its catalog follows the member's list: what is no longer served is
        // off (found at its provider) or gone (named by hand).
        let mut catalog = row.catalog.clone();
        let follows = !row.catalog.models.is_empty() || row.api.is_some();
        if follows {
            if catalog.models.is_empty() {
                catalog = pill_proto::catalog::Catalog { discovery: catalog.discovery.take(), ..Default::default() };
            }
            // One named by hand that the member's list leaves out is gone
            // from the catalog, unless a harness turned it on for itself:
            // then it stays, off, as theirs to keep, and counts among those
            // named by hand. One more of those than there may be is refused,
            // with nothing of the change kept; one the account serves already
            // with no room in its catalog (`model.update` gave it) is no more
            // than there was, so a list read back is taken as it is.
            let keep: BTreeSet<String> = wanted.keys().cloned().collect();
            let fit = catalog.follow_keeping(&members, &row.format, &keep);
            let taken = |model: &String| catalog.models.get(model).is_some_and(|m| m.enabled && !m.learned_hidden);
            if !fit && members.keys().any(|m| !row.models.contains_key(m) && !taken(m)) {
                return invalid(format!("an account has at most {} custom models", pill_proto::catalog::CATALOG_MOST));
            }
        }
        // What it serves: the member's list, and what each harness on it
        // wants for itself whether the list named it or not.
        let mut serving = members;
        serving.extend(super::account::harness_wanted_models(ctx, &row, &catalog)?);
        linked = swap_models(ctx, &mut row, &serving)?;
        if linked.changed || members_changed {
            if follows && catalog != row.catalog {
                row.catalog = catalog;
                changed.insert("models".into(), json!(row.models.keys().collect::<Vec<_>>()));
            }
            if linked.changed {
                changed.insert("models".into(), json!(row.models.keys().collect::<Vec<_>>()));
            }
        }
    }
    if changed.is_empty() {
        return skipped("it is that already");
    }
    ctx.put(&mut row)?;
    link_models(ctx, &row.name, &linked)?;
    ctx.emit(EventKind::AccountUpdated, ctx::row_ref(&row), serde_json::Value::Object(changed));
    if row.models != before.models || row.catalog != before.catalog {
        super::account::let_go_of_models(ctx, &before)?;
        super::account::seed_efforts(ctx, &before.name, Some(&before), true)?;
        super::account::migrate_direct_antigravity(ctx, &before.name, &before)?;
    }
    Ok(Output::Done)
}

/// What a change to an account's `models` took on and let go of.
#[derive(Default)]
pub(crate) struct ModelsSwap {
    pub changed: bool,
    new: Vec<String>,
    gone: Vec<String>,
}

/// Puts `models` on the account as what it serves, each name checked; a
/// model the record does not have yet is added first. Its catalog is left
/// as it is: the caller puts the row, then `link_models`.
pub(crate) fn swap_models(ctx: &mut Ctx, row: &mut Account, models: &BTreeMap<String, String>) -> R<ModelsSwap> {
    let mut next = BTreeMap::new();
    for (model, there) in models {
        named(model, "a model's name")?;
        let model = model.trim().to_owned();
        let there = there.trim();
        next.insert(model.clone(), if there.is_empty() { model.clone() } else { there.to_owned() });
    }
    if next == row.models {
        return Ok(ModelsSwap::default());
    }
    add_missing_models(ctx, next.keys())?;
    let gone = row.models.keys().filter(|m| !next.contains_key(*m)).cloned().collect();
    let new = next.keys().filter(|m| !row.models.contains_key(*m)).cloned().collect();
    row.models = next;
    Ok(ModelsSwap { changed: true, new, gone })
}

/// The model rows follow a swap: each lists the accounts that serve it.
pub(crate) fn link_models(ctx: &mut Ctx, account: &str, swap: &ModelsSwap) -> R<()> {
    for model in &swap.new {
        super::account::serves_model(ctx, model, account)?;
    }
    for model in &swap.gone {
        super::account::serves_model_no_longer(ctx, model, account)?;
    }
    Ok(())
}

/// An account's `models` set to what its catalog has on, the catalog left
/// as it is (a model turned off stays in it, with what it can do), and the
/// model rows linked. The row is put; says whether `models` changed.
pub(crate) fn sync_account_models(ctx: &mut Ctx, row: &mut Account, models: &BTreeMap<String, String>) -> R<bool> {
    let swap = swap_models(ctx, row, models)?;
    ctx.put(row)?;
    link_models(ctx, &row.name, &swap)?;
    if swap.changed {
        ctx.emit(EventKind::AccountUpdated, ctx::row_ref(row), json!({ "models": row.models.keys().collect::<Vec<_>>() }));
    }
    Ok(swap.changed)
}

/// Whether `account` may name the credential `name`: never a channel's
/// secret or a Git account's, and, for a sign-in, never one another account
/// names (a sign-in's token is its own, and renewing it for one would sign
/// the other out). Key accounts may share a key. What the hub keeps under
/// the name is checked by the hub before the record sees the command.
pub(crate) fn may_name(ctx: &Ctx, account: &Account, name: &str) -> R<()> {
    if name.is_empty() {
        return Ok(());
    }
    if let Some(channel) = ctx.list::<Channel>("1", &[])?.into_iter().find(|c| c.secrets.iter().any(|s| s.secret_ref.trim() == name)) {
        return invalid(format!("`{name}` is the channel `{}`'s secret: an account names a credential of its own", channel.name));
    }
    if let Some(git) = ctx.list::<GitAccount>("1", &[])?.into_iter().find(|g| matches!(&g.sign_in, GitSignIn::App { secret_ref, .. } if secret_ref.trim() == name)) {
        return invalid(format!("`{name}` is the Git account {}@{}'s secret: an account names a credential of its own", git.login, git.host));
    }
    let others: Vec<Account> = ctx
        .list::<Account>("1", &[])?
        .into_iter()
        .filter(|a| a.name != account.name && a.credential.trim() == name)
        .collect();
    if let Some(other) = others.iter().find(|a| account.kind == AccountKind::SignIn || a.kind == AccountKind::SignIn) {
        return invalid(format!("`{name}` is the account `{}`'s credential, and a sign-in's is its own: name another", other.name));
    }
    Ok(())
}

/// Adds each model the record does not have yet, with no names of its own
/// and no accounts: the account that serves it is put on it after.
pub(crate) fn add_missing_models<'a>(ctx: &mut Ctx, models: impl Iterator<Item = &'a String>) -> R<()> {
    for model in models {
        let model = model.trim();
        named(model, "a model's name")?;
        if ctx.get::<Model>(model)?.is_none() {
            super::setup::model_add_by(ctx, &ModelAdd { name: model.to_owned(), names: ModelNames::default(), efforts: Vec::new(), accounts: Vec::new() }, None)?;
        }
    }
    Ok(())
}

// ------------------------------------------------- a node's skills and MCPs

/// The node a command names: a paired node or a place that is a node.
enum Target {
    Node(Box<Node>),
    Place(Box<Place>),
}

fn target(ctx: &Ctx, node: &Option<NodeId>, place: &Option<PlaceId>) -> R<Target> {
    match (node, place) {
        (Some(node), None) => {
            let row: Node = ctx.need(node.as_str())?;
            if row.revoked {
                return invalid(format!("{} is revoked", row.name));
            }
            // A node a place runs its threads on is that place: one machine
            // has one list, the place's.
            if let Some(place) = place_of_node(ctx, node)? {
                return Ok(Target::Place(Box::new(place)));
            }
            Ok(Target::Node(Box::new(row)))
        }
        (None, Some(place)) => {
            let row: Place = ctx.need(place.as_str())?;
            if row.kind != PlaceKind::Node {
                return invalid(format!("{} is not a node: skills and MCP servers are a node's, and the hub runs no thread", row.name));
            }
            Ok(Target::Place(Box::new(row)))
        }
        _ => invalid("name one node: `node` for a paired node, or `place` for a place that is a node"),
    }
}

/// The place whose threads a paired node runs, if one names it.
pub(crate) fn place_of_node(ctx: &Ctx, node: &NodeId) -> R<Option<Place>> {
    Ok(ctx.list::<Place>("1", &[])?.into_iter().find(|p| p.node.as_ref() == Some(node)))
}

fn distinct<'a>(names: impl Iterator<Item = &'a str>, what: &str) -> R<()> {
    let mut seen = BTreeSet::new();
    for name in names {
        named(name, what)?;
        if !seen.insert(name.trim()) {
            return invalid(format!("`{}` is named twice", name.trim()));
        }
    }
    Ok(())
}

fn tools_set(ctx: &mut Ctx, target: Target, skills: Option<Vec<NodeSkill>>, servers: Option<Vec<McpServer>>) -> R<Output> {
    let what = if skills.is_some() { "skills" } else { "mcp_servers" };
    match target {
        Target::Node(mut row) => {
            if skills.as_ref().is_some_and(|s| *s == row.skills) || servers.as_ref().is_some_and(|s| *s == row.mcp_servers) {
                return skipped("it is that already");
            }
            if let Some(skills) = skills {
                row.skills = skills;
            }
            if let Some(servers) = servers {
                row.mcp_servers = servers;
            }
            ctx.put(&mut *row)?;
            ctx.emit(EventKind::NodeToolsSet, ctx::row_ref(&*row), json!({ "set": what, "skills": row.skills.len(), "mcp_servers": row.mcp_servers.len() }));
        }
        Target::Place(mut row) => {
            if skills.as_ref().is_some_and(|s| *s == row.skills) || servers.as_ref().is_some_and(|s| *s == row.mcp_servers) {
                return skipped("it is that already");
            }
            if let Some(skills) = skills {
                row.skills = skills;
            }
            if let Some(servers) = servers {
                row.mcp_servers = servers;
            }
            ctx.put(&mut *row)?;
            ctx.emit(EventKind::NodeToolsSet, ctx::row_ref(&*row), json!({ "set": what, "skills": row.skills.len(), "mcp_servers": row.mcp_servers.len() }));
        }
    }
    Ok(Output::Done)
}

/// What `node.set_skills` refuses for its own fields, the member's yes or
/// not: a skill named twice, and an address with a user name, token or
/// password in it, or one cut from such an address (`***`, as the hub cuts
/// a kept one at start): an `ssh://` or `user@host:` one cut reads as a
/// plain user name, so it is refused as its `https://` kind is, whether
/// given back with the rest of a machine's skills or applied by a yes to an
/// ask raised before it was cut. Checked too when a thread proposes it
/// (`setting::proposal_checked`), before any ask: the ask keeps the command
/// as it is written, its address cut.
pub(crate) fn node_set_skills_checked(a: &NodeSetSkills) -> R<()> {
    distinct(a.skills.iter().map(|s| s.name.as_str()), "a skill's name")?;
    // A user name, token or password in a git address would be on the
    // node's `git clone` command line, in the clone's `.git/config` and in
    // the record: refused, in every spelling git takes, and never repeated
    // in the refusal.
    if let Some(skill) = a.skills.iter().find(|s| pill_proto::userinfo::has_userinfo(&s.from) || pill_proto::userinfo::has_redacted_userinfo(&s.from)) {
        return invalid(format!(
            "`{}` comes from an address with a user name, token or password in it ({}): give it without them, and let git sign in with its credential helper, or use an SSH address",
            skill.name.trim(),
            pill_proto::userinfo::redact_address(skill.from.trim())
        ));
    }
    Ok(())
}

pub(crate) fn node_set_skills(ctx: &mut Ctx, a: &NodeSetSkills) -> R<Output> {
    ctx.owner("node.set_skills", "sets a machine's skills")?;
    node_set_skills_checked(a)?;
    let t = target(ctx, &a.node, &a.place)?;
    let skills = a.skills.iter().map(|s| NodeSkill { name: s.name.trim().to_owned(), from: s.from.trim().to_owned(), on: s.on, projects: projects_of(&s.projects) }).collect();
    tools_set(ctx, t, Some(skills), None)
}

/// A skill's address, or an MCP server's, with a user name, token or
/// password in it, kept by a hub from before they were refused
/// (`node_set_skills`, `node_set_mcp_servers`), cut each time the hub
/// starts (`hub.connection_found`): the user part said as `***`
/// ([`pill_proto::userinfo::redact_address`]; an MCP server's command line
/// is left as it is, [`pill_proto::userinfo::redact_mcp_target`]), wherever
/// the record keeps it.
///
/// - Every node's and place's row, revoked ones too. The skill or server
///   stays as it was otherwise (its name, on or off, its projects), so the
///   member sees it and gives its address again without the secret; the
///   node refuses it as it is. Each row is written again, with a new
///   revision, so a screen holding it is sent the cut one, and each node
///   its settings without it. The event says how many were cut, never
///   what.
/// - Every removed one (`gone`): the record keeps it, and a copy of the
///   record (`VACUUM INTO`) carries it. Its body alone is written again: no
///   revision, no event, for a row nobody is shown.
/// - Every ask about a `node.set_skills` or `node.set_mcp_servers` a thread
///   proposed, open or removed: its command, and the words and blocks the
///   member was shown, which quote the addresses as they were.
///
/// One already cut is left as it is, so a later start changes nothing. How
/// many rows changed.
///
/// Each read is by a word over the whole row (`instr`), on purpose: it runs
/// once a start, over nodes and places (one row a machine) and asks, and an
/// address may be anywhere in a row (an ask's command is in one of its
/// `parts`, at no fixed place), so no index on one expression finds them
/// all, and one this scrub missed would keep a secret.
pub(crate) fn scrub_tool_userinfo(ctx: &mut Ctx) -> R<usize> {
    let mut known = KnownAddresses::default();
    let mut changed = 0;
    for mut row in ctx.list::<Node>("instr(body, '@') > 0", &[])? {
        let (skills, servers) = (known.cut(&mut row.skills), known.cut_servers(&mut row.mcp_servers));
        if skills + servers == 0 {
            continue;
        }
        ctx.put(&mut row)?;
        ctx.emit(EventKind::NodeToolsSet, ctx::row_ref(&row), scrubbed_tools(skills, servers, row.skills.len(), row.mcp_servers.len()));
        changed += 1;
    }
    for mut row in ctx.list::<Place>("instr(body, '@') > 0", &[])? {
        let (skills, servers) = (known.cut(&mut row.skills), known.cut_servers(&mut row.mcp_servers));
        if skills + servers == 0 {
            continue;
        }
        ctx.put(&mut row)?;
        ctx.emit(EventKind::NodeToolsSet, ctx::row_ref(&row), scrubbed_tools(skills, servers, row.skills.len(), row.mcp_servers.len()));
        changed += 1;
    }
    for kind in [RowKind::Node, RowKind::Place] {
        changed += rewrite_removed(ctx, kind, "instr(body, '@') > 0", |body| {
            let skills = known.cut_skills_in(body.get_mut("skills"));
            let servers = known.cut_servers_in(body.get_mut("mcp_servers"));
            skills | servers
        })?;
    }
    // Asks last: the addresses cut above are found in their words too.
    let about_tools = "instr(body, '\"node.set_skills\"') > 0 OR instr(body, '\"node.set_mcp_servers\"') > 0";
    for (id, body) in bodies(ctx, RowKind::Ask, "gone = 0", about_tools)? {
        let Ok(mut body) = serde_json::from_str::<serde_json::Value>(&body) else { continue };
        let parts = known.cut_ask(&mut body);
        if parts == 0 {
            continue;
        }
        // Written as a row, with an event, so the start moves the record's
        // revision on even when nothing else changed: a screen holding the
        // open ask, and Memory's index of it, are sent the cut one. The
        // event says how many parts were cut, never what. One that no
        // longer reads as an ask is written back as it is, cut.
        match serde_json::from_value::<Ask>(body.clone()) {
            Ok(mut ask) => {
                ctx.put(&mut ask)?;
                ctx.emit(EventKind::AskUpdated, ctx::row_ref(&ask), json!({ "by": ctx.actor, "reason": "an address it quoted with a user name, token or password in it was cut", "scrubbed": parts }));
            }
            Err(_) => {
                write_body(ctx, RowKind::Ask, &id, &body)?;
                // Not through `Ctx::put`, so Memory's index is told here: a
                // document an earlier hub made of it, uncut, goes.
                crate::curated::on_put(ctx.conn, RowKind::Ask, &id, &body.to_string(), ctx.now)?;
            }
        }
        changed += 1;
    }
    changed += rewrite_removed(ctx, RowKind::Ask, about_tools, |body| known.cut_ask(body) > 0)?;
    Ok(changed)
}

/// A job's text fields a key may be in.
const JOB_TEXTS: [&str; 3] = ["command", "log", "output_tail"];

/// Those of what its events tell.
const EVENT_TEXTS: [&str; 2] = ["command", "reason"];

/// The events that tell one: `job.started` names a thread and a placement,
/// and `project.sandbox_job_failed`, a project's, the job's id alone.
const EVENT_KINDS: [EventKind; 2] = [EventKind::JobAsked, EventKind::JobEnded];

/// The states of a job that is over, as its row keeps them
/// ([`JobState::ended`]): any other keeps its command, which is what runs.
const ENDED_STATES: [&str; 3] = ["done", "failed", "stopped"];

/// What of `column` (a row's body, an event's detail, as kept) may hold a
/// link's key, a sandbox's own token or an address's user part: a wide net,
/// each it finds then decided by the cut itself. `LIKE` takes either case.
///
/// A sandbox's token is told by its name (`ASCII_TOKEN`), or, where it
/// stands alone, as any JWT is: two parts, each starting `eyJ`, a dot
/// between them. JSON keeps both as they are written. What opens a private
/// preview is told by the name of its header or its cookie, and the token an
/// `Authorization` carries by that and its scheme, `Bearer` or `FlyV1`.
///
/// A link's `/d/` may have each of its slashes written its own way (`/`,
/// `%2F`, or `\/`, whose `\` JSON keeps as `\\`): every pair is looked for.
/// Before the `d` a `\/` ends in `/`, so it needs no pair of its own.
fn may_hold_a_key(column: &str) -> String {
    let mut likes = vec![r"%\_token=%".to_owned(), r"%\_token\%3d%".to_owned(), r"%\%5ftoken%".to_owned(), "%://%@%".to_owned(), r"%ascii\_token%".to_owned(), "%eyj%.eyj%".to_owned()];
    likes.extend(["%x-blaxel-preview-token%", "%x-daytona-preview-token%", "%e2b-traffic-access-token%", r"%\_\_host-hsbx\_ep%"].map(str::to_owned));
    likes.extend(["%authorization%bearer%", "%authorization%flyv1%"].map(str::to_owned));
    for before in ["/", r"\%2f"] {
        for after in ["/", r"\%2f", r"\\"] {
            likes.push(format!("%{before}d{after}%"));
        }
    }
    likes.iter().map(|like| format!(r"{column} LIKE '{like}' ESCAPE '\'")).collect::<Vec<_>>().join(" OR ")
}

/// A link's key (a sandbox preview's, a file download's), a sandbox's own
/// token or an address's user part an earlier hub kept of a job, cut each
/// time the hub starts (`hub.connection_found`) as a job's end cuts it now
/// ([`pill_proto::link_tokens::redact`]):
///
/// - An ended job's command, reason and output tail. A queued or running
///   one keeps its command: it is what runs, and its end cuts it.
/// - What the history tells of any job (`job.asked`'s command,
///   `job.ended`'s reason), which an earlier hub wrote with the key whole:
///   read from the events themselves, for a job let go of
///   ([`super::job::retire`]) has no command left in its row.
/// - A removed job's body, as [`scrub_tool_userinfo`] cuts removed rows.
///
/// Each row cut is written at a new revision, so a screen holding it is sent
/// the cut one; the caller tells of them all in one event of the hub's. One
/// already cut is left as it is, so a later start writes nothing. How many
/// rows and events changed.
///
/// Reading every job and its events takes many seconds of a large record's
/// only writer, so a start reads only what was written since the last one
/// that cut them ([`JobKeysMark`]), and all of it when that is not known.
pub(crate) fn scrub_job_keys(ctx: &mut Ctx) -> R<usize> {
    let kept = JobKeysMark::kept(ctx.conn)?;
    let past = match &kept {
        Some(mark) if mark.holds(ctx.conn)? => Some(mark),
        _ => None,
    };
    let mut changed = 0;
    for (id, gone, body) in jobs_that_may_hold_a_key(ctx, past.map(|mark| mark.job_rev))? {
        let Ok(mut body) = serde_json::from_str::<serde_json::Value>(&body) else { continue };
        let ended = body["state"].as_str().is_some_and(|state| ENDED_STATES.contains(&state));
        if !(gone || ended) || !cut_texts(&mut body, &JOB_TEXTS) {
            continue;
        }
        // Cut, a tail can be a few bytes longer: kept to its ceiling, as a
        // job's end keeps it.
        if let Some(serde_json::Value::String(tail)) = body.get_mut("output_tail") {
            *tail = tail_on_char(tail, JOB_ENDED_TAIL_BYTES).to_owned();
        }
        if gone {
            write_body(ctx, RowKind::Job, &id, &body)?;
        } else if let Ok(mut job) = serde_json::from_value::<Job>(body.clone()) {
            ctx.put(&mut job)?;
        } else {
            // One this hub no longer reads as a job: its revision moves as
            // any write's does, so a screen holding it is sent it too.
            body["rev"] = json!(ctx.rev);
            write_body(ctx, RowKind::Job, &id, &body)?;
            ctx.conn.execute("UPDATE r_job SET rev = ?1 WHERE id = ?2", rusqlite::params![ctx.rev.0 as i64, id])?;
        }
        changed += 1;
    }
    changed += cut_job_events(ctx, past.map(|mark| mark.event_seq))?;
    let mark = JobKeysMark::after(ctx, changed > 0)?;
    if kept != Some(mark) {
        mark.keep(ctx.conn)?;
    }
    Ok(changed)
}

/// The version of the rules a job's keys are cut by: what is looked for
/// ([`may_hold_a_key`]), in which jobs and events ([`ENDED_STATES`],
/// [`EVENT_KINDS`]) and which of their fields ([`JOB_TEXTS`],
/// [`EVENT_TEXTS`]), and what is cut of it ([`cut_texts`], by
/// [`pill_proto::link_tokens::redact`] and the [`pill_proto::userinfo`] it
/// goes by). Raised with any change to what they find, so the next start
/// reads every job and event again by the new ones: a test holds it to their
/// source.
///
/// 2: a sandbox's own token is looked for too, by its name or as a JWT.
///
/// 3: and what opens a private preview, by its header's or its cookie's
/// name, and the token of an `Authorization: Bearer` or `FlyV1`.
const JOB_KEY_RULES_VERSION: i64 = 3;

/// How far the jobs and their events are cut, as the last start that cut
/// them left it (`job_key_scrub`), kept in the same change as the cuts. A
/// start reads only what lies past it:
///
/// - `job_rev`: no job written at this revision or before it holds a key,
///   but one queued or running, which keeps its command until its end. Its
///   end is a write like any other, at the revision of its change, so past
///   this. The one write that leaves a job at the revision it had is
///   [`super::job::retire`], of a job ended before, and it drops every text
///   of it.
/// - `event_seq`: no event up to this number holds one. The newest event is
///   never let go of (`retention`), so no number is ever given again.
///
/// A hub from before this mark leaves it as it is, and what it writes is
/// past it, so the next start of one that reads it cuts that too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct JobKeysMark {
    rules_version: i64,
    job_rev: i64,
    event_seq: i64,
}

impl JobKeysMark {
    /// The mark the record keeps; none before the first start that cut by it.
    fn kept(conn: &rusqlite::Connection) -> R<Option<JobKeysMark>> {
        let read = |row: &rusqlite::Row<'_>| Ok(JobKeysMark { rules_version: row.get(0)?, job_rev: row.get(1)?, event_seq: row.get(2)? });
        Ok(conn.query_row("SELECT rules_version, job_rev, event_seq FROM job_key_scrub", [], read).optional()?)
    }

    /// Whether what is up to the mark need not be read again: it was cut by
    /// the rules as they are now, and the record still reaches it. One that
    /// does not is not the record the mark was made on (put together from
    /// two copies, say), so nothing is taken as cut.
    ///
    /// The history reaches the mark's revision too ([`JobKeysMark::after`]).
    /// Where it no longer does, the hub gives revisions from before the mark
    /// again, and a job written at one would be taken as cut.
    fn holds(&self, conn: &rusqlite::Connection) -> R<bool> {
        Ok(self.rules_version == JOB_KEY_RULES_VERSION
            && self.job_rev >= 0
            && self.event_seq >= 0
            && newest(conn, NEWEST_JOB_REV)? >= self.job_rev
            && newest(conn, NEWEST_EVENT_REV)? >= self.job_rev
            && newest(conn, NEWEST_EVENT_SEQ)? >= self.event_seq)
    }

    /// The mark once this change has cut every key there was; `cut`: it cut
    /// one, so the caller's event takes this change's revision.
    ///
    /// A change that writes a job and says no event (where a sandbox moved
    /// to, who read its end) leaves the record's revision as it was: the
    /// next change writes at that job's revision again. So the mark is never
    /// past the newest revision the history holds, however new the newest
    /// job is: past that, a job written later could be at it.
    fn after(ctx: &Ctx, cut: bool) -> R<JobKeysMark> {
        let taken = if cut { ctx.rev.0 as i64 } else { newest(ctx.conn, NEWEST_EVENT_REV)? };
        Ok(JobKeysMark {
            rules_version: JOB_KEY_RULES_VERSION,
            job_rev: newest(ctx.conn, NEWEST_JOB_REV)?.min(taken),
            event_seq: newest(ctx.conn, NEWEST_EVENT_SEQ)?,
        })
    }

    fn keep(&self, conn: &rusqlite::Connection) -> R<()> {
        conn.execute(
            "INSERT OR REPLACE INTO job_key_scrub (id, rules_version, job_rev, event_seq) VALUES (1, ?1, ?2, ?3)",
            rusqlite::params![self.rules_version, self.job_rev, self.event_seq],
        )?;
        Ok(())
    }
}

/// The newest of each, read from the end of its index alone; 0 of none.
pub(crate) const NEWEST_JOB_REV: &str = "SELECT COALESCE(MAX(rev), 0) FROM r_job";
pub(crate) const NEWEST_EVENT_REV: &str = "SELECT COALESCE(MAX(rev), 0) FROM events";
pub(crate) const NEWEST_EVENT_SEQ: &str = "SELECT COALESCE(MAX(seq), 0) FROM events";

fn newest(conn: &rusqlite::Connection, sql: &str) -> R<i64> {
    Ok(conn.query_row(sql, [], |row| row.get(0))?)
}

/// The jobs [`may_hold_a_key`] finds, there or removed (`gone`): each by its
/// key, whether it is removed, and its body. Of those written past the
/// revision `past` alone, or, with none, of them all in one read.
fn jobs_that_may_hold_a_key(ctx: &Ctx, past: Option<i64>) -> R<Vec<(String, bool, String)>> {
    let mut stmt = ctx.conn.prepare(&jobs_that_may_hold_a_key_sql(past.is_some()))?;
    let rows = stmt.query_map(rusqlite::params_from_iter(past), |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect::<Result<_, _>>()?;
    Ok(rows)
}

/// [`jobs_that_may_hold_a_key`]'s read. Past a revision (`?1`) it walks
/// `r_job_rev` from there, by name: with statistics SQLite may weigh the
/// revision and read the whole table instead. With none it reads the table in
/// its own order, where that index would go back to it for every row.
pub(crate) fn jobs_that_may_hold_a_key_sql(past: bool) -> String {
    let (index, past) = if past { ("INDEXED BY r_job_rev ", "rev > ?1 AND ") } else { ("", "") };
    format!("SELECT id, gone, body FROM r_job {index}WHERE {past}({})", may_hold_a_key("body"))
}

/// The text fields `keys` of `body`, each cut
/// ([`pill_proto::link_tokens::redact`]). Whether one was.
fn cut_texts(body: &mut serde_json::Value, keys: &[&str]) -> bool {
    let mut cut = false;
    for key in keys {
        let Some(serde_json::Value::String(text)) = body.get_mut(*key) else { continue };
        let said = pill_proto::link_tokens::redact(text);
        if said != *text {
            *text = said;
            cut = true;
        }
    }
    cut
}

/// The command and the reason the jobs' events tell, cut in place: of the
/// only ones that say either ([`EVENT_KINDS`]). How many events changed.
/// Of those numbered past `past` alone, or, with none, of them all.
fn cut_job_events(ctx: &Ctx, past: Option<i64>) -> R<usize> {
    let [asked, ended] = EVENT_KINDS;
    let mut params: Vec<rusqlite::types::Value> = [RowKind::Job.as_str(), asked.as_str(), ended.as_str()].map(|name| name.to_owned().into()).into();
    params.extend(past.map(Into::into));
    let events = ctx
        .conn
        .prepare(&job_events_that_may_hold_a_key_sql(past.is_some()))?
        .query_map(rusqlite::params_from_iter(params), |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<(i64, String)>, _>>()?;
    let mut changed = 0;
    for (seq, detail) in events {
        let Ok(mut detail) = serde_json::from_str::<serde_json::Value>(&detail) else { continue };
        if cut_texts(&mut detail, &EVENT_TEXTS) {
            ctx.conn.prepare_cached("UPDATE events SET detail = ?1 WHERE seq = ?2")?.execute(rusqlite::params![serde_json::to_string(&detail)?, seq])?;
            changed += 1;
        }
    }
    Ok(changed)
}

/// [`cut_job_events`]'s read, its parameters the jobs' kind of row and the two
/// kinds of event. Past a number (`?4`) it walks the events from there by
/// that number alone: `NOT INDEXED` keeps it off `events_row`, which would
/// read every event of every job.
pub(crate) fn job_events_that_may_hold_a_key_sql(past: bool) -> String {
    let (index, past) = if past { ("NOT INDEXED ", "seq > ?4 AND ") } else { ("", "") };
    format!("SELECT seq, detail FROM events {index}WHERE {past}row_kind = ?1 AND kind IN (?2, ?3) AND ({})", may_hold_a_key("detail"))
}

/// What a start's cut of a row's skills and MCP servers says: what was set,
/// how many it has, and how many were cut, never what.
fn scrubbed_tools(skills_cut: usize, servers_cut: usize, skills: usize, mcp_servers: usize) -> serde_json::Value {
    let what = match (skills_cut, servers_cut) {
        (_, 0) => "skills",
        (0, _) => "mcp_servers",
        _ => "skills_and_mcp_servers",
    };
    json!({ "set": what, "skills": skills, "mcp_servers": mcp_servers, "scrubbed": skills_cut + servers_cut })
}

/// The rows of `kind` that match `gone` and `cond`, each by its key with its
/// body as kept.
fn bodies(ctx: &Ctx, kind: RowKind, gone: &str, cond: &str) -> R<Vec<(String, String)>> {
    let sql = format!("SELECT id, body FROM {} WHERE {gone} AND ({cond})", crate::schema::table(kind));
    let mut stmt = ctx.conn.prepare(&sql)?;
    let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<Vec<(String, String)>, _>>()?;
    Ok(rows)
}

/// A row's body written again as it is given, its revision as it was.
fn write_body(ctx: &Ctx, kind: RowKind, id: &str, body: &serde_json::Value) -> R<()> {
    let sql = format!("UPDATE {} SET body = ?1 WHERE id = ?2", crate::schema::table(kind));
    ctx.conn.execute(&sql, rusqlite::params![serde_json::to_string(body)?, id])?;
    Ok(())
}

/// The removed rows of `kind` that match `cond`, each changed by `cut` and,
/// where it changed one, its body written again (read as JSON, so one kept
/// by an older hub in a shape this one no longer reads is cut too). How
/// many were written.
fn rewrite_removed(ctx: &Ctx, kind: RowKind, cond: &str, mut cut: impl FnMut(&mut serde_json::Value) -> bool) -> R<usize> {
    let mut changed = 0;
    for (id, body) in bodies(ctx, kind, "gone = 1", cond)? {
        let Ok(mut body) = serde_json::from_str::<serde_json::Value>(&body) else { continue };
        if cut(&mut body) {
            write_body(ctx, kind, &id, &body)?;
            changed += 1;
        }
    }
    Ok(changed)
}

/// A text as an older hub's asks said it: `{`, `}` and `·` as spaces,
/// every run of white space one space, none at either end. Only to find an
/// address in an ask kept before braces were said as written.
fn legacy_said(text: &str) -> String {
    let clean: String = text.chars().map(|c| if matches!(c, '{' | '}' | '\u{00B7}') { ' ' } else { c }).collect();
    clean.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The credentialed addresses met while cutting, each whole and as it is
/// cut: an ask's words quote them as they were, in whatever text was around
/// them.
#[derive(Default)]
struct KnownAddresses(BTreeMap<String, String>);

impl KnownAddresses {
    /// An address met whole and as it is cut; trimmed too, and as an ask's
    /// words say it ([`super::plain::say_text`]: each run of white space,
    /// a tab or a line break in it too, one space, and `·` a space, its
    /// braces kept), when that is not the address as it is. An ask kept by
    /// an older hub said `{` and `}` as spaces too ([`legacy_said`]): that
    /// shape is noted as well, so such an ask is still cut.
    fn note(&mut self, whole: String, said: String) {
        let (trimmed, said_trimmed) = (whole.trim(), said.trim());
        if trimmed != whole && !trimmed.is_empty() {
            self.0.insert(trimmed.to_owned(), said_trimmed.to_owned());
        }
        for shape in [super::plain::say_text, legacy_said] {
            let (shaped, said_shaped) = (shape(&whole), shape(&said));
            if !shaped.is_empty() && shaped != whole {
                self.0.insert(shaped, said_shaped);
            }
        }
        self.0.insert(whole, said);
    }

    /// Cuts each skill's address, noting it. How many were cut.
    fn cut(&mut self, skills: &mut [NodeSkill]) -> usize {
        let mut cut = 0;
        for skill in skills {
            let whole = skill.from.clone();
            if skill.redact_from() {
                self.note(whole, skill.from.clone());
                cut += 1;
            }
        }
        cut
    }

    /// Cuts each MCP server's address, noting it. How many were cut.
    fn cut_servers(&mut self, servers: &mut [McpServer]) -> usize {
        let mut cut = 0;
        for server in servers {
            let whole = server.target.clone();
            if server.redact_target() {
                self.note(whole, server.target.clone());
                cut += 1;
            }
        }
        cut
    }

    /// [`Self::cut_servers`], on servers as JSON (`[{"target": ...}, ...]`).
    fn cut_servers_in(&mut self, servers: Option<&mut serde_json::Value>) -> bool {
        let mut cut = false;
        for server in servers.and_then(serde_json::Value::as_array_mut).into_iter().flatten() {
            let Some(target) = server.get_mut("target") else { continue };
            let Some(whole) = target.as_str().map(str::to_owned) else { continue };
            let said = pill_proto::userinfo::redact_mcp_target(&whole);
            if said != whole {
                *target = serde_json::Value::String(said.clone());
                self.note(whole, said);
                cut = true;
            }
        }
        cut
    }

    /// [`Self::cut`], on skills as JSON (`[{"from": ...}, ...]`).
    fn cut_skills_in(&mut self, skills: Option<&mut serde_json::Value>) -> bool {
        let mut cut = false;
        for skill in skills.and_then(serde_json::Value::as_array_mut).into_iter().flatten() {
            if let Some(from) = skill.get_mut("from") {
                // One cut already reads as having a user part still
                // (`https://***@`): cut again, it is the same, and left so.
                let Some(whole) = from.as_str().map(str::to_owned) else { continue };
                let said = pill_proto::userinfo::redact_address(&whole);
                if said != whole {
                    *from = serde_json::Value::String(said.clone());
                    self.note(whole, said);
                    cut = true;
                }
            }
        }
        cut
    }

    /// An ask, as JSON: each part about a `node.set_skills` or a
    /// `node.set_mcp_servers` has its command's addresses cut, and every
    /// text it shows (what is now, what would be, its blocks) cut wherever
    /// it quotes one. How many parts changed.
    fn cut_ask(&mut self, ask: &mut serde_json::Value) -> usize {
        let mut parts = 0;
        for part in ask.get_mut("parts").and_then(serde_json::Value::as_array_mut).into_iter().flatten() {
            let Some(spec) = part.get_mut("spec") else { continue };
            let Some(command) = spec.pointer_mut("/of/command") else { continue };
            let mut cut = match command.get("name").and_then(serde_json::Value::as_str) {
                Some("node.set_skills") => self.cut_skills_in(command.pointer_mut("/args/skills")),
                Some("node.set_mcp_servers") => self.cut_servers_in(command.pointer_mut("/args/servers")),
                _ => continue,
            };
            for words in ["before", "after"] {
                cut |= self.cut_text_in(spec.get_mut(words));
            }
            cut |= self.cut_text_in(part.get_mut("blocks"));
            parts += usize::from(cut);
        }
        parts
    }

    /// Every text in `value`, at any depth, with each credentialed address
    /// in it cut. Whether one was.
    fn cut_text_in(&self, value: Option<&mut serde_json::Value>) -> bool {
        match value {
            Some(serde_json::Value::String(text)) => {
                let said = self.cut_text(text);
                let cut = said != *text;
                *text = said;
                cut
            }
            Some(serde_json::Value::Array(values)) => values.iter_mut().fold(false, |cut, v| self.cut_text_in(Some(v)) | cut),
            Some(serde_json::Value::Object(map)) => map.values_mut().fold(false, |cut, v| self.cut_text_in(Some(v)) | cut),
            _ => false,
        }
    }

    /// `text` with each credentialed address in it cut: every one met whole
    /// (longest first, so none is cut halfway by a shorter one in it), every
    /// `scheme://` one ([`pill_proto::userinfo::redact`]), and every word
    /// that is one by itself, as the `user:pass@host:path` form is, which
    /// that misses (around it, a quote, a bracket or a comma left out).
    fn cut_text(&self, text: &str) -> String {
        let mut said = text.to_owned();
        let mut whole: Vec<(&String, &String)> = self.0.iter().collect();
        whole.sort_by_key(|(from, _)| std::cmp::Reverse(from.len()));
        for (from, cut) in whole {
            if said.contains(from.as_str()) {
                said = said.replace(from.as_str(), cut);
            }
        }
        let said = pill_proto::userinfo::redact(&said);
        let mut out = String::with_capacity(said.len());
        let mut rest = said.as_str();
        while !rest.is_empty() {
            let word_at = rest.find(|c: char| !c.is_whitespace()).unwrap_or(rest.len());
            out.push_str(&rest[..word_at]);
            rest = &rest[word_at..];
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let word = &rest[..end];
            let around = |c: char| matches!(c, '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | ',' | ';');
            let inner = word.trim_start_matches(around);
            let lead = word.len() - inner.len();
            let inner = inner.trim_end_matches(around);
            if pill_proto::userinfo::has_userinfo(inner) {
                out.push_str(&word[..lead]);
                out.push_str(&pill_proto::userinfo::redact_address(inner));
                out.push_str(&word[lead + inner.len()..]);
            } else {
                out.push_str(word);
            }
            rest = &rest[end..];
        }
        out
    }
}

/// What `node.set_mcp_servers` refuses for its own fields, the member's yes
/// or not: a server named twice, and one reached at an address with a user
/// name, token or password in it, or one cut from such an address (`***`,
/// as the hub cuts a kept one at start), whether given back with the rest
/// of a machine's servers or applied by a yes to an ask raised before it
/// was cut. The node would write the address into a harness's file of MCP
/// servers, or hand it to its `mcp-http` bridge, and the record would keep
/// it: refused, as the hub's own MCP servers refuse one in their `url`, and
/// never repeated in the refusal. Checked too when a thread proposes it
/// (`setting::proposal_checked`), before any ask.
pub(crate) fn node_set_mcp_servers_checked(a: &NodeSetMcpServers) -> R<()> {
    distinct(a.servers.iter().map(|s| s.name.as_str()), "an MCP server's name")?;
    if let Some(server) = a.servers.iter().find(|s| pill_proto::userinfo::mcp_address_has_userinfo(&s.target)) {
        return invalid(format!(
            "`{}` is reached at an address with a user name, token or password in it ({}): give it without them, and its key as a secret header (`Authorization`) of an MCP server the hub keeps",
            server.name.trim(),
            pill_proto::userinfo::redact_mcp_target(server.target.trim())
        ));
    }
    Ok(())
}

pub(crate) fn node_set_mcp_servers(ctx: &mut Ctx, a: &NodeSetMcpServers) -> R<Output> {
    // Each is a command a machine's harnesses start.
    ctx.owner("node.set_mcp_servers", "sets a machine's MCP servers")?;
    node_set_mcp_servers_checked(a)?;
    for server in &a.servers {
        named(&server.target, "an MCP server's command or address")?;
        // Computer use's name is pill.dev's own everywhere: a server of
        // that name would be taken for it (Claude Code allows its tools
        // unasked).
        if pill_proto::cua::computer_use_name(&server.name) {
            return invalid(format!("`{}` is, or begins as, the name of pill.dev's own computer use (`pill_cua`): an MCP server needs another", server.name.trim()));
        }
        if !server.projects.is_empty() {
            scoped_server(server)?;
        }
    }
    let t = target(ctx, &a.node, &a.place)?;
    let servers = a.servers.iter().map(|s| McpServer { name: s.name.trim().to_owned(), target: kept_target(&s.target, !s.projects.is_empty()), on: s.on, projects: projects_of(&s.projects) }).collect();
    tools_set(ctx, t, None, Some(servers))
}

/// Names a node's own MCP server may not have when it is named for
/// projects: the hub's tool server, computer use's and the engine's, which
/// a thread's run already carries under those names.
const RESERVED_SERVER_NAMES: [&str; 3] = ["pill", "zeron", pill_proto::cua::CUA_SERVER];

/// An MCP server named for projects is added to each of their threads'
/// runs on its own, beside the run's other servers: its name is plain
/// (`[A-Za-z0-9_-]`, which every harness takes as one key) and none of the
/// run's own. One reached at an address (the node's `pill-node mcp-http`
/// carries it to the run) has a whole one: a host right after the scheme,
/// and no space or control character.
fn scoped_server(server: &McpServer) -> R<()> {
    let name = server.name.trim();
    let target = server.target.trim();
    let lower = target.get(..8).unwrap_or(target).to_ascii_lowercase();
    if let Some(scheme) = ["http://", "https://"].into_iter().find(|scheme| lower.starts_with(scheme)) {
        whole_address(name, target, &target[scheme.len()..])?;
    }
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return invalid(format!("`{name}`: an MCP server named for projects is named with letters, digits, `_` and `-` only"));
    }
    if RESERVED_SERVER_NAMES.iter().any(|reserved| name.eq_ignore_ascii_case(reserved)) {
        return invalid(format!("`{name}` is the name of a tool server every thread's run already has: an MCP server named for projects needs another"));
    }
    Ok(())
}

/// An MCP server's `http(s)://` address, `rest` what follows its scheme:
/// no space or control character anywhere, and a whole host right after
/// the scheme (`pill_proto::whole_authority`). The node reads an address
/// with the same rule, so what is taken here is never left out there.
fn whole_address(name: &str, target: &str, rest: &str) -> R<()> {
    if target.chars().any(|c| c.is_whitespace() || c.is_control()) || !pill_proto::whole_authority(rest) {
        return invalid(format!("`{name}`: its address is not a whole http:// or https:// address, a host right after the scheme with no space in it"));
    }
    Ok(())
}

/// A project's MCP server's target as kept: trimmed, and an address's
/// scheme in lower case, so a node from before the bridge, which read only
/// `http://` and `https://` as addresses, leaves it out rather than
/// starting `HTTP://...` as a command.
fn kept_target(target: &str, scoped: bool) -> String {
    let target = target.trim();
    let lower = target.get(..8).unwrap_or(target).to_ascii_lowercase();
    match ["http://", "https://"].into_iter().find(|scheme| scoped && lower.starts_with(scheme)) {
        Some(scheme) => format!("{scheme}{}", &target[scheme.len()..]),
        None => target.to_owned(),
    }
}

/// The projects a skill or MCP server is named for, each once, in order.
fn projects_of(projects: &[pill_proto::ProjectId]) -> Vec<pill_proto::ProjectId> {
    let mut out: Vec<pill_proto::ProjectId> = projects.to_vec();
    out.sort();
    out.dedup();
    out
}

// ------------------------------------------------------------- the hub

pub(crate) fn hub_move(ctx: &mut Ctx, a: &HubMoveTo) -> R<Output> {
    ctx.owner("workspace.move_hub", "moves the hub")?;
    if let Some(dest) = &a.dest {
        return hub_move_to(ctx, dest, a);
    }
    let mut workspace: Workspace = ctx.need(WORKSPACE_KEY)?;
    match &a.to {
        Some(to) => {
            let to = to.trim();
            if !to.starts_with("https://") || to.contains(char::is_whitespace) || to.len() <= "https://".len() {
                return invalid("the server the hub moves to is named by its https address, such as https://hub.example.com");
            }
            let keep_node = a.keep_node.unwrap_or(true);
            if workspace.hub_move.as_ref().is_some_and(|m| m.to == to && m.keep_node == keep_node) {
                return skipped("that move is under way already");
            }
            let old_node = if keep_node { OldNode::Keep } else { OldNode::Off };
            workspace.hub_move = Some(HubMove { to: to.to_owned(), keep_node, since: ctx.now, dest: None, old_node, token: None });
        }
        None => {
            let Some(moving) = workspace.hub_move.take() else {
                return skipped("no move is under way");
            };
            super::places::revoke_move_token(&mut workspace, moving.token.as_ref());
        }
    }
    ctx.put(&mut workspace)?;
    ctx.emit(EventKind::HubMoveSet, ctx::row_ref(&workspace), json!({ "move": workspace.hub_move }));
    Ok(Output::Done)
}

/// Where the hub goes, and what becomes of the node it leaves (spec 18):
/// to a node's machine, whose node keeps running beside it, or to a new
/// machine, which takes it over with a token the hub made. A node never
/// moves.
fn hub_move_to(ctx: &mut Ctx, dest: &MoveDest, a: &HubMoveTo) -> R<Output> {
    let mut workspace: Workspace = ctx.need(WORKSPACE_KEY)?;
    // The same move asked again: only what becomes of the node the hub
    // leaves can change. Its token stays the one made; the move starts
    // only when the new machine takes the snapshot.
    if let Some(moving) = workspace.hub_move.clone() {
        if moving.dest.as_ref() != Some(dest) {
            return invalid("a move is under way: call it off first");
        }
        let has_node = match &workspace.local_node {
            Some(node) => ctx.get::<Node>(node.as_str())?.is_some_and(|n| !n.revoked && n.state != NodeState::Off),
            None => false,
        };
        let old_node = if has_node { a.old_node.unwrap_or(moving.old_node) } else { OldNode::Keep };
        if old_node == moving.old_node {
            return skipped("that move is under way already");
        }
        let changed = HubMove { old_node, keep_node: old_node == OldNode::Keep, ..moving };
        workspace.hub_move = Some(changed);
        ctx.put(&mut workspace)?;
        ctx.emit(EventKind::HubMoveSet, ctx::row_ref(&workspace), json!({ "move": workspace.hub_move }));
        return Ok(Output::Done);
    }
    let to = a.to.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
    if let Some(to) = &to {
        if !to.starts_with("https://") || to.contains(char::is_whitespace) {
            return invalid("the server the hub moves to is named by its https address, such as https://hub.example.com");
        }
    }
    // With no node of its own, the hub leaves none behind.
    let has_node = match &workspace.local_node {
        Some(node) => ctx.get::<Node>(node.as_str())?.is_some_and(|n| !n.revoked && n.state != NodeState::Off),
        None => hub_node(ctx)?.is_some_and(|p| p.state == PlaceState::On),
    };
    let old_node = if has_node { a.old_node.unwrap_or(OldNode::Keep) } else { OldNode::Keep };
    // A node's machine is named by its node; a new machine says where it
    // is when it takes the hub over.
    let to = match dest {
        MoveDest::Node { node } => {
            let row: Node = ctx.need(node.as_str())?;
            if row.revoked {
                return invalid(format!("{} is revoked", row.name));
            }
            // As `hub_local_node` holds it.
            if row.agent_managed.is_some() {
                return invalid(format!("{} is an Agent-Managed server: the hub moves to a machine of the workspace's own", row.name));
            }
            if workspace.local_node.as_ref() == Some(node) {
                return invalid(format!("the hub is on {} already", row.name));
            }
            Some(node.to_string())
        }
        MoveDest::New { .. } => to,
    };
    // Either machine takes the hub over with the move's token.
    let e = super::places::move_token(ctx, &a.digest)?;
    workspace = ctx.need(WORKSPACE_KEY)?;
    let output = Output::Enrollment {
        enrollment: e.id.clone(),
        what: e.kind,
        expires_at: e.expires_at,
        multi: false,
        max_uses: None,
        token: None,
        url: None,
        hub_key: None,
        snapshot_folder: None,
        via: None,
        install: None,
        join: None,
    };
    let token = Some(e.id);
    workspace.hub_move = Some(HubMove {
        to: to.unwrap_or_default(),
        keep_node: old_node == OldNode::Keep,
        since: ctx.now,
        dest: Some(dest.clone()),
        old_node,
        token,
    });
    ctx.put(&mut workspace)?;
    ctx.emit(EventKind::HubMoveSet, ctx::row_ref(&workspace), json!({ "move": workspace.hub_move }));
    Ok(output)
}

/// The hub started at an address: if a move was under way to it, the move
/// is done. The machine the hub left is no longer the hub's: its node stays
/// a node of the workspace, away from the hub, when the move kept it, and is
/// switched off when it did not.
/// Why a hub move is not finished by a `HubMoved` now.
enum NoMove {
    /// This is the copy the hub left: it is never the hub again.
    Demoted(String),
    /// No move to that address, or for that token, is under way.
    NotUnderWay,
}

const NOT_UNDER_WAY: &str = "no move to this address is under way";

/// The move a `HubMoved` for `at`, shown the move token's `digest`, finishes
/// at `now`: one to that address, or one whose token is that digest's and
/// still usable (not expired, revoked or used up). Read only.
fn move_under_way(workspace: &Workspace, at: &str, digest: Option<&str>, now: Millis) -> Result<HubMove, NoMove> {
    // The copy the hub left behind is never the hub again, token or not:
    // the snapshot that moved was made before it was demoted.
    if let Some(to) = &workspace.moved_to {
        return Err(NoMove::Demoted(format!("this copy of the hub was demoted when the hub moved to {to}")));
    }
    let at = at.trim().trim_end_matches('/');
    // A new machine shows the move's token; any other is known by its address.
    let by_token = |m: &HubMove| {
        let digest = digest.unwrap_or("");
        !digest.is_empty() && m.token.as_ref().is_some_and(|t| workspace.enrollments.iter().any(|e| &e.id == t && e.digest.eq_ignore_ascii_case(digest) && e.usable(now).is_ok()))
    };
    workspace.hub_move.clone().filter(|m| (!m.to.is_empty() && m.to.trim_end_matches('/') == at) || by_token(m)).ok_or(NoMove::NotUnderWay)
}

/// Whether the move the token's `digest` is for was finished here already
/// (TEAR-W8-FU1 F3): this hub started with the token, committed `hub.moved`
/// (which spent the token) and stopped before it removed what `move-in`
/// left (`move.json`). True only on the hub that moved: not on a demoted
/// copy, not while another move is under way, and only for a move token
/// that was used here and never revoked. Every other token is still
/// refused, as [`hub_move_refused`] says.
pub fn hub_move_already_done(workspace: Option<&Workspace>, digest: Option<&str>) -> bool {
    let Some(workspace) = workspace else { return false };
    let digest = digest.unwrap_or("").trim();
    workspace.moved_to.is_none() && workspace.hub_move.is_none() && !digest.is_empty() && newest_spent_move(workspace).is_some_and(|e| e.digest.eq_ignore_ascii_case(digest))
}

/// The token of the last move finished into this record, if it was never
/// revoked: the newest used move token, by the order the record made them
/// in (enrollments are appended, and pruning keeps their order), never by
/// `made_at`, which another machine's clock may have set. Only it is a way
/// in again after a stop ([`hub_move_already_done`]): an earlier move's
/// spent token is not, and revoking the last one revives none before it
/// (TEAR-W8-FU1 r6). It is kept past enrollment pruning (`places::prune`).
pub(crate) fn newest_spent_move(workspace: &Workspace) -> Option<&Enrollment> {
    workspace.enrollments.iter().rev().find(|e| e.kind == EnrollKind::HubMove && e.uses > 0).filter(|e| !e.revoked)
}

/// Why a hub started for `at` with the move token's `digest` would be
/// refused at `now`, without changing anything: `None` when it starts.
/// That is when [`hub_moved`] would take the move (by the very rules it
/// applies), or when the move that token is for was finished here already
/// ([`hub_move_already_done`]: a stop came between `hub.moved` and
/// removing `move.json`), which `hub_moved` itself skips. A hub's start
/// asks this before it begins anything beside itself, and applies the move
/// (which spends the token) only once nothing else can stop the start.
pub fn hub_move_refused(workspace: Option<&Workspace>, at: &str, digest: Option<&str>, now: Millis) -> Option<String> {
    let Some(workspace) = workspace else {
        return Some("the record has no workspace".to_owned());
    };
    match move_under_way(workspace, at, digest, now) {
        Ok(_) => None,
        Err(NoMove::Demoted(why)) => Some(why),
        // Finished here already, before a crash left `move.json` behind:
        // the hub starts, and spends nothing again.
        Err(NoMove::NotUnderWay) if hub_move_already_done(Some(workspace), digest) => None,
        Err(NoMove::NotUnderWay) => Some(NOT_UNDER_WAY.to_owned()),
    }
}

pub(crate) fn hub_moved(ctx: &mut Ctx, a: &HubMoved) -> R<Output> {
    let mut workspace: Workspace = ctx.need(WORKSPACE_KEY)?;
    let mut moving = match move_under_way(&workspace, &a.at, a.digest.as_deref(), ctx.now) {
        Ok(moving) => moving,
        Err(NoMove::Demoted(why)) => return ctx::not_allowed(why),
        Err(NoMove::NotUnderWay) => return skipped(NOT_UNDER_WAY),
    };
    let at = a.at.trim().trim_end_matches('/');
    if moving.to.is_empty() {
        moving.to = at.to_owned();
    }
    let left = hub_node(ctx)?;
    if let Some(mut row) = left.clone() {
        row.location = Where::Away;
        if moving.old_node != OldNode::Keep {
            row.state = PlaceState::Off;
        }
        ctx.put(&mut row)?;
    }
    // The node the hub leaves stays on its machine: kept, paused or off.
    let leaving = workspace.local_node.clone();
    if let Some(node) = &leaving {
        if let Some(mut row) = ctx.get::<Node>(node.as_str())? {
            let state = moving.old_node.state();
            if row.state != state && !row.revoked {
                row.state = state;
                ctx.put(&mut row)?;
                ctx.emit(EventKind::NodeStateSet, ctx::row_ref(&row), json!({ "state": state, "running": [] }));
            }
        }
    }
    workspace = ctx.need(WORKSPACE_KEY)?;
    if let Some(token) = &moving.token {
        if let Some(e) = workspace.enrollments.iter_mut().find(|e| &e.id == token) {
            e.uses += 1;
        }
    }
    workspace.hub_move = None;
    // A node's machine keeps its node, which is the hub's own now; a new
    // machine's is named again when the hub there pairs it.
    workspace.local_node = match &moving.dest {
        Some(MoveDest::Node { node }) => Some(node.clone()),
        _ => None,
    };
    workspace.hub_host = None;
    // Paused on the hub it left while its snapshot was made: here it runs.
    if workspace.hub_state == HubState::Paused {
        workspace.hub_state = HubState::Running;
    }
    ctx.put(&mut workspace)?;
    ctx.emit(
        EventKind::HubMoved,
        ctx::row_ref(&workspace),
        json!({ "to": moving.to, "keep_node": moving.keep_node, "left": left.map(|p| p.id) }),
    );
    Ok(Output::Done)
}

/// The node the hub runs on its own machine. The place that is the hub's
/// machine names it, so its threads run on that node and the machine is
/// one place.
pub(crate) fn hub_local_node(ctx: &mut Ctx, a: &HubLocalNode) -> R<Output> {
    let node: Node = ctx.need(a.node.as_str())?;
    if node.revoked {
        return invalid(format!("{} is revoked", node.name));
    }
    // One project's server is never the machine every thread may run on.
    if node.agent_managed.is_some() {
        return invalid(format!("{} is an Agent-Managed server, never the hub's own machine", node.name));
    }
    let mut workspace: Workspace = ctx.need(WORKSPACE_KEY)?;
    let mut changed = false;
    if workspace.local_node.as_ref() != Some(&a.node) {
        workspace.local_node = Some(a.node.clone());
        ctx.put(&mut workspace)?;
        changed = true;
    }
    // Another machine runs threads already: the hub's own is a place too,
    // so it keeps running threads beside it. The place made for this node
    // when it paired is not another machine's.
    if hub_node(ctx)?.is_none() {
        let others = ctx
            .list::<Place>("1", &[])?
            .iter()
            .any(|p| p.kind.takes_threads() && !(p.auto_node && p.node.as_ref() == Some(&a.node)));
        if others {
            ensure_hub_node(ctx)?;
            changed |= hub_node(ctx)?.is_some();
        }
    }
    let mut place_id = None;
    if let Some(mut row) = hub_node(ctx)? {
        if row.node.as_ref() != Some(&a.node) {
            row.node = Some(a.node.clone());
            ctx.put(&mut row)?;
            changed = true;
        }
        place_id = Some(row.id.clone());
    }
    // The place made when it paired: the hub's machine is one place. With
    // no `This machine` yet, one nothing uses goes now; one in use is
    // folded into `This machine` when it is made.
    let before = ctx.list::<Place>("1", &[])?.len();
    super::pairing::drop_node_place(ctx, &a.node, place_id.as_ref())?;
    changed |= ctx.list::<Place>("1", &[])?.len() != before;
    if !changed {
        return skipped("it is that already");
    }
    ctx.emit(EventKind::HubLocalNodeSet, ctx::row_ref(&workspace), json!({ "node": a.node, "place": place_id }));
    Ok(Output::Done)
}

/// The node on the hub's own machine: a place of kind node that is here.
pub(crate) fn hub_node(ctx: &Ctx) -> R<Option<Place>> {
    Ok(ctx.list::<Place>("1", &[])?.into_iter().find(|p| p.kind == PlaceKind::Node && p.location == Where::Here))
}

pub(crate) fn hub_set_node(ctx: &mut Ctx, a: &HubSetNode) -> R<Output> {
    match (hub_node(ctx)?, a.on) {
        (Some(mut row), on) => {
            let state = if on { PlaceState::On } else { PlaceState::Off };
            if row.state == state {
                return skipped(if on { "it is on already" } else { "it is off already" });
            }
            row.state = state;
            ctx.put(&mut row)?;
            ctx.emit(EventKind::HubNodeSet, ctx::row_ref(&row), json!({ "on": on }));
            Ok(Output::Done)
        }
        (None, false) => {
            // The hub's own node runs threads as any paired node does until
            // its machine is a place: switched off, it is made one, off.
            if ctx.need::<Workspace>(WORKSPACE_KEY)?.local_node.is_none() {
                return skipped("the hub's machine runs no node");
            }
            hub_set_node(ctx, &HubSetNode { on: true, name: a.name.clone() })?;
            hub_set_node(ctx, a)
        }
        (None, true) => make_hub_node(ctx, a.name.as_deref(), None, None),
    }
}

/// Once another machine runs threads, the hub's own machine is a place
/// too (`This machine`), so it keeps running threads beside it: as many at
/// once as a paired machine of its size, and the next machine takes what
/// it has no room for. Only for a hub that runs a node of its own (not
/// revoked, no provider's sandbox) and has no such place yet.
pub(crate) fn ensure_hub_node(ctx: &mut Ctx) -> R<()> {
    let Some(local) = ctx.get::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.local_node) else {
        return Ok(());
    };
    let Some(local) = ctx.get::<Node>(local.as_str())? else {
        return Ok(());
    };
    if local.revoked || local.sandbox.is_some() || hub_node(ctx)?.is_some() {
        return Ok(());
    }
    let room = (super::pairing::node_place_at_once(&local), WhenFull::Next);
    make_hub_node(ctx, None, None, Some(room))?;
    Ok(())
}

/// Make the node place on the hub's machine, switched on. `like`: a place
/// whose capacity it takes (how many at once, when full, how long it keeps
/// idle threads, its updates); else two at once, queued when full. `room`:
/// how many at once and when full, over either.
fn make_hub_node(ctx: &mut Ctx, name: Option<&str>, like: Option<&Place>, room: Option<(u32, WhenFull)>) -> R<Output> {
    let name = name.map(str::trim).filter(|n| !n.is_empty()).unwrap_or("This machine").to_owned();
    let added = super::setup::place_add(
        ctx,
        &PlaceAdd {
            id: None,
            provider: "here".into(),
            name,
            kind: PlaceKind::Node,
            location: Where::Here,
            at_once: room.as_ref().map_or_else(|| like.map_or(2, |place| place.at_once.max(1)), |(at_once, _)| (*at_once).max(1)),
            when_full: room.map_or_else(|| like.map_or(WhenFull::Queue, |place| place.when_full.clone()), |(_, when_full)| when_full),
            keeps_idle: like.and_then(|place| place.keeps_idle),
            updates: like.map(|place| place.updates),
            region: None,
            reach: like.map(|place| place.reach.clone()),
        },
    )?;
    if let Some(mut row) = hub_node(ctx)? {
        // It runs its threads on the hub's own node, once paired.
        let local = ctx.need::<Workspace>(WORKSPACE_KEY)?.local_node;
        if local.is_some() && row.node != local {
            row.node = local.clone();
            ctx.put(&mut row)?;
        }
        // The place made for that node when it paired is this one now:
        // what named it names this place, and it goes.
        if let Some(local) = &local {
            super::pairing::drop_node_place(ctx, local, Some(&row.id))?;
        }
        ctx.emit(EventKind::HubNodeSet, ctx::row_ref(&row), json!({ "on": true, "node": row.node }));
    }
    Ok(added)
}

// ------------------------------------------------------------- migration

/// A record from before the hub stopped running threads may keep threads
/// at the hub: placed there, pinned there, offered it by their project, or
/// queued for it. Once, they are moved to the node on the hub's machine,
/// made (switched on, named `This machine`) if there is none, so none waits
/// forever for a place that takes no thread.
pub(crate) fn move_threads_off_hub(ctx: &mut Ctx) -> R<()> {
    let Some(mut workspace) = ctx.get::<Workspace>(WORKSPACE_KEY)? else {
        return Ok(());
    };
    if workspace.threads_off_hub {
        return Ok(());
    }
    let hub_places: Vec<Place> = ctx.list::<Place>("1", &[])?.into_iter().filter(|p| p.kind == PlaceKind::Hub).collect();
    let hubs: BTreeSet<PlaceId> = hub_places.iter().map(|p| p.id.clone()).collect();
    let on_hub = |place: &Option<PlaceId>| place.as_ref().is_some_and(|p| hubs.contains(p));
    let threads: Vec<Thread> = if hubs.is_empty() {
        Vec::new()
    } else {
        ctx.list::<Thread>("1", &[])?.into_iter().filter(|t| on_hub(&t.place) || on_hub(&t.pinned_place)).collect()
    };
    let projects: Vec<Project> = if hubs.is_empty() {
        Vec::new()
    } else {
        ctx.list::<Project>("1", &[])?.into_iter().filter(|p| p.settings.task_places.iter().any(|s| hubs.contains(&s.place))).collect()
    };
    let queued: Vec<QueueEntry> = if hubs.is_empty() {
        Vec::new()
    } else {
        ctx.list::<QueueEntry>("1", &[])?.into_iter().filter(|e| matches!(&e.waits_for, Capacity::Place { place } if hubs.contains(place))).collect()
    };
    let mut node = None;
    if !(threads.is_empty() && projects.is_empty() && queued.is_empty()) {
        if hub_node(ctx)?.is_none() {
            // It takes the threads the hub ran, so it takes the hub's room
            // for them too.
            make_hub_node(ctx, None, hub_places.first(), None)?;
        }
        node = hub_node(ctx)?.map(|p| p.id);
    }
    if let Some(node) = &node {
        for mut thread in threads.iter().cloned() {
            if on_hub(&thread.place) {
                thread.place = Some(node.clone());
            }
            if on_hub(&thread.pinned_place) {
                thread.pinned_place = Some(node.clone());
            }
            ctx.put(&mut thread)?;
        }
        for mut project in projects.iter().cloned() {
            let mut places: Vec<PlaceSwitch> = Vec::new();
            for switch in &project.settings.task_places {
                let place = if hubs.contains(&switch.place) { node.clone() } else { switch.place.clone() };
                match places.iter_mut().find(|s| s.place == place) {
                    Some(have) => have.on |= switch.on,
                    None => places.push(PlaceSwitch { place, on: switch.on }),
                }
            }
            project.settings.task_places = places;
            ctx.put(&mut project)?;
        }
        for mut entry in queued.iter().cloned() {
            entry.waits_for = Capacity::Place { place: node.clone() };
            ctx.put(&mut entry)?;
        }
        // The queue is looked at again: the node may have room now.
        ctx.room = true;
    }
    workspace = ctx.need(WORKSPACE_KEY)?;
    workspace.threads_off_hub = true;
    ctx.put(&mut workspace)?;
    if node.is_some() {
        ctx.emit(
            EventKind::ThreadsMovedOffHub,
            ctx::row_ref(&workspace),
            json!({
                "to": node,
                "threads": threads.iter().map(|t| &t.id).collect::<Vec<_>>(),
                "projects": projects.iter().map(|p| &p.id).collect::<Vec<_>>(),
                "queued": queued.len(),
            }),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    use super::*;

    /// `source` as it is compiled: its comments and layout left out.
    fn code(source: &str) -> String {
        source.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with("//")).collect::<Vec<_>>().join("\n")
    }

    /// A source file but its tests, the module it ends in. A helper for
    /// tests alone further up is read as code, and so is all after it.
    fn without_tests(source: &str) -> &str {
        let (code, tests) = source.rsplit_once("\n#[cfg(test)]\nmod tests {\n").expect("the file ends in its tests");
        assert_eq!(tests.find("\n}\n"), Some(tests.len() - 3), "nothing stands after the tests");
        code
    }

    /// The function `name` of `source`, from its first line to its last.
    fn function<'a>(source: &'a str, name: &str) -> &'a str {
        let starts: Vec<usize> = source.match_indices(&format!("\nfn {name}(")).map(|(at, _)| at + 1).collect();
        let [start] = starts[..] else { panic!("one `{name}`, not {}", starts.len()) };
        let end = source[start..].find("\n}\n").expect("its end");
        &source[start..start + end + 2]
    }

    /// Code after a helper for tests alone is held to the version too, and so
    /// is that helper; only the tests at the end are not.
    #[test]
    fn a_test_only_helper_hides_no_code_after_it() {
        let source = "fn a() {}\n\n#[cfg(test)]\nfn helper() {}\n\n// Why.\nfn b() {\n    a()\n}\n\n#[cfg(test)]\nmod tests {\n    fn c() {}\n}\n";
        assert_eq!(code(without_tests(source)), "fn a() {}\n#[cfg(test)]\nfn helper() {}\nfn b() {\na()\n}");
        assert_eq!(function(source, "b"), "fn b() {\n    a()\n}");
    }

    /// The rules a job's keys are cut by, held to their version: a record
    /// cut by the old ones is read whole again only when it is raised.
    #[test]
    fn the_rules_a_jobs_keys_are_cut_by_are_held_to_their_version() {
        let rules = [
            code(without_tests(include_str!("../../../proto/src/link_tokens.rs"))),
            code(without_tests(include_str!("../../../proto/src/userinfo.rs"))),
            code(function(include_str!("upkeep.rs"), "cut_texts")),
            may_hold_a_key("body"),
            JOB_TEXTS.join(","),
            EVENT_TEXTS.join(","),
            ENDED_STATES.join(","),
            EVENT_KINDS.map(|kind| kind.as_str()).join(","),
        ];
        assert!(rules.iter().all(|rule| !rule.is_empty()));
        let digest: String = Sha256::digest(rules.join("\n\n")).iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(
            (JOB_KEY_RULES_VERSION, digest.as_str()),
            (3, "328c1c4dd8a7860c517969ac03537cbe48db78ecda5ddff62d9806ab3f3c20c3"),
            "What is cut from a job, or how it is found, has changed. If anything is found or cut now that was not, raise JOB_KEY_RULES_VERSION, \
             or no record already cut is ever read again for it; then put the version and the digest here."
        );
    }
}
