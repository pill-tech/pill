use super::*;
use pill_proto::IdGen;

mod retry_and_limits;
mod steer_and_lifecycle;
mod context_and_opening;
mod runner_health;
mod runner_isolation;
mod node_up_race;
mod source_states;

/// A thread offered these tools, as the owner's own.
fn offering(names: &[&str]) -> Exposed {
    let offered: std::collections::HashSet<String> = names.iter().map(|name| (*name).to_owned()).collect();
    Exposed::held(&offered, &crate::tools::AssistantCaller::Owner)
}

fn owner() -> Actor {
    Actor::Member { member: pill_proto::MemberId::parse("mem_01M90DMF1XHGBMYFXVJ7MR53FB").unwrap() }
}

fn outside(name: &str) -> Actor {
    Actor::Outside { name: name.into() }
}

const LEAVE_TO_OUT: &str = "leave `to` out";

fn queued(id: &str, by: Actor, via: Option<&str>) -> QueuedMessage {
    QueuedMessage { id: id.into(), text: format!("message {id}"), by, at: 0, via: via.map(str::to_owned), via_id: None, via_from: None, via_group: None, via_event: Default::default(), attachments: Vec::new(), mentions: Vec::new(), via_reply_to: None, via_reply_to_text: None, via_parts: Vec::new(), from_routine: None, via_unproven: false, via_from_name: None, job_ended: Vec::new(), execution_target: None, directed_by: None, local_key: false, attached: None, opened_file: false, coalesced_ids: Vec::new(), coalesced_from: Vec::new(), sender_hold: None, in_transcript: false }
}

fn kept(name: &str, mime: &str, size: u64, dims: Option<(u32, u32)>) -> pill_proto::AttachmentMeta {
    let sha = format!("{:0>64}", name.len());
    pill_proto::AttachmentMeta { pages: None, encrypted: false,
        id: pill_proto::IdGen::new().id(1),
        sha256: sha.clone(),
        size,
        mime: mime.into(),
        declared_mime: None,
        name: name.into(),
        class: pill_proto::AttachmentClass::Image,
        dims,
        runs_at: None,
        path: format!("/var/lib/pill-hub/uploads/{}/{sha}/{name}", &sha[..2]),
        derivatives: Vec::new(),
    }
}

fn sees_jpeg() -> pill_proto::ModelInput {
    pill_proto::ModelInput {
        image: Some(pill_proto::ImageIn { mimes: vec!["image/png".into(), "image/jpeg".into()], max_bytes: 5 << 20, max_side: 8000, max_count: 20 }),
        ..Default::default()
    }
}

fn hub_share() -> PathShare {
    PathShare::Hub
}

fn queued_helper(n: u32, entered_at: Millis, why: Option<&str>, position: usize, total: usize) -> pill_record::QueuedHelper {
    pill_record::QueuedHelper {
        thread: ThreadId::parse(&format!("thr_01JD00000000000000000000{n:02}")).unwrap(),
        title: format!("Helper {n}"),
        waits_for: pill_proto::Capacity::Place { place: pill_proto::PlaceId::parse("plc_01JD0000000000000000000001").unwrap() },
        why: why.map(str::to_owned),
        position,
        total,
        entered_at,
    }
}

fn efforts(list: &[&str]) -> Vec<String> {
    list.iter().map(|e| (*e).to_owned()).collect()
}

fn gemini(name: &str, offered: &[&str]) -> pill_proto::Model {
    serde_json::from_value(serde_json::json!({
        "name": name, "state": { "state": "up" }, "rev": 1, "created_rev": 1, "efforts": offered,
        "names": { "harnesses": [{ "harness": "antigravity", "name": "" }] },
    }))
    .unwrap()
}

fn leased(models: &[(&str, &str)]) -> pill_proto::Account {
    let models: serde_json::Map<String, serde_json::Value> = models.iter().map(|(m, t)| ((*m).to_owned(), serde_json::json!(t))).collect();
    serde_json::from_value(serde_json::json!({
        "name": "pill-router-antigravity", "provider": "google-antigravity", "kind": "sign_in", "plan": "", "format": "gemini",
        "address": "https://cloudcode", "credential": "", "models": models, "state": "ok", "rev": 1, "created_rev": 1,
    }))
    .unwrap()
}

/// An event of the record for the usage-limit watch's tests: `kind` of
/// the row `row` named `id`, by `actor`, saying `detail`.
fn watch_event(kind: EventKind, row: RowKind, id: &str, actor: Actor, detail: serde_json::Value) -> Event {
    Event { seq: 1, rev: pill_proto::Revision(1), at: 0, actor, cause: Cause::Tick, kind, row: pill_proto::RowRef::new(row, id), detail }
}

/// [`pill_router_probe`] with `back` for the whole harness, or none.
fn b133_probe(
    harness: &str,
    pill_router: Option<&pill_proto::api::PillRouter>,
    models: &[String],
    back: bool,
    periodic: bool,
    reset_passed: bool,
) -> PillRouterLook {
    pill_router_probe(
        harness,
        pill_router,
        models,
        &BackScope::of(back),
        periodic,
        reset_passed,
    )
}

fn b133_router(models: &[(&str, bool)]) -> pill_proto::api::PillRouter {
    let model = |(id, available): &(&str, bool)| {
        (
            (*id).to_owned(),
            pill_proto::api::PillRouterModel {
                id: (*id).into(),
                aliases: Vec::new(),
                wires: vec![pill_proto::api::PillRouterWire::Anthropic],
                harnesses: vec!["claude-code".into()],
                available: *available,
                http_tools_supported: false,
                enabled: true,
                efforts: Vec::new(),
                speeds: Vec::new(),
                default_speed: None,
                input: None,
                tier_kinds: Vec::new(),
            },
        )
    };
    pill_proto::api::PillRouter {
        url: "http://127.0.0.1:8317".into(),
        enabled: true,
        has_key: true,
        status: Some(pill_proto::api::PillRouterStatus {
            ok: true,
            ..Default::default()
        }),
        models: models.iter().map(model).collect(),
    }
}

fn b133_routing() -> pill_proto::Routing {
    pill_proto::Routing {
        harnesses: [(
            "claude-code".to_owned(),
            pill_proto::api::HarnessAuth {
                mode: pill_proto::api::AuthMode::PillRouter,
                provider: None,
            },
        )]
        .into_iter()
        .collect(),
        ..Default::default()
    }
}

fn b133_thread(n: u8) -> ThreadId {
    format!("thr_01M9K3NH02N5Z28C400CYWZF1{}", (b'0' + n) as char)
        .parse()
        .unwrap()
}

fn b133_names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// The legacy `claude` sign-in of the incident: ok, unlocked, serving Fable.
fn b133_claude_sign_in() -> pill_proto::Account {
    serde_json::from_value(serde_json::json!({
        "name": "claude", "provider": "claude", "kind": "sign_in", "plan": "", "format": "messages",
        "address": "https://api.anthropic.com", "credential": "account:claude",
        "models": { "claude-fable-5-2": "claude-fable-5-2", "claude-opus-5-5": "claude-opus-5-5" },
        "state": "ok", "rev": 1, "created_rev": 1,
    }))
    .unwrap()
}

fn b133_back(names: &[&str]) -> BackScope {
    BackScope::Models(names.iter().map(|name| (*name).to_owned()).collect())
}

