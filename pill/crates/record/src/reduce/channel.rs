//! Channels are plugins (BRIEF-P1, the record's part).
//!
//! A `plugin` row is an installed package; a `channel` row is a plugin,
//! its settings, the names of its secrets and the place that runs it. A
//! member may have one or many. A channel flagged `assistant` is his
//! assistant line: what he sends on it lands in his one assistant thread,
//! and the reply goes back on the channel it came from. A contact is
//! reached on a channel by an address of a kind its plugin uses, never on
//! one that reaches only the member's own line. How the agent writes on a
//! channel is a style: a preset name and the member's own words, any
//! preset on any channel; a contact may have their own style there, and a
//! voice where the plugin lists voices.
//!
//! The record judges by what it keeps of a plugin's manifest (whom it
//! reaches, its kinds of address, whether it lists voices); the hub reads
//! the manifest, runs the package and gives a secret's value only to the
//! plugin it is configured for.

use pill_proto::command::*;
use pill_proto::*;
use serde_json::json;

use super::{created, named};
use crate::ctx::{self, conflict, invalid, no, not_allowed, Ctx, R};
use crate::{derive, may};

/// The title the member's assistant thread starts with.
pub(crate) const THREAD_TITLE: &str = "Personal assistant";

// ------------------------------------------------------------------ plugins

/// A plugin's name as it may be kept: not empty, and plain text on one line,
/// as a sandbox provider's is (`places::provider_named`), since it is shown
/// and said in the same places.
pub(crate) fn plugin_name_plain(name: &str) -> R<()> {
    named(name, "the plugin's name")?;
    pill_proto::places::check_plain_name("the plugin's name", name.trim()).or_else(invalid)
}

/// A plugin's id as a command names one there already (an update, a
/// removal): plain text on one line, since an ask's title says it. Held to
/// as a thread's ask is raised, and no more than that: one kept from before
/// ids were held to [`plugin_id_new`] is still brought up to date or
/// removed, and by the member whatever it holds.
pub(crate) fn plugin_id_plain(id: &str) -> R<()> {
    pill_proto::places::check_plain_name("the plugin's id", id).or_else(invalid)
}

/// The id a plugin comes in under: reverse-DNS, the rule every manifest's
/// is held to (`places::plugin_id_ok`), so none is told from another by a
/// joiner or a variation selector no one sees. Held to as one is installed
/// and as a thread's ask to is raised, never on a row kept from before.
pub(crate) fn plugin_id_new(id: &str) -> R<()> {
    if !pill_proto::places::plugin_id_ok(id) {
        return invalid("the plugin's id is not reverse-DNS, such as `dev.example.chat`: lower-case letters, digits and `-`, in two parts or more joined by `.`");
    }
    Ok(())
}

/// What an ask to install or update a plugin says of it in the ask's title
/// beside its name: its version, one its manifest may say
/// (`places::plugin_version_ok`), and what it asks to reach and read, each
/// plain text on one line. A thread's is refused before it is asked, and
/// the command itself here, whoever sends it.
pub(crate) fn plugin_said_plain(version: &str, permissions: &PluginPermissions) -> R<()> {
    named(version, "the plugin's version")?;
    if let Some(long) = pill_proto::places::plugin_version_long(version) {
        return invalid(format!("the plugin's version {long}"));
    }
    if !pill_proto::places::plugin_version_ok(version) {
        return invalid("the plugin's version is not one such as `1.0.0` or `1.0.0-rc.1`: MAJOR.MINOR.PATCH, in plain letters, digits, `.`, `-` and `+`");
    }
    for (asked, what) in [(&permissions.network, "a host it may reach"), (&permissions.files, "a file it may read")] {
        for one in asked {
            pill_proto::places::check_plain_name(what, one).or_else(invalid)?;
        }
    }
    Ok(())
}

fn plugin_parts(a: &PluginInstall) -> R<()> {
    plugin_id_new(a.id.trim())?;
    named(&a.name, "the plugin's name")?;
    named(&a.kind, "the plugin's kind")?;
    offered(
        &a.version,
        &a.manifest_hash,
        &a.package,
        &a.permissions,
        &a.offers,
    )
}

fn offered(
    version: &str,
    hash: &str,
    package: &str,
    permissions: &PluginPermissions,
    offers: &PluginOffers,
) -> R<()> {
    plugin_said_plain(version, permissions)?;
    if !hash.starts_with("sha256:") || hash.len() <= "sha256:".len() {
        return invalid("the manifest's hash is `sha256:` and its digest");
    }
    named(package, "the folder the package is in")?;
    for kind in &offers.addresses {
        if !ADDRESS_KINDS.contains(&kind.as_str()) {
            return invalid(format!(
                "`{kind}` is no kind of address: one of {}",
                ADDRESS_KINDS.join(", ")
            ));
        }
    }
    Ok(())
}

fn plugin_row(a: &PluginInstall) -> Plugin {
    Plugin {
        id: a.id.trim().to_owned(),
        name: a.name.trim().to_owned(),
        version: a.version.clone(),
        kind: a.kind.clone(),
        manifest_hash: a.manifest_hash.clone(),
        source: a.source.clone(),
        package: a.package.clone(),
        approved: a.permissions.clone(),
        offers: a.offers.clone(),
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    }
}

/// A package from a file, a git URL, a URL or a thread of the workspace.
/// A thread's install is the member's to approve: the record asks him
/// first, with the permissions in the ask.
///
/// Its name is held to [`plugin_name_plain`] here, where every plugin not
/// pill.dev's own comes in (one attached too), and never in
/// [`plugin_parts`]: what pill.dev ships is brought up to date by it at each
/// start, and one kept from before the rule is changed without its name.
pub(crate) fn plugin_install(ctx: &mut Ctx, a: &PluginInstall) -> R<Output> {
    // `dev.pill` and `dev.pill.*` are what pill.dev ships: only the hub
    // installs those (`HubPluginBuiltIn`), never a member or an agent.
    // Said first, so `Dev.Pill.x` is told whose it is, not how it is written.
    if pill_proto::integrations_exec::is_reserved_built_in_id(a.id.trim()) {
        return invalid(pill_proto::integrations_exec::reserved_id_refused());
    }
    plugin_parts(a)?;
    plugin_name_plain(&a.name)?;
    match &a.source {
        PluginSource::BuiltIn => {
            return invalid("what pill.dev ships, the hub installs itself");
        }
        PluginSource::File { path } => named(path, "the file it came from")?,
        PluginSource::Git { url } | PluginSource::Url { url } => named(url, "where it came from")?,
        PluginSource::MadeHere { thread } => {
            ctx.need::<Thread>(thread.as_str())?;
        }
    }
    if ctx.exists(RowKind::Plugin, a.id.trim())? {
        return no(Rejected::Exists {
            row: RowRef::new(RowKind::Plugin, a.id.trim()),
        });
    }
    let mut row = plugin_row(a);
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::PluginInstalled,
        ctx::row_ref(&row),
        json!({ "version": row.version, "source": row.source, "permissions": row.approved }),
    );
    Ok(created(&row))
}

/// A plugin pill.dev ships: installed, or brought to the version this hub
/// ships, with what its manifest asks.
pub(crate) fn plugin_built_in(ctx: &mut Ctx, a: &PluginInstall) -> R<Output> {
    plugin_parts(a)?;
    if a.source != PluginSource::BuiltIn {
        return invalid("the hub installs only what pill.dev ships this way");
    }
    let Some(mut row) = ctx.get::<Plugin>(a.id.trim())? else {
        let mut row = plugin_row(a);
        ctx.put(&mut row)?;
        ctx.emit(
            EventKind::PluginInstalled,
            ctx::row_ref(&row),
            json!({ "version": row.version, "source": row.source, "permissions": row.approved }),
        );
        return Ok(created(&row));
    };
    if row.source != PluginSource::BuiltIn {
        return conflict(format!(
            "{} is installed from elsewhere; remove it before pill.dev's own is",
            row.id
        ));
    }
    // What it offers is read from its manifest by this hub: a hub that
    // reads more of it than the last one did brings the row up to date,
    // the manifest the same.
    if row.version == a.version
        && row.manifest_hash == a.manifest_hash
        && row.package == a.package
        && row.offers == a.offers
    {
        return Ok(Output::Skipped {
            reason: "that version is installed".into(),
        });
    }
    let from = std::mem::replace(&mut row.version, a.version.clone());
    row.name = a.name.trim().to_owned();
    row.manifest_hash = a.manifest_hash.clone();
    row.package = a.package.clone();
    row.approved = a.permissions.clone();
    row.offers = a.offers.clone();
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::PluginUpdated,
        ctx::row_ref(&row),
        json!({ "from": from, "version": row.version }),
    );
    Ok(Output::Done)
}

/// A new version. What it asks for that it did not before is named in
/// the event: from a thread, the member's ask shows it.
pub(crate) fn plugin_update(ctx: &mut Ctx, a: &PluginUpdate) -> R<Output> {
    let mut row: Plugin = ctx.need(&a.plugin)?;
    if row.source == PluginSource::BuiltIn {
        return conflict("the hub brings what pill.dev ships to its own version");
    }
    offered(
        &a.version,
        &a.manifest_hash,
        &a.package,
        &a.permissions,
        &a.offers,
    )?;
    if row.version == a.version
        && row.manifest_hash == a.manifest_hash
        && row.approved == a.permissions
        && row.offers == a.offers
    {
        return Ok(Output::Skipped {
            reason: "that version is installed".into(),
        });
    }
    let grew = a.permissions.grew_from(&row.approved);
    let from = std::mem::replace(&mut row.version, a.version.clone());
    row.manifest_hash = a.manifest_hash.clone();
    row.package = a.package.clone();
    row.approved = a.permissions.clone();
    row.offers = a.offers.clone();
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::PluginUpdated,
        ctx::row_ref(&row),
        json!({ "from": from, "version": row.version, "grew": grew }),
    );
    Ok(Output::Done)
}

/// A plugin as a refusal names it to the member: its name, never its id
/// (an internal id such as `dev.example.chat` is no words for the UI);
/// a row with no name reads "this plugin". Never the sentence's first word:
/// the app capitalises that, and a name such as `iMessage` keeps its own.
fn plugin_named(name: &str) -> &str {
    match name.trim() {
        "" => "this plugin",
        name => name,
    }
}

/// Refused while a channel uses it, naming the channels and the plugin.
pub(crate) fn plugin_remove(ctx: &mut Ctx, a: &OnPlugin) -> R<Output> {
    let row: Plugin = ctx.need(&a.plugin)?;
    if row.source == PluginSource::BuiltIn {
        return conflict("pill.dev ships it; a channel that uses it can be removed instead");
    }
    let mut using: Vec<String> = ctx
        .list::<Channel>("1", &[])?
        .into_iter()
        .filter(|channel| channel.plugin.as_deref() == Some(row.id.as_str()))
        .map(|channel| channel.name)
        .collect();
    if !using.is_empty() {
        using.sort();
        let one = using.len() == 1;
        return conflict(format!(
            "the channel{} {} run{} on {}: remove {} first",
            if one { "" } else { "s" },
            using.join(", "),
            if one { "s" } else { "" },
            plugin_named(&row.name),
            if one { "it" } else { "them" },
        ));
    }
    ctx.remove(RowKind::Plugin, &row.id)?;
    ctx.emit(
        EventKind::PluginRemoved,
        RowRef::new(RowKind::Plugin, row.id.as_str()),
        json!({}),
    );
    Ok(Output::Done)
}

// ----------------------------------------------------------------- channels

pub(crate) fn plugin_of(ctx: &Ctx, channel: &Channel) -> R<Option<Plugin>> {
    plugin_on(ctx.conn, channel)
}

/// [`plugin_of`], read from the record outside a change.
pub(crate) fn plugin_on(conn: &rusqlite::Connection, channel: &Channel) -> R<Option<Plugin>> {
    match &channel.plugin {
        Some(id) => ctx::get::<Plugin>(conn, id),
        None => Ok(None),
    }
}

/// Whether the member is written to on an assistant line: his own address
/// there, or the line's own on a plugin that reaches only his.
pub(crate) fn member_reached_on(ctx: &Ctx, line: &Channel) -> R<bool> {
    if line.member_address.is_some() {
        return Ok(true);
    }
    if line.own_address.is_none() {
        return Ok(false);
    }
    Ok(plugin_of(ctx, line)?.is_some_and(|plugin| plugin.offers.audience == Audience::SelfOnly))
}

/// Whether a thread may send on a line, by the same test `guarded_as`
/// holds a send to: its own line while it is not sealed, or one whose
/// reach covers it. The member may send on any.
fn usable(using: Option<(&Thread, &Reaching)>, line: &Channel) -> bool {
    match using {
        None => true,
        Some((thread, reaching)) => {
            // Never the In-app line from sealed work (`in_app::sealed_wall`),
            // whatever its reach names.
            if line.is_in_app() && reaching.sealed() {
                return false;
            }
            (pill_proto::line_of(thread).as_deref() == Some(line.name.as_str()) && !reaching.sealed()) || reaching.covers(&line.reach)
        }
    }
}

/// The owner's default assistant line, by one fixed order and never by how
/// the record keys its channels (by name, so `Telegram` before `iMessage`).
/// Of the assistant lines he is reached on that the thread (if any) may
/// use ([`usable`]): his chosen line (`workspace.assistant.unknown
/// .owner_line`) when it is not paused; else the unpaused line he himself
/// last wrote on (`traffic.last_owner_in`, never anyone else's message);
/// else, before he has written since that was kept, the line his
/// assistant thread replies on; else the earliest added unpaused line; and
/// only when all are paused, his chosen line or the earliest. A line the
/// thread may not use is never picked, nor named. A line still being set
/// up (`setting_up`) is left out while any unpaused finished one is in the
/// pool: setup's hello stamps `last_owner_in` there, and only his
/// assistant thread or his own hand may send on it ([`setting_up_send`]).
/// A paused finished line never pushes it out: nothing is sent on that.
/// Setup's hello still answers on it ([`answering_line`]).
pub(crate) fn default_owner_line(ctx: &Ctx, thread: Option<&Thread>) -> R<Option<Channel>> {
    let reaching = match thread {
        Some(thread) => Some(super::reach::reaching(ctx, thread)?),
        None => None,
    };
    let using = thread.zip(reaching.as_ref());
    let mut pool = Vec::new();
    for line in ctx.list::<Channel>("1", &[])? {
        if line.assistant && usable(using, &line) && member_reached_on(ctx, &line)? {
            pool.push(line);
        }
    }
    finished_first(&mut pool);
    let (chosen, replies) = owner_choice(ctx)?;
    Ok(pick_owner_line(pool, chosen.as_deref(), replies.as_deref()))
}

/// A pool of the owner's lines with those still being set up left out,
/// while any unpaused finished one is in it.
fn finished_first(pool: &mut Vec<Channel>) {
    if pool.iter().any(|line| !line.setting_up && !line.line.paused) {
        pool.retain(|line| !line.setting_up);
    }
}

/// The owner's chosen line, and the line his assistant thread replies on.
fn owner_choice(ctx: &Ctx) -> R<(Option<String>, Option<String>)> {
    let Some(workspace) = ctx.get::<Workspace>(WORKSPACE_KEY)? else {
        return Ok((None, None));
    };
    let replies = match &workspace.assistant_thread {
        Some(thread) => ctx.get::<Thread>(thread.as_str())?.and_then(|t| t.reply_on).map(|on| on.channel),
        None => None,
    };
    Ok((workspace.assistant.unknown.owner_line, replies))
}

/// [`default_owner_line`]'s order over lines already gathered: `chosen`
/// is his chosen line, `replies` the line his assistant thread replies on.
fn pick_owner_line(pool: Vec<Channel>, chosen: Option<&str>, replies: Option<&str>) -> Option<Channel> {
    let earliest = |line: &Channel| (line.created_rev, line.name.clone());
    let (open, paused): (Vec<Channel>, Vec<Channel>) = pool.into_iter().partition(|line| !line.line.paused);
    if !open.is_empty() {
        if let Some(line) = chosen.and_then(|name| open.iter().find(|line| line.name == name)) {
            return Some(line.clone());
        }
        let last_owner_in = open
            .iter()
            .filter(|line| line.traffic.last_owner_in.is_some())
            .min_by_key(|line| (std::cmp::Reverse(line.traffic.last_owner_in), earliest(line)));
        if let Some(line) = last_owner_in {
            return Some(line.clone());
        }
        // Before he has written on any since `last_owner_in` was kept: the
        // line his assistant thread replies on, which only his own
        // messages set.
        if let Some(line) = replies.and_then(|name| open.iter().find(|line| line.name == name)) {
            return Some(line.clone());
        }
        return open.into_iter().min_by_key(earliest);
    }
    if let Some(line) = chosen.and_then(|name| paused.iter().find(|line| line.name == name)) {
        return Some(line.clone());
    }
    paused.into_iter().min_by_key(earliest)
}

/// Where the hub texts `member` that a new sender waits on `written_on`: a
/// line and his own address there. His chosen line, else the one they wrote
/// on, else his default ([`pick_owner_line`]); of his assistant lines that
/// are on and finished. None: no line reaches him.
///
/// Never the In-app chat, which is his assistant's conversation; nor a line
/// that would hear the notice back as his (one with no address of his apart
/// from its own: a speaker, a note to self), which would hand a stranger's
/// words to his assistant; nor another member's line (one that names no
/// member is the workspace's owner's, and so is the chosen line: another
/// member is told on his own lines or on none). A sealed line's senders are
/// told of on that line alone.
pub(crate) fn senders_notice_to(ctx: &Ctx, member: &MemberId, written_on: &str, sealed: bool) -> R<Option<(String, ChannelAddress)>> {
    let owners = super::assistant::owner_member(ctx)?.as_ref() == Some(member);
    let mut pool: Vec<Channel> = ctx
        .list::<Channel>("1", &[])?
        .into_iter()
        .filter(|line| line.assistant && !line.line.paused && !line.setting_up && !line.is_in_app())
        .filter(|line| line.member_address.as_ref().is_some_and(|member| !is_lines_own(line, member)))
        .filter(|line| line.member.as_ref().map_or(owners, |own| own == member))
        .filter(|line| !sealed || line.name == written_on)
        .collect();
    let (chosen, replies) = if owners { owner_choice(ctx)? } else { (None, None) };
    let named = |name: &str| pool.iter().position(|line| line.name == name);
    let line = match chosen.as_deref().and_then(named).or_else(|| named(written_on)) {
        Some(at) => Some(pool.swap_remove(at)),
        None => pick_owner_line(pool, None, replies.as_deref()),
    };
    Ok(line.and_then(|line| line.member_address.map(|to| (line.name, to))))
}

/// The owner's chosen line let go when that line goes or stops being an
/// assistant line: never left naming a line that is not his.
fn let_go_owner_line(ctx: &mut Ctx, name: &str) -> R<()> {
    let Some(mut workspace) = ctx.get::<Workspace>(WORKSPACE_KEY)? else {
        return Ok(());
    };
    if workspace.assistant.unknown.owner_line.as_deref() == Some(name) {
        workspace.assistant.unknown.owner_line = None;
        ctx.put(&mut workspace)?;
    }
    Ok(())
}

/// An address of a kind there is, and one the plugin uses.
fn address_fits(plugin: Option<&Plugin>, address: &ChannelAddress, what: &str) -> R<()> {
    named(&address.address, what)?;
    if !ADDRESS_KINDS.contains(&address.kind.as_str()) {
        return invalid(format!(
            "`{}` is no kind of address: one of {}",
            address.kind,
            ADDRESS_KINDS.join(", ")
        ));
    }
    kind_fits(plugin, &address.kind)
}

fn kind_fits(plugin: Option<&Plugin>, kind: &str) -> R<()> {
    match plugin {
        Some(plugin)
            if !plugin.offers.addresses.is_empty()
                && !plugin.offers.addresses.iter().any(|k| k == kind) =>
        {
            invalid(format!(
                "{} takes {} addresses, not {kind}",
                plugin.name,
                plugin.offers.addresses.join(" or ")
            ))
        }
        _ => Ok(()),
    }
}

/// A contact's address on a channel: a channel the record has, never one
/// that reaches only the member's own line, and of a kind its plugin uses.
pub(crate) fn contact_address(ctx: &Ctx, address: &Address) -> R<()> {
    named(&address.address, "an address")?;
    let channel: Channel = ctx.need(&address.channel)?;
    let plugin = plugin_of(ctx, &channel)?;
    if let Some(plugin) = &plugin {
        if plugin.offers.audience == Audience::SelfOnly {
            return invalid(format!(
                "{} reaches only the member's own line: no contact is reached on it",
                channel.name
            ));
        }
    }
    if let Some(kind) = &address.kind {
        if !ADDRESS_KINDS.contains(&kind.as_str()) {
            return invalid(format!(
                "`{kind}` is no kind of address: one of {}",
                ADDRESS_KINDS.join(", ")
            ));
        }
        kind_fits(plugin.as_ref(), kind)?;
    }
    Ok(())
}

fn style_fits(style: &ChannelStyle) -> R<()> {
    if style.preset == StylePreset::Custom
        && style
            .instructions
            .as_deref()
            .is_none_or(|text| text.trim().is_empty())
    {
        return invalid("custom is the member's own instructions: give them");
    }
    Ok(())
}

fn secrets_fit(secrets: &[SecretName]) -> R<()> {
    for (n, secret) in secrets.iter().enumerate() {
        // A value pasted in Settings is the hub's key store's: it never
        // reaches a row.
        if secret.value.is_some() {
            return invalid("a secret's value is kept by the hub, never written: name the kept secret");
        }
        named(&secret.name, "the plugin's name for a secret")?;
        named(&secret.secret_ref, "the name of the kept secret")?;
        if secrets[..n].iter().any(|before| before.name == secret.name) {
            return invalid(format!("`{}` is named twice", secret.name));
        }
    }
    Ok(())
}

/// The member's assistant thread: the one he has, unless it, or the project
/// it was moved into, was archived.
/// Tagged with the owner's contact once there is one (`tag_owners_thread`).
pub(crate) fn assistant_thread(ctx: &mut Ctx, member: &MemberId) -> R<ThreadId> {
    let mut workspace: Workspace = ctx.need(WORKSPACE_KEY)?;
    if let Some(thread) = &workspace.assistant_thread {
        if let Some(row) = ctx.get::<Thread>(thread.as_str())? {
            // Settled, it is still his: tagged his (once there is his
            // contact) before a new one takes its place, and marked one he
            // had either way, so it is never taken for a thread of work.
            tag_owners_thread(ctx)?;
            // Moved into a project archived since, it runs no turn either.
            if row.state != ThreadState::Archived && !crate::hub::project_archived(ctx, &row)? {
                return Ok(row.id);
            }
            former_owners_thread(ctx, &row.id)?;
        }
    }
    // It runs on the Assistant's model, else the workspace's default
    // model, as a project made with none does: else its first turn has no
    // harness to run in. Of the hub's own pick, only a model that runs now
    // ([`super::setup::default_runs`]): a chat model in a harness that has
    // been added. A model the record would not take for a thread (its
    // harness not added) is left out rather than refuse the channel.
    let default = super::setup::assistant_model(ctx, Some(&workspace))?;
    let create = |model: Option<&RoleModel>| ThreadCreate {
        target: None,
        id: None,
        project: None,
        title: THREAD_TITLE.into(),
        role: None,
        model: model.map(|m| m.model.clone()),
        harness: model.and_then(|m| m.harness.clone()),
        place: None,
        anywhere: false,
        paths: Vec::new(),
        origin: Some(ThreadOrigin::Member {
            member: member.clone(),
        }),
        parent: None,
        ask: None,
        outcomes: Vec::new(),
        short_desc: None,
        focus_paths: Vec::new(),
        folder: None,
        effort: None,
        claim_item: None,
        worktree: None,
        claim_lease_ms: None,
        expected_holder_role: None,
        sandbox_image: None,
        first_message: None,
        speed: None,
        source: None,
        handoff: None,
        handoff_post: None,
    };
    let made = match super::run::thread_create(ctx, &create(default.as_ref())) {
        Ok(made) => made,
        Err(_) if default.is_some() => super::run::thread_create(ctx, &create(None))?,
        Err(refused) => return Err(refused),
    };
    let Output::Created { row } = made else {
        return invalid("the assistant thread was not made");
    };
    let Ok(thread) = row.id.parse::<ThreadId>() else {
        return invalid("the assistant thread was not made");
    };
    workspace = ctx.need(WORKSPACE_KEY)?;
    workspace.assistant_thread = Some(thread.clone());
    ctx.put(&mut workspace)?;
    adopt_assistant_model(ctx, &thread)?;
    tag_owners_thread(ctx)?;
    Ok(thread)
}

