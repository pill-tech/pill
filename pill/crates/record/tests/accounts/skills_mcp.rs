//! The skills and MCP servers the hub keeps for the workspace (`skill.*`,
//! `mcp_server.*`): what the record keeps of them, what it refuses, and
//! that no file's bytes nor secret's value ever reaches it.
//!
//! Run with `cargo test -p pill-record --test accounts skills_mcp::`.

use crate::common;

use std::collections::BTreeMap;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

fn entry(path: &str, body: &str) -> SkillFileEntry {
    SkillFileEntry { path: path.into(), sha256: sha256_hex(body.as_bytes()), size: body.len() as u64, executable: false }
}

fn skill_md() -> SkillFileEntry {
    entry("SKILL.md", "---\ndescription: Writes tidy notes.\n---\n# Notes")
}

fn create(slug: &str, kept: Vec<SkillFileEntry>) -> SkillCreate {
    SkillCreate { id: None, slug: slug.into(), name: format!("Skill {slug}"), description: None, on: None, access: None, files: Vec::new(), kept }
}

fn node(w: &mut World, name: &str, n: u8) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", format!("{n:02x}").repeat(32)) })))
}

fn skill(w: &World, id: &SkillId) -> SkillRow {
    w.store.find::<SkillRow>(id.as_str()).unwrap().unwrap()
}

fn server(w: &World, id: &McpServerId) -> McpServerRow {
    w.store.find::<McpServerRow>(id.as_str()).unwrap().unwrap()
}

fn invalid(rejected: Rejected, words: &str) {
    assert!(matches!(&rejected, Rejected::Invalid { .. }), "{rejected:?}");
    assert!(rejected.to_string().contains(words), "`{words}` not in: {rejected}");
}

fn stdio(command: &str) -> McpTransport {
    McpTransport::Stdio { command: command.into(), args: vec!["--stdio".into()], cwd: None, env: BTreeMap::new() }
}

fn add(name: &str, host: &NodeId) -> McpServerAdd {
    McpServerAdd { id: None, name: name.into(), host_node: host.clone(), transport: stdio("tool-mcp"), secrets: Vec::new(), on: None, access: None }
}

#[test]
fn a_skill_is_kept_by_its_files_hashes_and_changes_version_by_version() {
    let mut w = World::new();
    let applied = w.ok(w.member(), Command::SkillCreate(create("notes", vec![skill_md(), entry("scripts/tidy.sh", "echo tidy")])));
    assert_eq!(events_of(&applied.events, EventKind::SkillCreated).len(), 1);
    let id: SkillId = made(&applied);
    let row = skill(&w, &id);
    assert_eq!((row.slug.as_str(), row.version, row.on, row.total_bytes), ("notes", 1, true, skill_md().size + 9));
    assert_eq!(row.access, AccessPolicy::open(), "a new skill is everyone's, everywhere");
    assert_eq!(row.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["SKILL.md", "scripts/tidy.sh"]);
    assert_eq!(row.bundle_hash, skill_bundle_hash(&row.files));

    // Its files change in one step: one added, one taken out.
    w.ok(w.member(), Command::SkillPutFiles(SkillPutFiles { id: id.clone(), description: None, upserts: Vec::new(), deletes: vec!["scripts/tidy.sh".into()], replace_all: false, kept: vec![entry("references/style.md", "be brief")] }));
    let row = skill(&w, &id);
    assert_eq!(row.version, 2);
    assert_eq!(row.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["SKILL.md", "references/style.md"]);
    assert_eq!(row.bundle_hash, skill_bundle_hash(&row.files));
    // The same files again: nothing to do.
    let again = w.ok(w.member(), Command::SkillPutFiles(SkillPutFiles { id: id.clone(), description: None, upserts: Vec::new(), deletes: Vec::new(), replace_all: false, kept: vec![entry("references/style.md", "be brief")] }));
    assert!(matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);
    // `SKILL.md` never goes, nor a path not there, nor one both sent and deleted.
    invalid(w.refused(w.member(), Command::SkillPutFiles(SkillPutFiles { id: id.clone(), description: None, upserts: Vec::new(), deletes: vec!["SKILL.md".into()], replace_all: false, kept: Vec::new() })), "SKILL.md");
    invalid(w.refused(w.member(), Command::SkillPutFiles(SkillPutFiles { id: id.clone(), description: None, upserts: Vec::new(), deletes: vec!["nope.md".into()], replace_all: false, kept: Vec::new() })), "not in the skill");
    invalid(w.refused(w.member(), Command::SkillPutFiles(SkillPutFiles { id: id.clone(), description: None, upserts: Vec::new(), deletes: vec!["references/style.md".into()], replace_all: false, kept: vec![entry("references/style.md", "x")] })), "both");
    // `replace_all` makes the files sent the whole skill.
    w.ok(w.member(), Command::SkillPutFiles(SkillPutFiles { id: id.clone(), description: None, upserts: Vec::new(), deletes: Vec::new(), replace_all: true, kept: vec![skill_md()] }));
    assert_eq!(skill(&w, &id).files, vec![skill_md()]);
    assert_eq!(skill(&w, &id).version, 3);

    // Its name, switch and access.
    w.ok(w.member(), Command::SkillUpdate(SkillUpdate { id: id.clone(), slug: Some("tidy-notes".into()), name: Some("Tidy notes".into()), description: Some("Notes, tidied.".into()), on: Some(false), access: None }));
    let row = skill(&w, &id);
    assert_eq!((row.slug.as_str(), row.name.as_str(), row.description.as_str(), row.on, row.version), ("tidy-notes", "Tidy notes", "Notes, tidied.", false, 4));
    let same = w.ok(w.member(), Command::SkillUpdate(SkillUpdate { id: id.clone(), slug: Some("tidy-notes".into()), name: None, description: None, on: Some(false), access: None }));
    assert!(matches!(same.output, Output::Skipped { .. }));

    let deleted = w.ok(w.member(), Command::SkillDelete(SkillDelete { id: id.clone() }));
    assert_eq!(events_of(&deleted.events, EventKind::SkillDeleted).len(), 1);
    assert!(w.store.find::<SkillRow>(id.as_str()).unwrap().is_none());
    // Its slug is free again.
    w.ok(w.member(), Command::SkillCreate(create("tidy-notes", vec![skill_md()])));
}