/// The string literals of zeron-proto's `pub const <name>: &[&str]`.
fn protos_list(name: &str) -> Vec<&'static str> {
    // Public or its own: `LIMIT_SAID` and `SIGNIN_SAID` are proto's alone.
    let head = format!("const {name}: &[&str] = &[");
    let at = PROTO_AGENT
        .find(&format!("pub {head}"))
        .map(|at| at + "pub ".len())
        .or_else(|| PROTO_AGENT.find(&format!("\n{head}")).map(|at| at + 1))
        .unwrap_or_else(|| panic!("zeron-proto's {name} is gone"))
        + head.len();
    let body = &PROTO_AGENT[at..at + PROTO_AGENT[at..].find("];").expect("its list closes")];
    body.split('"').skip(1).step_by(2).collect()
}

/// zeron-proto's agent rules, read from its source: the hub cannot depend
/// on that crate, so its words are pinned against the source instead.
const PROTO_AGENT: &str = include_str!("../../../../../../crates/proto/src/agent.rs");

/// The string zeron-proto's public constant `name` holds, read from its
/// source as [`protos_list`] reads a list.
fn protos_str(name: &str) -> &'static str {
    let head = format!("pub const {name}: &str =");
    let at = PROTO_AGENT.find(&head).unwrap_or_else(|| panic!("zeron-proto's {name} is gone")) + head.len();
    let body = &PROTO_AGENT[at..at + PROTO_AGENT[at..].find(';').expect("it closes")];
    body.split('"').nth(1).unwrap_or_else(|| panic!("zeron-proto's {name} is a literal"))
}

/// Antigravity's words for an MCP server whose transport cut out as it
/// started, as seen live, with the server's name and port made up.
const MCP_EOF: &str = "Antigravity ended the turn on a provider error: The MCP server 'acme-logs' failed to initialize: calling \"initialize\": sending \"initialize\": rejected by transport: Post \"http://127.0.0.1:40999/mcp/acme-logs\": EOF. Fix the MCP server, or remove it from your configuration and start a new session, to continue.";

/// A provider of API keys that serves Claude Code's and OpenCode's wire.
fn gateway_api_provider(name: &str) -> pill_proto::Account {
    serde_json::from_value(serde_json::json!({
        "name": name, "provider": "api-custom", "kind": "key", "plan": "", "format": "messages",
        "address": "https://router.example", "credential": format!("account:{name}"),
        "models": { "m": "m" },
        "state": "ok", "rev": 1, "created_rev": 1,
        "api": { "preset": "custom", "label": name, "wire": "anthropic" },
    }))
    .unwrap()
}

fn routed(harness: &str, mode: pill_proto::api::AuthMode, provider: Option<&str>) -> pill_proto::Routing {
    let mut routing = pill_proto::Routing::default();
    routing.harnesses.insert(harness.into(), pill_proto::api::HarnessAuth { mode, provider: provider.map(str::to_owned) });
    routing
}

/// Pill's own relay to the hub's gateway away for a moment (a hub
/// disconnect or restart), as Claude Code and other harnesses report it:
/// `502` now, `503` from a node or gateway from before.
const RELAY_AWAY: &[&str] = &[
    // The node's loopback proxy.
    r#"API Error: 502 {"type":"error","error":{"type":"gateway_proxy","origin":"gateway","message":"no hub gateway is set for this node: try again shortly"}}"#,
    r#"API Error: 503 {"type":"error","error":{"type":"gateway_proxy","message":"no hub gateway is set for this node: try again shortly"}}"#,
    r#"API Error: 502 {"type":"error","error":{"type":"gateway_proxy","origin":"gateway","message":"the gateway proxy is stopping"}}"#,
    r#"API Error: 503 {"type":"error","error":{"type":"gateway_proxy","message":"the gateway proxy is stopping"}}"#,
    r#"API Error: 502 {"type":"error","error":{"type":"gateway_proxy","origin":"gateway","message":"the hub's gateway could not be reached"}}"#,
    r#"API Error: 502 {"type":"error","error":{"type":"gateway_proxy","origin":"gateway","message":"the request to the hub's gateway failed"}}"#,
    "API Error: Connection error. (the hub's gateway answer was cut: error decoding response body)",
    // A sandbox's tunnel.
    r#"API Error: 502 {"type":"error","error":{"type":"gateway_tunnel","origin":"gateway","message":"the sandbox is not connected to its hub: try again shortly"}}"#,
    r#"API Error: 503 {"type":"error","error":{"type":"gateway_tunnel","message":"the sandbox is not connected to its hub: try again shortly"}}"#,
    r#"API Error: 502 {"type":"error","error":{"type":"gateway_tunnel","origin":"gateway","message":"the sandbox's connection to its hub dropped: try again"}}"#,
    r#"API Error: 503 {"type":"error","error":{"type":"gateway_tunnel","message":"the sandbox's connection to its hub dropped: try again"}}"#,
    r#"API Error: 502 {"type":"error","error":{"type":"gateway_tunnel","origin":"gateway","message":"the gateway tunnel is stopping"}}"#,
    // pill-gateway: the hub away, or itself stopping.
    r#"API Error: 502 {"type":"error","error":{"type":"api_error","message":"pill.dev gateway: the token is not one the gateway has seen, and the hub cannot be asked now; try again","code":"hub_away","origin":"gateway"}}"#,
    r#"API Error: 503 {"type":"error","error":{"type":"overloaded_error","message":"pill.dev gateway: the thread needs an account, and the hub cannot be told now which it is given; try again","code":"hub_away","origin":"gateway"}}"#,
    r#"API Error: 502 {"type":"error","error":{"type":"api_error","message":"pill.dev gateway: the gateway is stopping","code":"stopping","origin":"gateway"}}"#,
    r#"API Error: 503 {"type":"error","error":{"type":"overloaded_error","message":"pill.dev gateway: the gateway is stopping","code":"stopping","origin":"gateway"}}"#,
    r#"unexpected status 502 Bad Gateway: {"error":{"message":"pill.dev gateway: x","type":"hub_away","param":null,"code":"hub_away"}}"#,
    // A relay's type alone, with a 502 or 503 headline; quoted JSON too.
    r#"API Error: 503 {"type":"error","error":{"type":"gateway_proxy","message":"words from a later node"}}"#,
    r#"API Error: 502 {\"type\":\"error\",\"error\":{\"type\":\"gateway_tunnel\",\"message\":\"words from a later node\"}}"#,
];

/// Claude Code 2.1.319's refusal notice, as its `<synthetic>` assistant
/// frame says it (`error: invalid_request`, `stop_reason: refusal`).
const CLI_REFUSAL: &str = "API Error: Claude Opus 5.5's safeguards flagged this message (https://www.anthropic.com/legal/aup). This sometimes happens with safe, normal conversations. Claude Code can't respond to this message with Claude Opus 5.5.\nTry rephrasing the request in a new session or change your model.\nRequest ID: req_011CVzQ4b8Xh2mJkLp9sTnRw";

/// The router's empty completion, with the diagnostics its refusal and
/// empty-body branch adds.
const EMPTY_502: &str = "API Error: 502 upstream returned an empty completion on 2 targets; not trying further targets (last: empty completion from upstream (stop_reason=refusal, output_tokens=429, body=sse, bytes=503, request_id=req_9f2c))";

fn told_as(steered: &SteeredIds, thread: &ThreadId, message: &QueuedMessage, supports_system: bool) -> MessageFrom {
    steered_from(steered_of(steered, thread, &message.id), &message.by, thread, &message.text, supports_system)
}

fn hubs(id: &str, text: &str) -> QueuedMessage {
    QueuedMessage { text: text.into(), ..queued(id, Actor::Hub, None) }
}