/// Tags the member's assistant thread with the owner's contact, once
/// there is one and the thread has no tag yet, settled or not: by its tag
/// alone it is then the Assistant's, so settled and replaced by a new one
/// it stays out of Threads and in the owner's history. Its line: the
/// owner's first, else the first assistant line, else none yet
/// ([`owners_tag_line`]). No owner contact is made here. Tagging it, it
/// tags what else is his own and has no tag yet ([`tag_owners_own`]).
/// Tagged already (or none), it tags the assistant threads he had that a
/// record from before this kept untagged ([`tag_former_owners_threads`]).
pub(crate) fn tag_owners_thread(ctx: &mut Ctx) -> R<()> {
    let current = match ctx.get::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.assistant_thread) {
        Some(thread) => ctx.get::<Thread>(thread.as_str())?,
        None => None,
    };
    let Some(mut row) = current.filter(|row| row.assistant.is_none()) else {
        return tag_former_owners_threads(ctx);
    };
    let Some(owner) = super::assistant::owner_in(ctx)? else {
        return Ok(());
    };
    let line = owners_tag_line(ctx, &owner)?;
    super::assistant::tag_thread(ctx, &mut row, &owner, &line, false)?;
    ctx.put(&mut row)?;
    tag_owners_own(ctx, &owner, &line)
}

/// An assistant thread the owner had and has no tag: his own (no
/// channel's, no routine's), outside any project, marked as one of the
/// Assistant's (`follows_assistant`, which no thread of work carries).
const FORMER_OWNERS_UNTAGGED: &str = "project IS NULL \
     AND json_extract(body, '$.assistant') IS NULL \
     AND json_extract(body, '$.follows_assistant') IS NOT NULL \
     AND json_extract(body, '$.origin.kind') = 'member'";

/// The assistant threads the owner had, settled or replaced while his
/// assistant thread was already tagged (a record from before every thread
/// of his was tagged as his contact came), tagged his once there is his
/// contact: they leave Threads for his history. Reads only such threads,
/// and the owner's contact only when there is one.
fn tag_former_owners_threads(ctx: &mut Ctx) -> R<()> {
    let former = ctx.list::<Thread>(FORMER_OWNERS_UNTAGGED, &[])?;
    if former.is_empty() {
        return Ok(());
    }
    let Some(owner) = super::assistant::owner_in(ctx)? else {
        return Ok(());
    };
    let line = owners_tag_line(ctx, &owner)?;
    for mut row in former {
        super::assistant::tag_thread(ctx, &mut row, &owner, &line, false)?;
        ctx.put(&mut row)?;
    }
    Ok(())
}

/// The line a thread of the owner's is tagged on when no message says
/// which: his first, else his default assistant line
/// ([`default_owner_line`]), else the earliest added assistant line, else
/// none yet.
pub(crate) fn owners_tag_line(ctx: &Ctx, owner: &Contact) -> R<String> {
    if let Some(at) = owner.addresses.first() {
        return Ok(at.channel.clone());
    }
    if let Some(line) = default_owner_line(ctx, None)? {
        return Ok(line.name);
    }
    Ok(ctx
        .list::<Channel>("1", &[])?
        .into_iter()
        .filter(|c| c.assistant)
        .min_by_key(|c| (c.created_rev, c.name.clone()))
        .map(|c| c.name)
        .unwrap_or_default())
}

/// Every thread of the owner's own that has no tag yet, tagged his now
/// there is his contact: an assistant thread he had (settled, replaced or
/// moved), a helper or handoff of his outside any project, a run of a
/// routine of his (`assistant::Owners::whose`). Each is then held from
/// threads of work by its tag alone, as his assistant thread is.
fn tag_owners_own(ctx: &mut Ctx, owner: &Contact, line: &str) -> R<()> {
    let threads: std::collections::HashMap<ThreadId, Thread> =
        ctx.list::<Thread>("1", &[])?.into_iter().map(|t| (t.id.clone(), t)).collect();
    let mut his = Vec::new();
    {
        let mut owners = super::assistant::Owners::scan(ctx.conn, &threads)?;
        for row in threads.values() {
            if row.assistant.is_none() && owners.whose(row)?.owners() {
                his.push(row.id.clone());
            }
        }
    }
    for id in his {
        let mut row = threads[&id].clone();
        super::assistant::tag_thread(ctx, &mut row, owner, line, false)?;
        ctx.put(&mut row)?;
    }
    Ok(())
}

/// An assistant thread the owner had, as another takes its place (or none
/// does): marked one of the Assistant's (`follows_assistant`, which no
/// thread of work ever carries, kept as it is when it has it), so it is
/// told his while it has no tag (`assistant::Owners::whose`), and tagged
/// his once there is his contact. One in a project, or tagged already, is
/// left as it is.
fn former_owners_thread(ctx: &mut Ctx, thread: &ThreadId) -> R<()> {
    let Some(mut row) = ctx.get::<Thread>(thread.as_str())? else { return Ok(()) };
    if row.project.is_some() || row.assistant.is_some() {
        return Ok(());
    }
    if let Some(owner) = super::assistant::owner_in(ctx)? {
        let line = owners_tag_line(ctx, &owner)?;
        super::assistant::tag_thread(ctx, &mut row, &owner, &line, false)?;
        return ctx.put(&mut row);
    }
    if row.follows_assistant.is_none() {
        // Settled or moved away: it follows the Assistant's model no more.
        row.follows_assistant = Some(false);
        ctx.put(&mut row)?;
    }
    Ok(())
}

/// What the Assistant runs on now, as a thread's row says it: its model
/// (`workspace.set_assistant_model`, else the default model, else the one
/// last used: [`super::setup::assistant_model`]) and the
/// harness for it. None when there is none, or none the record would take
/// for a thread (its harness not added).
pub(crate) fn assistant_runs(ctx: &Ctx) -> R<Option<(String, Option<String>)>> {
    assistant_runs_on(ctx, None)
}

/// Whether one of the Assistant's threads that names no model of its own has
/// one to run on, as its next turn resolves it ([`crate::hub`]'s
/// `model_for`): the Assistant's, else the workspace's default, but never
/// one inferred past a model the member chose for the Assistant.
pub(crate) fn assistant_resolves(ctx: &Ctx) -> R<bool> {
    if assistant_runs(ctx)?.is_some() {
        return Ok(true);
    }
    let workspace: Option<Workspace> = ctx.get(WORKSPACE_KEY)?;
    if workspace.is_some_and(|w| w.assistant_model.is_some() && w.default_model.is_none()) {
        return Ok(false);
    }
    Ok(crate::hub::default_run(ctx, None)?.is_some())
}

/// What the Assistant runs on now ([`assistant_runs`]), for one of its
/// threads when `on` is given. A model that names no harness, where two or
/// more added harnesses run it, runs in the oldest row the record has of
/// them (shipped harnesses in the order they ship, by name); a thread
/// already on that model in one of them stays in its own, so a
/// conversation never changes harness between turns because another
/// harness came to run its model.
pub(crate) fn assistant_runs_on(ctx: &Ctx, on: Option<&Thread>) -> R<Option<(String, Option<String>)>> {
    Ok(assistant_pick(ctx)?.on(ctx, on))
}

/// What the Assistant runs on now, before a thread's own harness is
/// weighed ([`assistant_runs_on`]): read once for every thread
/// [`move_assistant`] moves, as nothing it reads is a thread's.
enum AssistantPick {
    /// The same for every thread: none, or its model in this harness.
    Fixed(Option<(String, Option<String>)>),
    /// Its model names no harness and two or more added harnesses run it
    /// (`running`, the first picked): a thread already on it in one of
    /// them stays there, where that one still runs it (`could`).
    Running { model: String, running: Vec<String>, could: super::setup::Could },
}

impl AssistantPick {
    /// What `on` (or a thread new to it) runs on.
    fn on(&self, ctx: &Ctx, on: Option<&Thread>) -> Option<(String, Option<String>)> {
        use pill_proto::api::harness_id;
        match self {
            AssistantPick::Fixed(fixed) => fixed.clone(),
            AssistantPick::Running { model, running, could } => {
                let own = on
                    .filter(|t| t.model.as_deref() == Some(model.as_str()))
                    .and_then(|t| t.harness.as_ref())
                    .filter(|own| running.iter().any(|h| harness_id(h) == harness_id(own)));
                let picked = own.or(running.first()).cloned();
                super::setup::runs_in(ctx, could, picked.as_deref()).then(|| (model.clone(), picked))
            }
        }
    }
}

fn assistant_pick(ctx: &Ctx) -> R<AssistantPick> {
    let workspace: Option<Workspace> = ctx.get(WORKSPACE_KEY)?;
    let auth = super::setup::auth_of(ctx)?;
    let natives = super::setup::Natives::of_auth(ctx, &auth)?;
    let Some(chosen) = super::setup::assistant_model(ctx, workspace.as_ref())? else {
        return Ok(AssistantPick::Fixed(None));
    };
    // Not known to the record: as `harness_runs` checks it, in the harness
    // named, if any.
    let Some(row) = ctx.get::<Model>(&chosen.model)? else {
        let runs = super::setup::harness_runs(ctx, &chosen.model, chosen.harness.as_ref()).is_ok();
        return Ok(AssistantPick::Fixed(runs.then_some((chosen.model, chosen.harness))));
    };
    // Its harnesses read once, on the workspace's auth read above: what
    // harness it runs in, and whether that one runs it, never read again.
    let could = super::setup::could_run_with(ctx, &row, &auth, &natives)?;
    let only = chosen.harness.clone().or_else(|| super::setup::only_harness_of(&auth, &chosen.model, &could));
    let Some(harness) = only else {
        // Never moved onto pill-router while a harness off it runs it.
        let running = super::setup::running_harnesses_of(ctx, &auth, &chosen.model, &could)?;
        return Ok(AssistantPick::Running { model: chosen.model, running, could });
    };
    // Runs in the harness named; or, naming none, as `harness_runs` has it
    // (the only one that runs it), else in the only one off pill-router of
    // two or more that do, as `default_runs` took it: never refused for
    // there being two where `only` is the one it runs in.
    let runs = match &chosen.harness {
        Some(named) => super::setup::runs_in(ctx, &could, Some(named)),
        None => super::setup::runs_in(ctx, &could, None) || super::setup::runs_in(ctx, &could, Some(&harness)),
    };
    Ok(AssistantPick::Fixed(runs.then_some((chosen.model, Some(harness)))))
}

/// Whether a thread is one of the Assistant's: the member's own assistant
/// thread, or a contact's conversation. A conversation a channel's rule
/// routed into a project is that project's work, on its model: never one.
fn assistants(workspace: Option<&Workspace>, thread: &Thread) -> bool {
    thread.project.is_none()
        && (workspace.and_then(|w| w.assistant_thread.as_ref()) == Some(&thread.id)
            || thread.assistant.is_some()
            || matches!(thread.origin, ThreadOrigin::Channel { .. }))
}

/// One of the Assistant's threads, just made, goes on the Assistant's
/// model and follows it from then on. One in a project stays on its own.
/// Where the model the member chose for the Assistant cannot run, and he set
/// no default, it is left with none: never on one inferred as it was made
/// (`thread.create`), which he did not choose for it.
fn adopt_assistant_model(ctx: &mut Ctx, thread: &ThreadId) -> R<()> {
    let mut row: Thread = ctx.need(thread.as_str())?;
    let workspace: Option<Workspace> = ctx.get(WORKSPACE_KEY)?;
    if !assistants(workspace.as_ref(), &row) {
        return Ok(());
    }
    if let Some((model, harness)) = assistant_runs(ctx)? {
        row.model = Some(model);
        row.harness = harness;
        row.chosen = true;
    } else if workspace.is_some_and(|w| w.assistant_model.is_some() && w.default_model.is_none()) {
        (row.model, row.harness, row.effort) = (None, None, None);
    }
    row.follows_assistant = Some(true);
    ctx.put(&mut row)?;
    Ok(())
}

/// The Assistant's model changed from `before`: each of its threads that
/// follows it goes on with the one it has now, from its next turn. Only a
/// thread between turns has its row moved now; one with a turn running or
/// waiting starts its next on the new model ([`crate::hub`]'s `model_for`),
/// as a handoff would. A thread the member moved to another model by
/// itself stays. One made before this was kept follows when it is still on
/// what the Assistant ran on, and is marked either way. Gives the threads
/// moved.
pub(crate) fn move_assistant(ctx: &mut Ctx, before: Option<&(String, Option<String>)>) -> R<Vec<ThreadId>> {
    // Read once: nothing it reads is a thread's, so moving one leaves it
    // as it was for the next.
    let pick = assistant_pick(ctx)?;
    let Some((model, harness)) = pick.on(ctx, None) else {
        return Ok(Vec::new());
    };
    if before.is_some_and(|(m, h)| *m == model && *h == harness) {
        return Ok(Vec::new());
    }
    let workspace: Option<Workspace> = ctx.get(WORKSPACE_KEY)?;
    let mut moved = Vec::new();
    for mut row in ctx.list::<Thread>("1", &[])? {
        if row.state == ThreadState::Archived || !assistants(workspace.as_ref(), &row) {
            continue;
        }
        let mut marked = false;
        let follows = match row.follows_assistant {
            Some(follows) => follows,
            None => {
                let was = row.model.as_ref().map(|m| (m.clone(), row.harness.clone()));
                let follows = match (&was, before) {
                    (None, _) => true,
                    (Some(was), Some(before)) => was == before,
                    (Some(_), None) => false,
                };
                row.follows_assistant = Some(follows);
                marked = true;
                follows
            }
        };
        // Its own harness kept where the Assistant's model names none and
        // that one still runs it ([`assistant_runs_on`]).
        let (model, harness) = if follows {
            pick.on(ctx, Some(&row)).unwrap_or_else(|| (model.clone(), harness.clone()))
        } else {
            (model.clone(), harness.clone())
        };
        let moves = follows && row.turn.is_none() && (row.model.as_ref() != Some(&model) || row.harness != harness);
        if moves {
            row.model = Some(model);
            row.harness = harness;
            row.chosen = true;
            moved.push(row.id.clone());
        }
        if moves || marked {
            ctx.put(&mut row)?;
        }
    }
    Ok(moved)
}

/// Why a channel is given no place: nothing but the hub runs channels, so
/// one set to a place would only stop. One set to a place before this was
/// refused keeps it until `channel.update` empties it (`clear_place`).
const ONLY_THE_HUB_RUNS_CHANNELS: &str = "only the hub runs channels, and one set to a place would stop: leave `place` out";

pub(crate) fn channel_add(ctx: &mut Ctx, a: &ChannelAdd) -> R<Output> {
    // The In-app channel is added as it always is (`in_app::added`).
    let in_app = super::in_app::added(ctx, a)?;
    let a = in_app.as_ref().unwrap_or(a);
    named(&a.name, "a channel's name")?;
    super::setup::channel_settings(&a.settings)?;
    let plugin = match &a.plugin {
        Some(id) => Some(ctx.need::<Plugin>(id)?),
        None => None,
    };
    let kind = match (&plugin, a.kind.trim()) {
        (Some(plugin), "") => plugin.id.clone(),
        (Some(plugin), kind) if kind != plugin.id => {
            return invalid(format!(
                "a plugin's channel is of the plugin's kind, {}",
                plugin.id
            ))
        }
        (_, kind) => kind.to_owned(),
    };
    named(&kind, "the channel's kind")?;
    secrets_fit(&a.secrets)?;
    if a.place.is_some() {
        return invalid(ONLY_THE_HUB_RUNS_CHANNELS);
    }
    if let Some(own) = &a.own_address {
        address_fits(plugin.as_ref(), own, "the channel's own line")?;
    }
    if let Some(member) = &a.member_address {
        address_fits(plugin.as_ref(), member, "the member's address on it")?;
    }
    if let Some(style) = &a.style {
        style_fits(style)?;
    }
    if ctx.exists(RowKind::Channel, &a.name)? {
        return no(Rejected::Exists {
            row: RowRef::new(RowKind::Channel, a.name.as_str()),
        });
    }
    let member = ctx.actor.member().cloned();
    let mut row = Channel {
        name: a.name.clone(),
        kind,
        settings: a.settings.clone(),
        plugin: plugin.map(|plugin| plugin.id),
        secrets: a.secrets.clone(),
        place: None,
        assistant: a.assistant,
        member: member.clone(),
        own_address: a.own_address.clone(),
        member_address: a.member_address.clone(),
        style: a.style.clone(),
        reach: Reach::everywhere(),
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
        line: Default::default(),
        traffic: Default::default(),
        setting_up: a.setting_up,
        notices: Vec::new(),
    };
    let thread = match (a.assistant, &member) {
        (true, Some(member)) => Some(assistant_thread(ctx, member)?),
        (true, None) => return invalid("an assistant line is a member's"),
        _ => None,
    };
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::ChannelAdded,
        ctx::row_ref(&row),
        json!({ "kind": row.kind, "plugin": row.plugin, "assistant": row.assistant, "thread": thread }),
    );
    Ok(created(&row))
}

pub(crate) fn channel_update(ctx: &mut Ctx, a: &ChannelUpdate) -> R<Output> {
    let mut row: Channel = ctx.need(&a.channel)?;
    super::in_app::update_fits(&row, a)?;
    // Set up once, a channel is never set back to being set up: that would
    // open its plugin switch and its always-allowed removal again.
    if a.setting_up == Some(true) && !row.setting_up {
        return conflict(format!("{} is set up already: it is never set back to being set up", row.name));
    }
    let mut plugin = plugin_of(ctx, &row)?;
    let switched = match a.plugin.as_deref().map(str::trim) {
        Some(id) if Some(id) != row.plugin.as_deref() => Some(switch_plugin(ctx, &mut row, id)?),
        _ => None,
    };
    let moved_plugin = switched.is_some();
    if let Some(new) = switched {
        plugin = Some(new);
    }
    // Sign-ins given again, other adapter settings or another own line may
    // be another account's: the plan its health showed goes, until the
    // plugin says the new one. Any sign-ins given count: the hub keeps a value pasted again
    // under the name it had, so the names alone never tell. Another plugin
    // is another account (its health went with the switch already).
    let mut account_moved = a.secrets.is_some() || moved_plugin;
    if let Some(settings) = &a.settings {
        super::setup::channel_settings(settings)?;
        account_moved |= settings.adapter != row.settings.adapter;
        row.settings = settings.clone();
    }
    if let Some(secrets) = &a.secrets {
        secrets_fit(secrets)?;
        row.secrets = secrets.clone();
    }
    if a.clear_place && a.place.is_some() {
        return invalid("`clear_place` moves a channel back to the hub: leave `place` out");
    }
    // The place it has already, said again, changes nothing: an app's
    // settings form sends the whole channel, one set to a place before too.
    if a.place.is_some() && a.place != row.place {
        return invalid(ONLY_THE_HUB_RUNS_CHANNELS);
    }
    if a.clear_place {
        row.place = None;
    }
    if let Some(own) = &a.own_address {
        address_fits(plugin.as_ref(), own, "the channel's own line")?;
        // Another line may be on another plan.
        account_moved |= row
            .own_address
            .as_ref()
            .is_none_or(|old| !same_address(old, own));
        row.own_address = Some(own.clone());
    }
    if let Some(member) = &a.member_address {
        address_fits(plugin.as_ref(), member, "the member's address on it")?;
        let old = row.member_address.replace(member.clone());
        if old.as_ref().is_none_or(|old| !same_address(old, member)) {
            owner_moved(ctx, &row.name, old.as_ref(), member)?;
        }
    }
    if let Some(setting_up) = a.setting_up {
        row.setting_up = setting_up;
    }
    let mut thread = None;
    if let Some(assistant) = a.assistant {
        if assistant && !row.assistant {
            let Some(member) = ctx.actor.member().cloned().or_else(|| row.member.clone()) else {
                return invalid("an assistant line is a member's");
            };
            thread = Some(assistant_thread(ctx, &member)?);
            row.member = Some(member);
        }
        if !assistant && row.assistant {
            let_go_owner_line(ctx, &row.name)?;
        }
        row.assistant = assistant;
    }
    if account_moved {
        forget_plan(ctx, &row.name)?;
    }
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::ChannelUpdated,
        ctx::row_ref(&row),
        json!({ "assistant": row.assistant, "thread": thread }),
    );
    Ok(Output::Done)
}

/// A channel moved to another plugin: only while it is being set up, or
/// before anything went in or out on it and no contact but the owner is
/// reached on it. Its own line, the member's address there (the owner
/// contact's too) and its health were the old plugin's: they start over.
fn switch_plugin(ctx: &mut Ctx, row: &mut Channel, id: &str) -> R<Plugin> {
    if !row.setting_up {
        let used = row.traffic.inbound > 0 || row.traffic.outbound > 0;
        let reached = ctx
            .list::<Contact>("1", &[])?
            .iter()
            .any(|c| c.tier() != pill_proto::Tier::Owner && c.addresses.iter().any(|at| at.channel == row.name));
        if used || reached {
            return conflict(format!(
                "{} has carried messages or reaches contacts already: add a new channel for the other provider instead",
                row.name
            ));
        }
    }
    let new: Plugin = ctx.need(id)?;
    if new.kind != "channel" && !new.kind.is_empty() {
        return invalid(format!("{} is not a channel plugin", new.name));
    }
    row.plugin = Some(new.id.clone());
    row.kind = new.id.clone();
    row.own_address = None;
    row.member_address = None;
    row.notices.clear();
    // The old plugin's keys and settings are never the new one's (two
    // plugins may name a key alike): only what the same update gives.
    // The hub lets go of the keys no row names any more.
    row.secrets.clear();
    row.settings.adapter.clear();
    for mut owner in super::assistant::owner_contacts_on(ctx.conn)? {
        if owner.addresses.iter().any(|at| at.channel == row.name) {
            owner.addresses.retain(|at| at.channel != row.name);
            ctx.put(&mut owner)?;
        }
    }
    let needs = Needs::Channel { channel: row.name.clone() };
    if ctx.get::<Health>(&needs.key())?.is_some() {
        ctx.remove(RowKind::Health, &needs.key())?;
    }
    Ok(new)
}

/// `channel.check` is answered by the hub, which keeps nothing of it: the
/// record never applies it.
pub(crate) fn channel_check(_ctx: &mut Ctx, _a: &ChannelCheck) -> R<Output> {
    invalid("a channel check is answered by the hub and kept nowhere")
}

/// Takes the plan off a channel's health, if it shows one.
fn forget_plan(ctx: &mut Ctx, channel: &str) -> R<()> {
    let needs = Needs::Channel {
        channel: channel.to_owned(),
    };
    if let Some(mut health) = super::wait::health(ctx, &needs)? {
        if health.tier.take().is_some() {
            ctx.put(&mut health)?;
        }
    }
    Ok(())
}