#[test]
fn a_skills_description_follows_the_skill_md_its_files_change_with() {
    let mut w = World::new();
    let id: SkillId = made(&w.ok(w.member(), Command::SkillCreate(create("notes", vec![skill_md()]))));
    let put = |kept: Vec<SkillFileEntry>, description: Option<&str>| {
        Command::SkillPutFiles(SkillPutFiles { id: id.clone(), upserts: Vec::new(), deletes: Vec::new(), replace_all: false, kept, description: description.map(str::to_owned) })
    };
    let md = entry("SKILL.md", "---\ndescription: Notes, tidier.\n---\n# Notes");
    // A `SKILL.md` sent that says a description: the skill's anew.
    let applied = w.ok(w.member(), put(vec![md.clone()], Some("  Notes, tidier. ")));
    let row = skill(&w, &id);
    assert_eq!((row.description.as_str(), row.version), ("Notes, tidier.", 2));
    assert_eq!(events_of(&applied.events, EventKind::SkillFilesPut)[0].detail["changed"], serde_json::json!(["files", "description"]));
    // The same files with another description: still a change, saying so.
    let applied = w.ok(w.member(), put(vec![md.clone()], Some("Notes, tidiest.")));
    let row = skill(&w, &id);
    assert_eq!((row.description.as_str(), row.version), ("Notes, tidiest.", 3));
    assert_eq!(events_of(&applied.events, EventKind::SkillFilesPut)[0].detail["changed"], serde_json::json!(["description"]));
    // The same files and description: nothing to do.
    let same = w.ok(w.member(), put(vec![md.clone()], Some("Notes, tidiest.")));
    assert!(matches!(same.output, Output::Skipped { .. }), "{:?}", same.output);
    // Left out, the description stays as it is.
    let applied = w.ok(w.member(), put(vec![entry("references/style.md", "be brief")], None));
    assert_eq!(events_of(&applied.events, EventKind::SkillFilesPut)[0].detail["changed"], serde_json::json!(["files"]));
    let row = skill(&w, &id);
    assert_eq!((row.description.as_str(), row.version), ("Notes, tidiest.", 4));
    // One that is no plain text is refused.
    invalid(w.refused(w.member(), put(vec![entry("references/more.md", "more")], Some("a\u{7}b"))), "description");
    invalid(w.refused(w.member(), put(vec![entry("references/more.md", "more")], Some("d".repeat(SKILL_DESCRIPTION_MOST + 1).as_str()))), "description");
}