/// One turn of a thread as the runner takes it: its project pulse read,
/// a quiet read's revision moved on, noted as handed when `handed` (its
/// node took it), and the text it rides with. No thread is read as
/// having said anything since.
fn pulse_turn(w: &HiveWorld, sent: &mut HashMap<ThreadId, ProjectPulseSent>, thread: &ThreadId, fresh: bool, handed: bool) -> Option<String> {
    let row = w.row(thread);
    let told = project_pulse_for_turn(&w.store, &row, false, sent.get(thread), fresh, w.now, &|_: &mut Thread| {})?;
    if let Some(rev) = told.quiet_to {
        advance_project_pulse(sent, thread, row.project.as_ref(), rev);
    }
    if let (true, Some(note)) = (handed, told.note) {
        note_project_pulse(sent, thread, note);
    }
    told.text
}

fn project_rule(w: &mut HiveWorld, text: &str) -> String {
    let Actor::Member { member } = w.me.clone() else { unreachable!() };
    let add = serde_json::from_value(serde_json::json!({
        "scope": { "kind": "project", "project": w.project }, "text": text,
        "origin": { "member": member, "words": text, "at": w.now },
    }))
    .unwrap();
    w.made(w.me.clone(), Command::RuleAdd(add))
}

fn board_post(w: &mut HiveWorld, by: &ThreadId, body: &str) {
    let post = serde_json::from_value(serde_json::json!({ "channel": "waves/active", "body": body })).unwrap();
    w.send(agent(by), Command::BoardPost(post)).unwrap();
}

/// A thread in the project's Hive role, made by the hub as it makes
/// one: a check-in, a routine's run, a handoff.
fn hive_role_thread(w: &mut HiveWorld, title: &str, origin: pill_proto::ThreadOrigin, parent: Option<pill_proto::ThreadParent>) -> ThreadId {
    let create = pill_proto::command::ThreadCreate {
        id: None,
        project: Some(w.project.clone()),
        title: title.into(),
        ask: None,
        role: Some(w.hive_role.clone()),
        model: None,
        harness: None,
        place: None,
        origin: Some(origin),
        parent,
        outcomes: Vec::new(),
        short_desc: None,
        focus_paths: Vec::new(),
        target: None,
        anywhere: false,
        paths: Vec::new(),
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
    w.made(Actor::Hub, Command::ThreadCreate(create)).parse().unwrap()
}

/// Every thread read as one that has just said something: its last
/// line names it.
fn said_now(now: Millis) -> impl Fn(&mut Thread) {
    move |row: &mut Thread| {
        row.last_at = Some(now);
        row.last_line = format!("{} said this", row.title);
    }
}

/// The whole pulse a thread's fresh turn would be told, as the record
/// is: none for a thread told no pulse.
fn first_turn_pulse(store: &SqliteStore, row: &Thread, owners: bool, now: Millis, current: &dyn Fn(&mut Thread)) -> Option<String> {
    project_pulse_for_turn(store, row, owners, None, true, now, current).and_then(|told| told.text)
}

/// The pulse a thread's first turn would be told, as the record is.
fn pulse_for(w: &HiveWorld, thread: &ThreadId) -> Option<String> {
    first_turn_pulse(&w.store, &w.row(thread), false, w.now, &said_now(w.now))
}

fn discussion(w: &mut HiveWorld, title: &str) -> ThreadId {
    let create = pill_proto::command::DiscussionCreate { project: w.project.clone(), title: title.into(), first_message: format!("About {title}"), mentions: vec![], from_thread: None };
    w.made(w.me.clone(), Command::DiscussionCreate(create)).parse().unwrap()
}

fn queued_message(id: &str) -> QueuedMessage {
    QueuedMessage { id: id.into(), text: "Check in".into(), by: Actor::Hub, at: 0, via: None, via_id: None, via_from: None, via_group: None, via_event: Default::default(), attachments: Vec::new(), mentions: Vec::new(), via_reply_to: None, via_reply_to_text: None, via_parts: Vec::new(), from_routine: None, via_unproven: false, via_from_name: None, job_ended: Vec::new(), execution_target: None, directed_by: None, local_key: false, attached: None, opened_file: false, coalesced_ids: Vec::new(), coalesced_from: Vec::new(), sender_hold: None, in_transcript: false }
}

/// A project thread's opening, with and without a registry note.
fn registered(registry: Option<&str>, wiki: &str) -> Opening {
    Opening {
        role: "Check every figure.".into(),
        rules: vec!["Never send on a Friday".into(), "Say what you did not check".into()],
        registry: registry.map(str::to_owned),
        wiki: Some(wiki.to_owned()),
    }
}

const REGISTER_FIRST: &str = "Register what this thread is doing first (`thread_register`).";

const HOURLY: &str = "Hourly check-in: your registration is an hour old.";

const WIKI_V1: &str = "Project wiki:\n- architecture [v1, fresh today] — How it fits";

const WIKI_V2: &str = "Project wiki:\n- architecture [v2, fresh today] — How it fits now";

/// The note alone: no role, no rules, no index.
fn note_only(note: &str) -> Opening {
    Opening { role: String::new(), rules: Vec::new(), registry: Some(note.to_owned()), wiki: None }
}

/// Every tool the opening names, in backticks, that is one of the
/// hub's tools.
fn tools_named(rules: &[String]) -> Vec<String> {
    let known: std::collections::HashSet<String> =
        crate::tools::offered(None).into_iter().map(|(tool, _)| tool.name).chain(crate::tools::read_tools(None).into_iter().map(|(tool, _)| tool.name)).collect();
    let mut named = Vec::new();
    for rule in rules {
        for (at, piece) in rule.split('`').enumerate() {
            if at % 2 == 1 && known.contains(piece) && !named.iter().any(|n: &String| n.as_str() == piece) {
                named.push(piece.to_owned());
            }
        }
    }
    named
}

/// Every kind of thread, in a fresh project: the Hive, a workhorse, a
/// reader, Home, the owner's assistant thread and a contact's
/// conversation, each with its row and role. The last two are as the
/// record makes them on the owner's line ([`on_the_line`]): his own
/// assistant thread, and a Trusted contact's conversation (every
/// capability a contact may have), each bound to its conversation there
/// (`reply_on`) by a message that came in on it, so the channel rule
/// they are told is measured with them.
fn every_kind(w: &mut HiveWorld) -> Vec<(&'static str, Thread)> {
    use pill_proto::command::*;
    let reader_role: RoleCreate = serde_json::from_value(serde_json::json!({ "scope": { "kind": "project", "project": w.project }, "name": "Auditor", "text": "When code needs a careful read.", "reads_only": true })).unwrap();
    let reader_role: pill_proto::RoleId = w.made(w.me.clone(), Command::RoleCreate(reader_role)).parse().unwrap();
    let audit: ThreadCreate = serde_json::from_value(serde_json::json!({ "project": w.project, "title": "Audit", "role": reader_role })).unwrap();
    let audit: ThreadId = w.made(agent(&w.talk), Command::ThreadCreate(audit)).parse().unwrap();
    let (mine, theirs) = on_the_line(w);
    vec![
        ("hive", w.row(&w.talk)),
        ("workhorse", w.row(&w.task)),
        ("reader", w.row(&audit)),
        ("home", w.row(&w.home)),
        ("owner-assistant", w.row(&mine)),
        ("contact", w.row(&theirs)),
    ]
}

/// The owner's iMessage line, his assistant thread bound to it by his
/// first message there, and Noor's conversation (Trusted) bound to her
/// own by hers, both routed by the record (`hub.channel_received`): made
/// once in a world, found again after. Gives the two threads.
fn on_the_line(w: &mut HiveWorld) -> (ThreadId, ThreadId) {
    use pill_proto::command::*;
    if w.store.find::<pill_proto::Channel>("iMessage").unwrap().is_none() {
        line_offering(w, sendblue_like());
        owner_texts(w, "kinds-m1");
        let address = pill_proto::Address { channel: "iMessage".into(), address: "+15550177".into(), kind: Some("phone".into()) };
        let noor: pill_proto::ContactId = w.made(w.me.clone(), Command::ContactAdd(ContactAdd { id: None, name: "Noor".into(), addresses: vec![address], place: None, projects: Vec::new() })).parse().unwrap();
        w.send(w.me.clone(), Command::AssistantContactSetTier(pill_proto::assistant::ContactSetTier { contact: noor, access: pill_proto::AccessChoice::preset(pill_proto::Tier::Trusted) })).unwrap();
        let mut got = ChannelReceived::text("iMessage", phone("+15550177"), "Are you free on Saturday?", 2);
        got.id = Some("kinds-n1".into());
        w.send(Actor::Hub, Command::HubChannelReceived(got)).unwrap();
    }
    let mine = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the owner's assistant thread");
    let noor = w.store.all::<pill_proto::Contact>().unwrap().into_iter().find(|contact| contact.name == "Noor").expect("Noor").id;
    let theirs = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|row| matches!(&row.origin, pill_proto::ThreadOrigin::Channel { contact, .. } if *contact == noor))
        .expect("Noor's conversation")
        .id;
    for thread in [&mine, &theirs] {
        assert!(w.row(thread).reply_on.is_some(), "the premise: {thread} answers on the line");
    }
    (mine, theirs)
}