/// Refused while open work or a routine needs it, or a contact has an
/// address on it. Its rules and its health go with it.
pub(crate) fn channel_remove(ctx: &mut Ctx, a: &OnChannel) -> R<Output> {
    let row: Channel = ctx.need(&a.channel)?;
    let needs = Needs::Channel {
        channel: row.name.clone(),
    };
    if !row.setting_up {
        super::wait::not_needed(ctx, &needs, &format!("the channel {}", row.name))?;
    } else {
        // Never finished: it always goes, and what was held on it while it
        // was being set up goes with it.
        super::wait::drop_waits_on(ctx, &needs, "the channel was removed before its setup was finished")?;
        let line = [rusqlite::types::Value::Text(row.name.clone())];
        for request in ctx.list::<AssistantRequest>("line = ?", &line)? {
            ctx.remove(RowKind::AssistantRequest, &AnyRow::AssistantRequest(request.clone()).key())?;
        }
        for pre in ctx.list::<Preapproval>("line = ?", &line)? {
            ctx.remove(RowKind::Preapproval, &AnyRow::Preapproval(pre.clone()).key())?;
        }
        // Every contact's address on it goes too, never handed to the next
        // channel of that name.
        for mut contact in ctx.list::<Contact>("1", &[])? {
            if contact.addresses.iter().any(|at| at.channel == row.name) {
                contact.addresses.retain(|at| at.channel != row.name);
                ctx.put(&mut contact)?;
            }
        }
    }
    let contacts = ctx.list::<Contact>("1", &[])?;
    // The owner's own address on the line goes with it: the Assistant put
    // it there, from the line's own setting.
    for mut owner in contacts.iter().filter(|c| c.tier() == pill_proto::Tier::Owner).cloned() {
        if owner.addresses.iter().any(|at| at.channel == row.name) {
            owner.addresses.retain(|at| at.channel != row.name);
            ctx.put(&mut owner)?;
        }
    }
    let mut reached: Vec<String> = contacts
        .iter()
        .filter(|contact| contact.tier() != pill_proto::Tier::Owner)
        .filter(|contact| contact.addresses.iter().any(|at| at.channel == row.name))
        .map(|contact| contact.name_for(&ctx.actor))
        .collect();
    if !reached.is_empty() {
        reached.sort();
        return conflict(format!(
            "{} is reached on {}: take their address there off first",
            reached.join(", "),
            row.name
        ));
    }
    for mut contact in contacts {
        let before = contact.channels.len();
        contact.channels.retain(|own| own.channel != row.name);
        if contact.channels.len() != before {
            ctx.put(&mut contact)?;
        }
    }
    for rule in ctx.list::<ChannelRule>("1", &[])? {
        if rule.channel == row.name {
            ctx.remove(
                RowKind::ChannelRule,
                &AnyRow::ChannelRule(rule.clone()).key(),
            )?;
        }
    }
    super::wait::forget(ctx, &needs)?;
    let_go_owner_line(ctx, &row.name)?;
    ctx.remove(RowKind::Channel, &row.name)?;
    ctx.emit(
        EventKind::ChannelRemoved,
        RowRef::new(RowKind::Channel, row.name.as_str()),
        json!({ "plugin": row.plugin }),
    );
    Ok(Output::Done)
}

/// Any preset on any channel: the record does not sort channels into
/// text and voice.
pub(crate) fn channel_style_set(ctx: &mut Ctx, a: &ChannelStyleSet) -> R<Output> {
    let mut row: Channel = ctx.need(&a.channel)?;
    if let Some(style) = &a.style {
        style_fits(style)?;
    }
    let style = a.style.clone().map(trimmed);
    if row.style == style {
        return Ok(Output::Skipped {
            reason: "it is written so already".into(),
        });
    }
    row.style = style;
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::ChannelStyleSet,
        ctx::row_ref(&row),
        style_detail(row.style.as_ref()),
    );
    Ok(Output::Done)
}

fn trimmed(mut style: ChannelStyle) -> ChannelStyle {
    style.instructions = style
        .instructions
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty());
    style
}

fn style_detail(style: Option<&ChannelStyle>) -> serde_json::Value {
    let style = style.cloned().unwrap_or_default();
    json!({ "preset": style.preset, "instructions": style.instructions })
}

/// The contact, and the channel they have an address on.
fn contact_on(ctx: &Ctx, contact: &ContactId, channel: &str) -> R<(Contact, Channel)> {
    let contact: Contact = ctx.need(contact.as_str())?;
    let channel: Channel = ctx.need(channel)?;
    if !contact
        .addresses
        .iter()
        .any(|at| at.channel == channel.name)
    {
        return invalid(format!(
            "{} has no address on {}",
            contact.name_for(&ctx.actor), channel.name
        ));
    }
    Ok((contact, channel))
}

/// Their own way on the channel, changed, and dropped when nothing of it
/// is left.
fn set_own(contact: &mut Contact, channel: &str, change: impl FnOnce(&mut ContactChannel)) {
    let mut own = contact
        .on_channel(channel)
        .cloned()
        .unwrap_or(ContactChannel {
            channel: channel.to_owned(),
            ..ContactChannel::default()
        });
    change(&mut own);
    contact.channels.retain(|have| have.channel != channel);
    if !own.is_empty() {
        contact.channels.push(own);
        contact.channels.sort_by(|a, b| a.channel.cmp(&b.channel));
    }
}

pub(crate) fn contact_style_set(ctx: &mut Ctx, a: &ContactChannelStyleSet) -> R<Output> {
    let (mut contact, channel) = contact_on(ctx, &a.contact, &a.channel)?;
    if let Some(style) = &a.style {
        style_fits(style)?;
    }
    let style = a.style.clone().map(trimmed);
    if contact
        .on_channel(&channel.name)
        .and_then(|own| own.style.clone())
        == style
    {
        return Ok(Output::Skipped {
            reason: "they are written to so already".into(),
        });
    }
    set_own(&mut contact, &channel.name, |own| own.style = style.clone());
    ctx.put(&mut contact)?;
    let mut detail = style_detail(style.as_ref());
    detail["channel"] = json!(channel.name);
    detail["cleared"] = json!(style.is_none());
    ctx.emit(
        EventKind::ContactChannelStyleSet,
        ctx::row_ref(&contact),
        detail,
    );
    Ok(Output::Done)
}

/// A voice only where the channel's plugin lists voices.
pub(crate) fn contact_voice_set(ctx: &mut Ctx, a: &ContactChannelVoiceSet) -> R<Output> {
    let (mut contact, channel) = contact_on(ctx, &a.contact, &a.channel)?;
    match plugin_of(ctx, &channel)? {
        Some(plugin) if plugin.offers.voices => {}
        Some(plugin) => {
            return invalid(format!(
                "{} lists no voices: nobody is given a voice on {}",
                plugin.name, channel.name
            ))
        }
        None => return invalid(format!("{} has no plugin to list voices", channel.name)),
    }
    let voice = match &a.voice {
        Some(voice) => {
            named(voice, "a voice")?;
            Some(voice.trim().to_owned())
        }
        None => None,
    };
    if contact
        .on_channel(&channel.name)
        .and_then(|own| own.voice.clone())
        == voice
    {
        return Ok(Output::Skipped {
            reason: "they have that voice already".into(),
        });
    }
    set_own(&mut contact, &channel.name, |own| own.voice = voice.clone());
    ctx.put(&mut contact)?;
    ctx.emit(
        EventKind::ContactChannelVoiceSet,
        ctx::row_ref(&contact),
        json!({ "channel": channel.name, "voice": voice }),
    );
    Ok(Output::Done)
}

/// How Pill cards reach a contact on a channel they have an address on
/// (PC-4): `auto` (also when left out), `native_card` or `plain_link`, and
/// whether they have the line's card app, kept as it is when left out: an
/// agent changing the mode is not shown it. Any
/// channel: one whose plugin sends no cards sends each as its link.
pub(crate) fn contact_cards_set(ctx: &mut Ctx, a: &ContactChannelCardsSet) -> R<Output> {
    let (mut contact, channel) = contact_on(ctx, &a.contact, &a.channel)?;
    let had = contact.on_channel(&channel.name).map(|own| (own.cards_mode, own.cards_app_installed)).unwrap_or_default();
    let installed = a.cards_app_installed.or(had.1);
    if had == (a.cards_mode, installed) {
        return Ok(Output::Skipped {
            reason: "cards reach them so already".into(),
        });
    }
    set_own(&mut contact, &channel.name, |own| {
        own.cards_mode = a.cards_mode;
        own.cards_app_installed = installed;
    });
    ctx.put(&mut contact)?;
    ctx.emit(
        EventKind::ContactChannelCardsSet,
        ctx::row_ref(&contact),
        json!({ "channel": channel.name, "cards_mode": a.cards_mode, "cards_app_installed": installed }),
    );
    Ok(Output::Done)
}

// ----------------------------------------------------------------- received

pub(super) fn same_address(a: &ChannelAddress, b: &ChannelAddress) -> bool {
    a.kind == b.kind && a.address.trim() == b.address.trim()
}

/// The owner's address on a line, moved where the line's own setting for
/// it moved, on the owner contact (once there is one: the Assistant gives
/// it the lines' addresses when it makes it): in place of his old one
/// there, else his only one there, else added, unless another contact is
/// reached at that address there.
fn owner_moved(ctx: &mut Ctx, line: &str, old: Option<&ChannelAddress>, new: &ChannelAddress) -> R<()> {
    let contacts = ctx.list::<Contact>("1", &[])?;
    let handle = |at: &Address| ChannelAddress { kind: at.kind.clone().unwrap_or_default(), address: at.address.clone() };
    let moved = Address { channel: line.to_owned(), address: new.address.trim().to_owned(), kind: Some(new.kind.clone()) };
    let taken = contacts
        .iter()
        .filter(|c| c.tier() != pill_proto::Tier::Owner)
        .any(|c| c.addresses.iter().any(|at| at.channel == line && same_handle_text(&at.address, &new.address)));
    for mut owner in contacts.iter().filter(|c| c.tier() == pill_proto::Tier::Owner).cloned() {
        let there: Vec<usize> = owner.addresses.iter().enumerate().filter(|(_, at)| at.channel == line).map(|(i, _)| i).collect();
        let was = |at: &Address| old.is_some_and(|old| same_handle(&handle(at), old));
        let at = there.iter().copied().find(|&i| was(&owner.addresses[i])).or(if there.len() == 1 { there.first().copied() } else { None });
        // Another contact reached there already: the owner contact never
        // takes their address.
        match at {
            Some(at) if owner.addresses[at] == moved || taken => continue,
            Some(at) => owner.addresses[at] = moved.clone(),
            None if there.iter().any(|&i| same_handle(&handle(&owner.addresses[i]), new)) || taken => continue,
            None => owner.addresses.push(moved.clone()),
        }
        let mut seen = std::collections::HashSet::new();
        owner.addresses.retain(|at| seen.insert((at.channel.clone(), at.kind.clone(), at.address.clone())));
        ctx.put(&mut owner)?;
    }
    Ok(())
}

/// A message in. The Assistant's gate decides first
/// ([`super::assistant::gate`]): the owner (You, on any of his lines) to
/// his assistant thread; an approved contact, or their linked agent, to
/// their own conversation, pinned to where they run; a blocked one is
/// dropped; anyone else, 1:1 or group, is held as a request, unanswered.
pub(crate) fn received(ctx: &mut Ctx, a: &ChannelReceived) -> R<Output> {
    let mut channel: Channel = ctx.need(&a.channel)?;
    if a.text.trim().is_empty() && a.parts.is_empty() && a.attachments.is_empty() {
        return invalid("what came cannot be empty");
    }
    let plugin = plugin_of(ctx, &channel)?;
    let self_only = plugin
        .as_ref()
        .is_some_and(|plugin| plugin.offers.audience == Audience::SelfOnly);
    let group = matches!(a.conversation, Conversation::Group { .. });
    // Only his own line is reached on a self-only plugin: every 1:1 there
    // is his, even when the provider gave him a new scoped id.
    let his_address = !group && channel.member_address.as_ref().is_some_and(|member| same_address(member, &a.from));
    let from_member = (self_only && !group) || (his_address && super::assistant::unknown_policy(ctx)?.proves_owner(a.transport));
    // The line's own address (a speaker that hears in the room) is never
    // the member's.
    let own_line = channel.own_address.as_ref().is_some_and(|own| same_address(own, &a.from));
    // Only an address of the line's own kinds and form: one the host
    // would refuse is never kept as his.
    let fits = address_fits(plugin.as_ref(), &a.from, "the member's address on it").is_ok();
    if self_only && !group && !own_line && fits && channel.member_address.as_ref().is_none_or(|member| !same_address(member, &a.from)) {
        let old = channel.member_address.replace(a.from.clone());
        ctx.put(&mut channel)?;
        owner_moved(ctx, &channel.name, old.as_ref(), &a.from)?;
    }
    match super::assistant::gate(ctx, &mut channel, from_member, a)? {
        super::assistant::Gate::Stop(output) => Ok(output),
        super::assistant::Gate::Owner => deliver_owner(ctx, &channel, a, None),
        super::assistant::Gate::Contact(mut contact, agent) => {
            // A group's people as the line shows them now: who wrote, by the
            // name it showed, and everyone in it. Never the line's own.
            if let (Conversation::Group { participants, .. }, false) = (&a.conversation, agent) {
                // An SMS that nothing proves names no one there.
                let shown = if unproven_sender(ctx, &channel, &contact.id, a)? { None } else { a.from_name.as_deref() };
                if contact.is_group() && super::assistant::seen_in_group(&mut contact, &channel, Some((&a.from, shown)), participants) {
                    ctx.put(&mut contact)?;
                }
            }
            // Who the channel answers: a rule for them (a group by its key),
            // by address or by name.
            let rule = rule_for_received(ctx, &channel.name, &a.conversation, &a.from, &contact.name)?;
            if rule.as_ref().is_some_and(|rule| !rule.on) {
                return Ok(Output::Skipped {
                    reason: format!("{} does not answer {}", channel.name, contact.name_or_kind()),
                });
            }
            let threads: Vec<Thread> = ctx
                .list::<Thread>("1", &[])?
                .into_iter()
                .filter(|thread| thread.state != ThreadState::Archived)
                .collect();
            // A thread that wrote to them on this channel and waits for their
            // answer hears it, within a day and the first time only: so a thread
            // that asked another person's agent something is told what it says.
            // Where a rule sends their messages to a project, only a thread of
            // that project. Else their own conversation there.
            let ruled = rule_project(ctx, rule.as_ref())?;
            let mut awaiting: Vec<(Millis, Revision, &Thread)> = threads
                .iter()
                .filter(|thread| ruled.as_ref().is_none_or(|project| thread.project.as_ref() == Some(project)))
                .filter_map(|thread| {
                    thread
                        .wrote_to
                        .iter()
                        .find(|wrote| wrote.channel == channel.name && wrote.contact == contact.id)
                        .and_then(|wrote| wrote.awaiting)
                        .filter(|since| ctx.now.saturating_sub(*since) <= REPLY_WINDOW)
                        .map(|since| (since, thread.created_rev, thread))
                })
                .collect();
            awaiting.sort_by(|a, b| (b.0, b.1, &b.2.id).cmp(&(a.0, a.1, &a.2.id)));
            // One whose project is archived runs no turn: it is passed over
            // as an archived one is, never sent what nobody would answer.
            // Asked only of those that wait for it, the newest first.
            let mut awaited = None;
            for (_, _, thread) in awaiting {
                if !crate::hub::project_archived(ctx, thread)? {
                    awaited = Some(thread.id.clone());
                    break;
                }
            }
            let thread = match awaited {
                Some(thread) => thread,
                None => conversation_in(ctx, &channel, &contact, agent, ruled)?,
            };
            deliver_to(ctx, &channel, &thread, a, &contact, agent)
        }
    }
}

/// The member's assistant thread, tagged as the owner's on this line, and
/// the member it is: where what he writes on his lines goes.
pub(crate) fn owners_conversation(ctx: &mut Ctx, channel: &Channel) -> R<(ThreadId, MemberId)> {
    let member = match channel.member.clone() {
        Some(member) => member,
        None => match ctx.list::<Member>("revoked = 0", &[])?.into_iter().next() {
            Some(member) => member.id,
            None => return invalid("the assistant line has no member"),
        },
    };
    let thread = assistant_thread(ctx, &member)?;
    let owner = super::assistant::owner_contact(ctx)?;
    // His contact may be new: what was his own is tagged his.
    tag_owners_thread(ctx)?;
    let mut row: Thread = ctx.need(thread.as_str())?;
    super::assistant::tag_thread(ctx, &mut row, &owner, &channel.name, false)?;
    ctx.put(&mut row)?;
    Ok((thread, member))
}

/// What the owner wrote on one of his lines, into his assistant thread:
/// queued under `queued_id` when it is one he sent before that handle was
/// his, so a file of it fetched later joins it. A new-sender notice he quotes
/// or sends back goes on without the stranger's words: known by its id where
/// he answers one (however little of it he picked to quote), else by its own
/// ([`without_senders_notice`]).
pub(crate) fn deliver_owner(ctx: &mut Ctx, channel: &Channel, a: &ChannelReceived, queued_id: Option<String>) -> R<Output> {
    let text = without_senders_notice(&a.text, false);
    let quoted = match a.reply_to.as_deref() {
        Some(id) if channel.is_notice(id) => Some(SENDERS_NOTICE_LEFT_OUT.to_owned()),
        _ => a.reply_to_text.as_deref().and_then(|said| without_senders_notice(said, true)),
    };
    let cleaned = (text.is_some() || quoted.is_some()).then(|| {
        let mut own = a.clone();
        own.text = text.unwrap_or(own.text);
        own.reply_to_text = quoted.or(own.reply_to_text);
        own
    });
    let a = cleaned.as_ref().unwrap_or(a);
    let (thread, member) = owners_conversation(ctx, channel)?;
    let out = deliver(ctx, channel, &thread, a, Actor::Member { member }, None, queued_id)?;
    // A repeat is remembered once, as it was the first time.
    if matches!(out, Output::Skipped { .. }) {
        return Ok(out);
    }
    let row: Thread = ctx.need(thread.as_str())?;
    // A reaction or an edit wakes a turn, never Memory.
    if a.event == InboundEvent::Message {
        super::assistant::remember(ctx, &row, "owner", &a.text, a.at)?;
    }
    Ok(out)
}

/// Where what came in a contact's `conversation` goes by the channel's rule
/// for it (a 1:1's is its sender's, a group's the group's own): nowhere
/// where the channel does not answer it, else their own conversation (the
/// open one, else a new one made in the rule's project), tagged with them
/// and pinned to where they run. Whether one of a group's people is
/// answered in it is asked of each message ([`answers`]).
pub(crate) fn ruled_conversation(ctx: &mut Ctx, channel: &Channel, contact: &Contact, conversation: &Conversation, from: &ChannelAddress) -> R<Option<ThreadId>> {
    let at = match conversation {
        Conversation::Group { key, .. } => ChannelAddress { kind: "group_id".into(), address: key.clone() },
        Conversation::Direct => from.clone(),
    };
    let rule = rule_for(ctx, &channel.name, &at, &contact.name)?;
    if rule.as_ref().is_some_and(|rule| !rule.on) {
        return Ok(None);
    }
    let project = rule_project(ctx, rule.as_ref())?;
    conversation_in(ctx, channel, contact, false, project).map(Some)
}

/// Whether the channel answers what `from` said in a contact's
/// conversation, as [`received`] asks of a message as it comes.
pub(crate) fn answers(ctx: &Ctx, channel: &Channel, contact: &Contact, conversation: &Conversation, from: &ChannelAddress) -> R<bool> {
    Ok(rule_for_received(ctx, &channel.name, conversation, from, &contact.name)?.is_none_or(|rule| rule.on))
}

/// The project a rule sends someone's messages to, while it can take
/// them: one archived or removed since the rule was set sends them to no
/// project, as a rule naming none would, so their messages are never
/// refused for it.
fn rule_project(ctx: &Ctx, rule: Option<&ChannelRule>) -> R<Option<ProjectId>> {
    let Some(project) = rule.and_then(|rule| rule.project.as_ref()) else {
        return Ok(None);
    };
    Ok(ctx
        .get::<Project>(project.as_str())?
        .filter(|row| row.state != ProjectState::Archived)
        .map(|row| row.id))
}

fn conversation_in(ctx: &mut Ctx, channel: &Channel, contact: &Contact, agent: bool, project: Option<ProjectId>) -> R<ThreadId> {
    let origin = ThreadOrigin::Channel {
        channel: channel.name.clone(),
        contact: contact.id.clone(),
    };
    // Their conversation in a project archived since runs no turn: a new one
    // is opened, as when it is archived itself.
    let mut open: Option<Thread> = None;
    for thread in ctx.list::<Thread>("1", &[])? {
        if thread.state != ThreadState::Archived
            && thread.origin == origin
            && thread.assistant.as_ref().is_none_or(|tag| tag.agent == agent)
            && open.as_ref().is_none_or(|newest| thread.created_rev >= newest.created_rev)
            && !crate::hub::project_archived(ctx, &thread)?
        {
            open = Some(thread);
        }
    }
    let open = open.map(|thread| thread.id);
    let id = match open {
        Some(id) => id,
        None => {
            let runs_at = contact.access.as_ref().and_then(|access| access.runs_at.clone());
            let place = match &runs_at {
                Some(target) => super::assistant::place_of(ctx, target)?,
                None => None,
            };
            let title: String = if agent { format!("{} (agent)", contact.name_shown()) } else { contact.name_shown() }
                .chars()
                .take(MAX_REG_TITLE_CHARS)
                .collect();
            // Registered at once, so the index and Memory know whose it is.
            let short_desc = format!(
                "{} with {} on {}",
                if agent { "Agent messages" } else { "Messages" },
                contact.name_or_kind().chars().take(80).collect::<String>(),
                line_label(&channel.name)
            );
            let made = super::run::thread_create(
                ctx,
                &ThreadCreate {
                    target: None,
                    id: None,
                    project,
                    title,
                    role: None,
                    model: None,
                    harness: None,
                    place,
                    anywhere: false,
                    paths: Vec::new(),
                    origin: Some(origin),
                    parent: None,
                    ask: None,
                    outcomes: Vec::new(),
                    short_desc: Some(short_desc),
                    focus_paths: Vec::new(),
                    folder: None,
                    effort: None,
                    claim_item: None,
                    worktree: None,
                    claim_lease_ms: None,
                    expected_holder_role: None,
                    sandbox_image: None,
                    first_message: None,
                    speed: None,
                    source: None,
                    handoff: None,
                    handoff_post: None,
                },
            )?;
            let Output::Created { row } = made else {
                return invalid("their conversation was not made");
            };
            let id: ThreadId = match row.id.parse() {
                Ok(id) => id,
                Err(_) => return invalid("their conversation was not made"),
            };
            // It runs on the Assistant's model, as the member's own
            // assistant thread does.
            adopt_assistant_model(ctx, &id)?;
            id
        }
    };
    let mut row: Thread = ctx.need(id.as_str())?;
    let before = (row.assistant.clone(), row.runs_at.clone(), row.place.clone(), row.pinned_place.clone(), row.target.clone());
    super::assistant::tag_thread(ctx, &mut row, contact, &channel.name, agent)?;
    if (row.assistant.clone(), row.runs_at.clone(), row.place.clone(), row.pinned_place.clone(), row.target.clone()) != before {
        ctx.put(&mut row)?;
    }
    Ok(id)
}

/// A contact's message into a thread: remembered where their contact
/// stores memory, and queued for a turn only where their assistant
/// replies by itself.
pub(crate) fn deliver_to(ctx: &mut Ctx, channel: &Channel, thread: &ThreadId, a: &ChannelReceived, contact: &Contact, agent: bool) -> R<Output> {
    deliver_as(ctx, channel, thread, a, contact, agent, None)
}

/// A held message of a sender just approved, into their conversation,
/// queued under `queued_id` so a file of it fetched later joins it.
pub(crate) fn deliver_held(ctx: &mut Ctx, channel: &Channel, thread: &ThreadId, a: &ChannelReceived, contact: &Contact, queued_id: &str) -> R<Output> {
    deliver_as(ctx, channel, thread, a, contact, false, Some(queued_id.to_owned()))
}

fn deliver_as(ctx: &mut Ctx, channel: &Channel, thread: &ThreadId, a: &ChannelReceived, contact: &Contact, agent: bool, queued_id: Option<String>) -> R<Output> {
    let row: Thread = ctx.need(thread.as_str())?;
    // A repeat of what reached the thread already is neither remembered
    // again nor queued again (`deliver` says the same).
    if delivered_already(&row, channel, a) {
        return Ok(Output::Skipped { reason: "the message reached the thread already".into() });
    }
    // Only a session that keeps what is said writes it, and only a group's
    // reads the contacts to tell its people apart.
    if row.assistant.as_ref().is_some_and(|tag| tag.stored) {
        // In a group, who of its people said it, never as a role they could
        // name themselves (`group_speaker`); else them, or their agent.
        let speaker = match &a.conversation {
            Conversation::Group { .. } if !agent && contact.is_group() => {
                let contacts = ctx.list::<Contact>("1", &[])?;
                let sender = resolve_group_sender(contact, &contacts, Some(channel), &channel.name, &a.from, a.from_name.as_deref());
                group_speaker(&if unproven_sender(ctx, channel, &contact.id, a)? { sender.unproven(&a.from) } else { sender })
            }
            _ => (if agent { "agent" } else { "them" }).to_owned(),
        };
        super::assistant::remember(ctx, &row, &speaker, &a.text, a.at)?;
    }
    if !contact.caps().auto_reply {
        ctx.emit(
            EventKind::AssistantReceivedQuiet,
            ctx::row_ref(&row),
            json!({ "thread": thread, "contact": contact.id }),
        );
        return Ok(Output::Done);
    }
    let name = if agent { format!("{}'s agent", contact.name_shown()) } else { contact.name_shown() };
    deliver(ctx, channel, thread, a, Actor::Outside { name }, Some(&contact.id), queued_id)
}