#[test]
fn a_skill_that_is_no_whole_bundle_or_carries_bytes_is_refused() {
    let mut w = World::new();
    invalid(w.refused(w.member(), Command::SkillCreate(create("x", Vec::new()))), "SKILL.md");
    invalid(w.refused(w.member(), Command::SkillCreate(create("x", vec![entry("README.md", "r")]))), "SKILL.md");
    invalid(w.refused(w.member(), Command::SkillCreate(create("x", vec![skill_md(), entry("../escape", "e")]))), "..");
    invalid(w.refused(w.member(), Command::SkillCreate(create("x", vec![skill_md(), entry("/abs", "e")]))), "relative");
    invalid(w.refused(w.member(), Command::SkillCreate(create("x", vec![skill_md(), entry("a", "1"), entry("A", "2")]))), "twice");
    invalid(w.refused(w.member(), Command::SkillCreate(create("Bad Slug", vec![skill_md()]))), "slug");
    let mut oversized = skill_md();
    oversized.size = SKILL_MD_MOST + 1;
    invalid(w.refused(w.member(), Command::SkillCreate(create("x", vec![oversized]))), "KiB");
    // The bytes themselves are the hub's: a command still carrying them did
    // not come through it.
    let mut carried = create("x", vec![skill_md()]);
    carried.files = vec![SkillFileInput { path: "SKILL.md".into(), utf8: Some("# x".into()), base64: None, executable: None }];
    invalid(w.refused(w.member(), Command::SkillCreate(carried)), "kept by the hub");
    // A slug is one live skill's.
    w.ok(w.member(), Command::SkillCreate(create("taken", vec![skill_md()])));
    invalid(w.refused(w.member(), Command::SkillCreate(create("taken", vec![skill_md()]))), "kept already");
    // An access naming what the record has not is refused, not kept.
    let mut ghost = create("ghost", vec![skill_md()]);
    ghost.access = Some(AccessPolicy { audience: AudienceScope::Scoped { projects: vec![ProjectId::parse("prj_01ARZ3NDEKTSV4RRFFQ69G5F99").unwrap()], assistant: false }, runtime: RuntimeScope::All });
    invalid(w.refused(w.member(), Command::SkillCreate(ghost)), "no project");
}

#[test]
fn a_skills_access_is_kept_whole_and_in_order() {
    let mut w = World::new();
    let (a, b) = (w.project("Alpha"), w.project("Beta"));
    let mac = node(&mut w, "Studio", 1);
    let id: SkillId = made(&w.ok(w.member(), Command::SkillCreate(create("notes", vec![skill_md()]))));
    let access = AccessPolicy {
        audience: AudienceScope::Scoped { projects: vec![b.clone(), a.clone(), b.clone()], assistant: true },
        runtime: RuntimeScope::Scoped { nodes: NodeScope::Specific { nodes: vec![mac.clone(), mac.clone()] }, sandboxes: true, vms: false },
    };
    w.ok(w.member(), Command::SkillSetAccess(SkillSetAccess { id: id.clone(), access: access.clone(), on: None }));
    let mut sorted = vec![a.clone(), b.clone()];
    sorted.sort();
    let row = skill(&w, &id);
    assert_eq!(row.access.audience, AudienceScope::Scoped { projects: sorted, assistant: true });
    assert_eq!(row.access.runtime, RuntimeScope::Scoped { nodes: NodeScope::Specific { nodes: vec![mac.clone()] }, sandboxes: true, vms: false });
    assert_eq!(row.version, 2);
    // A revoked node is no node to name anew, but one named before it was
    // revoked never stops the skill being turned off.
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: mac.clone() }));
    let gone = node(&mut w, "Old laptop", 2);
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: gone.clone() }));
    let mut adding = access.clone();
    adding.runtime = RuntimeScope::Scoped { nodes: NodeScope::Specific { nodes: vec![mac.clone(), gone] }, sandboxes: true, vms: false };
    invalid(w.refused(w.member(), Command::SkillSetAccess(SkillSetAccess { id: id.clone(), access: adding, on: None })), "revoked");
    w.ok(w.member(), Command::SkillSetAccess(SkillSetAccess { id: id.clone(), access, on: Some(false) }));
    assert!(!skill(&w, &id).on);
}