/// What a project thread's prompt pays once its wiki holds a playbook
/// (Hill-Climb Wave 6B): `PLAYBOOKS_RULE` on a line of its own. The
/// budget tests measure a fresh project, whose wiki holds none and so is
/// told no playbooks rule; adding it back keeps every project seat's
/// real headroom held to its ceiling, not 136 characters it never has
/// once a playbook is written. Keyed on the project brief itself, so a
/// seat that comes to carry it is held the same.
fn playbooks_headroom(kind: &str, prompt: &str) -> usize {
    if !prompt.contains(prompt::BRIEF_HEAD) {
        assert!(!matches!(kind, "hive" | "workhorse" | "reader"), "{kind}: a project thread is told its brief: {prompt}");
        return 0;
    }
    assert!(!prompt.contains(PLAYBOOKS_RULE), "{kind}: a fresh project's wiki holds no playbook: {prompt}");
    PLAYBOOKS_RULE.chars().count() + 1
}

/// A thread's whole built-in prompt as it is held to `offered`: its
/// role's text and its opening's rules, the Recall instruction last
/// among them (`with_static_rules`).
fn prompt_of(w: &HiveWorld, row: &Thread, offered: &impl prompt::Offers) -> String {
    let role = row.role.as_ref().and_then(|r| w.store.find::<Role>(r.as_str()).unwrap());
    let tools = held_as_row(&w.store, offered, row).unwrap();
    let opening = with_static_rules(opening_held(&w.store, row, role.as_ref(), w.now, &tools, crate::integrations::catalog(), offered.cards_enabled()).unwrap(), Some(fit(RECALL_INSTRUCTION, &tools)), Vec::new());
    format!("{}\n\n{}", opening.role, opening.rules.join("\n\n"))
}

/// A workspace with a project, its Hive's discussion, a thread of work
/// the Hive started in the workhorse role, a peer of it, and a Home
/// thread: what the record tests below act on.
struct HiveWorld {
    store: SqliteStore,
    me: Actor,
    project: pill_proto::ProjectId,
    talk: ThreadId,
    task: ThreadId,
    peer: ThreadId,
    home: ThreadId,
    hive_role: pill_proto::RoleId,
    now: Millis,
    n: u32,
}

impl HiveWorld {
    fn new() -> HiveWorld {
        use pill_proto::command::*;
        use pill_record::RecordStore;
        let mut store = SqliteStore::in_memory().unwrap();
        let now: Millis = 1_800_000_000_000;
        let member = store.init("A workspace", "The owner", now).unwrap();
        let me = Actor::Member { member };
        let mut n = 0u32;
        let mut made = |store: &mut SqliteStore, by: Actor, command: Command| -> String {
            n += 1;
            match store.apply(&pill_proto::Envelope::new(format!("h{n}"), by, command), now).unwrap().output {
                Output::Created { row } => row.id,
                other => panic!("{other:?}"),
            }
        };
        let project: pill_proto::ProjectId = made(&mut store, me.clone(), Command::ProjectCreate(ProjectCreate { id: None, name: "Engineering".into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None })).parse().unwrap();
        let of = |store: &SqliteStore, kind: pill_proto::ProjectRole| {
            store.all::<Role>().unwrap().into_iter().find(|r| r.project_role == Some(kind) && matches!(&r.scope, Scope::Project { project: of } if *of == project)).unwrap().id
        };
        let hive_role = of(&store, pill_proto::ProjectRole::Hive);
        let workhorse = of(&store, pill_proto::ProjectRole::Workhorse);
        let talk: ThreadId = made(&mut store, me.clone(), Command::DiscussionCreate(DiscussionCreate { project: project.clone(), title: "Launch".into(), first_message: "Let's plan the launch".into(), mentions: vec![], from_thread: None })).parse().unwrap();
        let by_hive = Actor::Thread { thread: talk.clone() };
        let thread = |project: Option<pill_proto::ProjectId>, role: Option<pill_proto::RoleId>| ThreadCreate {
            id: None,
            project,
            title: "A thread".into(),
            ask: None,
            role,
            model: None,
            harness: None,
            place: None,
            origin: None,
            parent: None,
            outcomes: Vec::new(),
            short_desc: None,
            focus_paths: Vec::new(),
            target: None,
            anywhere: false,
            paths: Vec::new(),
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
        let task: ThreadId = made(&mut store, by_hive.clone(), Command::ThreadCreate(thread(Some(project.clone()), Some(workhorse.clone())))).parse().unwrap();
        let peer: ThreadId = made(&mut store, by_hive, Command::ThreadCreate(thread(Some(project.clone()), Some(workhorse)))).parse().unwrap();
        let home: ThreadId = made(&mut store, me.clone(), Command::ThreadCreate(thread(None, None))).parse().unwrap();
        HiveWorld { store, me, project, talk, task, peer, home, hive_role, now, n }
    }

    fn send(&mut self, by: Actor, command: Command) -> Result<pill_proto::Applied, pill_proto::Rejected> {
        use pill_record::RecordStore;
        self.n += 1;
        self.store.apply(&pill_proto::Envelope::new(format!("h{}", self.n), by, command), self.now)
    }

    fn made(&mut self, by: Actor, command: Command) -> String {
        match self.send(by, command) {
            Ok(applied) => match applied.output {
                Output::Created { row } => row.id,
                other => panic!("{other:?}"),
            },
            Err(refused) => panic!("refused: {refused:?}"),
        }
    }

    fn row(&self, id: &ThreadId) -> Thread {
        self.store.find::<Thread>(id.as_str()).unwrap().unwrap()
    }

    fn rules(&self, row: &Thread) -> Vec<String> {
        opening_of(&self.store, row, None, self.now).unwrap().rules
    }
}

fn agent(thread: &ThreadId) -> Actor {
    Actor::Thread { thread: thread.clone() }
}

fn text_ask(title: &str) -> Command {
    let mut part = pill_proto::PartKind::Text.example();
    part["id"] = "p1".into();
    Command::AskRaise(pill_proto::command::AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: None,
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![serde_json::from_value(part).unwrap()],
        together: false,
        // A thread's ask is written for someone not in the loop.
        brief: pill_proto::Brief { context: format!("A worker thread asks the project's Hive: {title}"), ..Default::default() },
        blocks: Vec::new(),
    })
}