/// Whether nothing proves who wrote a group's message: it came by SMS, and
/// the owner has let in no SMS from who it says it is. A group's messages
/// are heard all the same, so they are told apart by this; a 1:1 one is held
/// before it gets here (`assistant::gate`).
fn unproven_sender(ctx: &Ctx, channel: &Channel, group: &ContactId, a: &ChannelReceived) -> R<bool> {
    if a.transport != Some(Transport::Basic) || !matches!(a.conversation, Conversation::Group { .. }) {
        return Ok(false);
    }
    let contacts = ctx.list::<Contact>("1", &[])?;
    let Some(group) = contacts.iter().find(|c| &c.id == group) else { return Ok(true) };
    let sender = resolve_group_sender(group, &contacts, Some(channel), &channel.name, &a.from, None);
    if sender.is_owner {
        return Ok(!super::assistant::unknown_policy(ctx)?.proves_owner(a.transport));
    }
    Ok(!sender.contact_id.is_some_and(|id| contacts.iter().any(|c| c.id == id && c.lets_sms_in())))
}

/// Words for the files a message carried that are not opened here (on
/// another place, not fetched yet, or not fetched at all), so the thread
/// knows they came: what each is, never where the line keeps it. A
/// message's `parts` are its files still only by reference and its
/// `attachments` the ones stored: the hub moves each part it stores out of
/// `parts`, so every part left is one not opened, however many of the
/// others were stored (a count taken from both would drift on a message
/// where some were stored and some were not).
///
/// A released held message's (`held`) are named one a line, each by which
/// of its files it is: the hub fetches them at once (`release`), and each
/// one fetched while the message still waits takes its own line away
/// ([`opened_held_part`]), so the words never say a file is not opened
/// once it is there. One the hub could not fetch keeps its line.
fn unopened_words(a: &ChannelReceived, held: bool) -> Option<String> {
    // A reaction's or an edit's parts are the message's it is about,
    // never files that came now.
    if a.event != InboundEvent::Message {
        return None;
    }
    // One the hub tried and could not store is said, with why, already.
    let left: Vec<&InboundPart> = a.parts.iter().filter(|p| !p.unstored).collect();
    // A line's place among a held message's is its part's only while every
    // part is left: none of a held one is stored where it came.
    debug_assert!(!held || left.len() == a.parts.len(), "a released held message's parts are all left");
    if left.is_empty() {
        return None;
    }
    let what: Vec<String> = left
        .iter()
        .map(|p| {
            let kind = match p.kind.as_str() {
                "image" => "a photo",
                "video" => "a video",
                "audio" => "a voice note",
                _ => "a file",
            };
            // The sender's own name for it, made safe: on one line, with no
            // brackets, so it can never pass for a line of these words.
            match p.name.as_deref().map(|n| untrusted(n, UNOPENED_NAME_MOST)).filter(|n| !n.is_empty()) {
                Some(name) => format!("{kind} ({name})"),
                None => kind.to_string(),
            }
        })
        .collect();
    if !held {
        return Some(format!("{UNOPENED}: {}]", what.join(", ")));
    }
    // Every part of a held message is left (none was stored where it came),
    // so a line's place among them is its part's.
    let total = what.len();
    let lines: Vec<String> = what
        .into_iter()
        .enumerate()
        .map(|(n, what)| if total == 1 { format!("{UNOPENED}: {what}]") } else { format!("{UNOPENED} ({} of {total}): {what}]", n + 1) })
        .collect();
    Some(lines.join("\n"))
}

/// How the words for files not opened here begin.
const UNOPENED: &str = "[Also sent, not opened here yet";

/// The most characters of a file's name those words say.
const UNOPENED_NAME_MOST: usize = 80;

/// A released held message's words once its part `part` (from 0) is
/// fetched and joins it: that part's line naming it as not opened is taken
/// away, every other line kept. The lines [`unopened_words`] wrote come
/// last, after the sender's words, and name no file in a way that breaks
/// or brackets a line, so the last line starting as part `part`'s is its
/// own: never one the sender wrote to look like it. A message of one file
/// names it with no count. Words with no line for it are given back as
/// they were.
pub(crate) fn opened_held_part(text: &str, part: usize) -> String {
    let counted = format!("{UNOPENED} ({} of ", part + 1);
    // Its message carried that one file alone: named with no count.
    let alone = format!("{UNOPENED}: ");
    let mut lines: Vec<&str> = text.split('\n').collect();
    let found = lines
        .iter()
        .rposition(|line| line.starts_with(&counted))
        .or_else(|| if part == 0 { lines.iter().rposition(|line| line.starts_with(&alone)) } else { None });
    match found {
        Some(at) => {
            lines.remove(at);
            lines.join("\n")
        }
        None => text.to_owned(),
    }
}

/// The conversation a received message came in: its group, else who
/// wrote it 1:1. What `heard` and a queued message are matched by.
fn conversation_of(a: &ChannelReceived) -> ChannelAddress {
    match &a.conversation {
        Conversation::Group { key, .. } => ChannelAddress { kind: "group_id".into(), address: key.clone() },
        Conversation::Direct => a.from.clone(),
    }
}

/// Whether this message (by the provider's own id, trimmed) already
/// reached the thread from the same line and the same conversation: heard
/// there, or still waiting in its queue. A repeat the command table missed
/// (read again under another command id, or after a restart) is then
/// never a second message. Never by the id alone: a line's ids may be per
/// conversation (Telegram's count up in each chat), so the same id in
/// another conversation is another message. Reactions and edits carry the
/// line's own ids for the event and are never matched.
fn delivered_already(row: &Thread, channel: &Channel, a: &ChannelReceived) -> bool {
    if a.event != InboundEvent::Message {
        return false;
    }
    let Some(id) = a.id.as_deref().map(str::trim).filter(|id| !id.is_empty()) else {
        return false;
    };
    let conversation = conversation_of(a);
    if row.heard_from(&channel.name, &conversation, id) {
        return true;
    }
    let group = |at: &ChannelAddress| at.kind == "group_id";
    row.queued.iter().any(|queued| {
        if queued.via.as_deref() != Some(channel.name.as_str()) || queued.via_id.as_deref().map(str::trim) != Some(id) {
            return false;
        }
        let at = match (&queued.via_group, &queued.via_from) {
            (Some(key), _) => ChannelAddress { kind: "group_id".into(), address: key.clone() },
            (None, Some(from)) => from.clone(),
            (None, None) => return false,
        };
        group(&at) == group(&conversation) && same_handle(&at, &conversation)
    })
}

/// The message, steered into the thread's running turn or else queued for
/// it, and the thread's reply set to go back where it came from: never a
/// contact on the member's assistant thread, whose reply stays his. A
/// contact's message answers what the thread waited for from them; the
/// member's lets it write again.
fn deliver(
    ctx: &mut Ctx,
    channel: &Channel,
    thread: &ThreadId,
    a: &ChannelReceived,
    by: Actor,
    contact: Option<&ContactId>,
    queued_id: Option<String>,
) -> R<Output> {
    let mut row: Thread = ctx.need(thread.as_str())?;
    if row.state == ThreadState::Archived {
        return conflict("the thread is archived");
    }
    // Only a message is their answer, or the member writing again: a
    // reaction or an edit is heard where it lands and leaves the thread
    // waiting for their answer. Every message goes on to the thread as it
    // is: none is read as the answer to an ask (asks are answered in the
    // app, or by the owner's assistant for him), and none withdraws one.
    let is_message = a.event == InboundEvent::Message;
    // A message this thread already has from there, read again: nothing
    // changes, nothing wakes.
    if delivered_already(&row, channel, a) {
        return Ok(Output::Skipped { reason: "the message reached the thread already".into() });
    }
    // A group is answered in the group, never one of its people alone.
    let conversation = conversation_of(a);
    if let (Some(contact), true) = (contact, is_message) {
        for wrote in row
            .wrote_to
            .iter_mut()
            .filter(|wrote| wrote.channel == channel.name && &wrote.contact == contact)
        {
            wrote.awaiting = None;
        }
    }
    if is_message && matches!(by, Actor::Member { .. }) {
        member_wrote(&mut row, ctx.now);
        super::run::bump_for_member_message(&mut row, ctx.rev);
    }
    let assistants = ctx
        .get::<Workspace>(WORKSPACE_KEY)?
        .and_then(|workspace| workspace.assistant_thread)
        .is_some_and(|assistant| assistant == row.id);
    let keeps_reply = assistants && contact.is_some();
    let text = match unopened_words(a, queued_id.is_some()) {
        Some(words) if a.text.trim().is_empty() => words,
        Some(words) => format!("{}\n{words}", a.text),
        None => a.text.clone(),
    };
    let explicit = queued_id.is_some();
    // The message it answers there, for a message alone (a reaction's or
    // an edit's is the line's own), and what that one said: as the line
    // quoted it (the part meant, and current after an edit), else as the
    // thread heard or sent it in this conversation. An earlier message of
    // the same burst was heard already, so a reply to it is told what it
    // said on a line that quotes nothing.
    let via_reply_to = a.reply_to.as_deref().map(str::trim).filter(|id| !id.is_empty()).filter(|_| is_message).map(str::to_owned);
    let via_reply_to_text = via_reply_to
        .as_deref()
        .and_then(|target| a.reply_to_text.as_deref().and_then(preview_of).or_else(|| row.message_preview(&channel.name, &conversation, target).map(str::to_owned)));
    let via_unproven = match contact {
        Some(contact) => unproven_sender(ctx, channel, contact, a)?,
        None => false,
    };
    let message = QueuedMessage {
        id: queued_id.unwrap_or_else(|| ctx.ids.ulid(ctx.now).to_string()),
        text,
        by,
        at: a.at,
        via: Some(channel.name.clone()),
        // A message's own id alone: a reaction's or an edit's is the
        // line's synthetic id for the event, never one to read or react to.
        via_id: a.id.as_deref().map(str::trim).filter(|id| !id.is_empty()).filter(|_| a.event == InboundEvent::Message).map(str::to_owned),
        via_from: Some(a.from.clone()),
        // The name the line showed is theirs, not the record's: made safe.
        via_unproven,
        via_from_name: a.from_name.as_deref().map(|n| untrusted(n, GROUP_MEMBER_NAME_MOST)).filter(|n| !n.is_empty()),
        via_event: a.event,
        via_group: match &a.conversation {
            Conversation::Group { key, .. } => Some(key.clone()),
            Conversation::Direct => None,
        },
        attachments: a.attachments.clone(),
        mentions: Vec::new(),
        via_reply_to,
        via_reply_to_text,
        via_parts: Vec::new(),
        from_routine: crate::reduce::routine::routine_mark(ctx, &ctx.actor.clone())?,
        job_ended: Vec::new(),
        execution_target: None,
        directed_by: None,
        local_key: super::direct::by_local_key(ctx)?,
        attached: Some(false),
        opened_file: false,
        coalesced_ids: Vec::new(),
        coalesced_from: Vec::new(),
        sender_hold: None,
        in_transcript: false,
    };
    let mut message = message;
    // The member's own word on his line carries his direct instruction; a
    // contact's, or a routine's run's, none.
    if message.from_routine.is_none() {
        message.directed_by = super::direct::of_message(&row, &message.by, message.local_key);
    }
    // A turn of the thread that runs now takes it at once, steered in, as
    // it does whatever else comes for it: never kept waiting for that turn
    // to end. Whatever line or plugin brought it, and whoever sent it.
    // Unless something of the same sender's still waits in its queue (a
    // message queued before, a steer folded back): it then waits behind
    // that, in order. What others left waiting never holds it back.
    // Never into a turn that runs where its contact may run no more (one
    // stopped, and not over yet): it waits, and runs where they run now.
    let steers = steers_now(&row, &message.by) && !crate::hub::session_exposed(ctx, &row)?;
    // One that comes while the last message waiting is from the same
    // sender on the same line and conversation joins it: the next turn
    // reads them as one message, never one turn each. Never the message the
    // running turn took, and never one queued under an id given for it (a
    // held message, whose files join it later by that id).
    let mut joined: Option<String> = None;
    if !steers {
        let into = row.queued.len().checked_sub(1).filter(|&last| !explicit && joinable(&row, &row.queued[last]) && same_provenance(&row.queued[last], &message));
        match into {
            Some(last) => {
                // Joined on a routine's run's doing, all of it is that run's.
                let into = &mut row.queued[last];
                coalesce_after(into, message.clone());
                super::run::keep_routine_mark(into, &message);
                joined = Some(into.id.clone());
            }
            None => row.queued.push(message.clone()),
        }
    } else if row.turn_reply_on.is_none() && matches!(message.by, Actor::Member { .. }) && !keeps_reply {
        // The member writing on a channel into a turn they started in the
        // app: the turn answers on that channel from now on. Its asks still
        // reach Needs you; the thread tells the owner of them on the
        // channel itself (`channel_send`), never the hub.
        row.turn_reply_on = row.channel_turn_of(&message);
    }
    let queued_as = joined.clone().unwrap_or_else(|| message.id.clone());
    // A message's provider id, never a reaction's or an edit's (their ids
    // are the line's own for the event): what the thread may react to or
    // thread a reply onto, in that conversation alone. Heard on the owner's
    // assistant thread too, where a contact's reply leaves `reply_on` his.
    let came = a.id.as_deref().map(str::trim).filter(|id| !id.is_empty()).filter(|_| is_message).map(str::to_owned);
    if let Some(id) = &came {
        row.hear(&channel.name, &conversation, id, preview_of(&a.text));
    }
    if !keeps_reply {
        // The newest message from there is what a reaction is about by
        // default: none when it came with no id, so an older one never
        // stands for it. A reaction or an edit is no newer message: the
        // last one from that same conversation still stands.
        let last_id = if is_message {
            came
        } else {
            row.reply_on
                .as_ref()
                .filter(|on| on.channel == channel.name && (on.to.kind == "group_id") == (conversation.kind == "group_id") && same_handle(&on.to, &conversation))
                .and_then(|on| on.last_id.clone())
        };
        row.reply_on = Some(ReplyOn { channel: channel.name.clone(), to: conversation, last_id });
    }
    // A turn that waits is for what heads its queue now (the first message
    // into an empty one, or one joined at its head), and stands for it.
    super::run::put_queue_changed(ctx, &mut row)?;
    let mut heard = json!({ "thread": thread, "from": a.from, "message": queued_as });
    // The locations it shared, whole, beside the words that say them.
    if !a.locations.is_empty() {
        heard["locations"] = json!(a.locations);
    }
    // From the owner himself, on a line of his: what the hub may answer
    // when his assistant has no model to run on yet (`pill_hub::channels`).
    if contact.is_none() && matches!(message.by, Actor::Member { .. }) {
        heard["owner"] = json!(true);
    }
    ctx.emit(EventKind::ChannelReceived, ctx::row_ref(channel), heard);
    if steers {
        steer_message(ctx, &row, &message)?;
        return Ok(Output::Done);
    }
    let mut detail = json!({ "message": queued_as, "waiting": row.queued.len(), "via": channel.name });
    if joined.is_some() {
        detail["coalesced"] = json!(true);
    }
    ctx.emit(EventKind::ThreadMessageQueued, ctx::row_ref(&row), detail);
    Ok(Output::Done)
}

/// Whether two queued messages came in on the same line, from the same
/// sender there (one proven never with one that is not) and in the same
/// conversation: what the hub folds together (`fold_runs`). Only messages a
/// line brought.
pub(crate) fn same_provenance(a: &QueuedMessage, b: &QueuedMessage) -> bool {
    let same_from = match (&a.via_from, &b.via_from) {
        (Some(x), Some(y)) => same_address(x, y),
        (None, None) => true,
        _ => false,
    };
    a.via.is_some() && a.via == b.via && a.by == b.by && same_from && a.via_unproven == b.via_unproven && a.via_group == b.via_group
}

/// Whether another message may be joined onto `message` waiting in the
/// thread's queue: never the one the thread's running turn took (it is
/// being answered), or may be taking while the hub has not said which it
/// handed ([`Thread::may_take`]: what is joined then could go unread),
/// nor a released held message, whose files are still fetched and join it
/// by its id, nor the word that such a file has been opened (the hub's
/// words, not the sender's), put back or not, nor one put back after its turn failed (what
/// comes later must not fail, or be dropped, with it), nor one the
/// transcript shows already (its turn shows nothing of it, so what joined it
/// would be seen nowhere), nor one put back
/// from a turn that let go of the member's word (what he writes later says
/// it anew, `direct::taken_let_go`).
pub(crate) fn joinable(row: &Thread, message: &QueuedMessage) -> bool {
    let turns = row.may_take() == Some(message.id.as_str());
    !turns
        && !message.id.starts_with(super::assistant::HELD)
        && !message.id.starts_with(super::assistant::OPENED)
        && !message.tells_opened_file()
        && !message.id.starts_with(super::run::FAILED)
        && !message.in_transcript
        && !super::direct::taken_let_go(row, message)
}

/// Two messages' words as one: both, the earlier first, else whichever
/// has any.
fn joined_text(earlier: &str, later: &str) -> String {
    match (earlier.trim().is_empty(), later.trim().is_empty()) {
        (false, false) => format!("{earlier}\n\n{later}"),
        (true, false) => later.to_owned(),
        _ => earlier.to_owned(),
    }
}

/// Tags given in order, each once, as many as a message holds.
fn joined_mentions(first: &[pill_proto::TurnMention], then: &[pill_proto::TurnMention]) -> Vec<pill_proto::TurnMention> {
    let all: Vec<_> = first.iter().chain(then).cloned().collect();
    let mut out = pill_proto::dedupe_mentions(&all);
    out.truncate(pill_proto::MAX_MENTIONS);
    out
}

/// `later` joined onto the end of `into`, which keeps its id: its words
/// after, its files and tags added, and a message among them making them
/// one. A later message's provider id stands for them, none if it came
/// with none (an older id never stands for a newer message, as with
/// `reply_on`); a reaction's or an edit's leaves the one there.
pub(crate) fn coalesce_after(into: &mut QueuedMessage, later: QueuedMessage) {
    // Each message kept apart too, with its own id and what it answers.
    let parts = joined_parts(into.channel_parts(), later.channel_parts());
    into.set_channel_parts(parts);
    into.text = joined_text(&into.text, &later.text);
    into.attached = pill_proto::joined_attached(into.attached, later.attached);
    into.local_key |= later.local_key;
    into.attachments.extend(later.attachments);
    into.mentions = joined_mentions(&into.mentions, &later.mentions);
    if later.via_event.is_message() || later.via_id.is_some() {
        into.via_id = later.via_id;
    }
    if later.via_from_name.is_some() {
        into.via_from_name = later.via_from_name;
    }
    if !into.via_event.is_message() {
        into.via_event = later.via_event;
    }
    into.at = into.at.max(later.at);
}

/// `earlier` joined onto the start of `into`, which keeps its id: its
/// words, files and tags first, and a message among them making them one.
/// `into`'s provider id stands for both when it is a message, even with
/// none; a reaction or an edit there takes the earlier one's.
pub(crate) fn coalesce_before(into: &mut QueuedMessage, earlier: QueuedMessage) {
    let parts = joined_parts(earlier.channel_parts(), into.channel_parts());
    into.set_channel_parts(parts);
    into.text = joined_text(&earlier.text, &into.text);
    into.attached = pill_proto::joined_attached(earlier.attached, into.attached);
    into.local_key |= earlier.local_key;
    let mut attachments = earlier.attachments;
    attachments.append(&mut into.attachments);
    into.attachments = attachments;
    into.mentions = joined_mentions(&earlier.mentions, &into.mentions);
    if !into.via_event.is_message() {
        into.via_id = into.via_id.take().or(earlier.via_id);
    }
    if into.via_from_name.is_none() {
        into.via_from_name = earlier.via_from_name;
    }
    if earlier.via_event.is_message() {
        into.via_event = InboundEvent::Message;
    }
    into.at = into.at.max(earlier.at);
}

/// Whether what `by` sends a thread on a line now is steered into its turn
/// that runs: one runs, and nothing of `by`'s own waits in its queue but
/// the message that turn took (`turn_message`). What comes now never
/// overtakes a message of the same sender still waiting for a later turn
/// (one queued before it, a steer folded back, one put back after its turn
/// failed); what others left waiting (another agent's message, a routine's,
/// the hub's, another contact's) never keeps it out of the turn. A member's
/// message never goes into a turn a workspace routine holds off channels,
/// nor one a routine's run started or steered ([`Thread::turn_routine`]:
/// on the owner's assistant thread, never held, that is all that says
/// so): it waits, so his own clean turn clears the hold and may answer him
/// there. A contact's message is kept out of neither.
///
/// Only the message the hub said the turn took counts as the turn's: while
/// it has not said yet ([`Thread::turn_unsaid`]), the turn may be taking
/// something else (a cut turn's carry-on), so what heads the queue still
/// waits, and so does what comes now from its sender: queued behind it,
/// never steered past it.
///
/// A live message still steers into a turn that tries again a message put
/// back after its turn failed (`failed-`), as it always did: the record no
/// longer knows the turn is a retry once its node took that message, and
/// a steer is durable, so one that turn never reaches (it fails before its
/// harness writes anything) is handed back and folded for the next turn,
/// never dropped with the failed message. Only what waited apart behind
/// that message is kept out of it ([`steer_queued_channels`]).
pub(crate) fn steers_now(row: &Thread, by: &Actor) -> bool {
    row.state == ThreadState::Running
        && row.turn.is_some()
        // A peer-asked turn on a contact's conversation takes nothing into
        // it (Review 2b P2-R2b-1): a line's message waits for a turn of its
        // own, bound to the line.
        && !row.peer_turn
        && !(keeps_member_out(row) && matches!(by, Actor::Member { .. }))
        && row.queued.iter().all(|m| row.turn_message.as_deref() == Some(m.id.as_str()) || &m.by != by)
}

/// Whether a workspace routine holds the thread off channels, or the turn
/// that runs is a routine's run's (it took or was steered with a routine's
/// message): either keeps a member's channel message out of it, waiting
/// for his own clean turn.
fn keeps_member_out(row: &Thread) -> bool {
    row.routine_hold.is_some() || row.turn_routine.is_some()
}

/// For each message waiting in the thread's queue, in order, whether it is
/// steered into the turn that runs now (`hub.steer_queued_channels`): one a
/// line brought that waits for no reason of its own. Never the message the
/// running turn took, one queued in the app or by the hub, an agent or a
/// routine (no line brought it), one folded back, one put back after its
/// turn failed, a released held message (its files still join it; the word
/// that one was opened, a message of its own, is steered), a member's while
/// a workspace routine holds the thread off channels or a routine's run's
/// turn runs ([`keeps_member_out`]), nor one behind any such message of the
/// same sender: none overtakes it.
/// Nothing goes into a turn that tries again a message put back after its
/// turn failed: what waited apart behind it must not fail with it.
fn steerable_waiting(row: &Thread) -> Vec<bool> {
    let taking = row.may_take();
    let retries_failed = taking.is_some_and(|m| m.starts_with(super::run::FAILED));
    if row.state != ThreadState::Running || row.turn.is_none() || retries_failed || row.peer_turn {
        return vec![false; row.queued.len()];
    }
    let mut blocked: Vec<&Actor> = Vec::new();
    // A message queued to run elsewhere (`execution_target`) is a hard
    // boundary: it is never steered into this turn, and nothing queued
    // behind it is either, so the queue runs strictly in order.
    let mut fenced = false;
    row.queued
        .iter()
        .map(|m| {
            // The message the hub said the turn took never blocks its
            // sender's later ones, as in `steers_now`; the head a turn
            // not said of yet may be taking is not the turn's there, so
            // what its sender sent behind it waits behind it.
            if row.turn_message.as_deref() == Some(m.id.as_str()) {
                return false;
            }
            if fenced || m.execution_target.as_ref().is_some_and(|t| !t.is_empty() && !t.met_by(row.harness.as_deref(), row.model.as_deref(), row.effort.as_deref(), row.speed.as_deref())) {
                fenced = true;
                return false;
            }
            if taking == Some(m.id.as_str()) {
                if !blocked.contains(&&m.by) {
                    blocked.push(&m.by);
                }
                return false;
            }
            let steers = m.via.is_some()
                && !m.id.starts_with(super::run::FAILED)
                && !m.id.starts_with(super::assistant::HELD)
                && !m.id.starts_with(super::run::FOLDED)
                && !(keeps_member_out(row) && matches!(m.by, Actor::Member { .. }))
                && !blocked.contains(&&m.by);
            if !steers && !blocked.contains(&&m.by) {
                blocked.push(&m.by);
            }
            steers
        })
        .collect()
}