#[test]
fn an_mcp_server_whose_host_was_revoked_is_still_turned_off() {
    let mut w = World::new();
    let mac = node(&mut w, "Studio", 1);
    let id: McpServerId = made(&w.ok(w.member(), Command::McpServerAdd(add("tracker", &mac))));
    // The laptop is lost: its server's focused toggle still works, sent
    // with the policy kept (host only, naming the revoked node).
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: mac.clone() }));
    w.ok(w.member(), Command::McpServerSetAccess(McpServerSetAccess { id: id.clone(), access: AccessPolicy::host_only(&mac), on: Some(false) }));
    assert!(!server(&w, &id).on);
}

#[test]
fn a_sandboxs_node_is_never_named_as_a_machine() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }));
    let provider = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
    let boxed = node(&mut w, "bt-1f2e", 9);
    w.hub(Command::HubNodeReported(NodeReported { node: boxed.clone(), os: "Ubuntu 24.04".into(), sandbox: Some(provider), capacity: None, threads_dir: None })).unwrap();
    let mut named = create("notes", vec![skill_md()]);
    named.access = Some(AccessPolicy { audience: AudienceScope::All, runtime: RuntimeScope::Scoped { nodes: NodeScope::Specific { nodes: vec![boxed.clone()] }, sandboxes: false, vms: false } });
    invalid(w.refused(w.member(), Command::SkillCreate(named)), "`sandboxes`");
    // Nor does one host an MCP server.
    invalid(w.refused(w.member(), Command::McpServerAdd(add("tracker", &boxed))), "sandbox");
}

#[test]
fn an_mcp_server_runs_on_its_host_alone_until_opened_and_keeps_secrets_by_name() {
    let mut w = World::new();
    let mac = node(&mut w, "Studio", 1);
    let applied = w.ok(w.member(), Command::McpServerAdd(add("tracker", &mac)));
    let event = &events_of(&applied.events, EventKind::McpServerAdded)[0];
    assert_eq!(event.detail["transport"], "stdio");
    let id: McpServerId = made(&applied);
    let row = server(&w, &id);
    assert_eq!(row.access, AccessPolicy::host_only(&mac), "a new server is used on its host alone");
    assert_eq!((row.status, row.on), (McpServerStatus::Unchecked, true));

    // Secrets are named under its own `mcp/<id>/`, with no value.
    let own = |name: &str| SecretName { name: name.into(), secret_ref: format!("mcp/{id}/{}", name.to_lowercase()), value: None };
    w.ok(w.member(), Command::McpServerUpdate(McpServerUpdate { id: id.clone(), name: None, host_node: None, transport: None, secrets: Some(vec![own("API_KEY")]), on: None, access: None }));
    assert_eq!(server(&w, &id).secrets, vec![own("API_KEY")]);
    let foreign = SecretName { name: "API_KEY".into(), secret_ref: "channel:chat:token".into(), value: None };
    invalid(w.refused(w.member(), Command::McpServerUpdate(McpServerUpdate { id: id.clone(), name: None, host_node: None, transport: None, secrets: Some(vec![foreign]), on: None, access: None })), "kept for it");
    let mut pasted = own("API_KEY");
    pasted.value = Some(pill_proto::dictation::PastedKey("synthetic-not-a-key".into()));
    invalid(w.refused(w.member(), Command::McpServerUpdate(McpServerUpdate { id: id.clone(), name: None, host_node: None, transport: None, secrets: Some(vec![pasted]), on: None, access: None })), "kept by the hub");
    // A transport that no longer names a variable for it is refused with it.
    let http = McpTransport::Http { url: "https://tools.example/mcp".into(), headers: BTreeMap::new() };
    invalid(w.refused(w.member(), Command::McpServerUpdate(McpServerUpdate { id: id.clone(), name: None, host_node: None, transport: Some(http.clone()), secrets: None, on: None, access: None })), "secret");
    w.ok(w.member(), Command::McpServerUpdate(McpServerUpdate { id: id.clone(), name: None, host_node: None, transport: Some(http), secrets: Some(Vec::new()), on: None, access: None }));
    assert!(server(&w, &id).secrets.is_empty());
    assert!(!serde_json::to_string(&w.store.all::<McpServerRow>().unwrap()).unwrap().contains("synthetic-not-a-key"));

    // Opened to every node, sandboxes and VMs.
    let open = AccessPolicy { audience: AudienceScope::All, runtime: RuntimeScope::All };
    w.ok(w.member(), Command::McpServerSetAccess(McpServerSetAccess { id: id.clone(), access: open.clone(), on: Some(false) }));
    let row = server(&w, &id);
    assert_eq!((row.access, row.on), (open, false));

    // Moved to another machine with its access left at its host alone, the
    // access follows; opened further, it stays as opened.
    let other = node(&mut w, "Workstation", 3);
    w.ok(w.member(), Command::McpServerSetAccess(McpServerSetAccess { id: id.clone(), access: AccessPolicy::host_only(&mac), on: None }));
    w.ok(w.member(), Command::McpServerUpdate(McpServerUpdate { id: id.clone(), name: None, host_node: Some(other.clone()), transport: None, secrets: None, on: None, access: None }));
    assert_eq!(server(&w, &id).access, AccessPolicy::host_only(&other));
    w.ok(w.member(), Command::McpServerSetAccess(McpServerSetAccess { id: id.clone(), access: AccessPolicy::open(), on: None }));
    w.ok(w.member(), Command::McpServerUpdate(McpServerUpdate { id: id.clone(), name: None, host_node: Some(mac.clone()), transport: None, secrets: None, on: None, access: None }));
    assert_eq!(server(&w, &id).access, AccessPolicy::open());

    let removed = w.ok(w.member(), Command::McpServerRemove(McpServerRemove { id: id.clone() }));
    assert_eq!(events_of(&removed.events, EventKind::McpServerRemoved).len(), 1);
    assert!(w.store.find::<McpServerRow>(id.as_str()).unwrap().is_none());
}