/// The owner's assistant thread as the record makes it: his iMessage
/// line with the assistant on it.
fn owners_assistant_thread(w: &mut HiveWorld) -> ThreadId {
    let sendblue = pill_proto::command::PluginInstall {
        id: "dev.pill.sendblue".into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: pill_proto::PluginSource::BuiltIn,
        package: "/hub/plugins/dev.pill.sendblue".into(),
        permissions: pill_proto::PluginPermissions::default(),
        offers: pill_proto::PluginOffers { audience: pill_proto::Audience::Groups, addresses: vec!["phone".into()], voices: false, ..Default::default() },
    };
    w.send(Actor::Hub, pill_proto::Command::HubPluginBuiltIn(sendblue)).unwrap();
    let line = pill_proto::command::ChannelAdd {
        name: "imessage".into(),
        plugin: Some("dev.pill.sendblue".into()),
        assistant: true,
        member_address: Some(pill_proto::ChannelAddress { kind: "phone".into(), address: "+15550100".into() }),
        ..pill_proto::command::ChannelAdd::default()
    };
    w.send(w.me.clone(), pill_proto::Command::ChannelAdd(line)).unwrap();
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the owner's assistant thread")
}

/// A run of a routine of the owner's (an assistant routine on his line,
/// for him): the thread it opens for itself.
fn owners_routine_run(w: &mut HiveWorld, name: &str) -> ThreadId {
    let upsert = pill_proto::RoutineUpsert {
        routine: None,
        name: name.into(),
        owner: None,
        line: "imessage".into(),
        when: pill_proto::RoutineWhen::Manual,
        text: "Sort what came in".into(),
        on: true,
        model: None,
        harness: None,
        effort: None,
        target: None,
        to: None,
        speed: None,
    };
    let routine: pill_proto::RoutineId = w.made(w.me.clone(), Command::AssistantRoutineUpsert(upsert)).parse().unwrap();
    w.send(Actor::Hub, Command::HubRunStarted(pill_proto::command::RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    let create: pill_proto::command::ThreadCreate = serde_json::from_value(serde_json::json!({ "title": name })).unwrap();
    w.made(Actor::Routine { routine }, Command::ThreadCreate(create)).parse().unwrap()
}

fn tagged_contact(row: &Thread) -> Thread {
    let mut row = row.clone();
    row.assistant = Some(pill_proto::AssistantSession {
        session_context: pill_proto::SessionContext::MessageAssistant,
        contact_id: pill_proto::ContactId::parse("ctc_01JD0000000000000000000003").unwrap(),
        contact_name: "Noor".into(),
        contact_tier: pill_proto::Tier::Trusted,
        line: "iMessage".into(),
        agent: false,
        stored: false,
        reads: false,
    });
    row
}

// ------------------------------------------------- turn signals (Wave C1)

/// What Sendblue's manifest says it does: typing, read receipts,
/// reactions and threading 1:1; threading alone in groups.
fn sendblue_like() -> pill_proto::PluginOffers {
    let words = |all: &[&str]| all.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
    pill_proto::PluginOffers {
        audience: pill_proto::Audience::Groups,
        addresses: words(&["phone", "group_id"]),
        voices: false,
        direct_features: words(&["typing", "read_receipt", "reaction", "reply_to"]),
        group_features: words(&["reply_to"]),
        // App cards too, as Sendblue sends them (PC-4).
        send_parts: words(&["text", "typing", "read_receipt", "reaction", "card"]),
    }
}

const OWNER_PHONE: &str = "+15550100";

fn phone(address: &str) -> pill_proto::ChannelAddress {
    pill_proto::ChannelAddress { kind: "phone".into(), address: address.into() }
}

/// The owner's iMessage line, on a plugin that offers `offers`.
fn line_offering(w: &mut HiveWorld, offers: pill_proto::PluginOffers) {
    let plugin = pill_proto::command::PluginInstall {
        id: "dev.pill.sendblue".into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: pill_proto::PluginSource::BuiltIn,
        package: "/hub/plugins/dev.pill.sendblue".into(),
        permissions: pill_proto::PluginPermissions::default(),
        offers,
    };
    w.send(Actor::Hub, Command::HubPluginBuiltIn(plugin)).unwrap();
    let line = pill_proto::command::ChannelAdd {
        name: "iMessage".into(),
        plugin: Some("dev.pill.sendblue".into()),
        assistant: true,
        member_address: Some(phone(OWNER_PHONE)),
        ..pill_proto::command::ChannelAdd::default()
    };
    w.send(w.me.clone(), Command::ChannelAdd(line)).unwrap();
}

/// The owner texts his line; his assistant thread and what it queued.
fn owner_texts(w: &mut HiveWorld, id: &str) -> (Thread, QueuedMessage) {
    let mut got = pill_proto::command::ChannelReceived::text("iMessage", phone(OWNER_PHONE), "Are we on for 6?", 1);
    got.id = Some(id.into());
    w.send(Actor::Hub, Command::HubChannelReceived(got)).unwrap();
    let mine = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.unwrap();
    let row = w.row(&mine);
    let message = row.queued.last().unwrap().clone();
    (row, message)
}

/// A thread made by the hub, in `project` or outside every project,
/// with no role, from `origin`, else opened by the hub for a test.
fn plain_thread(w: &mut HiveWorld, project: Option<pill_proto::ProjectId>, title: &str, origin: Option<pill_proto::ThreadOrigin>) -> ThreadId {
    let create = pill_proto::command::ThreadCreate {
        id: None,
        project,
        title: title.into(),
        ask: None,
        role: None,
        model: None,
        harness: None,
        place: None,
        origin: Some(origin.unwrap_or(pill_proto::ThreadOrigin::Hub { why: "a test".into(), hidden: false, scope: None })),
        parent: None,
        outcomes: Vec::new(),
        short_desc: None,
        focus_paths: Vec::new(),
        target: None,
        anywhere: false,
        paths: Vec::new(),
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
    w.made(Actor::Hub, Command::ThreadCreate(create)).parse().unwrap()
}

/// A routine of the project's, and the thread one of its runs turns in:
/// a routine whose runs still send on channels themselves.
fn project_routine_run(w: &mut HiveWorld, name: &str) -> (pill_proto::RoutineId, ThreadId) {
    let create = pill_proto::command::RoutineCreate {
        id: None,
        scope: pill_proto::Scope::Project { project: w.project.clone() },
        name: name.into(),
        note: String::new(),
        reads: None,
        when: pill_proto::RoutineWhen::Manual,
        does: pill_proto::RoutineDoes::Turn { text: "Sum up the day".into(), thread: None, role: None, to: pill_proto::RoutineTarget::default(), model: None, harness: None, effort: None, speed: None },
        settings: pill_proto::RoutineSettings::default(),
        gate: None,
    };
    let routine: pill_proto::RoutineId = w.made(w.me.clone(), Command::RoutineCreate(create)).parse().unwrap();
    let project = w.project.clone();
    let run = plain_thread(w, Some(project), &format!("{name} run"), Some(pill_proto::ThreadOrigin::Routine { routine: routine.clone(), listed: false }));
    (routine, run)
}

/// An assistant routine of the owner's on his line, and the thread one
/// of its runs turns in: his own, as his assistant thread is. Its runs
/// hand what they find to his assistant and never send on a channel
/// themselves, so what one sent is told only as the hub noted it
/// ([`went_out`]): a send from before they stopped.
fn owner_routine_run(w: &mut HiveWorld, name: &str) -> (pill_proto::RoutineId, ThreadId) {
    let upsert = pill_proto::assistant::RoutineUpsert {
        routine: None,
        name: name.into(),
        owner: None,
        line: "iMessage".into(),
        when: pill_proto::RoutineWhen::Manual,
        text: "Sum up the week".into(),
        on: true,
        model: None,
        harness: None,
        effort: None,
        target: None,
        to: None,
        speed: None,
    };
    w.send(w.me.clone(), Command::AssistantRoutineUpsert(upsert)).unwrap();
    let routine = w.store.all::<pill_proto::Routine>().unwrap().into_iter().find(|routine| routine.name == name).unwrap().id;
    let run = plain_thread(w, None, &format!("{name} run"), Some(pill_proto::ThreadOrigin::Routine { routine: routine.clone(), listed: false }));
    (routine, run)
}

/// What the hub records once a send went out (`hub.channel_delivered`):
/// `send` went out to `to` on the iMessage line as `id`, saying `said`.
fn went_out(w: &mut HiveWorld, thread: &ThreadId, send: &str, to: &str, id: &str, said: &str) {
    let done = pill_proto::command::ChannelDelivered {
        channel: "iMessage".into(),
        thread: Some(thread.clone()),
        send: send.into(),
        sent: 1,
        to: Some(phone(to)),
        ids: vec![id.into()],
        previews: vec![said.into()],
    };
    w.send(Actor::Hub, Command::HubChannelDelivered(done)).unwrap();
}

/// `thread` sends `messages` to the owner on his line (`channel_send`
/// with `to: member`); the id of the command it was.
fn sends_owner_all(w: &mut HiveWorld, thread: &ThreadId, messages: &[&str]) -> String {
    let send = pill_proto::command::ChannelSend {
        channel: Some("iMessage".into()),
        to: Some("member".into()),
        messages: messages.iter().map(|said| (*said).to_owned()).collect(),
        attachments: Vec::new(),
        reply_to: None,
        choices: Vec::new(),
    };
    w.send(agent(thread), Command::ChannelSend(send)).unwrap();
    format!("h{}", w.n)
}

/// `thread` sends `said` to the owner on his line, and it goes out as
/// `id`.
fn sends_owner(w: &mut HiveWorld, thread: &ThreadId, id: &str, said: &str) {
    let command = sends_owner_all(w, thread, &[said]);
    went_out(w, thread, &command, OWNER_PHONE, id, said);
}

#[derive(Default)]
struct Recorded(std::sync::Mutex<Vec<crate::channels::TurnSignal>>);

impl crate::channels::ChannelSignals for Recorded {
    fn signal(&self, signal: crate::channels::TurnSignal) {
        self.0.lock().unwrap().push(signal);
    }
}

// ------------------------------------- a channel is single-threaded

const NO_TOOLS: &str = "You have no tools beyond answering: never run commands, edit files or start tasks.";

const CONTACT_SUBAGENTS: &str = "You may run your own tools where you run; hand all but quick replies to background subagents and end the turn, never waiting on them.";

/// The channel rule of a thread on `name`, among its opening's rules.
fn channel_rule_in<'a>(rules: &'a [String], name: &str) -> &'a String {
    let head = format!("Messages in this thread can come in on the channel {name}.");
    rules.iter().find(|rule| rule.starts_with(&head)).unwrap_or_else(|| panic!("no channel rule: {rules:?}"))
}

/// A contact's conversation on the owner's iMessage line, with the
/// access given, tagged as the record tags one.
fn contacts_conversation(w: &mut HiveWorld, access: pill_proto::AccessChoice) -> Thread {
    use pill_proto::assistant::{AssistantSession, SessionContext};
    use pill_proto::command::*;
    line_offering(w, sendblue_like());
    let address = pill_proto::Address { channel: "iMessage".into(), address: "+15550177".into(), kind: Some("phone".into()) };
    let noor: pill_proto::ContactId = w.made(w.me.clone(), Command::ContactAdd(ContactAdd { id: None, name: "Noor".into(), addresses: vec![address], place: None, projects: Vec::new() })).parse().unwrap();
    w.send(w.me.clone(), Command::AssistantContactSetTier(pill_proto::assistant::ContactSetTier { contact: noor.clone(), access })).unwrap();
    let tier = w.store.find::<pill_proto::Contact>(noor.as_str()).unwrap().unwrap().tier();
    let mut row = w.row(&w.home);
    row.assistant = Some(AssistantSession { session_context: SessionContext::MessageAssistant, contact_id: noor, contact_name: "Noor".into(), contact_tier: tier, line: "iMessage".into(), agent: false, stored: false, reads: false });
    row.reply_on = Some(pill_proto::ReplyOn { channel: "iMessage".into(), to: phone("+15550177"), last_id: Some("n-1".into()) });
    row
}

/// Only an owner's thread that is writable and runs on its machine may
/// reach the whole host (`StartTurn::host_access`): never a contact's
/// conversation, by its caller or its tag, a thread whose role only
/// reads, or one in an Isolated VM.
#[test]
fn only_an_owners_writable_thread_on_its_machine_reaches_the_host() {
    use crate::tools::AssistantCaller;
    let mut w = HiveWorld::new();
    let home = w.row(&w.home);
    let task = w.row(&w.task);
    let worker = AssistantCaller::Worker { drafts_outward: false };
    assert!(host_access_of(&AssistantCaller::Owner, &home, true, false, false), "the owner's assistant");
    assert!(host_access_of(&AssistantCaller::Work, &home, false, false, false), "a thread of work in Home");
    assert!(host_access_of(&worker, &task, false, false, false), "a project's worker");
    assert!(host_access_of(&AssistantCaller::Hive, &task, false, false, false), "a project's Hive");
    assert!(!host_access_of(&worker, &task, false, true, false), "a role that only reads");
    assert!(!host_access_of(&worker, &task, false, false, true), "in an Isolated VM");
    assert!(!host_access_of(&AssistantCaller::Owner, &home, true, false, true), "the owner's assistant, isolated");
    assert!(!host_access_of(&AssistantCaller::Contact(Default::default()), &home, false, false, false), "a contact's caller");
    let contact = contacts_conversation(&mut w, pill_proto::AccessChoice::preset(pill_proto::Tier::Trusted));
    assert!(is_contacts(&contact, false));
    assert!(!host_access_of(&AssistantCaller::Work, &contact, false, false, false), "a contact's conversation by its tag");
    assert!(!host_access_of(&AssistantCaller::Contact(Default::default()), &contact, false, false, false));
}

fn picture(id: &str) -> pill_proto::AttachmentMeta {
    pill_proto::AttachmentMeta { pages: None, encrypted: false,
        id: id.parse().unwrap(),
        sha256: "ab".repeat(32),
        size: 2048,
        mime: "image/png".into(),
        declared_mime: None,
        name: "photo.png".into(),
        class: pill_proto::AttachmentClass::Image,
        dims: Some((8, 8)),
        runs_at: None,
        path: "/p/uploads/photo.png".into(),
        derivatives: Vec::new(),
    }
}

fn on_line(via: &str, from: &str, id: Option<&str>, event: pill_proto::InboundEvent, files: Vec<pill_proto::AttachmentMeta>) -> ChannelSteer {
    ChannelSteer { via: Some(via.into()), via_id: id.map(str::to_owned), via_from: Some(phone(from)), via_group: None, via_event: event, attachments: files, keeps_reply: false, via_reply_to: None, via_reply_to_text: None, via_parts: Vec::new(), via_unproven: false, via_from_name: None, routine: None, sender_hold: None, local_key: false, attached: None, opened_file: false, sent_at: None }
}

fn late(id: &str, text: &str, by: Actor, channel: ChannelSteer) -> Late {
    Late { text: text.into(), mentions: Vec::new(), by, id: id.into(), channel }
}

fn in_group(handle: &str, who: GroupWho) -> GroupNote {
    GroupNote { group: "Climbing".into(), handle: handle.into(), who }
}

/// `hub.turn_started`'s refusal of where a turn was placed is said as the
/// refusal read before placing it says it: its lead dropped, no double
/// colon. Any other refusal is none of it.
#[test]
fn a_placement_refusal_is_told_without_its_lead() {
    let reason = format!("{}: {}", pill_record::TURN_PLACEMENT_REFUSED, pill_record::NO_PLACE_SEALED);
    assert_eq!(super::dispatch::placement_refusal(&reason), Some(pill_record::NO_PLACE_SEALED));
    assert_eq!(super::dispatch::placement_refusal("a turn that failed says why"), None);
}

/// P2-6 (`itm_01M9S6K6814NF6F8RGW6D67CNC`): what `CreateThread` tells a node
/// of the folders under its `threads/` a thread may use is its own and its
/// line's, up the line in order, never a thread unrelated to it nor one
/// across a sealed wall it does not see.
#[test]
fn a_threads_allowed_folders_are_its_own_and_its_lines_it_sees() {
    use pill_proto::command::{Command, CompartmentCreate, ProjectCreate, ProjectSetCompartment, ThreadCreate};
    use pill_proto::event::Output;
    use pill_proto::{Envelope, MemberId, ProjectId};
    use pill_record::{RecordStore, SqliteStore};
    use serde_json::json;

    let mut store = SqliteStore::in_memory().unwrap();
    let now = 1_800_000_000_000;
    let member: MemberId = store.init("A workspace", "The owner", now).unwrap();
    let me = Actor::Member { member };
    let mut n = 0;
    let mut apply = |store: &mut SqliteStore, by: &Actor, command: Command| -> Output {
        n += 1;
        match store.apply(&Envelope::new(format!("c{n}"), by.clone(), command), now) {
            Ok(applied) => applied.output,
            Err(rejected) => panic!("refused: {rejected:?}"),
        }
    };
    let created = |output: Output| -> ThreadId {
        match output {
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        }
    };
    let project_named = |name: &str| Command::ProjectCreate(ProjectCreate { id: None, name: name.into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None });
    let project: ProjectId = match apply(&mut store, &me, project_named("Film")) {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    let sealed: ProjectId = match apply(&mut store, &me, project_named("Client A")) {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    let wall = match apply(&mut store, &me, Command::CompartmentCreate(serde_json::from_value::<CompartmentCreate>(json!({ "name": "A", "sealed": true })).unwrap())) {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    apply(&mut store, &me, Command::ProjectSetCompartment(serde_json::from_value::<ProjectSetCompartment>(json!({ "project": sealed, "compartment": wall })).unwrap()));
    let thread = |value: serde_json::Value| Command::ThreadCreate(serde_json::from_value::<ThreadCreate>(value).unwrap());
    let tree = |of: &ThreadId| format!("~/.pill/node/threads/{of}/tree");

    let starter: ThreadId = IdGen::new().id(now + 1);
    created(apply(&mut store, &me, thread(json!({ "id": starter, "project": project, "title": "Fix", "folder": tree(&starter) }))));
    let helper = created(apply(&mut store, &me, thread(json!({ "project": project, "title": "Check", "origin": { "kind": "thread", "thread": starter }, "folder": tree(&starter) }))));
    let grandhelper = created(apply(&mut store, &me, thread(json!({ "project": project, "title": "Check again", "origin": { "kind": "thread", "thread": helper }, "folder": tree(&starter) }))));
    let stranger = created(apply(&mut store, &me, thread(json!({ "project": project, "title": "Unrelated" }))));
    let behind: ThreadId = IdGen::new().id(now + 2);
    created(apply(&mut store, &me, thread(json!({ "id": behind, "project": sealed, "title": "Client A", "folder": tree(&behind) }))));
    let across = created(apply(&mut store, &me, thread(json!({ "project": project, "title": "Check", "origin": { "kind": "thread", "thread": behind }, "folder": tree(&behind) }))));

    let allowed = |id: &ThreadId| allowed_threads_of(&store, &store.find::<Thread>(id.as_str()).unwrap().unwrap()).unwrap();
    assert_eq!(allowed(&starter), vec![starter.clone()], "a thread from no other: its own alone");
    assert_eq!(allowed(&helper), vec![helper.clone(), starter.clone()], "its own, then its starter's");
    assert_eq!(allowed(&grandhelper), vec![grandhelper.clone(), helper.clone(), starter.clone()], "up its whole line, in order");
    assert_eq!(allowed(&stranger), vec![stranger.clone()], "never a thread unrelated to it");
    assert_eq!(allowed(&across), vec![across.clone()], "never a starter across a sealed wall it does not see");
    for id in [&helper, &grandhelper, &across] {
        assert!(!allowed(id).contains(&stranger), "{id}");
    }
}

/// P2-1 (`itm_01M9S6K6814NF6F8RGW6D67CNC`, Step 3 audit): a thread's line of
/// folders follows its forks as well as the threads it comes from, held to
/// sealed walls; and a thread a member (or the hub) pointed at another
/// thread's own folder may use that thread's, wherever the node keeps its
/// data, only while it sees that thread, and never on an agent's word.
#[test]
fn a_threads_folders_follow_its_forks_and_a_members_named_folder_within_its_walls() {
    use pill_proto::command::{Command, CompartmentCreate, ProjectCreate, ProjectSetCompartment, ThreadCreate, ThreadFork, ThreadMove};
    use pill_proto::event::Output;
    use pill_proto::{Envelope, MemberId, ProjectId};
    use pill_record::{RecordStore, SqliteStore};
    use serde_json::json;

    let mut store = SqliteStore::in_memory().unwrap();
    let now = 1_800_000_000_000;
    let member: MemberId = store.init("A workspace", "The owner", now).unwrap();
    let me = Actor::Member { member };
    let mut n = 0;
    let mut apply = |store: &mut SqliteStore, by: &Actor, command: Command| -> Output {
        n += 1;
        match store.apply(&Envelope::new(format!("c{n}"), by.clone(), command), now) {
            Ok(applied) => applied.output,
            Err(rejected) => panic!("refused: {rejected:?}"),
        }
    };
    let created = |output: Output| -> ThreadId {
        match output {
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        }
    };
    let project_named = |name: &str| Command::ProjectCreate(ProjectCreate { id: None, name: name.into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None });
    let project: ProjectId = match apply(&mut store, &me, project_named("Film")) {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    let sealed: ProjectId = match apply(&mut store, &me, project_named("Client A")) {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    let wall = match apply(&mut store, &me, Command::CompartmentCreate(serde_json::from_value::<CompartmentCreate>(json!({ "name": "A", "sealed": true })).unwrap())) {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    apply(&mut store, &me, Command::ProjectSetCompartment(serde_json::from_value::<ProjectSetCompartment>(json!({ "project": sealed, "compartment": wall })).unwrap()));
    let thread = |value: serde_json::Value| Command::ThreadCreate(serde_json::from_value::<ThreadCreate>(value).unwrap());
    let fork = |of: &ThreadId| Command::ThreadFork(serde_json::from_value::<ThreadFork>(json!({ "thread": of })).unwrap());
    let tree = |of: &ThreadId| format!("~/.pill/node/threads/{of}/tree");
    let allowed = |store: &SqliteStore, id: &ThreadId| allowed_threads_of(store, &store.find::<Thread>(id.as_str()).unwrap().unwrap()).unwrap();

    let starter: ThreadId = IdGen::new().id(now + 1);
    created(apply(&mut store, &me, thread(json!({ "id": starter, "project": project, "title": "Fix", "folder": tree(&starter) }))));
    let helper = created(apply(&mut store, &me, thread(json!({ "project": project, "title": "Check", "origin": { "kind": "thread", "thread": starter }, "folder": tree(&starter) }))));
    let stranger = created(apply(&mut store, &me, thread(json!({ "project": project, "title": "Unrelated" }))));

    // (a) A fork of a helper working in its starter's folder: its own, the
    // helper's, then the starter's.
    let forked = created(apply(&mut store, &me, fork(&helper)));
    assert_eq!(store.find::<Thread>(forked.as_str()).unwrap().unwrap().folder.as_deref(), Some(tree(&starter).as_str()), "the premise: a fork works where its source does");
    assert_eq!(allowed(&store, &forked), vec![forked.clone(), helper.clone(), starter.clone()], "(a) a fork keeps its source's line");
    // A fork of that fork walks on up through both.
    let refork = created(apply(&mut store, &me, fork(&forked)));
    assert_eq!(allowed(&store, &refork), vec![refork.clone(), forked.clone(), helper.clone(), starter.clone()], "a fork of a fork too");

    // (c) A helper the fork starts takes on the fork's line.
    let forks_helper = created(apply(&mut store, &me, thread(json!({ "project": project, "title": "Check the fork", "origin": { "kind": "thread", "thread": forked }, "folder": tree(&starter) }))));
    assert_eq!(allowed(&store, &forks_helper), vec![forks_helper.clone(), forked.clone(), helper.clone(), starter.clone()], "(c) a fork's helper keeps the fork's line");

    // (b) A fork of a sealed thread, moved out of its wall: its source,
    // and the source's folder it still names, are on the far side.
    let behind: ThreadId = IdGen::new().id(now + 2);
    created(apply(&mut store, &me, thread(json!({ "id": behind, "project": sealed, "title": "Client A", "folder": tree(&behind) }))));
    let escaped = created(apply(&mut store, &me, fork(&behind)));
    apply(&mut store, &me, Command::ThreadMove(serde_json::from_value::<ThreadMove>(json!({ "thread": escaped, "project": project })).unwrap()));
    assert_eq!(store.find::<Thread>(escaped.as_str()).unwrap().unwrap().folder.as_deref(), Some(tree(&behind).as_str()), "the premise: it still names the sealed thread's folder");
    assert_eq!(allowed(&store, &escaped), vec![escaped.clone()], "(b) never a source across a sealed wall it does not see");
    // A helper it starts walks no further through the wall either (nor,
    // as the record reaches a fork of sealed work, to the fork itself).
    let escaped_helper = created(apply(&mut store, &me, thread(json!({ "project": project, "title": "Check", "origin": { "kind": "thread", "thread": escaped } }))));
    let line = allowed(&store, &escaped_helper);
    assert_eq!(line.first(), Some(&escaped_helper));
    assert!(!line.contains(&behind), "never the sealed source: {line:?}");

    // (d) A thread a member pointed at another thread's own folder, under
    // a node's data kept anywhere (`PILL_NODE_DATA`): that thread's, while
    // it sees it.
    for folder in [tree(&stranger), format!("/custom/pill-data/threads/{stranger}/tree"), format!("/srv/pill/threads/{stranger}")] {
        let pointed = created(apply(&mut store, &me, thread(json!({ "project": project, "title": "Look", "folder": folder }))));
        assert_eq!(allowed(&store, &pointed), vec![pointed.clone(), stranger.clone()], "(d) {folder}");
        // And a helper it starts keeps it, through its line.
        let pointed_helper = created(apply(&mut store, &me, thread(json!({ "project": project, "title": "Look too", "origin": { "kind": "thread", "thread": pointed } }))));
        assert_eq!(allowed(&store, &pointed_helper), vec![pointed_helper.clone(), pointed.clone(), stranger.clone()], "{folder}");
    }

    // (e) One a member pointed at a sealed thread's folder: never that.
    for folder in [tree(&behind), format!("/custom/pill-data/threads/{behind}/tree")] {
        let pointed = created(apply(&mut store, &me, thread(json!({ "project": project, "title": "Peek", "folder": folder }))));
        assert_eq!(allowed(&store, &pointed), vec![pointed.clone()], "(e) {folder}");
    }
    // Nor a thread named that the record does not have.
    let nobody: ThreadId = IdGen::new().id(now + 3);
    let pointed = created(apply(&mut store, &me, thread(json!({ "project": project, "title": "Nobody", "folder": format!("/custom/pill-data/threads/{nobody}") }))));
    assert_eq!(allowed(&store, &pointed), vec![pointed.clone()], "never one the record does not have");

    // (f) A thread an agent started (`origin` a thread) pointed at an
    // unrelated thread's folder: never that, its folder being no member's
    // word.
    let agents = created(apply(&mut store, &me, thread(json!({ "project": project, "title": "Wander", "origin": { "kind": "thread", "thread": starter }, "folder": format!("/custom/pill-data/threads/{stranger}/tree") }))));
    assert_eq!(allowed(&store, &agents), vec![agents.clone(), starter.clone()], "(f) an agent's word names no other thread's folder");

    for id in [&forked, &refork, &forks_helper, &escaped, &escaped_helper, &agents] {
        assert!(!allowed(&store, id).contains(&stranger), "{id}");
    }
}

/// The threads a folder names by their own folders in a node's state:
/// `threads/<id>` wherever the data is kept, an id that reads as a
/// thread's alone.
#[test]
fn a_folder_names_the_threads_whose_own_folders_it_is_in() {
    let id = ThreadId::parse("thr_01JD0000000000000000000005").unwrap();
    for folder in [format!("~/.pill/node/threads/{id}/tree"), format!("/custom/pill-data/threads/{id}"), format!("C:\\pill\\threads\\{id}\\tree"), format!("/a/threads/{id}/threads/{id}")] {
        assert_eq!(super::dispatch::folder_names_threads(&folder), vec![id.clone()], "{folder}");
    }
    for folder in ["~/work/film", "/data/threads", "/data/threads/not-a-thread/tree", "/data/mythreads/thr_01JD0000000000000000000005"] {
        assert!(super::dispatch::folder_names_threads(folder).is_empty(), "{folder}");
    }
}

/// Which threads get a git worktree of their own: those that edit in a
/// folder on a machine, but for one started to work in the folder itself;
/// and that never for one made in an Isolated VM.
#[test]
fn a_thread_that_edits_gets_a_worktree_unless_its_folder_is_its_own() {
    use super::dispatch::gets_worktree;
    for (in_sandbox, in_vm, folder, reads_only, shares_folder, gets) in [
        (false, false, true, false, false, true),
        (false, false, true, false, true, false),
        (false, true, true, false, false, true),
        (false, true, true, false, true, true),
        (false, true, true, true, true, false),
        (false, false, true, true, false, false),
        (false, false, false, false, false, false),
        (true, false, true, false, false, false),
        (true, false, true, false, true, false),
    ] {
        assert_eq!(gets_worktree(in_sandbox, in_vm, folder, reads_only, shares_folder), gets, "sandbox {in_sandbox}, VM {in_vm}, folder {folder}, reads only {reads_only}, its own {shares_folder}");
    }
}