/// Whether a message a line brought waits in the thread's queue that its
/// running turn may take now, steered in (`hub.steer_queued_channels`).
pub fn steers_waiting_channel_messages(row: &Thread) -> bool {
    steerable_waiting(row).into_iter().any(|steers| steers)
}

/// The messages lines brought that wait in the thread's queue, steered
/// into the turn that has just started, as each would have been had it
/// come while that turn ran: whatever line brought each, and whoever sent
/// it. What waits for a reason of its own stays, in order
/// ([`steerable_waiting`]).
pub(crate) fn steer_queued_channels(ctx: &mut Ctx, a: &SteerQueuedChannels) -> R<Output> {
    let mut row: Thread = ctx.need(a.thread.as_str())?;
    if row.state != ThreadState::Running || row.turn.is_none() {
        return Ok(Output::Skipped { reason: "no turn is running".into() });
    }
    // Only into the turn whose node took it: a late ask for one that ended
    // steers nothing into the turn after.
    if a.turn.as_ref().is_some_and(|turn| row.turn.as_ref() != Some(turn)) {
        return Ok(Output::Skipped { reason: "it is not the turn that runs now".into() });
    }
    // The node has the turn's message by now (`hub.queued_sent` took it out
    // of the queue), so the hub says which it was: one put back after its
    // turn failed takes nothing in with it.
    if a.message.as_deref().is_some_and(|m| m.starts_with(super::run::FAILED)) {
        return Ok(Output::Skipped { reason: "the turn tries again a message that failed".into() });
    }
    // Nor into one that runs where its contact may run no more, as `deliver`
    // keeps what comes now out of it.
    if crate::hub::session_exposed(ctx, &row)? {
        return Ok(Output::Skipped { reason: "the turn runs where its contact may not".into() });
    }
    let steers = steerable_waiting(&row);
    let mut kept = Vec::with_capacity(row.queued.len());
    let mut promoted = Vec::new();
    for (m, steers) in std::mem::take(&mut row.queued).into_iter().zip(steers) {
        if steers {
            promoted.push(m);
        } else {
            kept.push(m);
        }
    }
    if promoted.is_empty() {
        row.queued = kept;
        return Ok(Output::Skipped { reason: "no waiting channel messages to steer".into() });
    }
    // The member writing on a line into a turn started otherwise: the turn
    // answers on that line from now on, as when he writes while it runs
    // (`deliver`). Only a contact's message keeps the reply off the line
    // it came on, on the owner's assistant thread; a member's never does.
    // The word that a file of his was opened is no writing of his: a turn
    // he started in the app stays the app's.
    for m in promoted.iter().filter(|m| !m.id.starts_with(super::assistant::OPENED)) {
        if row.turn_reply_on.is_none() && matches!(m.by, Actor::Member { .. }) {
            row.turn_reply_on = row.channel_turn_of(m);
        }
    }
    row.queued = kept;
    // Written before it steers, as every caller of `steer_running` does.
    ctx.put(&mut row)?;
    for m in &promoted {
        steer_message(ctx, &row, m)?;
    }
    Ok(Output::Done)
}

/// A message a line brought, steered into the thread's running turn
/// ([`super::run::steer_running`]) with what its line says of it, as the
/// word of whose it is ([`QueuedMessage::word`]).
pub(crate) fn steer_message(ctx: &mut Ctx, row: &Thread, message: &QueuedMessage) -> R<bool> {
    super::run::steer_running_as(ctx, row, &message.id, &message.text, &message.by, message.word(), steer_channel(message))
}

/// What a steer that came in on a line says of it, beside its words: the
/// channel, the provider's id, who sent it and where, what it was, and the
/// files it came with; and whether it goes back to the hub's local key alone
/// (sent or reworded so), or only tells that a file was opened. What it does
/// not have is left out.
fn steer_channel(message: &QueuedMessage) -> serde_json::Value {
    let mut extra = serde_json::Map::new();
    if let Some(via) = &message.via {
        extra.insert("via".into(), json!(via));
    }
    if let Some(id) = &message.via_id {
        extra.insert("via_id".into(), json!(id));
    }
    if let Some(from) = &message.via_from {
        extra.insert("via_from".into(), json!(from));
    }
    if let Some(name) = &message.via_from_name {
        extra.insert("via_from_name".into(), json!(name));
    }
    if message.via_unproven {
        extra.insert("via_unproven".into(), json!(true));
    }
    if let Some(group) = &message.via_group {
        extra.insert("via_group".into(), json!(group));
    }
    if !message.via_event.is_message() {
        extra.insert("via_event".into(), json!(message.via_event));
    }
    if message.local_key {
        extra.insert("local_key".into(), json!(true));
    }
    if message.tells_opened_file() {
        extra.insert("opened_file".into(), json!(true));
    }
    if !message.attachments.is_empty() {
        extra.insert("attachments".into(), json!(message.attachments));
    }
    if let Some(reply_to) = &message.via_reply_to {
        extra.insert("via_reply_to".into(), json!(reply_to));
    }
    if let Some(text) = &message.via_reply_to_text {
        extra.insert("via_reply_to_text".into(), json!(text));
    }
    if !message.via_parts.is_empty() {
        extra.insert("via_parts".into(), json!(message.via_parts));
    }
    serde_json::Value::Object(extra)
}

/// A turn's answer, marked sent on the thread before the hub sends it.
/// Only the turn that ended last may be marked, and only on a thread that
/// replies on a channel: so the mark only moves forward. The mark is the row's: no
/// event, so a reply is not a line in the history.
pub(crate) fn reply_sent(ctx: &mut Ctx, a: &ReplySent) -> R<Output> {
    let mut row: Thread = ctx.need(a.thread.as_str())?;
    if row.reply_on.is_none() {
        return conflict("the thread replies on no channel");
    }
    if row.reply_sent.as_ref() == Some(&a.turn) {
        return Ok(Output::Skipped {
            reason: "that turn's reply was sent".into(),
        });
    }
    if row.last_turn.as_ref().map(|over| &over.turn) != Some(&a.turn) {
        return conflict("that is not the turn the thread ended last");
    }
    row.reply_sent = Some(a.turn.clone());
    ctx.put(&mut row)?;
    Ok(Output::Done)
}

/// The member's rule for whoever is at an address on a channel, a group by
/// its key, if there is one ([`channel_rule_for`]).
fn rule_for(ctx: &Ctx, channel: &str, at: &ChannelAddress, name: &str) -> R<Option<ChannelRule>> {
    Ok(channel_rule_for(&ctx.list::<ChannelRule>("1", &[])?, channel, at, name).cloned())
}

/// The member's rule for a message that came in, if there is one: a
/// group's is the group's own ([`channel_rule_for_received`]).
fn rule_for_received(ctx: &Ctx, channel: &str, conversation: &Conversation, from: &ChannelAddress, name: &str) -> R<Option<ChannelRule>> {
    Ok(channel_rule_for_received(&ctx.list::<ChannelRule>("1", &[])?, channel, conversation, from, name).cloned())
}

// --------------------------------------------------------------------- send

/// Where a message on a channel goes: the channel, the address, and the
/// contact it is, if it is not the member.
struct Recipient {
    channel: Channel,
    to: ChannelAddress,
    contact: Option<Contact>,
}

/// Whom an ask to write out says it goes to: their name, and for a person
/// kept with none their address on `channel`, so the owner knows who it is
/// and the thread that asks reads no address of theirs on another line.
fn said_to(contact: &Contact, channel: &str) -> String {
    let at = || contact.addresses.iter().filter(|at| at.channel == channel && at.kind.as_deref() != Some("group_id")).map(|at| untrusted(&at.address, SENDER_ADDRESS_MOST)).find(|at| !at.is_empty());
    contact.name_told().or_else(at).unwrap_or_else(|| contact.name_or_kind())
}

/// A contact named by their id or their name, as it is kept or as a thread
/// is told it ([`same_name`]); a name two contacts share, so spelled, is not
/// enough.
fn contact_named(ctx: &Ctx, who: &str) -> R<Contact> {
    if let Ok(id) = who.parse::<ContactId>() {
        return match ctx.get::<Contact>(id.as_str())? {
            Some(contact) => Ok(contact),
            None => invalid(format!("no contact is {who}")),
        };
    }
    let mut named: Vec<Contact> = ctx
        .list::<Contact>("1", &[])?
        .into_iter()
        .filter(|contact| same_name(&contact.name, who))
        .collect();
    match named.len() {
        0 => invalid(format!(
            "no contact is named {who}: send to a contact the record has, by id or name, or to `member`"
        )),
        1 => Ok(named.remove(0)),
        _ => invalid(format!(
            "{} contacts are named {who}: name one by id ({})",
            named.len(),
            named.iter().map(|contact| contact.id.to_string()).collect::<Vec<_>>().join(", ")
        )),
    }
}

fn channel_named(ctx: &Ctx, name: &str) -> R<Channel> {
    match ctx.get::<Channel>(name)? {
        Some(channel) => Ok(channel),
        None => invalid(format!("there is no channel named {name}")),
    }
}

/// The contact an address on a channel is, if the record knows them.
fn contact_at(ctx: &Ctx, channel: &str, address: &ChannelAddress) -> R<Option<Contact>> {
    Ok(ctx.list::<Contact>("1", &[])?.into_iter().find(|contact| {
        contact.addresses.iter().any(|at| {
            at.channel == channel
                && at.address.trim() == address.address.trim()
                && at.kind.as_ref().is_none_or(|kind| kind == &address.kind)
        })
    }))
}

/// Whether an address on a channel is the member's own.
fn is_members(channel: &Channel, plugin: Option<&Plugin>, address: &ChannelAddress) -> bool {
    match &channel.member_address {
        Some(member) => same_address(member, address),
        None => plugin.is_some_and(|plugin| plugin.offers.audience == Audience::SelfOnly),
    }
}

/// Of `lines`, the one a thread answers on: the line it replies on, else
/// the one its turn answers on (a helper's: its parent's), while that line
/// is unpaused and the member is reached on it.
fn answering_line(ctx: &Ctx, thread: Option<&Thread>, lines: &[Channel]) -> R<Option<Channel>> {
    let Some(thread) = thread else {
        return Ok(None);
    };
    for on in [thread.reply_on.as_ref(), thread.turn_reply_on.as_ref()].into_iter().flatten() {
        if let Some(line) = lines.iter().find(|line| line.name == on.channel && !line.line.paused) {
            if member_reached_on(ctx, line)? {
                return Ok(Some(line.clone()));
            }
        }
    }
    Ok(None)
}

fn recipient(ctx: &Ctx, thread: Option<&Thread>, channel: Option<&str>, to: Option<&str>) -> R<Recipient> {
    let named = channel.map(str::trim).filter(|name| !name.is_empty());
    let replies_on = thread.and_then(|thread| thread.reply_on.clone());
    match to.map(str::trim).filter(|to| !to.is_empty()) {
        // Whoever the thread's last channel message came from.
        None => {
            let Some(on) = replies_on else {
                return invalid(
                    "no message came to this thread on a channel: name who it goes to in `to` (a contact, or `member`)",
                );
            };
            if let Some(named) = named.filter(|named| *named != on.channel) {
                return invalid(format!(
                    "this thread replies on {}: to send on {named}, name who it goes to in `to`",
                    on.channel
                ));
            }
            let channel = channel_named(ctx, &on.channel)?;
            let plugin = plugin_of(ctx, &channel)?;
            let contact = if is_members(&channel, plugin.as_ref(), &on.to) {
                None
            } else {
                match contact_at(ctx, &channel.name, &on.to)? {
                    Some(contact) => Some(contact),
                    None => {
                        return invalid(format!(
                            "{} on {} is no contact the record has any more",
                            on.to.address, channel.name
                        ))
                    }
                }
            };
            Ok(Recipient { channel, to: on.to, contact })
        }
        // The member, on his assistant line.
        Some(who) if who.eq_ignore_ascii_case("member") => {
            let channel = match named {
                Some(name) => channel_named(ctx, name)?,
                // Only among the assistant lines the thread may send on
                // (`usable`, as `guarded_as` holds it): the line it replies
                // on, else the one its turn answers on (a helper's: its
                // parent's), while that is unpaused and reaches him; else
                // his default line, by one fixed order
                // (`default_owner_line`); else the earliest added
                // assistant line, told below if he has no address there.
                // Never by the order channels are keyed in, and a line the
                // thread may not use is never named.
                None => {
                    let reaching = match thread {
                        Some(thread) => Some(super::reach::reaching(ctx, thread)?),
                        None => None,
                    };
                    let using = thread.zip(reaching.as_ref());
                    let lines: Vec<Channel> = ctx
                        .list::<Channel>("1", &[])?
                        .into_iter()
                        .filter(|channel| channel.assistant && usable(using, channel))
                        .collect();
                    let here = answering_line(ctx, thread, &lines)?;
                    match here {
                        Some(line) => line,
                        None => match default_owner_line(ctx, thread)? {
                            Some(line) => line,
                            None => match lines.into_iter().min_by_key(|line| (line.created_rev, line.name.clone())) {
                                Some(line) => line,
                                // Names no line, nor says whether he has lines this thread may not use.
                                None if thread.is_some() => return invalid("no assistant line this thread may write to the member on"),
                                None => return invalid("the member has no assistant line to be written to on"),
                            },
                        },
                    }
                }
            };
            if !channel.assistant {
                return invalid(format!("{} is not the member's assistant line", channel.name));
            }
            let plugin = plugin_of(ctx, &channel)?;
            let self_only = plugin.as_ref().is_some_and(|plugin| plugin.offers.audience == Audience::SelfOnly);
            let to = match (&channel.member_address, &channel.own_address) {
                (Some(member), _) => member.clone(),
                (None, Some(own)) if self_only => own.clone(),
                _ => return invalid(format!("{} has no address of the member's to write to", channel.name)),
            };
            Ok(Recipient { channel, to, contact: None })
        }
        // A contact: a person, or another person's agent.
        Some(who) => {
            let contact = contact_named(ctx, who)?;
            let channel = match named {
                Some(name) => channel_named(ctx, name)?,
                None => {
                    let reached = |name: &str| contact.addresses.iter().any(|at| at.channel == name);
                    let first = replies_on
                        .as_ref()
                        .map(|on| on.channel.clone())
                        .filter(|name| reached(name))
                        .or_else(|| contact.addresses.first().map(|at| at.channel.clone()));
                    match first {
                        Some(name) => channel_named(ctx, &name)?,
                        None => return invalid(format!("{} has no address on any channel", contact.name_or_kind())),
                    }
                }
            };
            let Some(at) = contact.addresses.iter().find(|at| at.channel == channel.name) else {
                return invalid(format!("{} has no address on {}", contact.name_or_kind(), channel.name));
            };
            let plugin = plugin_of(ctx, &channel)?;
            let kind = match (&at.kind, plugin.as_ref().and_then(|plugin| plugin.offers.addresses.first())) {
                (Some(kind), _) => kind.clone(),
                (None, Some(kind)) => kind.clone(),
                (None, None) => {
                    return invalid(format!(
                        "{}'s address on {} has no kind, and its plugin names none",
                        contact.name_or_kind(), channel.name
                    ))
                }
            };
            let to = ChannelAddress { kind, address: at.address.trim().to_owned() };
            Ok(Recipient { channel, to, contact: Some(contact) })
        }
    }
}

/// The member wrote in a thread: it may write to its contacts again.
pub(crate) fn member_wrote(thread: &mut Thread, at: Millis) {
    for wrote in &mut thread.wrote_to {
        wrote.since_member = 0;
    }
    // A person wrote in it: kept on the row for good (G15), so a list cut to
    // what it draws tells it from an agent's discussion as the hub does; and
    // when they last did, for the periodic check-in's member discussions.
    thread.note_member_message(at);
}

/// What an approval to send names as its action, before its recipient.
pub(crate) const SEND_ACTION: &str = "channel.send";

/// What an approval to send names as its action: the send, the channel,
/// the contact and the sending thread's project (`-` outside projects).
/// `always` on it is a standing approval for that action alone
/// (`rule::always`): one recipient, on one channel, from one project,
/// never the whole `outside` gate.
pub(crate) fn send_key(channel: &str, contact: &ContactId, project: Option<&ProjectId>) -> String {
    format!(
        "{SEND_ACTION}:{channel}:{contact}:{}",
        project.map_or_else(|| "-".to_owned(), ToString::to_string)
    )
}

/// What a send's key names in place of a project for a thread behind a
/// sealed wall that no one project keeps (a straddler, with a project of
/// its own or not): never `-`, a Home thread's, nor any project's id, so no
/// standing approval made elsewhere covers it (and `always` on its own
/// approval is refused, so none is made for it). The hub reads it back
/// when it tells a send rule's place (`hub::rule_words`).
pub(crate) const SEALED_SEND_SEGMENT: &str = "sealed";

/// A thread's send's key ([`send_key`]): from the project its rules are
/// read in (`derive::thread_rule_scope`), or for a thread straddling a
/// sealed wall, with a project of its own or not, [`SEALED_SEND_SEGMENT`].
pub(crate) fn send_key_for_thread(ctx: &Ctx, channel: &str, contact: &ContactId, thread: &Thread) -> R<String> {
    Ok(match derive::thread_rule_scope(ctx.conn, thread)? {
        derive::ThreadRuleScope::Straddles => format!("{SEND_ACTION}:{channel}:{contact}:{SEALED_SEND_SEGMENT}"),
        derive::ThreadRuleScope::Project(project) => send_key(channel, contact, Some(&project)),
        derive::ThreadRuleScope::Workspace => send_key(channel, contact, None),
    })
}

/// Whether an approval's action is a send to one recipient.
pub(crate) fn is_send_key(action: &str) -> bool {
    action.starts_with(&format!("{SEND_ACTION}:"))
}
const OUTSIDE: &str = "outside";
const HOUR: Millis = 60 * 60 * 1000;

/// The limits on writing to one contact on a channel: a thread names them
/// so many times before the member writes in it again, and every thread
/// together writes to them so many times an hour, so two agents never
/// write to each other without end. A reply in their own conversation
/// (`to` left out) is held only by the hour's limit: a person may chat
/// as long as they like.
fn within_limits(ctx: &Ctx, thread: &Thread, contact: &Contact, channel: &str, named: bool) -> R<()> {
    let ours = thread
        .wrote_to
        .iter()
        .find(|wrote| wrote.channel == channel && wrote.contact == contact.id);
    if named && ours.is_some_and(|wrote| wrote.since_member >= MOST_SENDS_SINCE_MEMBER) {
        return not_allowed(format!(
            "this thread has written to {} {MOST_SENDS_SINCE_MEMBER} times on {channel} since the member last wrote in it: ask him before writing again",
            contact.name_or_kind()
        ));
    }
    let since = ctx.now.saturating_sub(HOUR);
    let lately: usize = ctx
        .list::<Thread>("1", &[])?
        .iter()
        .flat_map(|thread| thread.wrote_to.iter())
        .filter(|wrote| wrote.channel == channel && wrote.contact == contact.id)
        .map(|wrote| wrote.recent.iter().filter(|at| **at > since).count())
        .sum();
    if lately >= MOST_SENDS_AN_HOUR {
        return not_allowed(format!(
            "{lately} messages went to {} on {channel} in the last hour, the most there may be: wait, or ask the member",
            contact.name_or_kind()
        ));
    }
    Ok(())
}