#[test]
fn an_mcp_server_that_is_not_one_is_refused() {
    let mut w = World::new();
    let mac = node(&mut w, "Studio", 1);
    w.ok(w.member(), Command::McpServerAdd(add("tracker", &mac)));
    invalid(w.refused(w.member(), Command::McpServerAdd(add("tracker", &mac))), "kept already");
    for reserved in ["pill", "zeron", "pill_cua"] {
        invalid(w.refused(w.member(), Command::McpServerAdd(add(reserved, &mac))), "already has");
    }
    invalid(w.refused(w.member(), Command::McpServerAdd(add("Bad Name", &mac))), "lowercase");
    let mut empty = add("empty", &mac);
    empty.transport = stdio(" ");
    invalid(w.refused(w.member(), Command::McpServerAdd(empty)), "command");
    let mut bad_url = add("web", &mac);
    bad_url.transport = McpTransport::Http { url: "https:///x".into(), headers: BTreeMap::new() };
    invalid(w.refused(w.member(), Command::McpServerAdd(bad_url)), "whole");
    let ghost = NodeId::parse("nod_01ARZ3NDEKTSV4RRFFQ69G5F99").unwrap();
    invalid(w.refused(w.member(), Command::McpServerAdd(add("ghost", &ghost))), "no node");
    let gone = node(&mut w, "Old laptop", 2);
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: gone.clone() }));
    invalid(w.refused(w.member(), Command::McpServerAdd(add("gone", &gone))), "revoked");
    // A secret named before the server has an id of its own is never its.
    let mut early = add("early", &mac);
    early.secrets = vec![SecretName { name: "TOKEN".into(), secret_ref: "mcp/mcp_01ARZ3NDEKTSV4RRFFQ69G5F01/token".into(), value: None }];
    invalid(w.refused(w.member(), Command::McpServerAdd(early)), "kept for it");
}

#[test]
fn a_thread_never_adds_an_mcp_server_or_a_skill_itself() {
    // An MCP server is the member's alone: Integrations manages them
    // (`unify_clean`), so a thread's add is refused outright. A skill a
    // thread adds is a setting (Slice 4), always asked of the member
    // (`setting::always_asked`), never made by the thread itself.
    let mut w = World::new();
    let mac = node(&mut w, "Studio", 1);
    let project = w.project("Alpha");
    let thread = w.thread(Some(&project), "wire up a tool");
    let refused = w.send(World::agent(&thread), Command::McpServerAdd(add("tracker", &mac))).expect_err("a thread's own add is refused");
    assert!(matches!(&refused, Rejected::MembersOnly { command } if command == "mcp_server.add"), "{refused:?}");
    let asked = w.send(World::agent(&thread), Command::SkillCreate(create("notes", vec![skill_md()]))).expect("a thread's skill is asked of the member");
    assert!(matches!(&asked.output, Output::Raised { .. }), "asked, never made: {asked:?}");
    assert!(w.store.all::<McpServerRow>().unwrap().is_empty(), "nothing runs before the member says so");
    assert!(w.store.all::<SkillRow>().unwrap().is_empty());
}