/// Words as they are compared: lower case, one space between words.
fn plain(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Nothing a private rule says goes outside: refused when the messages
/// hold the words of an active private rule that holds for the thread, for
/// its role, in the workspace or in any project its reach has a side in
/// (its own, its parents' and its root's). A prohibition fails closed: a
/// helper, or a thread straddling a sealed wall, keeps every one of those
/// projects' private rules.
fn keeps_private(ctx: &Ctx, thread: &Thread, messages: &[String]) -> R<()> {
    let said = plain(&messages.join(" "));
    let reach = derive::reaching(ctx.conn, thread)?;
    let mut projects: Vec<Option<&ProjectId>> = vec![None];
    for project in thread.project.iter().chain(reach.sides().filter_map(|side| side.project.as_ref())) {
        if !projects.contains(&Some(project)) {
            projects.push(Some(project));
        }
    }
    for rule in ctx.list::<Rule>("state = 'active'", &[])? {
        if !rule.private || !projects.iter().any(|project| derive::rule_in_scope(&rule, thread.role.as_ref(), *project)) {
            continue;
        }
        let words = plain(&rule.text);
        if !words.is_empty() && said.contains(&words) {
            return not_allowed(format!(
                "it says what a private rule says (rule {}): a private rule never goes outside",
                rule.id
            ));
        }
    }
    Ok(())
}

/// The asks this thread raised for exactly this send: an approval with
/// this action (its recipient) and these words, answered or not.
fn approvals_for(ctx: &Ctx, thread: &ThreadId, key: &str, does: &str) -> R<Vec<(Ask, usize)>> {
    let mut found = Vec::new();
    for ask in ctx.list::<Ask>("1", &[])? {
        if ask.thread.as_ref() != Some(thread) {
            continue;
        }
        for (index, part) in ask.parts.iter().enumerate() {
            if let PartSpec::Approve { action, does: what, .. } = &part.spec {
                if action == key && what == does {
                    found.push((ask.clone(), index));
                }
            }
        }
    }
    Ok(found)
}

/// What a thread asks the member's yes to, going outside: messages (with
/// their choices and files), or a reaction to one of their messages.
enum Asked<'a> {
    Send { messages: &'a [String], choices: &'a [String], attachments: &'a [String] },
    React { emoji: &'a str, message: &'a str },
    Edit { message: &'a str, text: &'a str, choices: &'a [String] },
    /// A request that they share their location with the line.
    LocationRequest,
}

/// Choices as an approval names them: after the words, so a yes to
/// exactly this is a yes to exactly these labels too.
fn with_choices(words: String, choices: &[String]) -> String {
    if choices.is_empty() {
        words
    } else {
        format!("{words} (choices: {})", choices.join(" | "))
    }
}

/// Files as an approval names them: after the words and choices, each as
/// the send names it, so a yes to exactly this is a yes to exactly these
/// files too (another file, or one more, is asked again).
fn with_attachments(words: String, attachments: &[String]) -> String {
    if attachments.is_empty() {
        words
    } else {
        format!("{words} (attachments: {})", attachments.iter().map(|file| file.trim()).collect::<Vec<_>>().join(" | "))
    }
}

/// Whether a send to a contact may go outside now; when it is the member's
/// (or Hive's) to say, the approval it raised, or the one it waits on.
/// The thread's role must write outward (the member's assistant thread
/// acts for him and has no role), nothing a private rule says may be in
/// it, and the project's `outside` gate decides: the thread's own to
/// decide, a yes to exactly this send (used once), a standing approval for
/// this recipient (`always` on such a yes), or one the member made for the
/// whole gate. A no to exactly this send is kept to: it is not asked
/// again.
fn outward(ctx: &mut Ctx, thread: &Thread, channel: &Channel, contact: &Contact, asked: &Asked<'_>) -> R<Option<Output>> {
    let assistants = ctx
        .get::<Workspace>(WORKSPACE_KEY)?
        .and_then(|workspace| workspace.assistant_thread)
        .is_some_and(|assistant| assistant == thread.id);
    if !assistants {
        may::draft_outward(ctx, &thread.id)?;
    }
    let whom = said_to(contact, &channel.name);
    let (does, title, undo) = match asked {
        Asked::Send { messages, choices, attachments } => {
            keeps_private(ctx, thread, &[*messages, *choices, *attachments].concat())?;
            let words = if messages.is_empty() {
                format!("Send to {} on {}", whom, channel.name)
            } else {
                format!("Send to {} on {}: {}", whom, channel.name, messages.join("\n\n"))
            };
            (
                with_attachments(with_choices(words, choices), attachments),
                format!("Send to {} on {}?", whom, channel.name),
                "A message that has gone out cannot be taken back.",
            )
        }
        Asked::Edit { message, text, choices } => {
            keeps_private(ctx, thread, &[&[(*text).to_owned()][..], *choices].concat())?;
            (
                with_choices(format!("Change the message {message} sent to {} on {} to: {text}", whom, channel.name), choices),
                format!("Change a message to {} on {}?", whom, channel.name),
                "Its old words were seen already; the new ones replace them.",
            )
        }
        Asked::React { emoji, message } => (
            format!("React {emoji} to {}'s message {message} on {}", whom, channel.name),
            format!("React to {} on {}?", whom, channel.name),
            "A reaction that has gone out may not be taken back.",
        ),
        Asked::LocationRequest => (
            format!("Ask {} to share their location on {}", whom, channel.name),
            format!("Ask {} for their location on {}?", whom, channel.name),
            "A request that has gone out cannot be taken back.",
        ),
    };
    // A project-less helper sends from the project it works for, so its
    // key is the one `always` on its own approval makes; a straddler's is
    // its own, never a Home thread's.
    let key = send_key_for_thread(ctx, &channel.name, &contact.id, thread)?;
    let found = approvals_for(ctx, &thread.id, &key, &does)?;
    // A yes to exactly this, not yet used: used now.
    for (mut ask, index) in found.iter().cloned() {
        let part_id = ask.parts[index].id.clone();
        let Some(answer) = ask.parts[index].answer.as_mut() else { continue };
        if answer.used.is_some() || !matches!(answer.value, AnswerValue::Yes | AnswerValue::Always { .. }) {
            continue;
        }
        answer.used = Some(ctx.now);
        ctx.put(&mut ask)?;
        ctx.emit(EventKind::AnswerUsed, ctx::row_ref(&ask), json!({ "part": part_id }));
        return Ok(None);
    }
    // He said no to exactly this: it is not asked again.
    if let Some((ask, _)) = found
        .iter()
        .find(|(ask, index)| ask.parts[*index].answer.as_ref().is_some_and(|answer| answer.value == AnswerValue::No))
    {
        return not_allowed(format!(
            "the member said no to exactly this (ask {}): it is not sent, nor asked again",
            ask.id
        ));
    }
    if derive::gate_decision(ctx.conn, &thread.id, OUTSIDE)?.alone {
        return Ok(None);
    }
    let mut covered = derive::standing_for(ctx.conn, &thread.id, &key, None, ctx.now)?;
    covered.extend(derive::standing_for(ctx.conn, &thread.id, OUTSIDE, None, ctx.now)?);
    if let Some(covered) = covered.into_iter().find(|covered| !covered.inside_gap) {
        super::rule::used(
            ctx,
            &RuleUsed { rule: covered.rule.id, thread: Some(thread.id.clone()), item: None, thing: None, reason: None },
        )?;
        return Ok(None);
    }
    // Asked already and not answered: it waits.
    if let Some((ask, _)) = found.iter().find(|(ask, index)| ask.state == AskState::Open && ask.parts[*index].answer.is_none()) {
        return Ok(Some(Output::Skipped {
            reason: format!("nothing was sent: it waits for the answer to ask {}; send it again once it is yes", ask.id),
        }));
    }
    let raise: AskRaise = serde_json::from_value(json!({
        "title": title,
        "gate": OUTSIDE,
        "parts": [{
            "id": "send",
            "kind": "approve",
            "action": key,
            "does": does,
            "where": channel.name,
            "undo": undo,
        }],
    }))
    .map_err(ctx::Stop::Json)?;
    // Shown as it goes: to whom, where, and the words themselves.
    let mut raise = raise;
    let (words, extra, target) = match asked {
        Asked::Send { messages, choices, attachments } => (messages.join("\n\n"), outside_extra(choices, attachments), None),
        Asked::Edit { message, text, choices } => ((*text).to_owned(), outside_extra(choices, &[]), Some(*message)),
        Asked::React { emoji, message } => ((*emoji).to_owned(), String::new(), Some(*message)),
        Asked::LocationRequest => ("(a request to share their location)".to_owned(), String::new(), None),
    };
    raise.parts[0].blocks = super::native_ask_blocks::outside(&channel.name, &whom, &words, &extra, undo, target);
    super::ask::raise_checked(ctx, &raise).map(Some)
}

/// What goes with a message to someone outside, under its words.
fn outside_extra(choices: &[String], attachments: &[String]) -> String {
    let mut said = Vec::new();
    if !choices.is_empty() {
        said.push(format!("Choices: {}", choices.join(", ")));
    }
    if !attachments.is_empty() {
        // Each by its whole path: two files of one name are never one.
        said.push(format!("Attachments: {}", attachments.iter().map(|a| a.trim()).collect::<Vec<_>>().join(", ")));
    }
    said.join(". ")
}

/// A message on a channel, recorded before the hub sends it: to the
/// thread's own correspondent or the member as it is, to a contact named
/// in `to` only through the outward checks ([`outward`]), and never past
/// the limits on writing to one contact ([`within_limits`]). Each command
/// is done once, so a call sent again is never a second message. What a
/// thread writes to a contact is noted on it: their first answer within a
/// day comes back to it. A reply threaded onto a message (`reply_to`) is
/// one the thread heard from them there, on a line that threads replies.
pub(crate) fn channel_send(ctx: &mut Ctx, a: &ChannelSend) -> R<Output> {
    let messages: Vec<String> = a
        .messages
        .iter()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .collect();
    if messages.is_empty() && a.attachments.is_empty() {
        return invalid("nothing to send: give the words in `messages`");
    }
    let reply_to = match a.reply_to.as_deref().map(str::trim) {
        Some("") => return invalid("`reply_to` names no message: give a message's id, or leave it out"),
        other => other.map(str::to_owned),
    };
    let Guarded { thread, channel, to, contact, plugin, named } = guarded(ctx, a.channel.as_deref(), a.to.as_deref())?;
    if channel.setting_up {
        setting_up_send(ctx, &channel, contact.as_ref())?;
    }
    let choices = choices_fit(&plugin, &channel, &to, &a.choices)?;
    if let Some(id) = &reply_to {
        if !plugin.offers.does(to.kind == "group_id", "reply_to") {
            return invalid(format!("{} does not thread replies here: leave `reply_to` out", channel.name));
        }
        known_there(thread.as_ref(), &channel, &to, id, "reply_to")?;
    }
    // Asked of the member last, once nothing else refuses it.
    if let (Some(thread), Some(contact), true) = (&thread, &contact, named) {
        if let Some(waits) = outward(ctx, thread, &channel, contact, &Asked::Send { messages: &messages, choices: &choices, attachments: &a.attachments })? {
            return Ok(waits);
        }
    }
    // To the member: the owner's own style on this channel, when he set
    // one. The owner is not made the recipient: that is a contact's path.
    let owner = match &contact {
        None => super::assistant::owner_if_any(ctx)?,
        Some(_) => None,
    };
    let style = style_for(contact.as_ref().or(owner.as_ref()), &channel);
    let voice = contact
        .as_ref()
        .and_then(|contact| contact.on_channel(&channel.name))
        .and_then(|own| own.voice.clone())
        .filter(|_| plugin.offers.voices);
    let send = match &ctx.cause {
        Cause::Command { id } => id.to_string(),
        Cause::Tick => String::new(),
    };
    let row = match (thread, &contact) {
        (Some(thread), Some(contact)) => {
            // The thread's own row, read again: an approval used above may
            // have written nothing to it, but the record is the truth.
            let mut thread: Thread = ctx.need(thread.id.as_str())?;
            let now = ctx.now;
            match thread
                .wrote_to
                .iter_mut()
                .find(|wrote| wrote.channel == channel.name && wrote.contact == contact.id)
            {
                // Only a send that names them waits for their answer and
                // counts toward the limit before the member writes again;
                // every send counts toward the hour's.
                Some(wrote) => {
                    wrote.before = Some(WroteBefore { send, at: Some(wrote.at), awaiting: wrote.awaiting, since_member: wrote.since_member });
                    wrote.at = now;
                    if named {
                        wrote.awaiting = Some(now);
                        wrote.since_member += 1;
                    }
                    wrote.recent.retain(|at| *at > now.saturating_sub(HOUR));
                    wrote.recent.push(now);
                }
                None => thread.wrote_to.push(WroteTo {
                    channel: channel.name.clone(),
                    contact: contact.id.clone(),
                    at: now,
                    awaiting: named.then_some(now),
                    since_member: u32::from(named),
                    recent: vec![now],
                    before: Some(WroteBefore { send, at: None, awaiting: None, since_member: 0 }),
                }),
            }
            ctx.put(&mut thread)?;
            ctx::row_ref(&thread)
        }
        (Some(thread), None) => ctx::row_ref(&thread),
        (None, _) => ctx::row_ref(&channel),
    };
    // What a session's assistant said, into Memory where its contact
    // stores memory.
    if let Actor::Thread { thread } = &ctx.actor {
        if let Some(sender) = ctx.get::<Thread>(thread.as_str())? {
            if sender.assistant.is_some() {
                let said = with_choices(messages.join("\n"), &choices);
                super::assistant::remember(ctx, &sender, "assistant", &said, ctx.now)?;
            }
        }
    }
    ctx.emit(
        EventKind::ChannelSent,
        row,
        json!({
            "channel": channel.name,
            "to": to,
            "contact": contact.as_ref().map(|contact| &contact.id),
            "member": contact.is_none(),
            "messages": messages,
            "choices": choices,
            "attachments": attachment_labels(&a.attachments),
            "reply_to": reply_to,
        }),
    );
    // An ask's prompt waiting there is no longer the newest message: a
    // bare reply after this is not taken as its answer (`reduce::run`, for
    // whatever goes out).
    Ok(Output::ChannelSent {
        channel: channel.name,
        to,
        contact: contact.map(|contact| contact.id),
        style,
        voice,
        messages,
        reply_to,
        choices,
        message_ids: Vec::new(),
    })
}

/// A send on a line still being set up: only to the owner, by the member
/// or from his assistant thread (with no side in a sealed compartment), so setup's hello goes both ways and
/// nothing else leaves on it.
fn setting_up_send(ctx: &Ctx, channel: &Channel, contact: Option<&Contact>) -> R<()> {
    let to_owner = contact.is_none_or(|contact| contact.tier() == pill_proto::Tier::Owner);
    let by_owner = match &ctx.actor {
        Actor::Member { .. } => true,
        // His assistant thread with a side in a sealed compartment (left
        // there by a record from before moves and seals refused it), or
        // one that is not there, speaks for him no more.
        Actor::Thread { thread } => {
            ctx.get::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.assistant_thread).as_ref() == Some(thread)
                && match ctx.get::<Thread>(thread.as_str())? {
                    Some(row) => super::assistant::open_thread_on(ctx.conn, &row)?,
                    None => false,
                }
        }
        _ => false,
    };
    if to_owner && by_owner {
        return Ok(());
    }
    conflict(format!("{} is still being set up: finish setup before sending on it", channel.name))
}

/// What a send's files are shown as where it is read back: a file's name
/// alone, never the path it was read from on the thread's machine, and
/// `Attachment` for one the hub keeps by its id (`att_...`).
pub(crate) fn attachment_labels(attachments: &[String]) -> Vec<String> {
    attachments
        .iter()
        .map(|file| file.trim())
        .filter(|file| !file.is_empty())
        .map(|file| {
            let name = file.rsplit(['/', '\\']).next().unwrap_or_default().trim();
            // An id the hub keeps the file by says nothing of it; a file named
            // like one (`att_notes.txt`) is still its name.
            if pill_proto::AttachmentId::parse(file).is_ok() || name.is_empty() { "Attachment".to_owned() } else { name.to_owned() }
        })
        .collect()
}

/// The most choices one message carries.
const CHOICES_MOST: usize = 16;
/// The longest a choice's label is, in characters.
const CHOICE_MOST: usize = 64;

/// A send's choices as they go: trimmed, on a line whose plugin shows
/// buttons in that conversation, 1 to [`CHOICES_MOST`], each a label of at
/// most [`CHOICE_MOST`] characters on one line, no two the same (case
/// aside: a tap comes back as its label). None given, none.
fn choices_fit(plugin: &Plugin, channel: &Channel, to: &ChannelAddress, choices: &[String]) -> R<Vec<String>> {
    if choices.is_empty() {
        return Ok(Vec::new());
    }
    if !plugin.offers.does(to.kind == "group_id", "buttons") {
        return invalid(format!("{} shows no choices here: leave `choices` out", channel.name));
    }
    if choices.len() > CHOICES_MOST {
        return invalid(format!("at most {CHOICES_MOST} choices go on one message"));
    }
    let mut seen = std::collections::HashSet::new();
    let mut fit = Vec::with_capacity(choices.len());
    for choice in choices {
        let label = choice.trim();
        if label.is_empty() {
            return invalid("a choice has no words");
        }
        if label.chars().count() > CHOICE_MOST {
            return invalid(format!("a choice is at most {CHOICE_MOST} characters"));
        }
        if label.chars().any(char::is_control) {
            return invalid("a choice is one line, with no control characters");
        }
        if !seen.insert(label.to_lowercase()) {
            return invalid(format!("two choices say {label}"));
        }
        fit.push(label.to_owned());
    }
    Ok(fit)
}

/// Why a workspace routine's run (or a helper or handoff under one) writes
/// nothing on a channel itself: send, react, edit or take back
/// (`assistant::is_workspace_routine_thread`). The hub refuses with the
/// same words before it reaches the record.
pub const WORKSPACE_ROUTINE_CHANNEL_REFUSED: &str = "workspace routines cannot send directly on a channel: hand actionable findings to the owner's assistant with `assistant_a2a_send` (leaving `to` out) so it checks context first";

/// Refused to a workspace routine's run: anything it would write on a
/// channel.
fn no_workspace_routine(ctx: &Ctx, thread: &Thread) -> R<()> {
    if super::assistant::is_workspace_routine_thread(ctx.conn, thread)? {
        return not_allowed(WORKSPACE_ROUTINE_CHANNEL_REFUSED);
    }
    Ok(())
}

/// Who a message, or a reaction, on a channel goes to, once every check
/// they share has passed: never the member's to ask.
struct Guarded {
    thread: Option<Thread>,
    channel: Channel,
    to: ChannelAddress,
    contact: Option<Contact>,
    plugin: Plugin,
    /// `to` names a contact: it goes outside, through [`outward`], which
    /// each command asks last, after its own checks.
    named: bool,
}

/// The checks every send on a channel passes, a reaction's too, short of
/// asking the member: who sends (a thread, not archived, or the member),
/// whom it resolves to, the line on, the thread's reach over it, its
/// plugin and the address's kind, and for a contact: not blocked, the
/// line's audience, the member's rule for them, and the limits on writing
/// to them.
fn guarded(ctx: &Ctx, channel: Option<&str>, to: Option<&str>) -> R<Guarded> {
    guarded_as(ctx, channel, to, true)
}

/// [`guarded`], for something that writes on the channel (`writes`), or
/// for a read that writes nothing there: a read is not held to the limits
/// on writing to a contact, nor refused to a workspace routine's run.
fn guarded_as(ctx: &Ctx, channel: Option<&str>, to: Option<&str>, writes: bool) -> R<Guarded> {
    let thread = match ctx.actor.clone() {
        Actor::Thread { thread } => {
            let row: Thread = ctx.need(thread.as_str())?;
            if row.state == ThreadState::Archived {
                return conflict("the thread is archived");
            }
            if writes {
                no_workspace_routine(ctx, &row)?;
                super::assistant::contact_helper_writes_nowhere(&row)?;
                super::assistant::peer_turn_writes_nowhere(ctx.conn, &row)?;
            }
            Some(row)
        }
        Actor::Member { .. } => None,
        _ => return not_allowed("a message on a channel is sent by a thread or the member"),
    };
    let named = to
        .map(str::trim)
        .filter(|to| !to.is_empty() && !to.eq_ignore_ascii_case("member"))
        .is_some();
    let Recipient { channel, to, contact } = recipient(ctx, thread.as_ref(), channel, to)?;
    // A disabled channel sends nothing, as it takes nothing in.
    if channel.line.paused {
        return conflict(format!(
            "{} is disabled: nothing is sent on it until the member turns it back on",
            channel.name
        ));
    }
    // A thread sends on a line it replies on, or one whose reach covers it.
    // A thread of a sealed compartment, or under one, sends only on a line
    // whose reach names its compartment or project, its own line included;
    // and never on the In-app line, kept on the member's open assistant
    // thread, whatever its reach names.
    if let Some(thread) = &thread {
        super::in_app::sealed_wall(ctx, &channel, thread)?;
        let own = pill_proto::line_of(thread).as_deref() == Some(channel.name.as_str())
            && !super::reach::reaching(ctx, thread)?.sealed();
        if !own {
            super::reach::used_by(
                ctx,
                &ReachTarget::Channel {
                    channel: channel.name.clone(),
                },
                thread,
            )?;
        }
    }
    let Some(plugin) = plugin_of(ctx, &channel)? else {
        return invalid(format!("{} has no installed plugin to send with", channel.name));
    };
    kind_fits(Some(&plugin), &to.kind)?;
    if let Some(contact) = &contact {
        // Nothing goes to someone blocked, however they are named.
        if contact.tier() == Tier::Blocked {
            return not_allowed(format!("{} is blocked: nothing is sent to them", contact.name_or_kind()));
        }
        if plugin.offers.audience == Audience::SelfOnly {
            return invalid(format!(
                "{} reaches only the member's own line: {} is not reached on it",
                channel.name, contact.name_or_kind()
            ));
        }
        let rule = rule_for(ctx, &channel.name, &to, &contact.name)?;
        if rule.is_some_and(|rule| !rule.on) {
            return not_allowed(format!(
                "the member switched {} off for {}: nothing is sent to them there",
                channel.name, contact.name_or_kind()
            ));
        }
        if let (Some(thread), true) = (&thread, writes) {
            within_limits(ctx, thread, contact, &channel.name, named)?;
        }
    }
    Ok(Guarded { thread, channel, to, contact, plugin, named })
}

// ---------------------------------------------------------------- locations

/// The feature a line reads a shared location with (1:1 only).
pub(crate) const LOCATION_READ: &str = "location_read";
/// The feature a line asks someone to share their location with (1:1 only).
pub(crate) const LOCATION_REQUEST: &str = "location_request";

/// Whose location a thread (or the member) reads or asks for, and on
/// which line: who it is as `channel.send` resolves them, under the same
/// checks ([`guarded_as`]; a read is not held to the limits on writing),
/// never a group, on a line whose plugin does `feature` 1:1.
///
/// `to` left out is whoever the thread answers, else the member. The
/// member, however named (`member`, the owner's own contact, or left out
/// in a thread that answers the member), with no line named is read on
/// their assistant line that does `feature`: the one the thread answers
/// on, else the only one. A contact's own conversation reads and asks
/// only that contact's, refused before anything else is resolved so its
/// errors say nothing of anyone else.
fn location_guarded(ctx: &Ctx, channel: Option<&str>, to: Option<&str>, feature: &str) -> R<Guarded> {
    let thread = match &ctx.actor {
        Actor::Thread { thread } => ctx.get::<Thread>(thread.as_str())?,
        _ => None,
    };
    let contacts = thread
        .as_ref()
        .and_then(|row| row.assistant.as_ref())
        .filter(|tag| tag.contact_tier != Tier::Owner)
        .cloned();
    let self_only = |tag: &pill_proto::assistant::AssistantSession| -> R<Guarded> {
        not_allowed(format!(
            "{}'s assistant reads and asks only {}'s own location",
            tag.name_told(), tag.name_told()
        ))
    };
    let replies_on = thread.as_ref().and_then(|row| row.reply_on.clone());
    let to = to.map(str::trim).filter(|to| !to.is_empty());
    let to = match (to, &contacts) {
        // A contact's conversation names only that contact: never the
        // member, nor anyone else (who is not looked up further).
        (Some(who), Some(tag)) => {
            if who.eq_ignore_ascii_case("member") || contact_named(ctx, who).ok().is_none_or(|named| named.id != tag.contact_id) {
                return self_only(tag);
            }
            Some(who)
        }
        // The owner's own contact, named: the member.
        (Some(who), None) if !who.eq_ignore_ascii_case("member") && contact_named(ctx, who).ok().is_some_and(|named| named.tier() == Tier::Owner) => Some("member"),
        (Some(who), None) => Some(who),
        // Left out with no one answered: the member, but never from a
        // contact's conversation.
        (None, Some(tag)) if replies_on.is_none() => {
            return invalid(format!(
                "{}'s conversation has no message from them on a channel yet: nothing to read or ask",
                tag.name_told()
            ))
        }
        (None, Some(_)) => None,
        (None, None) => match &replies_on {
            None => Some("member"),
            // Left out where the thread answers the member: the member,
            // on a line that does it.
            Some(on) if channel.map(str::trim).is_none_or(str::is_empty) && answers_member(ctx, on)? => Some("member"),
            Some(_) => None,
        },
    };
    let member = to.is_some_and(|to| to.eq_ignore_ascii_case("member"));
    let named_line = channel.map(str::trim).filter(|name| !name.is_empty());
    let picked = match (named_line, member) {
        (None, true) => {
            // Only lines the thread may send on (`usable`): one it may not
            // is never picked, nor named.
            let reaching = match &thread {
                Some(thread) => Some(super::reach::reaching(ctx, thread)?),
                None => None,
            };
            let using = thread.as_ref().zip(reaching.as_ref());
            let mut lines: Vec<Channel> = Vec::new();
            for line in ctx.list::<Channel>("1", &[])?.into_iter().filter(|line| line.assistant && !line.line.paused && usable(using, line)) {
                if plugin_of(ctx, &line)?.is_some_and(|plugin| plugin.offers.does(false, feature)) {
                    lines.push(line);
                }
            }
            let here = answering_line(ctx, thread.as_ref(), &lines)?;
            match (here, lines.as_slice()) {
                (Some(line), _) => Some(line.name),
                (None, [only]) => Some(only.name.clone()),
                (None, []) => None,
                // Several that do it: his default among them, by the same
                // fixed order as `default_owner_line`.
                (None, _) => {
                    let mut reached = Vec::with_capacity(lines.len());
                    for line in lines {
                        if member_reached_on(ctx, &line)? {
                            reached.push(line);
                        }
                    }
                    finished_first(&mut reached);
                    let (chosen, replies) = owner_choice(ctx)?;
                    pick_owner_line(reached, chosen.as_deref(), replies.as_deref()).map(|line| line.name)
                }
            }
        }
        (named, _) => named.map(str::to_owned),
    };
    let guarded = guarded_as(ctx, picked.as_deref(), to, feature == LOCATION_REQUEST)?;
    let what = if feature == LOCATION_REQUEST { "location requests are" } else { "location is" };
    if guarded.to.kind == "group_id" {
        return invalid(format!("{what} only supported in 1:1 direct chats"));
    }
    if !guarded.plugin.offers.does(false, feature) {
        let does = if feature == LOCATION_REQUEST { "request locations" } else { "read shared locations" };
        return invalid(format!("{} does not {does}", guarded.channel.name));
    }
    // A contact's conversation: only that contact, never the member or
    // anyone else (left out, whoever it answers is checked here).
    if let Some(tag) = &contacts {
        if guarded.contact.as_ref().is_none_or(|contact| contact.id != tag.contact_id) {
            return self_only(tag);
        }
    }
    Ok(guarded)
}

/// Whether the conversation a thread answers is the member's own: the
/// member's address on its line, or the owner's own contact.
fn answers_member(ctx: &Ctx, on: &ReplyOn) -> R<bool> {
    let Some(line) = ctx.get::<Channel>(&on.channel)? else { return Ok(false) };
    let plugin = plugin_of(ctx, &line)?;
    if is_members(&line, plugin.as_ref(), &on.to) {
        return Ok(true);
    }
    Ok(contact_at(ctx, &on.channel, &on.to)?.is_some_and(|contact| contact.tier() == Tier::Owner))
}

/// Whose shared location a caller may read, and on which line
/// (`channel.location`): the checks of [`location_guarded`], nothing
/// written.
pub(crate) fn location_target(ctx: &Ctx, channel: Option<&str>, to: Option<&str>) -> R<(String, ChannelAddress, Option<ContactId>)> {
    let Guarded { channel, to, contact, .. } = location_guarded(ctx, channel, to, LOCATION_READ)?;
    Ok((channel.name, to, contact.map(|contact| contact.id)))
}

/// A request that someone share their location with a line, recorded
/// before the hub sends it: checked as a send is ([`location_guarded`]),
/// 1:1 only, on a line whose plugin requests locations; asked of the
/// member last when it names a contact ([`outward`]). To a contact it
/// counts as a send does toward the limits on writing to them (every
/// request toward the hour's, a named one toward those before the member
/// writes again), undone with the send's id if it does not go out; it
/// waits for no answer, so a text reply is routed as before.
pub(crate) fn channel_location_request(ctx: &mut Ctx, a: &ChannelLocationRequest) -> R<Output> {
    let Guarded { thread, channel, to, contact, named, .. } = location_guarded(ctx, a.channel.as_deref(), a.to.as_deref(), LOCATION_REQUEST)?;
    // A line still being set up carries a request as it carries a send:
    // only to the owner, by the member or from his assistant thread.
    if channel.setting_up {
        setting_up_send(ctx, &channel, contact.as_ref())?;
    }
    if let (Some(thread), Some(contact), true) = (&thread, &contact, named) {
        if let Some(waits) = outward(ctx, thread, &channel, contact, &Asked::LocationRequest)? {
            return Ok(waits);
        }
    }
    let send = match &ctx.cause {
        Cause::Command { id } => id.to_string(),
        Cause::Tick => String::new(),
    };
    let row = match (&thread, &contact) {
        (Some(thread), Some(contact)) => {
            // The thread's own row, read again: an approval used above may
            // have written to it.
            let mut thread: Thread = ctx.need(thread.id.as_str())?;
            let now = ctx.now;
            match thread
                .wrote_to
                .iter_mut()
                .find(|wrote| wrote.channel == channel.name && wrote.contact == contact.id)
            {
                Some(wrote) => {
                    wrote.before = Some(WroteBefore { send, at: Some(wrote.at), awaiting: wrote.awaiting, since_member: wrote.since_member });
                    wrote.at = now;
                    if named {
                        wrote.since_member += 1;
                    }
                    wrote.recent.retain(|at| *at > now.saturating_sub(HOUR));
                    wrote.recent.push(now);
                }
                None => thread.wrote_to.push(WroteTo {
                    channel: channel.name.clone(),
                    contact: contact.id.clone(),
                    at: now,
                    awaiting: None,
                    since_member: u32::from(named),
                    recent: vec![now],
                    before: Some(WroteBefore { send, at: None, awaiting: None, since_member: 0 }),
                }),
            }
            ctx.put(&mut thread)?;
            ctx::row_ref(&thread)
        }
        (Some(thread), None) => ctx::row_ref(thread),
        (None, _) => ctx::row_ref(&channel),
    };
    ctx.emit(
        EventKind::ChannelLocationRequested,
        row,
        json!({
            "channel": channel.name,
            "to": to,
            "contact": contact.as_ref().map(|contact| &contact.id),
        }),
    );
    Ok(Output::ChannelLocationRequested {
        channel: channel.name,
        to,
        contact: contact.map(|contact| contact.id),
    })
}

/// A thread names only a message it heard, in the conversation it acts in
/// (`Thread::heard`): never one of another person's, another thread's, or
/// a group's from a 1:1. The member names any.
fn heard_there(thread: Option<&Thread>, channel: &Channel, to: &ChannelAddress, id: &str, what: &str) -> R<()> {
    match thread {
        Some(thread) if !thread.heard_from(&channel.name, to, id) => invalid(format!(
            "`{what}` names no message this thread heard from {} on {}: give an `[id: ...]` of theirs",
            to.address, channel.name
        )),
        _ => Ok(()),
    }
}

/// A thread threads a reply only onto a message of the conversation it
/// acts in: one it heard there (`Thread::heard`) or one it sent there that
/// went out (`Thread::sent`). Never another person's, another thread's,
/// or a group's from a 1:1. The member names any.
fn known_there(thread: Option<&Thread>, channel: &Channel, to: &ChannelAddress, id: &str, what: &str) -> R<()> {
    match thread {
        Some(thread) if !thread.heard_from(&channel.name, to, id) && !thread.sent_in(&channel.name, to, id) => invalid(format!(
            "`{what}` names no message this thread heard from {} on {}, nor one it sent there: give an `[id: ...]` from that conversation",
            to.address, channel.name
        )),
        _ => Ok(()),
    }
}

/// The longest emoji or tapback name a reaction may be.
const EMOJI_MOST: usize = 32;

/// A reaction to a message on a channel, recorded before the hub sends
/// it: checked as a send is ([`guarded`]), on a channel whose plugin sends
/// reactions in that conversation, to a message the thread heard from them
/// there, or by default the last one that came in from whoever it answers;
/// asked of the member last ([`outward`]). It counts toward no limit and
/// waits for no answer.
pub(crate) fn channel_react(ctx: &mut Ctx, a: &ChannelReact) -> R<Output> {
    let emoji = a.emoji.trim().to_owned();
    if emoji.is_empty() {
        return invalid("a reaction needs an emoji, or a tapback such as `love` or `like`");
    }
    if emoji.chars().count() > EMOJI_MOST || emoji.contains(char::is_control) {
        return invalid("a reaction is one emoji, or a tapback such as `love` or `like`");
    }
    let named_id = match a.message_id.as_deref().map(str::trim) {
        Some("") => return invalid("`message_id` names no message: give a message's id, or leave it out"),
        other => other.map(str::to_owned),
    };
    let Guarded { thread, channel, to, contact, plugin, named } = guarded(ctx, a.channel.as_deref(), a.to.as_deref())?;
    if !plugin.offers.does(to.kind == "group_id", "reaction") {
        return invalid(format!("{} does not send reactions here", channel.name));
    }
    let message_id = match named_id {
        Some(id) => {
            heard_there(thread.as_ref(), &channel, &to, &id, "message_id")?;
            id
        }
        // Left out: the last message from whoever the thread answers,
        // where it reacts to them.
        None => {
            let last = thread
                .as_ref()
                .and_then(|thread| thread.reply_on.as_ref())
                .filter(|on| on.channel == channel.name && (on.to.kind == "group_id") == (to.kind == "group_id") && same_handle(&on.to, &to))
                .and_then(|on| on.last_id.clone());
            match last {
                Some(id) => id,
                None => return invalid("no message to react to is known here: name it in `message_id` (`[id: ...]` on a message)"),
            }
        }
    };
    if let (Some(thread), Some(contact), true) = (&thread, &contact, named) {
        if let Some(waits) = outward(ctx, thread, &channel, contact, &Asked::React { emoji: &emoji, message: &message_id })? {
            return Ok(waits);
        }
    }
    let row = match &thread {
        Some(thread) => ctx::row_ref(thread),
        None => ctx::row_ref(&channel),
    };
    let row = super::in_app::row_for(ctx, &channel, row)?;
    let mut detail = json!({
        "channel": channel.name,
        "to": to,
        "contact": contact.as_ref().map(|contact| &contact.id),
        "message_id": message_id,
        "emoji": emoji,
    });
    // Whose it is, on the In-app chat: the member's own hand (no thread)
    // draws as his, never as the assistant's.
    if channel.is_in_app() {
        detail["by"] = json!(if thread.is_none() { "member" } else { "assistant" });
    }
    ctx.emit(EventKind::ChannelReacted, row, detail);
    super::in_app::touch(ctx, &channel.name)?;
    Ok(Output::ChannelReacted {
        channel: channel.name,
        to,
        contact: contact.map(|contact| contact.id),
        message_id,
        emoji,
    })
}

/// Where what became of a send is said: the thread that sent it, else the
/// channel; none when neither is there.
fn said_on(ctx: &Ctx, thread: Option<&ThreadId>, channel: &str) -> R<Option<RowRef>> {
    let thread = match thread {
        Some(thread) => ctx.get::<Thread>(thread.as_str())?,
        None => None,
    };
    Ok(match (thread, ctx.get::<Channel>(channel)?) {
        (Some(thread), _) => Some(ctx::row_ref(&thread)),
        (None, Some(channel)) => Some(ctx::row_ref(&channel)),
        (None, None) => None,
    })
}

/// A message recorded as sent did not go out in full: how many did, of
/// how many, the ones that did not and why. When none went out, what the
/// send noted of its recipient on the thread is undone, so it neither
/// waits for an answer nor counts against the limits.
pub(crate) fn send_failed(ctx: &mut Ctx, a: &ChannelSendFailed) -> R<Output> {
    let Some(row) = said_on(ctx, a.thread.as_ref(), &a.channel)? else {
        return Ok(Output::Skipped {
            reason: "neither the thread nor the channel is there".into(),
        });
    };
    // What of it did go out is the thread's to edit or take back, as a
    // whole send's is, each with what it said.
    note_sent_ids(ctx, a.thread.as_ref(), &a.channel, a.to.as_ref(), &a.ids, &a.previews)?;
    note_notice_ids(ctx, &a.channel, &a.send, &a.ids)?;
    if a.sent == 0 {
        if let Some(thread) = &a.thread {
            if let Some(mut thread) = ctx.get::<Thread>(thread.as_str())? {
                let before = thread.wrote_to.iter().position(|wrote| {
                    wrote.channel == a.channel && wrote.before.as_ref().is_some_and(|before| before.send == a.send)
                });
                if let Some(at) = before {
                    let wrote = &mut thread.wrote_to[at];
                    let was = wrote.before.take().unwrap_or(WroteBefore { send: a.send.clone(), at: None, awaiting: None, since_member: 0 });
                    match was.at {
                        None => {
                            thread.wrote_to.remove(at);
                        }
                        Some(last) => {
                            wrote.at = last;
                            wrote.awaiting = was.awaiting;
                            wrote.since_member = was.since_member;
                            wrote.recent.pop();
                        }
                    }
                    ctx.put(&mut thread)?;
                }
            }
        }
    }
    ctx.emit(
        EventKind::ChannelSendFailed,
        row,
        json!({ "channel": a.channel, "send": a.send, "sent": a.sent, "of": a.of, "unsent": a.unsent, "reason": a.reason, "uncertain": a.uncertain, "ids": a.ids }),
    );
    Ok(Output::Done)
}

/// A message recorded as sent went out, all of it: a line on the thread
/// that sent it, which a send told again (after a restart) is answered by.
pub(crate) fn delivered(ctx: &mut Ctx, a: &ChannelDelivered) -> R<Output> {
    let Some(row) = said_on(ctx, a.thread.as_ref(), &a.channel)? else {
        return Ok(Output::Skipped {
            reason: "neither the thread nor the channel is there".into(),
        });
    };
    // A legacy ask's prompt (an earlier hub asked asks on channels, under
    // `channel-ask:` keys), told again: only noted as delivered. Never
    // kept on the ask, and never the thread's to edit or take back.
    if parse_channel_prompt_key(&a.send).is_none() {
        // What went out, by the provider's ids: the only messages the
        // thread may edit or take back later, each where it went. Only the
        // hub says this, so a thread never names where its own message
        // went.
        note_sent_ids(ctx, a.thread.as_ref(), &a.channel, a.to.as_ref(), &a.ids, &a.previews)?;
    }
    note_notice_ids(ctx, &a.channel, &a.send, &a.ids)?;
    ctx.emit(
        EventKind::ChannelDelivered,
        row.clone(),
        json!({ "channel": a.channel, "send": a.send, "sent": a.sent, "ids": a.ids }),
    );
    super::in_app::delivered(ctx, row, a)?;
    Ok(Output::Done)
}

/// The provider's ids of a new-sender notice that went out (`send`, the
/// hub's own id for it), kept on its line ([`Channel::note_notice`]).
fn note_notice_ids(ctx: &mut Ctx, channel: &str, send: &str, ids: &[String]) -> R<()> {
    if !send.starts_with(SENDERS_NOTICE_SEND) || ids.is_empty() {
        return Ok(());
    }
    if let Some(mut line) = ctx.get::<Channel>(channel)? {
        for id in ids {
            line.note_notice(id);
        }
        ctx.put(&mut line)?;
    }
    Ok(())
}

/// The provider's ids of what a thread sent that went out, noted on it
/// with where they went (`Thread::sent`). Only the hub says this.
fn note_sent_ids(ctx: &mut Ctx, thread: Option<&ThreadId>, channel: &str, to: Option<&ChannelAddress>, ids: &[String], previews: &[String]) -> R<()> {
    let (Some(thread), Some(to)) = (thread, to) else { return Ok(()) };
    // Each id with the preview beside it, before any blank id is let go.
    let ids: Vec<(&str, Option<String>)> = ids.iter().enumerate().map(|(n, id)| (id.trim(), previews.get(n).and_then(|said| preview_of(said)))).filter(|(id, _)| !id.is_empty()).collect();
    if ids.is_empty() {
        return Ok(());
    }
    if let Some(mut thread) = ctx.get::<Thread>(thread.as_str())? {
        for (id, preview) in ids {
            thread.note_sent(channel, to, id, preview, Some(ctx.now));
        }
        ctx.put(&mut thread)?;
    }
    Ok(())
}

/// A message a thread sent that went out, as the caller names it: the
/// thread's own (`Thread::sent`), never one it names where to find; the
/// member's any thread's. Changing it writes on the line, so a thread is
/// held to what a send of it is ([`guarded_as`]): a contact's helper and a
/// turn a peer's question started write nowhere, and sealed work never on
/// the In-app chat. Its line still on, the thread's reach over it, and
/// nothing to someone blocked since. Where it went, from the record.
struct OwnSent {
    thread: Option<Thread>,
    channel: Channel,
    to: ChannelAddress,
    plugin: Plugin,
}

fn own_sent(ctx: &mut Ctx, message_id: &str, what: &str) -> R<OwnSent> {
    let id = message_id.trim();
    if id.is_empty() {
        return invalid("`message_id` names no message: give an id `channel.send` answered with");
    }
    let (thread, sent) = match ctx.actor.clone() {
        Actor::Thread { thread } => {
            let row: Thread = ctx.need(thread.as_str())?;
            if row.state == ThreadState::Archived {
                return conflict("the thread is archived");
            }
            no_workspace_routine(ctx, &row)?;
            super::assistant::contact_helper_writes_nowhere(&row)?;
            super::assistant::peer_turn_writes_nowhere(ctx.conn, &row)?;
            let Some(sent) = row.sent_message(id).cloned() else {
                return invalid(format!("`message_id` names no message this thread sent that it can {what}: give an id `channel.send` answered with"));
            };
            (Some(row), sent)
        }
        Actor::Member { .. } => {
            let found = ctx
                .list::<Thread>("1", &[])?
                .into_iter()
                .filter_map(|thread| thread.sent_message(id).cloned().map(|sent| (thread.created_rev, sent)))
                .max_by_key(|(at, _)| *at)
                .map(|(_, sent)| sent);
            let Some(sent) = found else {
                return invalid(format!("no thread sent a message {id} that it can {what}"));
            };
            (None, sent)
        }
        _ => return not_allowed("a message on a channel is changed by the thread that sent it, or the member"),
    };
    let Some(channel) = ctx.get::<Channel>(&sent.channel)? else {
        return conflict(format!("{} is no longer a channel", sent.channel));
    };
    if channel.line.paused {
        return conflict(format!("{} is disabled: nothing goes out on it until the member turns it back on", channel.name));
    }
    if let Some(thread) = &thread {
        super::in_app::sealed_wall(ctx, &channel, thread)?;
        let own = pill_proto::line_of(thread).as_deref() == Some(channel.name.as_str()) && !super::reach::reaching(ctx, thread)?.sealed();
        if !own {
            super::reach::used_by(ctx, &ReachTarget::Channel { channel: channel.name.clone() }, thread)?;
        }
    }
    let Some(plugin) = plugin_of(ctx, &channel)? else {
        return invalid(format!("{} has no installed plugin to send with", channel.name));
    };
    // Whatever kind a blocked one's address was kept as.
    let blocked = ctx.list::<Contact>("1", &[])?.into_iter().find(|contact| {
        contact.tier() == Tier::Blocked
            && contact.addresses.iter().any(|at| at.channel == channel.name && same_handle_text(&at.address, &sent.to.address))
    });
    if let Some(contact) = blocked {
        return not_allowed(format!("{} is blocked: nothing goes to them", contact.name_or_kind()));
    }
    Ok(OwnSent { thread, channel, to: sent.to, plugin })
}

/// The contact an address on a line is, if it is one: never the member
/// (his own address there, or the owner contact). By their address whatever
/// kind it was kept as, so an edit never slips past the outward checks.
fn contact_edited(ctx: &Ctx, channel: &Channel, to: &ChannelAddress) -> R<Option<Contact>> {
    if channel.member_address.as_ref().is_some_and(|member| same_handle(member, to)) {
        return Ok(None);
    }
    Ok(ctx.list::<Contact>("1", &[])?.into_iter().filter(|c| c.tier() != Tier::Owner).find(|c| {
        c.addresses.iter().any(|at| at.channel == channel.name && same_handle_text(&at.address, &to.address))
    }))
}

/// A message the thread sent, given new words and choices, recorded before
/// the hub sends the edit: only one it sent ([`own_sent`]), on a line
/// whose plugin edits in that conversation, its choices as a send's.
pub(crate) fn channel_edit(ctx: &mut Ctx, a: &ChannelEdit) -> R<Output> {
    let text = a.text.trim().to_owned();
    if text.is_empty() {
        return invalid("an edit needs the message's new words in `text`");
    }
    let OwnSent { thread, channel, to, plugin } = own_sent(ctx, &a.message_id, "edit")?;
    if !plugin.offers.does(to.kind == "group_id", "edit") {
        return invalid(format!("{} edits no messages here", channel.name));
    }
    let choices = choices_fit(&plugin, &channel, &to, &a.choices)?;
    let message_id = a.message_id.trim().to_owned();
    // New words to a contact pass what a send to them passes: the member's
    // rule for them there, and, from any thread but their own
    // conversation, the outward checks (the role, private rules, the
    // project's `outside` gate) on exactly these words and choices.
    if let (Some(thread), Some(contact)) = (&thread, contact_edited(ctx, &channel, &to)?) {
        if rule_for(ctx, &channel.name, &to, &contact.name)?.is_some_and(|rule| !rule.on) {
            return not_allowed(format!("the member switched {} off for {}: nothing is sent to them there", channel.name, contact.name_or_kind()));
        }
        let theirs = thread.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact.id);
        if !theirs {
            if let Some(waits) = outward(ctx, thread, &channel, &contact, &Asked::Edit { message: &message_id, text: &text, choices: &choices })? {
                return Ok(waits);
            }
        }
    }
    let row = match &thread {
        Some(thread) => ctx::row_ref(thread),
        None => ctx::row_ref(&channel),
    };
    let row = super::in_app::row_for(ctx, &channel, row)?;
    ctx.emit(EventKind::ChannelEdited, row, json!({ "channel": channel.name, "to": to, "message_id": message_id, "text": text, "choices": choices }));
    super::in_app::touch(ctx, &channel.name)?;
    Ok(Output::ChannelEdited { channel: channel.name, to, message_id, text, choices })
}

/// A message the thread sent, to be taken back, recorded before the hub
/// sends it: only one it sent ([`own_sent`]), on a line whose plugin
/// deletes in that conversation.
pub(crate) fn channel_unsend(ctx: &mut Ctx, a: &ChannelUnsend) -> R<Output> {
    let OwnSent { thread, channel, to, plugin } = own_sent(ctx, &a.message_id, "take back")?;
    if !plugin.offers.does(to.kind == "group_id", "delete") {
        return invalid(format!("{} takes back no messages here", channel.name));
    }
    let message_id = a.message_id.trim().to_owned();
    let row = match &thread {
        Some(thread) => ctx::row_ref(thread),
        None => ctx::row_ref(&channel),
    };
    let row = super::in_app::row_for(ctx, &channel, row)?;
    ctx.emit(EventKind::ChannelUnsent, row, json!({ "channel": channel.name, "to": to, "message_id": message_id }));
    super::in_app::touch(ctx, &channel.name)?;
    Ok(Output::ChannelUnsent { channel: channel.name, to, message_id })
}

/// Pairing a channel (`channel.pair_start`, `channel.pair_finish`), the
/// member's: checked here, a channel that is on with a plugin; the hub
/// asks its plugin and, once paired, keeps what it found with
/// `channel.update`. Nothing is written here.
pub(crate) fn channel_pair(ctx: &mut Ctx, a: &OnChannel) -> R<Output> {
    let channel: Channel = ctx.need(&a.channel)?;
    if channel.line.paused {
        return conflict(format!("{} is disabled: turn it back on to pair it", channel.name));
    }
    if plugin_of(ctx, &channel)?.is_none() {
        return invalid(format!("{} has no installed plugin to pair", channel.name));
    }
    Ok(Output::Done)
}

/// Stopping a channel's pairing (`channel.pair_cancel`), the member's: a
/// channel that is there, and nothing more. One turned off, or whose
/// plugin went, has nothing to cancel, and saying so is no error: the
/// hub ends whatever wait it has. Nothing is written here.
pub(crate) fn channel_pair_cancel(ctx: &mut Ctx, a: &OnChannel) -> R<Output> {
    let _: Channel = ctx.need(&a.channel)?;
    Ok(Output::Done)
}

// ---------------------------------------------------------------- migration