#[test]
fn a_nodes_own_skills_and_mcp_servers_stay_where_they_were() {
    // The hub's skills and servers are new rows: a node's own (`r_node`'s
    // JSON) are neither moved nor dropped by them.
    let mut w = World::new();
    let mac = node(&mut w, "Studio", 1);
    let legacy = McpServer { name: "legacy".into(), target: "legacy-mcp".into(), on: true, projects: Vec::new() };
    w.ok(w.member(), Command::NodeSetMcpServers(NodeSetMcpServers { node: Some(mac.clone()), place: None, servers: vec![legacy.clone()] }));
    w.ok(w.member(), Command::McpServerAdd(add("legacy", &mac)));
    // Kept where `node.set_mcp_servers` keeps them: the place that names
    // the node, else its own row.
    let kept = match w.store.all::<Place>().unwrap().into_iter().find(|place| place.node.as_ref() == Some(&mac)) {
        Some(place) => place.mcp_servers,
        None => w.store.find::<Node>(mac.as_str()).unwrap().unwrap().mcp_servers,
    };
    assert_eq!(kept, vec![legacy]);
    assert_eq!(w.store.all::<McpServerRow>().unwrap().len(), 1);
}

/// `mcp_server.test` keeps what the hub found trying the server on its host
/// (Slice 3), and only that: with nothing found it is refused, a tool count
/// is kept only for a ready server, and changing what it runs clears it.
#[test]
fn an_mcp_server_test_keeps_what_its_host_found_and_only_that() {
    let mut w = World::new();
    let mac = node(&mut w, "Studio", 1);
    let id: McpServerId = made(&w.ok(w.member(), Command::McpServerAdd(add("tracker", &mac))));
    invalid(w.refused(w.member(), Command::McpServerTest(McpServerTest { id: id.clone(), result: None })), "host node");
    assert_eq!(server(&w, &id).status, McpServerStatus::Unchecked);

    let ready = McpTestOutcome { status: McpServerStatus::Ok, tool_count: Some(7), error: None };
    let applied = w.ok(w.member(), Command::McpServerTest(McpServerTest { id: id.clone(), result: Some(ready) }));
    assert_eq!(events_of(&applied.events, EventKind::McpServerUpdated).len(), 1);
    let row = server(&w, &id);
    assert_eq!((row.status, row.tool_count, row.error.as_deref()), (McpServerStatus::Ok, Some(7), None));
    let checked = row.last_checked.expect("when it was tried");

    let offline = McpTestOutcome { status: McpServerStatus::Offline, tool_count: Some(3), error: Some("  Studio is offline  ".into()) };
    w.ok(w.member(), Command::McpServerTest(McpServerTest { id: id.clone(), result: Some(offline) }));
    let row = server(&w, &id);
    assert_eq!((row.status, row.tool_count, row.error.as_deref()), (McpServerStatus::Offline, None, Some("Studio is offline")), "a count only for a ready server, the words trimmed");
    assert!(row.last_checked.is_some_and(|at| at >= checked));

    // What it runs changed: what was found no longer holds.
    w.ok(w.member(), Command::McpServerUpdate(McpServerUpdate { id: id.clone(), name: None, host_node: None, transport: Some(stdio("other-mcp")), secrets: None, on: None, access: None }));
    let row = server(&w, &id);
    assert_eq!((row.status, row.last_checked, row.error), (McpServerStatus::Unchecked, None, None));

    let gone = McpServerId::parse("mcp_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
    assert!(matches!(w.refused(w.member(), Command::McpServerTest(McpServerTest { id: gone, result: Some(McpTestOutcome { status: McpServerStatus::Ok, tool_count: None, error: None }) })), Rejected::NotFound { .. }));
}