/// Part 13's personal channel, moved into a channel row flagged
/// `assistant`, once. His thread is kept as the assistant thread. Its
/// provider becomes the plugin that carries it now; the one secret it
/// named held both of Sendblue's keys, so the channel names none and
/// waits for its `api_key_id` and `api_secret` secrets.
pub(crate) fn move_personal_channel(ctx: &mut Ctx) -> R<()> {
    let mut workspace: Workspace = match ctx.get(WORKSPACE_KEY)? {
        Some(workspace) => workspace,
        None => return Ok(()),
    };
    let Some(old) = workspace.personal_channel.take() else {
        return Ok(());
    };
    let kept = ctx
        .get::<Thread>(old.thread.as_str())?
        .filter(|thread| thread.state != ThreadState::Archived)
        .map(|thread| thread.id);
    if workspace.assistant_thread.is_none() {
        workspace.assistant_thread = kept.clone();
    }
    ctx.put(&mut workspace)?;
    // His thread, settled or not taken as the assistant thread, is still
    // one he had.
    if workspace.assistant_thread.as_ref() != Some(&old.thread) {
        former_owners_thread(ctx, &old.thread)?;
    }
    if old.state == ChannelState::Off {
        return Ok(());
    }
    let base = if old.provider == ChatProvider::Sendblue {
        "iMessage".to_owned()
    } else {
        old.provider.title().to_owned()
    };
    let mut name = base.clone();
    let mut n = 1;
    while ctx.exists(RowKind::Channel, &name)? {
        n += 1;
        name = format!("{base} {n}");
    }
    let plugin = old.provider.plugin().to_owned();
    let mut row = Channel {
        name,
        kind: plugin.clone(),
        settings: ChannelSettings::default(),
        plugin: Some(plugin.clone()),
        secrets: Vec::new(),
        place: None,
        assistant: true,
        member: Some(old.member.clone()),
        own_address: None,
        member_address: Some(old.address.trim())
            .filter(|address| !address.is_empty())
            .map(|address| ChannelAddress {
                kind: "phone".into(),
                address: address.to_owned(),
            }),
        style: None,
        reach: Reach::everywhere(),
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
        line: Default::default(),
        traffic: Default::default(),
        setting_up: false,
        notices: Vec::new(),
    };
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::ChannelAdded,
        ctx::row_ref(&row),
        json!({
            "kind": plugin,
            "plugin": plugin,
            "assistant": true,
            "thread": kept,
            "from": "personal_channel",
            "key_ref": old.key_ref,
        }),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A refusal names a plugin by its name, trimmed; one with no name is
    /// "this plugin", never an empty word.
    #[test]
    fn a_plugin_is_named_by_its_name_or_this_plugin_never_empty() {
        assert_eq!(plugin_named("iMessage (Linq)"), "iMessage (Linq)");
        assert_eq!(plugin_named("  Speaker "), "Speaker");
        assert_eq!(plugin_named(""), "this plugin");
        assert_eq!(plugin_named("  \t"), "this plugin");
    }

    /// An assistant line; `owner_in` is when the owner himself last wrote
    /// on it (`last_owner_in`).
    fn line(name: &str, created_rev: u64, paused: bool, owner_in: Option<i64>) -> Channel {
        serde_json::from_value(json!({
            "name": name, "kind": "test", "assistant": true, "rev": created_rev, "created_rev": created_rev,
            "line": { "paused": paused }, "traffic": { "last_owner_in": owner_in },
        }))
        .unwrap()
    }

    fn picked(pool: Vec<Channel>, chosen: Option<&str>) -> Option<String> {
        pick_owner_line(pool, chosen, None).map(|line| line.name)
    }

    /// The owner's default line is never the one first by name (`T` before
    /// `i` in byte order): his chosen unpaused line, else the unpaused one
    /// he himself last wrote on (`last_owner_in`), else the earliest added;
    /// only when every line is paused, his chosen one or the earliest.
    #[test]
    fn the_owners_default_line_is_by_choice_then_last_owner_in_then_first_added_never_by_name() {
        let imessage = || line("iMessage", 10, false, None);
        let telegram = || line("Telegram", 20, false, None);
        // Earliest added wins over name order, whichever order they are read in.
        assert_eq!(picked(vec![telegram(), imessage()], None).as_deref(), Some("iMessage"));
        assert_eq!(picked(vec![imessage(), telegram()], None).as_deref(), Some("iMessage"));
        // The one he last wrote on wins over the earliest added.
        let wrote_on_telegram = vec![line("iMessage", 10, false, Some(100)), line("Telegram", 20, false, Some(200))];
        assert_eq!(picked(wrote_on_telegram.clone(), None).as_deref(), Some("Telegram"));
        let wrote_on_imessage = vec![line("Telegram", 20, false, Some(100)), line("iMessage", 10, false, Some(200))];
        assert_eq!(picked(wrote_on_imessage, None).as_deref(), Some("iMessage"));
        // A line he wrote on beats one he never did, however early it was added.
        assert_eq!(picked(vec![imessage(), line("Telegram", 20, false, Some(5))], None).as_deref(), Some("Telegram"));
        // Same moment: the earliest added.
        assert_eq!(picked(vec![line("Telegram", 20, false, Some(100)), line("iMessage", 10, false, Some(100))], None).as_deref(), Some("iMessage"));
        // His chosen line wins over both, while it is not paused.
        assert_eq!(picked(wrote_on_telegram, Some("iMessage")).as_deref(), Some("iMessage"));
        assert_eq!(picked(vec![imessage(), telegram()], Some("Telegram")).as_deref(), Some("Telegram"));
        // Chosen but paused: the next unpaused line.
        assert_eq!(picked(vec![line("iMessage", 10, true, Some(300)), telegram()], Some("iMessage")).as_deref(), Some("Telegram"));
        // A paused line he last wrote on is passed over.
        assert_eq!(picked(vec![line("Telegram", 20, true, Some(300)), line("iMessage", 30, false, None)], None).as_deref(), Some("iMessage"));
        // Every line paused: his chosen one, else the earliest added.
        let all_paused = || vec![line("Telegram", 20, true, Some(300)), line("iMessage", 10, true, None)];
        assert_eq!(picked(all_paused(), Some("Telegram")).as_deref(), Some("Telegram"));
        assert_eq!(picked(all_paused(), None).as_deref(), Some("iMessage"));
        // A chosen line not among his: as none chosen.
        assert_eq!(picked(vec![telegram(), imessage()], Some("Gone")).as_deref(), Some("iMessage"));
        assert_eq!(picked(Vec::new(), Some("iMessage")), None);
    }

    /// `#15991` Review 1 P1-1: only the owner's own messages count. Anyone
    /// else's (`last_in`: a contact, a group, a stranger) never moves his
    /// line; before he has written on any since `last_owner_in` was kept,
    /// the line his assistant thread replies on is his.
    #[test]
    fn only_the_owners_own_messages_move_his_default_line() {
        let mut someone_on_telegram = line("Telegram", 20, false, None);
        someone_on_telegram.traffic.last_in = Some(500);
        let mut him_on_imessage = line("iMessage", 10, false, Some(100));
        him_on_imessage.traffic.last_in = Some(100);
        assert_eq!(picked(vec![someone_on_telegram.clone(), him_on_imessage], None).as_deref(), Some("iMessage"), "anyone's message is not his");
        // No line he wrote on yet: the line his assistant thread replies on.
        let fresh = || vec![someone_on_telegram.clone(), line("iMessage", 10, false, None)];
        assert_eq!(pick_owner_line(fresh(), None, Some("Telegram")).map(|l| l.name).as_deref(), Some("Telegram"));
        assert_eq!(pick_owner_line(fresh(), None, None).map(|l| l.name).as_deref(), Some("iMessage"), "else the earliest added");
        // A reply line not among his usable lines is passed over.
        assert_eq!(pick_owner_line(fresh(), None, Some("Gone")).map(|l| l.name).as_deref(), Some("iMessage"));
        // His chosen line, and a line he wrote on, come before it.
        assert_eq!(pick_owner_line(fresh(), Some("iMessage"), Some("Telegram")).map(|l| l.name).as_deref(), Some("iMessage"));
        let wrote = vec![someone_on_telegram.clone(), line("iMessage", 10, false, Some(5))];
        assert_eq!(pick_owner_line(wrote, None, Some("Telegram")).map(|l| l.name).as_deref(), Some("iMessage"));
    }

    #[test]
    fn a_sends_files_are_read_back_by_name_alone() {
        let files = ["att_01ARZ3NDEKTSV4RRFFQ69G5FA1", "/Users/me/work/brief.png", "C:\\work\\deck.pdf", " notes.txt ", "", "/tmp/dir/", "att_notes.txt", "./att_01ARZ3NDEKTSV4RRFFQ69G5FA1.png"];
        let labels = attachment_labels(&files.map(str::to_owned));
        assert_eq!(labels, ["Attachment", "brief.png", "deck.pdf", "notes.txt", "Attachment", "att_notes.txt", "att_01ARZ3NDEKTSV4RRFFQ69G5FA1.png"]);
        assert!(labels.iter().all(|label| !label.contains('/') && !label.contains('\\')), "no path is kept");
    }

    /// Attachments going outside are named by their whole paths: two files
    /// of one name in different folders are never one.
    #[test]
    fn attachments_going_outside_are_named_by_their_whole_paths() {
        let said = outside_extra(&["Yes".into(), "No".into()], &["~/private/report.pdf".into(), " ~/public/report.pdf ".into()]);
        assert_eq!(said, "Choices: Yes, No. Attachments: ~/private/report.pdf, ~/public/report.pdf");
    }

    fn line_message(id: &str, text: &str, from: &str, group: Option<&str>) -> QueuedMessage {
        QueuedMessage {
            id: id.into(),
            text: text.into(),
            by: Actor::Outside { name: "Ana".into() },
            at: 1,
            via: Some("Chat".into()),
            via_id: Some(format!("p-{id}")),
            via_from: Some(ChannelAddress { kind: "user_id".into(), address: from.into() }),
            via_event: InboundEvent::Message,
            via_group: group.map(str::to_owned),
            attachments: Vec::new(),
            mentions: Vec::new(),
            via_reply_to: None,
            via_reply_to_text: None,
            via_parts: Vec::new(),
            from_routine: None,
            via_unproven: false,
            via_from_name: None,
            job_ended: Vec::new(),
            execution_target: None,
            directed_by: None,
            local_key: false,
            attached: None,
            opened_file: false,
            coalesced_ids: Vec::new(),
            coalesced_from: Vec::new(),
            sender_hold: None,
            in_transcript: false,
        }
    }

    fn file(n: u32) -> pill_proto::assistant::AttachmentMeta {
        serde_json::from_value(json!({ "id": format!("att_{n:026}"), "sha256": "00", "size": 1, "mime": "image/png", "name": format!("f-{n}.png"), "class": "image", "path": "/x" })).unwrap()
    }

    /// Only messages a line brought, from the same sender on the same line
    /// and in the same conversation, are one sender's: as the hub folds them.
    #[test]
    fn messages_share_provenance_only_from_one_sender_on_one_line_and_conversation() {
        let a = line_message("a", "hi", "ana", None);
        assert!(same_provenance(&a, &line_message("b", "there", "ana", None)));
        assert!(same_provenance(&a, &line_message("b", "there", " ana ", None)), "an address as the line wrote it");
        assert!(!same_provenance(&a, &line_message("b", "x", "noor", None)), "another sender");
        assert!(!same_provenance(&a, &line_message("b", "x", "ana", Some("g-1"))), "another conversation");
        let mut other_line = line_message("b", "x", "ana", None);
        other_line.via = Some("Telegram".into());
        assert!(!same_provenance(&a, &other_line), "another line");
        let mut other_by = line_message("b", "x", "ana", None);
        other_by.by = Actor::Outside { name: "Noor".into() };
        assert!(!same_provenance(&a, &other_by), "another actor");
        let mut plain = line_message("a", "x", "ana", None);
        plain.via = None;
        let mut plain_too = plain.clone();
        plain_too.id = "b".into();
        assert!(!same_provenance(&plain, &plain_too), "no line brought them");
    }

    /// Joined after: words in order, files and tags added, the newest
    /// provider id, the latest time, and a message among them makes them a
    /// message. Joined before: the earlier first, the later's id kept.
    #[test]
    fn messages_join_in_the_order_they_came() {
        let mut into = line_message("a", "first", "ana", None);
        into.attachments = vec![file(1)];
        let mut later = line_message("b", "second", "ana", None);
        later.attachments = vec![file(2)];
        later.at = 5;
        coalesce_after(&mut into, later);
        assert_eq!((into.id.as_str(), into.text.as_str(), into.via_id.as_deref(), into.at), ("a", "first\n\nsecond", Some("p-b"), 5));
        assert_eq!(into.attachments.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["f-1.png", "f-2.png"]);
        // Words only one has; a later message with no provider id leaves
        // none: an older id never stands for a newer message.
        let mut photo = line_message("c", "", "ana", None);
        photo.via_id = None;
        coalesce_after(&mut into, photo);
        assert_eq!((into.text.as_str(), into.via_id.as_deref()), ("first\n\nsecond", None));
        // A reaction with no id of its own leaves the message's.
        let mut said = line_message("s", "said", "ana", None);
        let mut liked = line_message("l", "👍", "ana", None);
        liked.via_event = InboundEvent::Reaction;
        liked.via_id = None;
        coalesce_after(&mut said, liked);
        assert_eq!(said.via_id.as_deref(), Some("p-s"));
        // A reaction then a message: they are a message.
        let mut liked = line_message("r", "👍", "ana", None);
        liked.via_event = InboundEvent::Reaction;
        coalesce_after(&mut liked, line_message("m", "and also", "ana", None));
        assert_eq!(liked.via_event, InboundEvent::Message);
        // A message then a reaction: still a message.
        let mut said = line_message("m", "ok", "ana", None);
        let mut reacted = line_message("r", "👍", "ana", None);
        reacted.via_event = InboundEvent::Reaction;
        coalesce_after(&mut said, reacted);
        assert_eq!(said.via_event, InboundEvent::Message);

        let mut next = line_message("n", "later", "ana", None);
        next.attachments = vec![file(2)];
        next.via_id = None;
        let mut earlier = line_message("e", "earlier", "ana", None);
        earlier.attachments = vec![file(1)];
        earlier.via_event = InboundEvent::Message;
        next.via_event = InboundEvent::Reaction;
        coalesce_before(&mut next, earlier);
        assert_eq!((next.id.as_str(), next.text.as_str(), next.via_id.as_deref(), next.via_event), ("n", "earlier\n\nlater", Some("p-e"), InboundEvent::Message));
        assert_eq!(next.attachments.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["f-1.png", "f-2.png"]);
        // A later message keeps its own id, even none: the earlier one's
        // never stands for it.
        let mut newer = line_message("n", "newer", "ana", None);
        newer.via_id = None;
        coalesce_before(&mut newer, line_message("o", "older", "ana", None));
        assert_eq!((newer.text.as_str(), newer.via_id.as_deref()), ("older\n\nnewer", None));
    }

    /// Joined messages keep each apart, oldest first, with its own id and
    /// what it answers, whichever way they join; the words stay as written,
    /// the newest id still stands for them, and only the newest
    /// `VIA_PARTS_MOST` parts are kept, each a preview of its words.
    #[test]
    fn joined_messages_keep_each_ones_id_and_what_it_answers() {
        let ids = |m: &QueuedMessage| m.via_parts.iter().map(|p| (p.id.clone().unwrap_or_default(), p.reply_to.clone(), p.reply_to_text.clone())).collect::<Vec<_>>();
        let mut first = line_message("a", "yes on the first", "ana", None);
        first.via_reply_to = Some("bot-1".into());
        first.via_reply_to_text = Some("Want 2pm?".into());
        let mut second = line_message("b", "make it 3pm", "ana", None);
        second.via_reply_to = Some("bot-2".into());
        coalesce_after(&mut first, second);
        coalesce_after(&mut first, line_message("c", "and the link", "ana", None));
        assert_eq!(first.text, "yes on the first\n\nmake it 3pm\n\nand the link");
        assert_eq!(first.via_id.as_deref(), Some("p-c"));
        assert_eq!((first.via_reply_to.as_ref(), first.via_reply_to_text.as_ref()), (None, None));
        assert_eq!(
            ids(&first),
            [("p-a".to_owned(), Some("bot-1".to_owned()), Some("Want 2pm?".to_owned())), ("p-b".to_owned(), Some("bot-2".to_owned()), None), ("p-c".to_owned(), None, None)]
        );
        // Joined before: the earlier ones go first, a burst onto a burst.
        let mut later = line_message("d", "d", "ana", None);
        coalesce_after(&mut later, line_message("e", "e", "ana", None));
        coalesce_before(&mut later, first);
        assert_eq!(ids(&later).iter().map(|(id, ..)| id.as_str()).collect::<Vec<_>>(), ["p-a", "p-b", "p-c", "p-d", "p-e"]);
        assert_eq!(later.via_parts[0].reply_to.as_deref(), Some("bot-1"));
        assert_eq!(later.text, "yes on the first\n\nmake it 3pm\n\nand the link\n\nd\n\ne");
        // Bounded.
        let mut many = line_message("m0", "m0", "ana", None);
        for n in 1..70 {
            coalesce_after(&mut many, line_message(&format!("m{n}"), &format!("m{n}"), "ana", None));
        }
        assert_eq!(many.via_parts.len(), VIA_PARTS_MOST);
        assert_eq!((many.via_parts[0].id.as_deref(), many.via_parts.last().and_then(|p| p.id.as_deref())), (Some("p-m6"), Some("p-m69")), "the newest kept");
        assert_eq!(many.via_id.as_deref(), Some("p-m69"), "the newest id still stands for them");
        assert_eq!(many.text.split("\n\n").count(), 70, "the words stay whole");
        // A part keeps a preview of its words, never them whole.
        let mut long = line_message("l", &"word ".repeat(5_000), "ana", None);
        coalesce_after(&mut long, line_message("s", "short", "ana", None));
        assert!(long.via_parts[0].text.chars().count() <= pill_proto::PREVIEW_CHARS && long.via_parts[0].text.ends_with('…'));
        assert_eq!(long.via_parts[1].text, "short");
        assert!(long.text.len() > 25_000, "the words themselves whole");
    }

    fn received(parts: &[(&str, Option<&str>)], stored: usize) -> ChannelReceived {
        let parts: Vec<serde_json::Value> = parts.iter().map(|(kind, name)| json!({ "kind": kind, "media_ref": format!("m-{kind}"), "name": name })).collect();
        let attachments: Vec<serde_json::Value> = (0..stored)
            .map(|n| json!({ "id": format!("att_{n:026}"), "sha256": "00", "size": 1, "mime": "image/png", "name": format!("stored-{n}.png"), "class": "image", "path": "/x" }))
            .collect();
        serde_json::from_value(json!({ "channel": "iMessage", "from": { "kind": "phone", "address": "+15550000001" }, "at": 1, "parts": parts, "attachments": attachments })).unwrap()
    }

    /// Two of three files stored and one not: the one not stored is named,
    /// whatever was stored beside it; nothing left unstored, nothing said.
    #[test]
    fn files_not_opened_are_counted_from_what_is_left_whatever_was_stored() {
        // The hub stored a photo and a video and could not store the file:
        // only the file is left in `parts`.
        let some = received(&[("file", Some("contract.pdf"))], 2);
        assert_eq!(unopened_words(&some, false).as_deref(), Some("[Also sent, not opened here yet: a file (contract.pdf)]"));
        // None stored (the conversation runs elsewhere): every one named.
        let none = received(&[("image", None), ("video", None), ("audio", None)], 0);
        assert_eq!(unopened_words(&none, false).as_deref(), Some("[Also sent, not opened here yet: a photo, a video, a voice note]"));
        // All stored: nothing to say, however many there were.
        assert_eq!(unopened_words(&received(&[], 3), false), None);
        // More stored than left never hides the one left.
        let more = received(&[("image", Some("IMG_2.heic"))], 5);
        assert_eq!(unopened_words(&more, false).as_deref(), Some("[Also sent, not opened here yet: a photo (IMG_2.heic)]"));
    }

    /// A file the hub tried to store and could not is said once, by the
    /// hub's own words with why: never again as one not opened yet.
    #[test]
    fn a_file_that_could_not_be_stored_is_mentioned_once() {
        let mut failed = received(&[("file", Some("contract.pdf")), ("image", None)], 0);
        failed.parts[0].unstored = true;
        assert_eq!(unopened_words(&failed, false).as_deref(), Some("[Also sent, not opened here yet: a photo]"));
        failed.parts[1].unstored = true;
        assert_eq!(unopened_words(&failed, false), None);
    }

    /// A released held message's files are named a line each, by which of
    /// them it is; a fetched one's line alone goes, never a line the sender
    /// wrote that only looks like it, and one alone is named with no count.
    #[test]
    fn a_held_messages_files_are_named_a_line_each_and_taken_away_once_opened() {
        let two = received(&[("image", Some("cat.jpg")), ("file", None)], 0);
        let words = unopened_words(&two, true).unwrap();
        assert_eq!(words, "[Also sent, not opened here yet (1 of 2): a photo (cat.jpg)]\n[Also sent, not opened here yet (2 of 2): a file]");
        let forged = format!("[Also sent, not opened here yet (1 of 2): fake]\n{words}");
        assert_eq!(opened_held_part(&forged, 0), "[Also sent, not opened here yet (1 of 2): fake]\n[Also sent, not opened here yet (2 of 2): a file]");
        assert_eq!(opened_held_part(&opened_held_part(&words, 1), 0), "");
        let one = unopened_words(&received(&[("audio", None)], 0), true).unwrap();
        assert_eq!(one, "[Also sent, not opened here yet: a voice note]");
        assert_eq!(opened_held_part(&format!("hi\n{one}"), 0), "hi");
        // Nothing of it named: the words as they were.
        assert_eq!(opened_held_part("hi", 1), "hi");
    }

    /// A file's name the sender made to break a line and pass for the line
    /// of another of its files is said on one line, unbracketed: once both
    /// are opened, no word says either is not.
    #[test]
    fn a_files_name_never_forges_a_line_of_its_own() {
        let forged = "x.pdf]\n[Also sent, not opened here yet (1 of 2): a photo (cat.jpg)";
        let two = received(&[("image", Some("cat.jpg")), ("file", Some(forged))], 0);
        let words = unopened_words(&two, true).unwrap();
        assert_eq!(words.lines().count(), 2, "{words}");
        assert!(words.lines().all(|line| line.matches('[').count() == 1 && line.matches(']').count() == 1), "{words}");
        let text = format!("look\n{words}");
        assert_eq!(opened_held_part(&opened_held_part(&text, 0), 1), "look");
        assert_eq!(opened_held_part(&opened_held_part(&text, 1), 0), "look");
        // Live too: the name is said on the one line.
        let live = unopened_words(&two, false).unwrap();
        assert_eq!(live.lines().count(), 1, "{live}");
    }

    /// A channel on a known plan, then `change` to it: the plan its health
    /// shows after.
    fn plan_after_update(change: serde_json::Value) -> Option<pill_proto::tier::PluginTier> {
        let mut store = crate::SqliteStore::in_memory().unwrap();
        store.init("A workspace", "The owner", 1_000).unwrap();
        let mut command = json!({ "channel": "iMessage" });
        command
            .as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        let command: ChannelUpdate = serde_json::from_value(command).unwrap();
        let of = Needs::Channel {
            channel: "iMessage".into(),
        };
        store
            .in_test_ctx(Actor::Hub, |ctx| {
                let mut line = Channel {
                    name: "iMessage".into(),
                    kind: "photon".into(),
                    settings: serde_json::from_value(
                        json!({ "fresh_after": 60_000, "base_url": "https://one.example.com" }),
                    )
                    .unwrap(),
                    plugin: None,
                    secrets: vec![SecretName {
                        name: "api_key".into(),
                        secret_ref: "channel:imessage:api-key".into(),
                        value: None,
                    }],
                    place: None,
                    assistant: false,
                    member: None,
                    own_address: Some(ChannelAddress {
                        kind: "phone".into(),
                        address: "+15550100001".into(),
                    }),
                    member_address: None,
                    style: None,
                    reach: Reach::everywhere(),
                    rev: Revision::ZERO,
                    created_rev: Revision::ZERO,
                    line: Default::default(),
                    traffic: Default::default(),
                    setting_up: false,
                    notices: Vec::new(),
                };
                ctx.put(&mut line)?;
                let mut health = Health {
                    of: of.clone(),
                    state: HealthState::Good,
                    reason: String::new(),
                    since: 1,
                    good_in_a_row: 0,
                    checked_at: 1,
                    next_check_at: None,
                    changes: Vec::new(),
                    tier: Some(pill_proto::tier::PluginTier {
                        id: "free".into(),
                        label: "Free — up to 25 shared assignments".into(),
                        source: "api".into(),
                        ..Default::default()
                    }),
                    error_kind: None,
                    rev: Revision::ZERO,
                    created_rev: Revision::ZERO,
                };
                ctx.put(&mut health)?;
                channel_update(ctx, &command)?;
                Ok(super::super::wait::health(ctx, &of)?.and_then(|health| health.tier))
            })
            .unwrap()
    }

    /// Another account's sign-ins, adapter settings or own line take the old
    /// plan off the channel's health; a change that leaves the account as it was
    /// keeps it.
    #[test]
    fn a_channel_given_another_account_forgets_the_plan_it_showed() {
        // The same adapter settings with a new rest time: kept.
        let kept = plan_after_update(
            json!({ "settings": { "fresh_after": 120_000, "base_url": "https://one.example.com" } }),
        );
        assert_eq!(kept.map(|tier| tier.id).as_deref(), Some("free"));
        // Other adapter settings: gone.
        assert_eq!(
            plan_after_update(
                json!({ "settings": { "fresh_after": 60_000, "base_url": "https://two.example.com" } })
            ),
            None
        );
        // The same own line, as written with spaces: kept. Another: gone.
        let kept = plan_after_update(
            json!({ "own_address": { "kind": "phone", "address": " +15550100001 " } }),
        );
        assert_eq!(kept.map(|tier| tier.id).as_deref(), Some("free"));
        assert_eq!(
            plan_after_update(
                json!({ "own_address": { "kind": "phone", "address": "+15550100002" } })
            ),
            None
        );
        // Sign-ins given again, under the very names they had: gone.
        assert_eq!(
            plan_after_update(
                json!({ "secrets": [{ "name": "api_key", "secret_ref": "channel:imessage:api-key" }] })
            ),
            None
        );
    }
}
