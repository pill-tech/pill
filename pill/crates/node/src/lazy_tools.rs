//! The input schemas of a thread's most used tools, said in its opening, for
//! a harness that keeps every tool server's schemas out of its model's view.
//!
//! Antigravity (`agy_acp_server`, measured on 1.3.0) loads every MCP tool
//! lazily: its model sees a tool's name and must read the tool's schema file
//! (`view_file`) before it calls the tool through `call_mcp_tool`. Nothing a
//! client sends can change that. ACP's `mcpServers`, and the SDK proto the
//! adapter turns them into, carry no eager flag; the harness's own
//! `force_all_tools_eager` and per-tool `eager` settings are never filled
//! from them, and a `tools.<name>.eager` key in `mcp_config.json` is dropped
//! by the adapter's parser. The split is not by count or size either: a
//! server with three tools is as lazy as one with three hundred. So on its
//! first turn the model spent 13 to 21 seconds reading the `pill` tools'
//! schema files before its first call.
//!
//! With a tool's input schema already in its context the model calls the
//! tool at once (measured: no `view_file` at all, a first turn of 10.5 s
//! where it took 27.4 s). So the opening of such a harness's thread names the
//! input schemas of the tools a turn reaches for first, read from the
//! thread's own list (what the tool server serves, never a copy that could
//! drift), within a budget. A tool the thread is not offered is left out; a
//! tool whose schema is larger than [`PER_TOOL_MAX`] stays lazy. To a Hive,
//! a schema over 2 KB is said slim (every field, type, word and choice,
//! without an optional field's words: [`said_schema`]), so its `item_file`
//! fits beside every everyday tool; every smaller one, and every schema
//! said to Home, the owner's assistant or a worker, is said byte for byte.

use pill_proto::command::Core;
use pill_proto::wire::ToolSpec;

/// The harnesses that keep their model from seeing tool schemas until it
/// reads them.
const LAZY_HARNESSES: [&str; 1] = ["antigravity"];

/// More harnesses that load tool schemas lazily, comma separated: for one
/// found to do so after this node was built, without a new build.
///
/// Only for a harness whose model calls MCP tools through `call_mcp_tool`
/// (as Antigravity's does): the opening it adds tells the model to call
/// that, by name. Never set it for `claude-code` or `codex`, whose models
/// see every tool's schema already and call tools by their own names: their
/// first turn would carry some 16 KB of schemas it does not need, and an
/// instruction to call a tool that does not exist.
pub const LAZY_HARNESSES_ENV: &str = "PILL_LAZY_TOOL_HARNESSES";

/// A tool whose input schema is larger than this, in compact JSON, is left
/// for the model to read: it would cost more of every opening than it saves.
pub const PER_TOOL_MAX: usize = pill_proto::command::LAZY_PER_TOOL_MAX;

/// The most the schemas in one opening may take, in compact JSON.
pub const BUDGET: usize = pill_proto::command::LAZY_BUDGET;

/// Pi registers a large tool server as two meta-tools (`pill_search_tools`
/// and `pill_call_tool`): its model then searches before every first call.
/// These tools are registered beside them as tools of their own, by their
/// bare names, within this budget (each tool's name, description and input
/// schema as compact JSON, as Pi registers them).
pub const PI_EAGER_BUDGET: usize = pill_proto::command::PI_EAGER_BUDGET;

/// A tool larger than this (name, description and input schema) stays
/// behind Pi's meta-tools.
pub const PI_EAGER_PER_TOOL_MAX: usize = pill_proto::command::PI_EAGER_PER_TOOL_MAX;

/// The most tools Pi registers eagerly.
pub const PI_EAGER_MAX_TOOLS: usize = pill_proto::command::PI_EAGER_MAX_TOOLS;

/// The hub's own meta-tools. Pi's bridge never registers either by its bare
/// name: it reaches them only through its own two meta-tools (`mcp.mjs`,
/// `HUB_META`, Hill-Climb 6A), and Pi's normalizer maps only the tools
/// registered bare. So neither is named in `PI_MCP_EAGER_TOOLS`, nor takes
/// any of [`PI_EAGER_BUDGET`] or [`PI_EAGER_MAX_TOOLS`].
const PI_HUB_META: [&str; 2] = ["tool_find", "tool_run"];

/// Tools [`pi_eager_tools`] never picks, whatever their size: their first
/// call goes through Pi's meta-tools. `thread_create` ranks ahead of the
/// board and channel tools and would take the room of several of them;
/// `item_file`, slim enough since Hill-Climb 5B, would too.
/// Apart from [`PI_HUB_META`], as the bridge does register these bare from
/// a list within [`PI_DEFER_THRESHOLD`] ([`pi_bare_tools`]).
const PI_EAGER_SKIP: [&str; 2] = ["thread_create", "item_file"];

/// The tools a Pi thread is given as its own (`PI_MCP_EAGER_TOOLS`), in
/// [`pi_rank`]'s order for the thread's [`tier`] (`in_project`: its turn
/// names a project): in a project Pi's own first
/// (`pill_proto::command::PI_FIRST_REACHED`), then as [`rank`] has them: the
/// tools that tier reaches for first, then the core lists, smallest first
/// within each. What [`note_rank`] adds to that for an opening (a check-in's
/// own first tools, the spare room's) is not Pi's. Never `tool_find` or
/// `tool_run` ([`PI_HUB_META`]), nor `thread_create` or `item_file`
/// ([`PI_EAGER_SKIP`]). A tool [`rank`]ed none, or over
/// [`PI_EAGER_PER_TOOL_MAX`], is skipped; so is one that would pass what is
/// left of [`PI_EAGER_BUDGET`], and a smaller one after it may still fit.
/// The list stops at [`PI_EAGER_MAX_TOOLS`].
/// Each tool's size is what Pi registers: its name, description and input
/// schema as compact JSON.
pub fn pi_eager_tools(in_project: bool, tools: &[ToolSpec]) -> Vec<String> {
    let tier = tier(in_project, tools);
    let mut ranked: Vec<((u8, usize), usize, &str)> = Vec::new();
    for tool in tools {
        if PI_HUB_META.contains(&tool.name.as_str()) || PI_EAGER_SKIP.contains(&tool.name.as_str()) {
            continue;
        }
        let Some(at) = pi_rank(&tool.name, tier) else { continue };
        if ranked.iter().any(|(_, _, name)| *name == tool.name) {
            continue;
        }
        let registered = serde_json::json!({ "name": tool.name, "description": tool.description, "inputSchema": crate::tools::input_schema(tool) });
        let size = serde_json::to_vec(&registered).map(|bytes| bytes.len()).unwrap_or(usize::MAX);
        if size > PI_EAGER_PER_TOOL_MAX {
            continue;
        }
        ranked.push((at, size, tool.name.as_str()));
    }
    ranked.sort();
    let mut out: Vec<String> = Vec::new();
    let mut used = 0usize;
    for (_, size, name) in ranked {
        if out.len() >= PI_EAGER_MAX_TOOLS {
            break;
        }
        if used + size > PI_EAGER_BUDGET {
            continue;
        }
        used += size;
        out.push(name.to_owned());
    }
    out
}

/// How many tools the Pi bridge registers one by one before it keeps them
/// behind its two meta-tools (mcp.mjs's default `deferThreshold`).
pub const PI_DEFER_THRESHOLD: usize = 16;

/// The tools a Pi thread's bridge registers by their bare names, named to
/// it and to Pi's normalizer (`PI_MCP_EAGER_TOOLS`): with at most
/// [`PI_DEFER_THRESHOLD`] tools every one but `tool_find` and `tool_run`
/// (the bridge registers the rest directly, `registerListed`), else
/// [`pi_eager_tools`] for the thread's [`tier`] (`in_project`: its turn
/// names a project).
pub fn pi_bare_tools(in_project: bool, tools: &[ToolSpec]) -> Vec<String> {
    if tools.len() <= PI_DEFER_THRESHOLD {
        return tools.iter().filter(|tool| !PI_HUB_META.contains(&tool.name.as_str())).map(|tool| tool.name.clone()).collect();
    }
    pi_eager_tools(in_project, tools)
}

/// Whether a harness loads tool schemas only when its model reads them.
pub fn lazy(harness: &str) -> bool {
    lazy_with(harness, std::env::var(LAZY_HARNESSES_ENV).ok().as_deref())
}

/// Whether a harness loads tool schemas lazily, with `more` as
/// [`LAZY_HARNESSES_ENV`] would say it (none: not set).
fn lazy_with(harness: &str, more: Option<&str>) -> bool {
    let harness = harness.trim();
    if harness.is_empty() {
        return false;
    }
    LAZY_HARNESSES.contains(&harness)
        || more.is_some_and(|more| more.split(',').any(|name| name.trim() == harness))
}

/// The tier an opening is told for, by where the thread is and what it
/// may do: outside every project, Home; in one, the Hive's when it is
/// offered the Hive's marker (`pill_proto::command::HIVE_TIER_MARKER`,
/// Hive core on both surfaces and never a worker's), else a worker's. Not
/// `thread_create`: a worker may start its own helpers too. Read from the
/// turn (`StartTurn::project`) and the thread's own list, never from a list
/// of thread kinds kept here.
pub fn tier(in_project: bool, tools: &[ToolSpec]) -> Core {
    let hive = pill_proto::command::HIVE_TIER_MARKER.replace('.', "_");
    if !in_project {
        Core::Home
    } else if tools.iter().any(|tool| tool.name == hive) {
        Core::Hive
    } else {
        Core::Worker
    }
}

/// How early a tool's schema is said to a thread of `tier`, by what the
/// record declares of it, with its place within its rank: `tool_find` and
/// `tool_run` first (on the tiered surface they reach every other tool);
/// then the tools that tier reaches for first
/// (`pill_proto::command::first_reached`), in that order; then a project
/// thread's core tools by tier, the flat-only ones, the Hive's core and
/// Home's (`COMMAND_CORE`, `READ_CORE`, `FLAT_ONLY`). A thread outside
/// every project is never told a project's core tools (its items, board
/// and wiki): it has none, so only the flat-only ones and Home's follow.
/// None for a tool none of them names: it stays lazy, as rarely reached
/// for, but where a tiered opening has room to spare ([`note_rank`]). Never
/// a list of names kept here: the thread's own list and the record's
/// declarations say it all, so a list on either surface is told the same
/// first tools.
fn rank(name: &str, tier: Core) -> Option<(u8, usize)> {
    use pill_proto::command::{first_reached, COMMAND_CORE, FLAT_ONLY};
    use pill_proto::reads::READ_CORE;
    if let Some(at) = PI_HUB_META.iter().position(|meta| *meta == name) {
        return Some((0, at));
    }
    let named = |declared: &str| declared.replace('.', "_") == name;
    if let Some(at) = first_reached(tier).iter().position(|declared| named(declared)) {
        return Some((1, at));
    }
    let core = COMMAND_CORE.iter().chain(READ_CORE).find(|(declared, _)| named(declared)).map(|(_, core)| *core);
    let flat = FLAT_ONLY.iter().any(|declared| named(declared));
    let rank = match (tier, core) {
        (Core::Home, Some(Core::Home)) => 3,
        (Core::Home, _) if flat => 2,
        (Core::Home, _) => return None,
        (_, Some(Core::Worker)) => 2,
        _ if flat => 3,
        (_, Some(Core::Hive)) => 4,
        (_, Some(Core::Home)) => 5,
        (_, None) => return None,
    };
    Some((rank, 0))
}

/// [`rank`] as Pi's bare tools are ranked: in a project, Pi's own first
/// (`pill_proto::command::PI_FIRST_REACHED`) before every other. The
/// meta-tools' rank is free for them: Pi is never named those.
fn pi_rank(name: &str, tier: Core) -> Option<(u8, usize)> {
    let own = pill_proto::command::PI_FIRST_REACHED.iter().position(|declared| declared.replace('.', "_") == name);
    match own.filter(|_| tier != Core::Home) {
        Some(at) => Some((0, at)),
        None => rank(name, tier),
    }
}

/// What a tiered opening in a project says first of the tools [`rank`]
/// names none of ([`note_rank`]), in this order: the ones a wiki review
/// reaches for most, so growth elsewhere drops a rarer tool before them;
/// then the one that runs a command-line integration (never listed to a wiki
/// review), so that in a cloud sandbox the smaller preview and file tools a
/// Hive or a worker is listed there never take its room.
const TIERED_FILL_HEAD: [&str; 7] = ["wiki_write", "wiki_verify", "items_closed", "wiki_split", "wiki_archive", "wiki_asset_list", "integration_exec"];

/// All a tiered opening outside every project says of the tools [`rank`]
/// names none of ([`note_rank`]), in this order: the two that run a
/// command-line integration and say how. Named one by one, so no project's
/// item, board or wiki tool, nor any other it is listed, is ever said there.
const HOME_FILL: [&str; 2] = ["integration_exec", "integration_catalog"];

/// [`rank`] as an opening ranks a tool ([`note`]), never as Pi's bare tools
/// are: on a tiered list (`tiered`: it holds `tool_find`) a Hive's check-in
/// is told its own first tools
/// (`pill_proto::command::HIVE_CHECK_IN_FIRST_REACHED`) just before
/// `HIVE_CHECK_IN_BEFORE`, in their order. Only a check-in's tiered list
/// holds them; a full one holds them for every Hive, so there they stay
/// lazy. Every other tool keeps [`rank`]'s order.
///
/// A tool [`rank`] names none of fills what a tiered opening in a project
/// leaves of [`BUDGET`], after every ranked one, so it never takes one's
/// room: [`TIERED_FILL_HEAD`] in its order, then the rest, smallest first
/// ([`note`]'s own order within a rank). A tiered list is short and picked
/// for its thread, so whatever it holds is worth the spare room; a full one
/// is the whole catalog. Home's tiered opening is filled with [`HOME_FILL`]
/// alone, after every ranked one too.
fn note_rank(name: &str, tier: Core, tiered: bool) -> Option<(u8, usize, usize)> {
    use pill_proto::command::{HIVE_CHECK_IN_BEFORE, HIVE_CHECK_IN_FIRST_REACHED, HIVE_FIRST_REACHED};
    let last = HIVE_CHECK_IN_FIRST_REACHED.len();
    if tier == Core::Hive
        && tiered
        && let Some(at) = HIVE_CHECK_IN_FIRST_REACHED.iter().position(|declared| declared.replace('.', "_") == name)
    {
        let before = HIVE_FIRST_REACHED.iter().position(|declared| *declared == HIVE_CHECK_IN_BEFORE).unwrap_or(HIVE_FIRST_REACHED.len());
        return Some((1, before, at));
    }
    if let Some((rank, at)) = rank(name, tier) {
        return Some((rank, at, last));
    }
    if tiered && tier == Core::Home {
        return HOME_FILL.iter().position(|head| *head == name).map(|at| (6, 0, at));
    }
    if !(tiered && matches!(tier, Core::Hive | Core::Worker)) {
        return None;
    }
    Some(match TIERED_FILL_HEAD.iter().position(|head| *head == name) {
        Some(at) => (6, 0, at),
        None => (7, 0, last),
    })
}

/// A tool's input schema as an opening of a thread of `tier` says it, in
/// compact JSON, and whether it was said slim: the schema `tools/list`
/// serves for it (so the two never differ), or, to a Hive alone and when
/// that is larger than
/// [`LAZY_SLIM_OVER`](pill_proto::command::LAZY_SLIM_OVER), its slim form
/// (`pill_proto::command::lazy_slim`: every field, type, word and choice,
/// without an optional field's words). One that size or smaller, and every
/// one said to Home, the owner's assistant or a worker, is said byte for
/// byte as served.
fn said_schema(tool: &ToolSpec, tier: Core) -> Option<(String, bool)> {
    use pill_proto::command::{lazy_slim, LAZY_SLIM_OVER};
    let input = crate::tools::input_schema(tool);
    let served = serde_json::to_string(&input).ok()?;
    if tier != Core::Hive || served.len() <= LAZY_SLIM_OVER {
        return Some((served, false));
    }
    let slim = serde_json::to_string(&lazy_slim(&input)).ok()?;
    Some(if slim.len() < served.len() { (slim, true) } else { (served, false) })
}

/// A tool whose schema an opening may say.
struct Candidate<'a> {
    /// Its place in the server's list.
    at: usize,
    name: &'a str,
    /// Its input schema, as [`said_schema`] says it.
    input: String,
    slim: bool,
    rank: (u8, usize, usize),
}

/// What an opening says of the thread's tools for a harness that loads them
/// lazily: the input schemas of the tools a thread of its [`tier`] reaches
/// for first (`in_project`: the turn names its project), read from the
/// thread's own list (`tools`, as the tool server lists it), within
/// [`BUDGET`], each as [`said_schema`] says it (a Hive's large one slim). Picked by
/// [`note_rank`] and, among the core lists, smallest first, so a large schema
/// never keeps several small everyday ones out; one over [`PER_TOOL_MAX`],
/// ranked none by [`note_rank`], or one its tier's opening never says
/// ([`note_lazy_for`](pill_proto::command::note_lazy_for): nothing of a
/// contact's), stays lazy. Said in the order the server lists them.
/// On the tiered surface (the list holds `tool_find`), `tool_find`'s index
/// of the thread's other tools is said too, so the model knows what it may
/// find without reading a schema file. None for any other harness, or when
/// nothing is said.
pub fn note(harness: &str, server: &str, in_project: bool, tools: &[ToolSpec]) -> Option<String> {
    if !lazy(harness) {
        return None;
    }
    let tier = tier(in_project, tools);
    let tiered = tools.iter().any(|tool| tool.name == "tool_find");
    let stays_lazy = pill_proto::command::note_lazy_for(tier, tools.iter().map(|tool| tool.name.as_str()));
    let mut schemas: Vec<Candidate> = Vec::new();
    for (at, tool) in tools.iter().enumerate() {
        if stays_lazy.iter().any(|declared| declared.replace('.', "_") == tool.name) {
            continue;
        }
        let Some(rank) = note_rank(&tool.name, tier, tiered) else { continue };
        let (input, slim) = said_schema(tool, tier)?;
        if input.len() <= PER_TOOL_MAX {
            schemas.push(Candidate { at, name: &tool.name, input, slim, rank });
        }
    }
    let mut order: Vec<usize> = (0..schemas.len()).collect();
    order.sort_by_key(|&i| (schemas[i].rank, schemas[i].input.len(), schemas[i].at));
    let mut used = 0usize;
    let mut picked: Vec<usize> = Vec::new();
    for i in order {
        let size = schemas[i].input.len();
        if used + size > BUDGET {
            continue;
        }
        used += size;
        picked.push(i);
    }
    picked.sort_unstable();
    let lines: Vec<String> = picked.iter().map(|&i| format!("- `{}`: {}", schemas[i].name, schemas[i].input)).collect();
    let slim = picked.iter().any(|&i| schemas[i].slim);
    let index = tools.iter().find(|tool| tool.name == "tool_find").map(|find| find.description.trim()).filter(|said| !said.is_empty());
    let mut said = Vec::new();
    if !lines.is_empty() {
        let words = if slim { " (the largest without their optional fields' words, which their schema files say)" } else { "" };
        said.push(format!(
            "Complete input schemas of your most used `{server}` tools{words}: call them with `call_mcp_tool` (server `{server}`) directly, without reading their schema files.\n{}",
            lines.join("\n")
        ));
    }
    if let Some(index) = index {
        said.push(format!("What `tool_find` says, with the index of your other `{server}` tools (run one with `tool_run`):\n{index}"));
    }
    (!said.is_empty()).then(|| said.join("\n\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool(name: &str, input: serde_json::Value) -> ToolSpec {
        ToolSpec {
            name: name.into(),
            description: format!("{name} does a thing."),
            input,
            ..ToolSpec::default()
        }
    }

    /// Read without the environment this test runs in, so an exported
    /// `PILL_LAZY_TOOL_HARNESSES` never changes what it finds.
    #[test]
    fn only_a_lazy_harness_is_told() {
        let others = ["claude-code", "codex", "pi", "opencode", "grok", ""];
        assert!(lazy_with("antigravity", None));
        assert!(lazy_with(" antigravity ", Some("")));
        for harness in others {
            assert!(!lazy_with(harness, None), "{harness}");
        }
        // One named in the variable is lazy too; the rest stay as they are.
        assert!(lazy_with("pi", Some("grok, pi")));
        assert!(lazy_with("grok", Some("grok, pi")));
        for harness in ["claude-code", "codex", "opencode", ""] {
            assert!(!lazy_with(harness, Some("grok, pi")), "{harness}");
        }
        assert!(!lazy_with("", Some(",")), "an empty name is never lazy");
    }

    #[test]
    fn says_the_schemas_the_server_serves_in_its_order_everyday_ones_first() {
        let slug = json!({"type": "object", "properties": {"slug": {"type": "string"}}, "required": ["slug"]});
        let reg = json!({"type": "object", "properties": {"title": {"type": "string"}}});
        // Listed as a tool server lists them: an everyday tool, one no tier
        // holds as core, another everyday one.
        let tools = vec![
            tool("wiki_read", slug.clone()),
            tool("node_pair", json!({})),
            tool("item_claim", reg.clone()),
        ];
        let said = note("antigravity", "pill", true, &tools).unwrap();
        let wiki_at = said.find("`wiki_read`").unwrap();
        let reg_at = said.find("`item_claim`").unwrap();
        assert!(wiki_at < reg_at, "in the server's order: {said}");
        assert!(said.contains(&serde_json::to_string(&slug).unwrap()));
        assert!(said.contains(&serde_json::to_string(&reg).unwrap()));
        // A tool no core list holds stays lazy, whatever the room.
        assert!(!said.contains("`node_pair`"));
        assert!(said.contains("`call_mcp_tool` (server `pill`)"));
        // With room for two, a worker's core tools win over the Hive's,
        // even a smaller one.
        let spare = |n: usize| json!({"type": "object", "description": "q".repeat(n)});
        let tight = vec![tool("board_task_create", spare(5_400)), tool("item_stuck", spare(5_500)), tool("thread_answer_peer", spare(5_500))];
        let said = note("antigravity", "pill", true, &tight).unwrap();
        assert!(said.contains("`item_stuck`") && said.contains("`thread_answer_peer`") && !said.contains("`board_task_create`"), "{said}");
    }

    #[test]
    fn a_tool_the_thread_lacks_is_left_out() {
        // A worker's list: no ask_raise, no thread_create.
        let tools = vec![tool("item_claim", json!({"type": "object"}))];
        let said = note("antigravity", "pill", true, &tools).unwrap();
        assert!(said.contains("`item_claim`"));
        assert!(!said.contains("ask_raise") && !said.contains("thread_create"));
        assert_eq!(note("antigravity", "pill", true, &[]), None);
    }

    #[test]
    fn large_schemas_stay_lazy_and_the_budget_holds() {
        let big = json!({"type": "object", "description": "x".repeat(PER_TOOL_MAX)});
        let mid = |n: usize| json!({"type": "object", "description": "y".repeat(n)});
        let mut tools = vec![tool("ask_raise", big)];
        // Ten everyday tools at a third of the budget: three fit, no more.
        for name in ["item_claim", "item_renew", "item_close", "item_stuck", "board_post", "board_reply", "board_read", "wiki_read", "wiki_write", "thread_register"] {
            tools.push(tool(name, mid(BUDGET / 3 - 64)));
        }
        let said = note("antigravity", "pill", true, &tools).unwrap();
        assert!(!said.contains("`ask_raise`"));
        assert_eq!(
            said.lines().filter(|line| line.starts_with("- `")).count(),
            3,
            "{said}"
        );
        let schemas: usize = said
            .lines()
            .filter_map(|line| line.split_once("`: "))
            .map(|(_, input)| input.len())
            .sum();
        assert!(schemas <= BUDGET);
    }

    #[test]
    fn a_tool_with_no_schema_takes_any_object() {
        // As `tools/list` serves it: null, or anything but an object.
        let said = note(
            "antigravity",
            "pill",
            true,
            &[
                tool("board_read", serde_json::Value::Null),
                tool("board_post", json!("text")),
            ],
        )
        .unwrap();
        assert!(
            said.contains(r#"- `board_read`: {"type":"object"}"#),
            "{said}"
        );
        assert!(
            said.contains(r#"- `board_post`: {"type":"object"}"#),
            "{said}"
        );
    }

    fn sized(name: &str, bytes: usize) -> ToolSpec {
        let mut spec = tool(name, json!({"type": "object"}));
        let base = serde_json::to_vec(&json!({ "name": spec.name, "description": spec.description, "inputSchema": spec.input })).unwrap().len();
        spec.description.push_str(&"d".repeat(bytes.saturating_sub(base)));
        spec
    }

    /// The tools a Pi thread in a project is given first, as the record
    /// declares them: none it is never given eagerly ([`PI_EAGER_SKIP`]).
    fn first_reached() -> Vec<String> {
        let first: Vec<String> = pill_proto::command::PI_FIRST_REACHED.iter().map(|name| name.replace('.', "_")).filter(|name| !PI_EAGER_SKIP.contains(&name.as_str())).collect();
        assert!(first.len() >= PI_EAGER_MAX_TOOLS, "too few to fill every slot: {}", first.len());
        first
    }

    #[test]
    fn pi_is_given_its_first_tools_eagerly_from_a_flat_catalog() {
        let tools: Vec<ToolSpec> = ["node_pair", "board_read", "thread_register", "wiki_read", "item_claim"].iter().map(|name| tool(name, json!({"type": "object"}))).collect();
        // In the order a turn reaches for them; a tool no list ranks left out.
        assert_eq!(pi_eager_tools(true, &tools), ["item_claim", "thread_register", "board_read", "wiki_read"]);
        assert!(pi_eager_tools(true, &[]).is_empty());
    }

    #[test]
    fn a_small_list_is_named_whole_for_pi_to_register_bare() {
        // At most 16 tools: the bridge registers each directly, so each is
        // named, ranked or not; never the hub's meta-tools, which it keeps
        // behind its own two (`registerListed`).
        let small: Vec<ToolSpec> = ["tool_find", "tool_run", "node_pair"].iter().map(|name| tool(name, json!({"type": "object"}))).collect();
        assert_eq!(pi_bare_tools(true, &small), ["node_pair"]);
        assert_eq!(pi_bare_tools(false, &small), ["node_pair"]);
        // More: only the eager ones.
        let mut large: Vec<ToolSpec> = (0..PI_DEFER_THRESHOLD).map(|n| tool(&format!("other_{n}"), json!({"type": "object"}))).collect();
        large.push(tool("board_read", json!({"type": "object"})));
        assert_eq!(pi_bare_tools(true, &large), ["board_read"]);
    }

    /// What Pi registers for a tool: its name, description and input
    /// schema as compact JSON (as [`pi_eager_tools`] measures it).
    fn pi_size(spec: &ToolSpec) -> usize {
        serde_json::to_vec(&json!({ "name": spec.name, "description": spec.description, "inputSchema": crate::tools::input_schema(spec) })).unwrap().len()
    }

    fn pi_used(tools: &[ToolSpec], eager: &[String]) -> usize {
        eager.iter().map(|name| pi_size(tools.iter().find(|tool| &tool.name == name).unwrap())).sum()
    }

    /// The hub's meta-tools are never named to Pi: its bridge keeps them
    /// behind its own two (`mcp.mjs`, `HUB_META`), so they take neither
    /// budget nor a slot.
    #[test]
    fn pi_never_names_the_hubs_meta_tools_and_they_cost_nothing() {
        let tools: Vec<ToolSpec> = ["thread_register", "tool_run", "board_read", "tool_find"].iter().map(|name| tool(name, json!({"type": "object"}))).collect();
        assert_eq!(pi_eager_tools(true, &tools), ["thread_register", "board_read"]);
        // No bytes: with the meta-tools near the per-tool cap, four
        // everyday tools at the cap still fill the whole budget.
        let first = first_reached();
        let mut tools = vec![sized("tool_find", PI_EAGER_PER_TOOL_MAX - 72), sized("tool_run", PI_EAGER_PER_TOOL_MAX - 72)];
        tools.extend(first[..4].iter().map(|name| sized(name, PI_EAGER_PER_TOOL_MAX)));
        let eager = pi_eager_tools(true, &tools);
        assert_eq!(eager, first[..4]);
        assert_eq!(pi_used(&tools, &eager), PI_EAGER_BUDGET);
        // No slots: sixteen everyday tools beside them are all named.
        let mut tools = vec![sized("tool_find", 100), sized("tool_run", 100)];
        tools.extend(first[..PI_EAGER_MAX_TOOLS].iter().map(|name| sized(name, 100)));
        assert_eq!(pi_eager_tools(true, &tools), first[..PI_EAGER_MAX_TOOLS]);
        // On every tier and surface, large list or small.
        for tier in [Core::Worker, Core::Hive, Core::Home] {
            for in_project in [true, false] {
                // The whole list, and one within the threshold (registered whole).
                for list in [live_tiered(tier), live_tiered(tier).into_iter().take(PI_DEFER_THRESHOLD).collect()] {
                    let bare = pi_bare_tools(in_project, &list);
                    assert!(!bare.iter().any(|name| name == "tool_find" || name == "tool_run"), "{tier:?} {in_project}: {bare:?}");
                }
            }
        }
    }

    /// One tool over what is left of the budget is passed over, not the
    /// end of the list: smaller ones ranked after it still fill the room.
    #[test]
    fn pi_passes_over_a_tool_too_large_for_the_room_left() {
        let first = first_reached();
        let mut tools: Vec<ToolSpec> = first[..4].iter().map(|name| sized(name, 2_900)).collect();
        // 688 bytes left: the fifth (1 KB) does not fit, the sixth does.
        tools.push(sized(&first[4], 1_000));
        tools.push(sized(&first[5], 600));
        let eager = pi_eager_tools(true, &tools);
        let mut want: Vec<String> = first[..4].to_vec();
        want.push(first[5].clone());
        assert_eq!(eager, want);
        assert!(pi_used(&tools, &eager) <= PI_EAGER_BUDGET);
    }

    /// A Pi Hive (its turn names a project, its list holds the Hive's
    /// marker) is given Pi's own first tools, then the Hive's in the room
    /// left: its helpers told, its items, the board it coordinates on, the
    /// record and the wiki are bare within the budget. Hill-Climb 5B put
    /// `item_hold` among them, at the cost of the peer questions.
    #[test]
    fn a_pi_hive_is_given_its_own_first_tools() {
        let tools = live_tiered(Core::Hive);
        assert!(tools.len() > PI_DEFER_THRESHOLD);
        let bare = pi_bare_tools(true, &tools);
        for name in ["thread_send", "record_rows", "wiki_read", "item_claim", "item_close", "item_renew", "board_read", "board_post"] {
            assert!(bare.iter().any(|got| got == name), "{name}: {bare:?}");
        }
        // In Pi's own order, then the Hive's (`thread_create` and
        // `item_file` are never picked: `PI_EAGER_SKIP`).
        assert_eq!(bare, ["thread_send", "item_claim", "item_close", "board_post", "record_rows", "board_read", "wiki_read", "item_hold", "board_reply", "item_renew"]);
        // What `item_hold` costs: a peer asked or answered goes through Pi's
        // own two, where the hub's live list named `thread_ask_peer` before 5B.
        for given_up in ["thread_ask_peer", "thread_answer_peer"] {
            assert!(!bare.iter().any(|got| got == given_up), "{given_up}: {bare:?}");
        }
        assert!(bare.len() <= PI_EAGER_MAX_TOOLS);
        assert!(pi_used(&tools, &bare) <= PI_EAGER_BUDGET, "{}", pi_used(&tools, &bare));
        // A worker's list is ranked in Pi's order too (its tiered list is
        // within the threshold, so registered whole).
        let worker = live_tiered(Core::Worker);
        assert!(worker.len() <= PI_DEFER_THRESHOLD);
        assert_eq!(pi_bare_tools(true, &worker).len(), worker.len() - 2, "all but the meta-tools");
        let ranked = pi_eager_tools(true, &worker);
        assert_eq!(ranked.first().map(String::as_str), Some("item_claim"), "{ranked:?}");
    }

    /// A Pi thread outside every project is ranked in Home's order and is
    /// never named a project's items, board or wiki.
    #[test]
    fn a_pi_home_thread_is_given_homes_first_tools_and_no_projects() {
        let tools = live_tiered(Core::Home);
        assert!(tools.len() > PI_DEFER_THRESHOLD);
        let bare = pi_bare_tools(false, &tools);
        for name in ["thread_send", "record_rows", "channel_send", "project_create", "discussion_create"] {
            assert!(bare.iter().any(|got| got == name), "{name}: {bare:?}");
        }
        assert_eq!(&bare[..3], ["thread_send", "record_rows", "channel_send"], "{bare:?}");
        for project in ["item_claim", "item_close", "item_renew", "item_stuck", "item_file", "board_post", "board_read", "board_reply", "board_task_create", "board_task_move", "wiki_read", "thread_ask_peer", "thread_answer_peer", "outcome_propose"] {
            assert!(!bare.iter().any(|got| got == project), "{project}: {bare:?}");
        }
        assert!(pi_used(&tools, &bare) <= PI_EAGER_BUDGET, "{}", pi_used(&tools, &bare));
        // The same list in a project is a Hive's (it holds the marker), and
        // its board and wiki are named.
        let hive = pi_bare_tools(true, &tools);
        assert!(hive.iter().any(|got| got == "wiki_read") && hive.iter().any(|got| got == "board_read"), "{hive:?}");
    }

    /// `item_file`, slim enough to be registered bare, stays behind Pi's
    /// meta-tools however much room is left.
    #[test]
    fn pi_is_never_given_item_file_eagerly() {
        for tools in [live_tiered(Core::Hive), live_full(Core::Hive), vec![sized("item_file", 100), sized("board_read", 100)]] {
            assert!(tools.iter().any(|tool| tool.name == "item_file" && pi_size(tool) <= PI_EAGER_PER_TOOL_MAX));
            let eager = pi_eager_tools(true, &tools);
            assert!(!eager.is_empty() && !eager.iter().any(|name| name == "item_file"), "{eager:?}");
        }
    }

    /// Pi is never given `thread_create` eagerly on any tier, however small
    /// it gets, so it never takes the room of the board and channel tools
    /// ranked after it; a list within the threshold, which the bridge
    /// registers whole, still names it, and a lazy harness's opening still
    /// says its schema. On a worker's full list `project_check_in_state` and
    /// `threads_index`, which Pi ranks ahead of them, leave no room for
    /// `board_read`, `wiki_read`, `item_hold` or `item_renew`: those are
    /// behind Pi's meta-tools, as the hub's own schemas say too
    /// (`tool_budgets.rs`, `pi_eager_tools_keep_the_board_and_channels_bare`).
    /// `board_list_channels` takes the room the nine leave only while it fits,
    /// so, as there, `WORKER` does not name it.
    #[test]
    fn pi_is_never_given_thread_create_eagerly_however_small() {
        const HIVE: &[&str] = &["thread_send", "record_rows", "wiki_read", "item_claim", "item_close", "item_renew", "board_read", "board_post", "board_reply"];
        const HOME: &[&str] = &["thread_send", "record_rows", "channel_send", "project_create", "discussion_create", "channel_unsend", "channel_edit", "channel_react"];
        const WORKER: &[&str] = &["thread_send", "item_claim", "item_close", "board_post", "record_rows", "job_output", "thread_register", "project_check_in_state", "threads_index"];
        for (at, in_project, wanted) in [(Core::Hive, true, HIVE), (Core::Home, false, HOME), (Core::Worker, true, WORKER)] {
            // A worker's tiered list has no `thread_create`: its full one.
            let live = if at == Core::Worker { live_full(at) } else { live_tiered(at) };
            assert_eq!(tier(in_project, &live), at);
            let mut tiny = live.clone();
            *tiny.iter_mut().find(|tool| tool.name == "thread_create").unwrap() = sized("thread_create", 100);
            for tools in [&live, &tiny] {
                let eager = pi_eager_tools(in_project, tools);
                assert!(!eager.iter().any(|name| name == "thread_create"), "{at:?}: {eager:?}");
                for name in wanted {
                    assert!(eager.iter().any(|got| got == name), "{at:?} {name}: {eager:?}");
                }
                assert!(pi_used(tools, &eager) <= PI_EAGER_BUDGET, "{at:?}: {}", pi_used(tools, &eager));
            }
            // Within the threshold, registered whole.
            let small = [sized("tool_find", 100), sized("thread_create", 100), sized("board_read", 100)];
            assert_eq!(pi_bare_tools(in_project, &small), ["thread_create", "board_read"], "{at:?}");
            // An opening for a harness that loads its tools lazily.
            let said = note("antigravity", "pill", in_project, &live).unwrap();
            assert!(said.contains("- `thread_create`: "), "{at:?}: {said}");
        }
    }

    /// The tiered fixture is as large as Pi registers the live lists, its
    /// descriptions with it: `thread_create`, and all Pi is given eagerly
    /// (`tool_budgets.rs`, `pi_eager_tools_keep_the_board_and_channels_bare`,
    /// `PI hive Tiered` and `PI home Tiered` lines, where [`LIVE_SIZES`] was
    /// measured). A worker's full one is too (`PI worker Full`).
    #[test]
    fn the_live_fixture_is_as_large_as_pi_registers_it() {
        for (tier, in_project, used) in [(Core::Hive, true, 11_980), (Core::Home, false, 11_320)] {
            let tools = live_tiered(tier);
            assert_eq!(pi_size(tools.iter().find(|tool| tool.name == "thread_create").unwrap()), 3_237, "{tier:?}");
            assert_eq!(pi_used(&tools, &pi_eager_tools(in_project, &tools)), used, "{tier:?}");
        }
        let worker = live_full(Core::Worker);
        assert_eq!(pi_used(&worker, &pi_eager_tools(true, &worker)), 12_193);
    }

    #[test]
    fn pi_skips_a_large_tool_and_holds_its_budget_and_count() {
        // One over the per-tool cap is skipped; the rest still come.
        let tools = vec![sized("thread_register", PI_EAGER_PER_TOOL_MAX + 1), sized("wiki_read", 500), sized("record_rows", 500)];
        assert_eq!(pi_eager_tools(true, &tools), ["record_rows", "wiki_read"]);
        // Each at 3 KB: four fit the 12 KB budget, the rest never do.
        let first = first_reached();
        let tools: Vec<ToolSpec> = first.iter().map(|name| sized(name, PI_EAGER_PER_TOOL_MAX)).collect();
        assert_eq!(pi_eager_tools(true, &tools), first[..4]);
        // Small ones: never more than the most tools, no meta-tool, none
        // twice.
        let mut tools: Vec<ToolSpec> = first.iter().map(|name| sized(name, 100)).collect();
        tools.push(sized("tool_find", 100));
        tools.push(sized("tool_run", 100));
        tools.push(sized("board_read", 100));
        let eager = pi_eager_tools(true, &tools);
        assert_eq!(eager.len(), PI_EAGER_MAX_TOOLS);
        assert_eq!(eager, first[..PI_EAGER_MAX_TOOLS]);
        let unique: std::collections::HashSet<&String> = eager.iter().collect();
        assert_eq!(unique.len(), eager.len());
    }

    #[test]
    fn the_small_everyday_tools_come_before_a_large_hive_one_and_tool_find_first() {
        // A tiered list as the hub lists it: `tool_find` and `tool_run`
        // first, then the rest by name, a Hive's core tool as large as a big
        // live schema among them.
        let mut tools: Vec<ToolSpec> = ["tool_find", "tool_run", "board_post", "board_read", "board_reply", "item_claim", "item_close", "threads_index", "wiki_read"]
            .iter()
            .map(|name| tool(name, json!({"type": "object", "description": "z".repeat(900)})))
            .collect();
        tools.iter_mut().find(|t| t.name == "threads_index").unwrap().input = json!({"type": "object", "description": "i".repeat(5_500)});
        let ranked = note("antigravity", "pill", true, &tools).unwrap();
        // Tools no core list holds: said only in the room those leave, and
        // never on a full list.
        for n in 0..8 {
            tools.push(tool(&format!("wiki_write{n}"), json!({"type": "object", "description": "w".repeat(900)})));
        }
        let said = note("antigravity", "pill", true, &tools).unwrap();
        for name in ["tool_find", "tool_run", "board_reply", "board_post", "board_read", "item_claim", "item_close", "wiki_read"] {
            assert!(said.contains(&format!("`{name}`")), "{name}: {said}");
        }
        assert!(said.find("`tool_find`").unwrap() < said.find("`board_post`").unwrap(), "{said}");
        let mut names = names_said(&said);
        names.retain(|name| !name.starts_with("wiki_write"));
        assert_eq!(names, names_said(&ranked), "none gives way to them");
        assert!(names_said(&said).len() < tools.len(), "they do not all fit: {said}");
        let full = note("antigravity", "pill", true, &tools[1..]).unwrap();
        assert!(!full.contains("wiki_write"), "{full}");
        let schemas: usize = said.lines().filter_map(|line| line.split_once("`: ")).map(|(_, input)| input.len()).sum();
        assert!(schemas <= BUDGET, "{schemas}");
    }

    /// The first tools a turn reaches for are said whichever surface the
    /// thread is on: a full list (every tool a thread may call, today's
    /// default) is told `thread_register`, `record_rows`, `recall_ask`,
    /// `wiki_index`, `board_list_channels` and `recall_search` before any
    /// core or flat-only tool, so its first turn reads no schema file for
    /// them; a large one (`threads_index`) never keeps them out.
    #[test]
    fn a_full_list_is_told_the_tools_a_turn_reaches_for_first() {
        let schema = |n: usize| json!({"type": "object", "description": "f".repeat(n)});
        let mut tools: Vec<ToolSpec> = Vec::new();
        // As the hub lists a worker's full surface: its own order, every tool
        // (no `outcome_propose`: a thread offered it is told as a Hive).
        for name in ["account_add", "ask_raise", "board_list_channels", "board_post", "board_read", "board_reply", "board_task_create", "channel_edit", "channel_react", "channel_send", "channel_unsend", "item_claim", "item_close", "item_file", "item_renew", "item_stuck", "job_start", "node_pair", "project_create", "recall_ask", "recall_search", "record_rows", "thread_answer_peer", "thread_ask_peer", "thread_register", "thread_send", "threads_index", "wiki_index", "wiki_read", "wiki_search"] {
            let size = match name {
                "threads_index" => 5_400,
                "item_file" => 9_800,
                "ask_raise" => 8_600,
                _ => 700,
            };
            tools.push(tool(name, schema(size)));
        }
        let said = note("antigravity", "pill", true, &tools).unwrap();
        for name in ["thread_register", "record_rows", "recall_ask", "wiki_index", "board_list_channels", "recall_search", "wiki_read", "board_read", "item_claim", "item_close", "board_post", "board_reply", "thread_send", "item_renew", "wiki_search"] {
            assert!(said.contains(&format!("- `{name}`: ")), "{name}: {said}");
        }
        // Over the most one schema may take: lazy.
        assert!(!said.contains("`item_file`") && !said.contains("`ask_raise`"), "{said}");
        // Never a tool no list declares.
        assert!(!said.contains("`account_add`") && !said.contains("`node_pair`"), "{said}");
        // No `tool_find` on a full surface: no index.
        assert!(!said.contains("What `tool_find` says"), "{said}");
        let schemas: usize = said.lines().filter_map(|line| line.split_once("`: ")).map(|(_, input)| input.len()).sum();
        assert!(schemas <= BUDGET, "{schemas}");
    }

    /// Where the thread is and what it may do says its tier: outside every
    /// project, Home, whatever it is offered; in one, the Hive's when it is
    /// offered the Hive's marker (`outcome_propose`), else a worker's, even
    /// one offered `thread_create` and `thread_send` for its own helpers.
    #[test]
    fn the_tier_is_read_from_the_turn_and_the_list() {
        assert_eq!(pill_proto::command::HIVE_TIER_MARKER.replace('.', "_"), "outcome_propose");
        assert_eq!(pill_proto::command::command_core(pill_proto::command::HIVE_TIER_MARKER), Some(Core::Hive));
        let hive = [tool("thread_create", json!({})), tool("outcome_propose", json!({})), tool("item_file", json!({}))];
        let worker = [tool("item_file", json!({})), tool("board_task_create", json!({}))];
        let helping = [tool("thread_create", json!({})), tool("thread_send", json!({})), tool("item_file", json!({}))];
        assert_eq!(tier(false, &hive), Core::Home);
        assert_eq!(tier(false, &worker), Core::Home);
        assert_eq!(tier(false, &[]), Core::Home);
        assert_eq!(tier(true, &hive), Core::Hive);
        assert_eq!(tier(true, &worker), Core::Worker);
        assert_eq!(tier(true, &helping), Core::Worker, "`thread_create` without the marker is a worker's");
        assert_eq!(tier(true, &[tool("outcome_propose", json!({}))]), Core::Hive);
        assert_eq!(tier(true, &[]), Core::Worker);
    }

    /// A list as the hub serves it under the full surface (every tool the
    /// caller may call), at the sizes its schemas are served at: the Hive's
    /// (with `outcome_propose`, the Hive's marker), Home's, or a worker's
    /// (`thread_create` and `thread_send` in it for its own helpers, never
    /// the Hive's marker or a project's setup: `hub::tools::WORKER_TOOLS`).
    /// Each may read the check-in's state, which Pi ranks early
    /// (`PI_FIRST_REACHED`) and no opening of a full list says.
    fn live_full(tier: Core) -> Vec<ToolSpec> {
        let state = LIVE_CHECK_IN_SIZES.iter().filter(|(name, ..)| *name == "project_check_in_state");
        let mut tools: Vec<ToolSpec> = LIVE_SIZES.iter().chain(state).map(live).collect();
        if tier == Core::Worker {
            tools.retain(|tool| !["outcome_propose", "project_create", "discussion_create"].contains(&tool.name.as_str()));
        }
        as_listed_to(tier, tools)
    }

    /// A list as the hub serves it under the tiered surface: `tool_find` and
    /// `tool_run`, then the caller's core list by name
    /// (`hub/tests/tool_budgets.rs`, `TIERED` lines), each at its tiered
    /// size (its `$ref`s inlined).
    fn live_tiered(tier: Core) -> Vec<ToolSpec> {
        let names: &[&str] = match tier {
            Core::Worker => &["ask_raise", "board_post", "board_read", "board_reply", "item_claim", "item_close", "item_hold", "item_renew", "item_stuck", "job_start", "record_rows", "thread_answer_peer", "thread_ask_peer", "wiki_read"],
            Core::Hive => &[
                "ask_raise", "board_post", "board_read", "board_reply", "board_task_create", "channel_edit", "channel_react", "channel_send", "channel_unsend", "item_claim", "item_close", "item_file", "item_hold", "item_renew", "item_stuck", "job_start",
                "outcome_propose", "record_rows", "thread_answer_peer", "thread_ask_peer", "thread_create", "thread_send", "wiki_read",
            ],
            Core::Home => &[
                "ask_raise", "board_post", "board_read", "board_reply", "board_task_create", "channel_edit", "channel_react", "channel_send", "channel_sent", "channel_unsend", "discussion_create", "item_claim", "item_close", "item_file", "item_hold",
                "item_renew", "item_stuck", "job_start", "outcome_propose", "project_create", "record_rows", "thread_answer_peer", "thread_ask_peer", "thread_create", "thread_send", "wiki_read",
            ],
        };
        let sizes = |name: &str| LIVE_TIERED_SIZES.iter().chain(LIVE_SIZES).find(|(listed, ..)| *listed == name).unwrap_or_else(|| panic!("{name}"));
        as_listed_to(tier, ["tool_find", "tool_run"].iter().chain(names).map(|name| live(sizes(name))).collect())
    }

    /// `tools` with those a worker is served smaller at a worker's sizes
    /// ([`LIVE_WORKER_SIZES`]); any other tier's as they are.
    fn as_listed_to(tier: Core, mut tools: Vec<ToolSpec>) -> Vec<ToolSpec> {
        if tier == Core::Worker {
            for tool in &mut tools {
                if let Some(size) = LIVE_WORKER_SIZES.iter().find(|(listed, ..)| *listed == tool.name) {
                    *tool = live(size);
                }
            }
        }
        tools
    }

    /// A tool of [`LIVE_SIZES`], with an input and a description of its
    /// sizes: as large as the live one, whole, as Pi registers it, and said
    /// to a Hive as slim.
    fn live((name, input, slim, described): &(&str, usize, usize, usize)) -> ToolSpec {
        ToolSpec { description: "d".repeat(*described), ..tool(name, padded_slim(*input, *slim)) }
    }

    /// An input schema of exactly `n` bytes of compact JSON:
    /// `{"description":"…","type":"object"}`, 34 bytes with no description.
    fn padded(n: usize) -> serde_json::Value {
        json!({"type": "object", "description": "s".repeat(n.saturating_sub(34))})
    }

    /// An input schema of exactly `n` bytes of compact JSON that an opening
    /// says in `slim` bytes ([`said_schema`]): the input's own description
    /// (kept slim) and one optional field's (left out). [`padded`] when the
    /// two are the same.
    fn padded_slim(n: usize, slim: usize) -> serde_json::Value {
        if n == slim {
            return padded(n);
        }
        let shape = |own: usize, field: usize| json!({"type": "object", "description": "s".repeat(own), "properties": {"o": {"type": "string", "description": "o".repeat(field)}}});
        let len = |schema: &serde_json::Value| serde_json::to_string(schema).unwrap().len();
        let own = slim - len(&pill_proto::command::lazy_slim(&shape(0, 0)));
        let field = n - len(&shape(own, 0));
        let schema = shape(own, field);
        assert_eq!(len(&schema), n);
        assert_eq!(said_schema(&tool("sized", schema.clone()), Core::Hive).map(|(said, slimmed)| (said.len(), slimmed)), Some((slim, true)), "{n} said in {slim}");
        schema
    }

    /// Each tool as the hub serves it under the full surface: its input's
    /// bytes of compact JSON, those a Hive's opening says of it (slim over
    /// `LAZY_SLIM_OVER`, [`said_schema`]; else the same) and its
    /// description's, escapes counted and quotes not, measured on its catalog
    /// (`hub/tests/tool_budgets.rs`, `lazy_first_reached_fit_the_opening`,
    /// `LAZY-SIZE` lines, on main at `e2091ea991`, 2027-01-02). `node_pair` and
    /// `board_task_move`, which no tier ranks and no `LAZY-SIZE` line says,
    /// were measured earlier, at `ee06e416` (2026-12-30), by a one-off print
    /// of the same sizes.
    /// `item_file`, `thread_create` and `threads_index` are as their tools
    /// show them
    /// (`hub::tools::ITEM_FILE_OMITTED`, `THREAD_CREATE_OMITTED`,
    /// `THREADS_INDEX_ADVERTISED`).
    const LIVE_SIZES: &[(&str, usize, usize, usize)] = &[
        ("ask_raise", 3_762, 2_701, 278),
        ("board_list_channels", 101, 101, 245),
        ("board_post", 1_365, 1_365, 280),
        ("board_read", 1_616, 1_616, 260),
        ("board_reply", 928, 928, 262),
        ("board_search", 245, 245, 252),
        ("board_task_create", 1_114, 1_114, 310),
        ("board_task_move", 399, 399, 219),
        ("board_tasks", 315, 315, 272),
        ("channel_edit", 498, 498, 226),
        ("channel_react", 764, 764, 249),
        ("channel_send", 1_400, 1_400, 377),
        ("channel_sent", 590, 590, 380),
        ("channel_unsend", 312, 312, 204),
        ("consult_model", 1_250, 1_250, 392),
        ("discussion_create", 1_192, 1_192, 313),
        ("files_read_from_node", 1_167, 1_167, 379),
        ("item_claim", 357, 357, 135),
        ("item_close", 1_262, 1_262, 93),
        ("item_file", 2_553, 1_279, 205),
        ("item_hold", 537, 537, 216),
        ("item_release", 152, 152, 112),
        ("item_renew", 357, 357, 116),
        ("item_stuck", 379, 379, 149),
        ("job_output", 871, 871, 372),
        ("job_start", 4_166, 1_628, 394),
        ("node_pair", 121, 121, 85),
        ("outcome_propose", 174, 174, 347),
        ("project_create", 1_682, 1_682, 279),
        ("recall_ask", 2_046, 2_046, 381),
        ("recall_search", 2_006, 2_006, 398),
        ("record_rows", 1_254, 1_254, 397),
        ("sandboxes_list", 878, 878, 396),
        ("thread_answer_peer", 245, 245, 164),
        ("thread_ask_peer", 442, 442, 399),
        ("thread_create", 2_815, 1_124, 366),
        ("thread_register", 801, 801, 253),
        ("thread_send", 1_133, 1_133, 374),
        ("threads_index", 1_263, 1_263, 194),
        ("wiki_check_watch_paths", 414, 414, 178),
        ("wiki_index", 541, 541, 382),
        ("wiki_read", 333, 333, 174),
        ("wiki_search", 590, 590, 185),
    ];

    /// The tools a worker is served smaller than a Hive on either surface,
    /// measured as [`LIVE_SIZES`].
    const LIVE_WORKER_SIZES: &[(&str, usize, usize, usize)] = &[("item_hold", 449, 449, 216)];

    /// The tools that differ under the tiered surface (its `$ref`s inlined),
    /// and its two meta-tools, measured as [`LIVE_SIZES`] (none of them
    /// slimmed). `tool_find`'s description, an index of the caller's other
    /// tools, is the Hive's (Home's is 1,304 bytes).
    const LIVE_TIERED_SIZES: &[(&str, usize, usize, usize)] = &[("tool_find", 281, 281, 922), ("tool_run", 204, 204, 222), ("project_create", 1_900, 1_900, 279)];

    fn schemas_said(said: &str) -> usize {
        said.lines().filter_map(|line| line.split_once("`: ")).map(|(_, input)| input.len()).sum()
    }

    fn told(said: &str, names: &[&str]) {
        for name in names {
            assert!(said.contains(&format!("- `{name}`: ")), "{name}: {said}");
        }
        assert!(schemas_said(said) <= BUDGET, "{}", schemas_said(said));
    }

    /// A thread outside every project (Home, the owner's own assistant) is
    /// told how to start, tell and find its helpers and ask a second
    /// opinion first, and never a project's items, board or wiki: it has no
    /// project, and they kept `thread_create` and `threads_index` out of the
    /// budget (the detour this fixes: reading their schema files, and the
    /// record's models, before its first helper). Under the full surface and
    /// the tiered one alike.
    #[test]
    fn home_is_told_its_helpers_first_and_no_projects_tools() {
        let never = ["item_claim", "item_close", "item_renew", "item_stuck", "item_file", "board_post", "board_read", "board_reply", "board_list_channels", "board_task_create", "board_task_move", "wiki_read", "wiki_index", "wiki_search", "thread_ask_peer", "thread_answer_peer", "outcome_propose", "node_pair"];
        let full = note("antigravity", "pill", false, &live_full(Core::Home)).unwrap();
        told(&full, &["thread_create", "thread_send", "consult_model", "threads_index", "thread_register", "record_rows", "recall_ask", "channel_send"]);
        let tiered = note("antigravity", "pill", false, &live_tiered(Core::Home)).unwrap();
        told(&tiered, &["tool_find", "tool_run", "thread_create", "thread_send", "record_rows", "channel_send", "discussion_create", "ask_raise"]);
        for said in [&full, &tiered] {
            for name in never {
                assert!(!said.contains(&format!("`{name}`")), "{name}: {said}");
            }
        }
        // Its helpers come first, in the record's order.
        let first: Vec<String> = pill_proto::command::first_reached(Core::Home).iter().map(|name| name.replace('.', "_")).collect();
        assert_eq!(&first[..4], ["thread_create", "thread_send", "consult_model", "threads_index"]);
        for (at, name) in first.iter().enumerate() {
            assert_eq!(rank(name, Core::Home), Some((1, at)), "{name}");
        }
        // After them, what asks or runs (flat only), then Home's own; never
        // a project's core.
        assert_eq!(rank("ask_raise", Core::Home), Some((2, 0)));
        assert_eq!(rank("assistant_a2a_reply", Core::Home), Some((3, 0)));
        for project in ["item_claim", "board_post", "wiki_read", "item_file", "board_task_create", "outcome_propose"] {
            assert_eq!(rank(project, Core::Home), None, "{project}");
        }
    }

    /// A project's Hive (offered `outcome_propose`) is told how to start,
    /// tell and find its helpers and ask a second opinion beside the record,
    /// wiki, items and board it coordinates with, within the budget, under
    /// both surfaces; `item_file` (the largest) never keeps the small ones
    /// before it out. A worker's list (its own `thread_create` in it, no
    /// marker) is told as before.
    #[test]
    fn a_hive_is_told_its_helpers_beside_its_board_and_a_worker_as_before() {
        let full = note("antigravity", "pill", true, &live_full(Core::Hive)).unwrap();
        told(&full, &["thread_register", "thread_create", "thread_send", "consult_model", "threads_index", "record_rows", "wiki_read", "item_claim", "item_close", "wiki_index", "item_renew", "board_read", "board_post"]);
        let tiered = note("antigravity", "pill", true, &live_tiered(Core::Hive)).unwrap();
        told(&tiered, &["tool_find", "tool_run", "thread_create", "thread_send", "record_rows", "wiki_read", "item_claim", "item_close", "item_renew", "board_read", "board_post", "board_reply"]);
        // A worker, whichever surface: its everyday tools, never the Hive's
        // order (no `consult_model` or `threads_index` ahead of its board).
        let worker = note("antigravity", "pill", true, &live_full(Core::Worker)).unwrap();
        // (Its `thread_create`, trimmed to some 3 KB, now fits in its place
        // in the worker's order, ahead of `item_renew`.)
        told(&worker, &["thread_register", "wiki_read", "record_rows", "recall_ask", "board_read", "wiki_index", "item_claim", "item_close", "board_post", "board_reply", "thread_send", "thread_create", "item_renew"]);
        assert!(!worker.contains("`consult_model`"), "{worker}");
        let worker = note("antigravity", "pill", true, &live_tiered(Core::Worker)).unwrap();
        told(&worker, &["tool_find", "tool_run", "wiki_read", "record_rows", "board_read", "item_claim", "item_close", "board_post", "board_reply", "item_renew"]);
    }

    /// On the tiered surface `tool_find`'s description (its index of the
    /// thread's other tools, by family) is said in the note too: a lazy
    /// harness otherwise sees only the tool's name.
    #[test]
    fn a_tiered_list_is_told_tool_finds_index_of_its_other_tools() {
        let index = "Find a tool you may call that is not listed here. Run one with `tool_run`. Yours, by family:\nboard (12): delete, edit, label …\nwiki (4): history, index, move, verify";
        let tools = vec![
            ToolSpec { name: "tool_find".into(), description: index.into(), input: json!({"type": "object", "properties": {"query": {"type": "string"}}}), ..ToolSpec::default() },
            tool("tool_run", json!({"type": "object"})),
            tool("item_claim", json!({"type": "object"})),
        ];
        let said = note("antigravity", "pill", true, &tools).unwrap();
        assert!(said.contains(index), "{said}");
        assert!(said.contains("- `tool_find`: ") && said.contains("- `item_claim`: "), "{said}");
        assert!(said.find("- `item_claim`").unwrap() < said.find(index).unwrap(), "the schemas first: {said}");
        // Said for a lazy harness alone.
        assert_eq!(note("claude-code", "pill", true, &tools), None);
    }

    /// What a Hive's opening says at least: a golden set, edited only on
    /// purpose. Hill-Climb 17B took the outward edits out of it,
    /// `HIVE_NOTE_LAZY`, and put `job_start` in; 5B put `item_hold` in; 31A
    /// took `item_stuck` and `outcome_propose` out.
    ///
    /// The tripwire's headroom on this fixture (as the hub's own list, held
    /// by `hub/tests/tools/tool_budgets.rs`): the tiered Hive says 17 tools
    /// in 14,345 B of [`BUDGET`] (2,039 B left), `job_start` (slim, 1,628 B)
    /// the last taken, so a schema there that grows by more than 2,039 B
    /// evicts `job_start` and fails here at once. The full Hive says 22 in
    /// 16,035 B (349 B left), every one of its golden set among them; those
    /// ranked after `wiki_index` are not in that set, so growth past
    /// 349 B evicts one of them first, and `wiki_index`, with 2,113 B left
    /// after it, is the first golden tool to trip. Either way: re-weigh
    /// [`HIVE_FIRST_REACHED`](pill_proto::command::HIVE_FIRST_REACHED) or
    /// trim the schema on purpose, never just add to a set or a constant.
    const HIVE_TIERED_SAID: &[&str] = &[
        "tool_find", "tool_run", "thread_create", "thread_send", "record_rows", "wiki_read", "item_claim", "item_close", "item_renew", "board_read", "board_post", "board_reply", "thread_ask_peer",
        "thread_answer_peer", "item_hold", "item_file", "job_start",
    ];
    const HIVE_FULL_SAID: &[&str] = &["thread_register", "thread_create", "thread_send", "consult_model", "threads_index", "record_rows", "wiki_read", "item_claim", "item_close", "wiki_index", "item_renew", "board_read", "board_post"];

    /// The tools a Hive coordinates by, said on either surface whatever
    /// else grows: its board, its helpers told and answered, the record,
    /// the wiki and its items.
    const HIVE_PINNED: &[&str] = &["board_read", "board_post", "board_reply", "thread_send", "thread_ask_peer", "thread_answer_peer", "record_rows", "wiki_read", "item_claim", "item_renew", "item_close"];

    /// A regression guard on a Hive's opening: no tool of its golden set is
    /// evicted, the pinned ones are said on both surfaces,
    /// the budget holds, and each schema said is said as `said_schema` says
    /// it: byte for byte at 2 KB or less, slim over.
    #[test]
    fn a_hive_opening_never_evicts_what_it_said_and_slims_only_large_schemas() {
        for (surface, tools, before) in [("tiered", live_tiered(Core::Hive), HIVE_TIERED_SAID), ("full", live_full(Core::Hive), HIVE_FULL_SAID)] {
            let said = note("antigravity", "pill", true, &tools).unwrap();
            told(&said, before);
            told(&said, HIVE_PINNED);
            for tool in &tools {
                let Some(line) = said.lines().find(|line| line.starts_with(&format!("- `{}`: ", tool.name))) else { continue };
                let served = serde_json::to_string(&crate::tools::input_schema(tool)).unwrap();
                let (_, input) = line.split_once("`: ").unwrap();
                if served.len() <= pill_proto::command::LAZY_SLIM_OVER {
                    assert_eq!(input, served, "{surface}: `{}` is said byte for byte", tool.name);
                } else {
                    assert!(input.len() < served.len(), "{surface}: `{}` is said slim", tool.name);
                    assert!(said.contains("(the largest without their optional fields' words"), "{said}");
                }
            }
        }
        // The pinned ones in the Hive's order, ahead of every large schema.
        let first: Vec<String> = pill_proto::command::first_reached(Core::Hive).iter().map(|name| name.replace('.', "_")).collect();
        assert_eq!(&first[..HIVE_PINNED.len()], ["board_read", "board_post", "board_reply", "thread_send", "record_rows", "wiki_read", "item_claim", "item_close", "item_renew", "thread_ask_peer", "thread_answer_peer"]);
        for large in ["item_file", "job_start", "ask_raise", "board_task_create", "channel_send"] {
            let at = first.iter().position(|name| name == large).unwrap_or_else(|| panic!("{large}"));
            for small in HIVE_PINNED.iter().chain(&["item_stuck", "item_hold", "outcome_propose", "channel_react", "channel_edit", "channel_unsend"]) {
                assert!(first.iter().position(|name| name == small).unwrap() < at, "`{small}` after `{large}`");
            }
        }
    }

    /// The names an opening says, in its order.
    fn names_said(said: &str) -> Vec<&str> {
        said.lines().filter_map(|line| line.strip_prefix("- `")?.split_once("`: ")).map(|(name, _)| name).collect()
    }

    /// Hill-Climb 17B, a snapshot: the tiered Hive's opening says exactly
    /// these, `job_start` and `item_file` among them, and leaves the rest of
    /// [`BUDGET`] spare. What [`HIVE_NOTE_LAZY`](pill_proto::command::HIVE_NOTE_LAZY)
    /// names is on neither surface, though every one is offered, however
    /// much room there is. The full surface's never reached any of them.
    #[test]
    fn a_hive_opening_says_job_start_and_leaves_the_outward_edits_and_asks_lazy() {
        let tools = live_tiered(Core::Hive);
        let tiered = note("antigravity", "pill", true, &tools).unwrap();
        assert_eq!(
            names_said(&tiered),
            [
                "tool_find", "tool_run", "board_post", "board_read", "board_reply", "item_claim", "item_close", "item_file", "item_hold", "item_renew", "job_start", "record_rows", "thread_answer_peer", "thread_ask_peer",
                "thread_create", "thread_send", "wiki_read",
            ]
        );
        assert_eq!(schemas_said(&tiered), 14_345);
        let full = note("antigravity", "pill", true, &live_full(Core::Hive)).unwrap();
        assert_eq!((names_said(&full).len(), schemas_said(&full)), (22, 16_035), "every one said before 5B, and more");
        let marker = pill_proto::command::HIVE_TIER_MARKER.replace('.', "_");
        for name in ["ask_raise", "channel_edit", "channel_react", "channel_unsend", "board_task_create", "channel_send", "item_stuck", "outcome_propose"] {
            assert!(tools.iter().any(|tool| tool.name == name), "{name} is offered");
            assert!(pill_proto::command::HIVE_NOTE_LAZY.iter().any(|declared| declared.replace('.', "_") == name), "{name}");
            for said in [&tiered, &full] {
                assert!(!said.contains(&format!("- `{name}`: ")), "{name}: {said}");
            }
            // With all the room there is, too: the marker, itself left lazy,
            // still makes the list a Hive's.
            let mut few = vec![sized("board_read", 100), sized(&marker, 100)];
            if name != marker {
                few.push(sized(name, 100));
            }
            assert_eq!(tier(true, &few), Core::Hive, "{name}");
            assert_eq!(names_said(&note("antigravity", "pill", true, &few).unwrap()), ["board_read"], "{name}");
        }
    }

    /// What stays lazy to a Hive is the Hive's opening's alone: Home's leaves
    /// its own lazy ([`HOME_NOTE_LAZY`](pill_proto::command::HOME_NOTE_LAZY),
    /// Hill-Climb 32A) and a worker's none (each schema as served:
    /// `only_a_hive_is_said_slim_schemas`; Hill-Climb 5B's shorter ones left
    /// room for one or two more), and Pi's Hive and Home are given their tools
    /// bare in Pi's own order, those an opening leaves lazy among them.
    #[test]
    fn what_stays_lazy_to_a_hive_changes_no_other_opening_and_not_pis() {
        const HOME_FULL: &[&str] = &["channel_send", "consult_model", "discussion_create", "files_read_from_node", "recall_ask", "recall_search", "record_rows", "thread_create", "thread_register", "thread_send", "threads_index"];
        const HOME_TIERED: &[&str] = &["tool_find", "tool_run", "ask_raise", "channel_send", "channel_sent", "discussion_create", "record_rows", "thread_create", "thread_send"];
        const WORKER_FULL: &[&str] = &["board_list_channels", "board_post", "board_read", "board_reply", "item_claim", "item_close", "item_renew", "item_stuck", "recall_ask", "record_rows", "thread_answer_peer", "thread_create", "thread_register", "thread_send", "wiki_index", "wiki_read", "wiki_search"];
        const WORKER_TIERED: &[&str] = &["tool_find", "tool_run", "ask_raise", "board_post", "board_read", "board_reply", "item_claim", "item_close", "item_hold", "item_renew", "item_stuck", "record_rows", "thread_answer_peer", "thread_ask_peer", "wiki_read"];
        assert!(pill_proto::command::note_lazy(Core::Worker).is_empty());
        assert_eq!(pill_proto::command::note_lazy(Core::Home), pill_proto::command::HOME_NOTE_LAZY);
        for (tier, surface, tools, names, bytes) in [
            (Core::Home, "full", live_full(Core::Home), HOME_FULL, 16_327),
            (Core::Home, "tiered", live_tiered(Core::Home), HOME_TIERED, 12_631),
            (Core::Worker, "full", live_full(Core::Worker), WORKER_FULL, 16_123),
            (Core::Worker, "tiered", live_tiered(Core::Worker), WORKER_TIERED, 13_234),
        ] {
            let said = note("antigravity", "pill", tier != Core::Home, &tools).unwrap();
            assert_eq!(names_said(&said), names, "{tier:?} {surface}");
            assert_eq!(schemas_said(&said), bytes, "{tier:?} {surface}");
            for name in pill_proto::command::note_lazy(tier) {
                let name = name.replace('.', "_");
                assert!(tools.iter().any(|tool| tool.name == name), "{tier:?} {surface}: {name} is offered");
                assert!(!said.contains(&format!("- `{name}`: ")), "{tier:?} {surface}: {name}");
            }
        }
        assert_eq!(
            pi_bare_tools(true, &live_tiered(Core::Hive)),
            ["thread_send", "item_claim", "item_close", "board_post", "record_rows", "board_read", "wiki_read", "item_hold", "board_reply", "item_renew"]
        );
        assert_eq!(
            pi_bare_tools(false, &live_tiered(Core::Home)),
            ["thread_send", "record_rows", "channel_send", "project_create", "discussion_create", "channel_unsend", "channel_edit", "channel_react"]
        );
    }

    /// A contact's conversation (outside every project, never offered
    /// `ask_raise`) is told its outward edits beside every other tool it
    /// ranks; the same list with `ask_raise` is Home's, and leaves them lazy.
    #[test]
    fn a_contact_is_told_its_outward_edits_and_home_is_not() {
        const EDITS: [&str; 3] = ["channel_edit", "channel_react", "channel_unsend"];
        let listed = ["channel_edit", "channel_react", "channel_send", "channel_unsend", "consult_model", "recall_ask", "recall_search", "thread_answer_peer", "thread_ask_peer", "thread_create", "thread_send", "threads_index", "wiki_read"];
        let contact: Vec<ToolSpec> = live_full(Core::Home).into_iter().filter(|tool| listed.contains(&tool.name.as_str())).collect();
        let said = note("antigravity", "pill", false, &contact).unwrap();
        assert_eq!(names_said(&said), ["channel_edit", "channel_react", "channel_send", "channel_unsend", "consult_model", "recall_ask", "recall_search", "thread_create", "thread_send", "threads_index"]);
        assert!(schemas_said(&said) <= BUDGET, "{}", schemas_said(&said));
        let mut home = contact.clone();
        home.extend(live_full(Core::Home).into_iter().filter(|tool| tool.name == "ask_raise"));
        let said = note("antigravity", "pill", false, &home).unwrap();
        assert!(!names_said(&said).iter().any(|name| EDITS.contains(name)), "{said}");
    }

    /// What a Hive's check-in is listed beside its core on the tiered surface
    /// (`hub::tools::CHECK_IN_LISTED`), measured as [`LIVE_SIZES`]
    /// (`LAZY-SIZE check-in` lines, on main at `f964028d` with the ledger's
    /// `commitments` trimmed, 2027-01-02).
    const LIVE_CHECK_IN_SIZES: &[(&str, usize, usize, usize)] = &[
        ("hold_release", 118, 118, 195),
        ("item_batch", 1_577, 1_577, 209),
        ("outcome_hand_over", 268, 268, 383),
        ("project_check_in_state", 599, 599, 283),
        ("project_set_check_in_ledger", 1_811, 1_811, 150),
        ("project_set_check_in_policy", 2_233, 946, 303),
        ("thread_member_messages", 545, 545, 383),
    ];

    /// `tools` with the check-in's own listed too, each once, by name after
    /// the meta-tools, as the hub lists them.
    fn with_check_in(mut tools: Vec<ToolSpec>) -> Vec<ToolSpec> {
        let unlisted: Vec<ToolSpec> = LIVE_CHECK_IN_SIZES.iter().filter(|(name, ..)| !tools.iter().any(|tool| tool.name == *name)).map(live).collect();
        tools.extend(unlisted);
        tools.sort_by_key(|tool| (!PI_HUB_META.contains(&tool.name.as_str()), tool.name.clone()));
        tools
    }

    /// The check-in's first tools, as the record declares them.
    fn check_in_first() -> Vec<String> {
        pill_proto::command::HIVE_CHECK_IN_FIRST_REACHED.iter().map(|name| name.replace('.', "_")).collect()
    }

    /// Hill-Climb 25A and 31A: a tiered Hive's check-in is told the schemas
    /// it reads first, whole: its ledger and its state. They take the room
    /// `job_start` is given in any other Hive's opening, which says everything
    /// else it did. The 1,257 B left at these sizes hold `integration_exec`
    /// first where it is listed, then the smallest of its unranked tools
    /// ([`note_rank`]). The hub's
    /// `a_check_ins_opening_says_its_ledger_state_and_integration_exec_whole`
    /// weighs the schemas served now.
    #[test]
    fn a_check_in_is_told_its_ledger_state_and_integration_exec_whole() {
        let tools = with_check_in(live_tiered(Core::Hive));
        let said = note("antigravity", "pill", true, &tools).unwrap();
        let pair = check_in_first();
        assert_eq!(pair, ["project_set_check_in_ledger", "project_check_in_state"]);
        // The two that run a command-line integration, at the sizes the hub
        // serves a check-in (`hub::tools::CHECK_IN_CLI_OMITTED` left out).
        let mut with_cli = tools.clone();
        with_cli.extend([tool("integration_catalog", padded(88)), tool("integration_exec", padded(799))]);
        with_cli.sort_by_key(|tool| (!PI_HUB_META.contains(&tool.name.as_str()), tool.name.clone()));
        let said_with_cli = note("antigravity", "pill", true, &with_cli).unwrap();
        for (said, tools, fill, filled) in [(&said, &tools, &["hold_release", "outcome_hand_over", "thread_member_messages"][..], 118 + 268 + 545), (&said_with_cli, &with_cli, &["integration_exec", "integration_catalog", "hold_release"][..], 799 + 88 + 118)] {
            for name in pair.iter().map(String::as_str).chain(fill.iter().copied()) {
                let served = serde_json::to_string(&crate::tools::input_schema(tools.iter().find(|tool| tool.name == name).unwrap())).unwrap();
                assert!(said.lines().any(|line| line == format!("- `{name}`: {served}")), "`{name}` is said whole: {said}");
            }
            let mut wanted: Vec<&str> = HIVE_TIERED_SAID.iter().copied().filter(|name| *name != "job_start").chain(pair.iter().map(String::as_str)).chain(fill.iter().copied()).collect();
            wanted.sort_unstable();
            let mut names = names_said(said);
            names.sort_unstable();
            assert_eq!(names, wanted);
            assert_eq!(schemas_said(said), 15_127 + filled);
            assert!(schemas_said(said) <= BUDGET);
        }

        // In their order, ranked just before `item_stuck`, after all before it.
        let first = pill_proto::command::HIVE_FIRST_REACHED;
        let stuck = first.iter().position(|name| *name == pill_proto::command::HIVE_CHECK_IN_BEFORE).expect("ranked itself");
        let ranks: Vec<_> = [first[stuck - 1].replace('.', "_")].into_iter().chain(pair).chain([first[stuck].replace('.', "_")]).map(|name| note_rank(&name, Core::Hive, true).unwrap()).collect();
        assert!(ranks.is_sorted_by(|a, b| a < b), "{ranks:?}");
    }

    /// The check-in's ranks are its tiered opening's alone. An opening of any
    /// other Hive is, byte for byte, the schemas it said before them; one of
    /// Home or a full surface says the same with the check-in's tools listed as
    /// without; a tiered worker's, never listed them, says all it did and only
    /// fills the room left ([`note_rank`]).
    #[test]
    fn the_check_ins_ranks_change_no_other_opening() {
        let tools = live_tiered(Core::Hive);
        let lines: Vec<String> = tools
            .iter()
            .filter(|tool| HIVE_TIERED_SAID.contains(&tool.name.as_str()))
            .map(|tool| format!("- `{}`: {}", tool.name, said_schema(tool, Core::Hive).unwrap().0))
            .collect();
        let before = format!(
            "Complete input schemas of your most used `pill` tools (the largest without their optional fields' words, which their schema files say): call them with `call_mcp_tool` (server `pill`) directly, without reading their schema files.\n{}\n\nWhat `tool_find` says, with the index of your other `pill` tools (run one with `tool_run`):\n{}",
            lines.join("\n"),
            tools[0].description
        );
        assert_eq!(note("antigravity", "pill", true, &tools).unwrap(), before);

        for (tier, surface, tools) in [
            (Core::Hive, "full", live_full(Core::Hive)),
            (Core::Home, "full", live_full(Core::Home)),
            (Core::Home, "tiered", live_tiered(Core::Home)),
            (Core::Worker, "full", live_full(Core::Worker)),
        ] {
            let in_project = tier != Core::Home;
            assert_eq!(note("antigravity", "pill", in_project, &with_check_in(tools.clone())), note("antigravity", "pill", in_project, &tools), "{tier:?} {surface}");
        }
        let worker = live_tiered(Core::Worker);
        let (alone, beside) = (note("antigravity", "pill", true, &worker).unwrap(), note("antigravity", "pill", true, &with_check_in(worker)).unwrap());
        told(&beside, &names_said(&alone));
    }

    /// Hill-Climb 26A+27: a tiered Hive or worker listed the two tools that
    /// run a command-line integration is told both, in the room its ranked
    /// tools leave, beside every one of them; so is Home's (Hill-Climb 32A),
    /// and never another unranked one. The full surface stays as it was with
    /// the two listed.
    #[test]
    fn a_tiered_opening_in_a_project_is_told_the_unranked_tools_that_fit() {
        // As the hub serves the two to a Hive, the larger of its listings.
        let with_cli = |mut tools: Vec<ToolSpec>| {
            tools.extend([tool("integration_catalog", padded(222)), tool("integration_exec", padded(1_144))]);
            tools.sort_by_key(|tool| (!PI_HUB_META.contains(&tool.name.as_str()), tool.name.clone()));
            tools
        };
        for tier in [Core::Hive, Core::Worker, Core::Home] {
            let in_project = tier != Core::Home;
            let tools = live_tiered(tier);
            let (before, after) = (note("antigravity", "pill", in_project, &tools).unwrap(), note("antigravity", "pill", in_project, &with_cli(tools)).unwrap());
            let mut names = names_said(&after);
            names.retain(|name| !name.starts_with("integration_"));
            assert_eq!(names, names_said(&before), "{tier:?}: none evicted, none else added");
            told(&after, &["integration_catalog", "integration_exec"]);
            assert_eq!(schemas_said(&after), schemas_said(&before) + 222 + 1_144, "{tier:?}");
        }
        // Home's holds a project's tools too, and one no tier ranks: none is
        // said, whatever the room.
        let mut listed = with_cli(live_tiered(Core::Home));
        listed.extend([tool("recall_read", padded(100)), tool("wiki_write", padded(100)), tool("items_closed", padded(100))]);
        assert_eq!(note("antigravity", "pill", false, &listed), note("antigravity", "pill", false, &with_cli(live_tiered(Core::Home))));
        for (tier, surface, tools) in [(Core::Home, "tiered", live_tiered(Core::Home)), (Core::Home, "full", live_full(Core::Home)), (Core::Hive, "full", live_full(Core::Hive)), (Core::Worker, "full", live_full(Core::Worker))] {
            let in_project = tier != Core::Home;
            if surface == "full" {
                assert_eq!(note("antigravity", "pill", in_project, &with_cli(tools.clone())), note("antigravity", "pill", in_project, &tools), "{tier:?}");
            }
            assert_eq!(pi_bare_tools(in_project, &with_cli(tools.clone())), pi_bare_tools(in_project, &tools), "{tier:?}: Pi");
        }
    }

    /// The fill comes after every ranked tool: [`TIERED_FILL_HEAD`] in its
    /// order (a wiki review's tools, then `integration_exec`), whatever its
    /// size, then the rest, smallest first; one that does not fit is passed
    /// over. [`rank`] names none of them, so a full list leaves them lazy, and
    /// Home's tiered one all but [`HOME_FILL`].
    #[test]
    fn the_fill_says_the_wiki_reviews_tools_first_then_the_smallest() {
        let find = ToolSpec { description: String::new(), ..tool("tool_find", padded(300)) };
        let ranked = ["item_claim", "board_read", "wiki_read"].map(|name| tool(name, padded(4_900)));
        // 1,384 B are left for these, listed smallest first.
        let spare = [("recall_read", 100), ("wiki_verify", 200), ("hold_release", 400), ("wiki_write", 900)].map(|(name, bytes)| tool(name, padded(bytes)));
        let list: Vec<ToolSpec> = std::iter::once(find).chain(spare).chain(ranked).collect();
        assert_eq!(names_said(&note("antigravity", "pill", true, &list).unwrap()), ["tool_find", "recall_read", "wiki_verify", "wiki_write", "item_claim", "board_read", "wiki_read"]);
        // Without `tool_find` it is no tiered list, and nothing is filled.
        assert_eq!(names_said(&note("antigravity", "pill", true, &list[1..]).unwrap()), ["item_claim", "board_read", "wiki_read"]);

        // In a cloud sandbox `integration_exec` is said before the smaller
        // tools listed there, which take only what it leaves.
        let sandboxed = [("files_edit_on_node", 500), ("integration_catalog", 222), ("integration_exec", 1_144), ("sandbox_preview", 562)].map(|(name, bytes)| tool(name, padded(bytes)));
        let sandboxed: Vec<ToolSpec> = list[..1].iter().cloned().chain(sandboxed).chain(list[5..].iter().cloned()).collect();
        assert_eq!(names_said(&note("antigravity", "pill", true, &sandboxed).unwrap()), ["tool_find", "integration_catalog", "integration_exec", "item_claim", "board_read", "wiki_read"]);

        let last = pill_proto::command::HIVE_CHECK_IN_FIRST_REACHED.len();
        for tier in [Core::Hive, Core::Worker] {
            for (at, name) in TIERED_FILL_HEAD.iter().enumerate() {
                assert_eq!(note_rank(name, tier, true), Some((6, 0, at)), "{tier:?} {name}");
            }
            assert_eq!(note_rank("integration_exec", tier, true), Some((6, 0, 6)), "{tier:?}");
            for name in ["integration_catalog", "recall_read"] {
                assert_eq!(note_rank(name, tier, true), Some((7, 0, last)), "{tier:?} {name}");
            }
        }
        for name in TIERED_FILL_HEAD.iter().chain(&["integration_catalog", "recall_read"]) {
            let home = HOME_FILL.iter().position(|fill| fill == name).map(|at| (6, 0, at));
            assert_eq!(note_rank(name, Core::Home, true), home, "{name}");
            for tier in [Core::Hive, Core::Worker, Core::Home] {
                assert_eq!((rank(name, tier), note_rank(name, tier, false)), (None, None), "{tier:?} {name}");
            }
        }
        assert_eq!(HOME_FILL.map(|name| note_rank(name, Core::Home, true)), [Some((6, 0, 0)), Some((6, 0, 1))]);
        assert_eq!(HOME_FILL, ["integration_exec", "integration_catalog"]);
    }

    /// A Pi check-in is given its ledger and its state bare, where
    /// `PI_FIRST_REACHED` puts them (Hill-Climb 5B), and nothing else of a
    /// check-in's: the rest are what any Pi Hive is given, in the same order,
    /// as far as the room goes. No opening ranks them for it.
    #[test]
    fn a_pi_check_in_is_given_its_ledger_and_state_beside_a_pi_hives() {
        const OWN: [&str; 2] = ["project_set_check_in_ledger", "project_check_in_state"];
        let few: Vec<ToolSpec> = ["board_read", "item_stuck", "outcome_propose"].iter().map(|name| sized(name, 100)).collect();
        assert_eq!(pi_eager_tools(true, &with_check_in(few)), ["project_set_check_in_ledger", "project_check_in_state", "board_read", "item_stuck", "outcome_propose"]);
        let live = pi_eager_tools(true, &with_check_in(live_tiered(Core::Hive)));
        assert_eq!(live, ["thread_send", "item_claim", "item_close", "board_post", "record_rows", OWN[0], OWN[1], "board_read"]);
        let plain = pi_eager_tools(true, &live_tiered(Core::Hive));
        let rest: Vec<&String> = live.iter().filter(|name| !OWN.contains(&name.as_str())).collect();
        assert_eq!(rest, plain.iter().take(rest.len()).collect::<Vec<_>>());
        for name in check_in_first() {
            assert_eq!(rank(&name, Core::Hive), None, "{name}");
        }
    }

    /// The budgets every opening and Pi's bare list are weighed by: changed
    /// only on purpose, never to make a schema fit.
    #[test]
    fn the_budgets_are_as_they_were() {
        assert_eq!((BUDGET, PER_TOOL_MAX, PI_EAGER_BUDGET, pill_proto::command::LAZY_SLIM_OVER), (16 * 1024, 6 * 1024, 12 * 1024, 2 * 1024));
    }

    /// Slim is the Hive's alone: Home, the owner's assistant (the same
    /// tier: [`tier`] reads no project from its turn) and a worker are said
    /// every schema byte for byte as served, those over 2 KB too
    /// (`thread_create`, `job_start`, `item_file`), and never the slim
    /// header, on either surface.
    #[test]
    fn only_a_hive_is_said_slim_schemas() {
        let header = "(the largest without their optional fields' words";
        let large = ["thread_create", "job_start", "item_file"];
        // The owner's assistant is of Home's tier ([`tier`] reads no project
        // from its turn): "home" covers it.
        for (who, in_project, tier) in [("home", false, Core::Home), ("worker", true, Core::Worker)] {
            for (surface, tools) in [("full", live_full(tier)), ("tiered", live_tiered(tier))] {
                assert_eq!(super::tier(in_project, &tools), tier, "{who} {surface}");
                let said = note("antigravity", "pill", in_project, &tools).unwrap();
                assert!(!said.contains(header), "{who} {surface}: {said}");
                let mut lines = 0;
                for tool in &tools {
                    let Some(line) = said.lines().find(|line| line.starts_with(&format!("- `{}`: ", tool.name))) else { continue };
                    let served = serde_json::to_string(&crate::tools::input_schema(tool)).unwrap();
                    assert_eq!(line.split_once("`: ").unwrap().1, served, "{who} {surface}: `{}` is said byte for byte", tool.name);
                    lines += 1;
                }
                assert!(lines > 0, "{who} {surface}: {said}");
            }
            // Each large one, alone in the list, as served if said at all.
            for name in large {
                let size = LIVE_SIZES.iter().find(|(listed, ..)| *listed == name).map(|(_, size, slim, _)| (*size, *slim)).unwrap();
                assert!(size.0 > pill_proto::command::LAZY_SLIM_OVER && size.1 < size.0, "{name}: {size:?}");
                let spec = tool(name, padded_slim(size.0, size.1));
                let served = serde_json::to_string(&crate::tools::input_schema(&spec)).unwrap();
                assert_eq!(said_schema(&spec, tier), Some((served.clone(), false)), "{who}: `{name}`");
                if let Some(said) = note("antigravity", "pill", in_project, &[spec]) {
                    assert!(!said.contains(header), "{who}: {said}");
                    assert_eq!(said.lines().find_map(|line| line.strip_prefix(&format!("- `{name}`: "))), Some(served.as_str()), "{who}: {said}");
                }
            }
        }
        // Home said `thread_create` whole, as before the slim large schemas.
        let home = note("antigravity", "pill", false, &live_full(Core::Home)).unwrap();
        let create = live_full(Core::Home).into_iter().find(|tool| tool.name == "thread_create").unwrap();
        assert!(home.contains(&format!("- `thread_create`: {}", serde_json::to_string(&crate::tools::input_schema(&create)).unwrap())), "{home}");
    }

    /// A large schema is said slim: every field, type, word, choice and
    /// required list kept; a required field's words and pattern kept, an
    /// opaque object's words kept; every other description and pattern left
    /// out, a field named `description` kept. A schema of 2 KB or less is
    /// said as served.
    #[test]
    fn a_large_schema_is_said_slim_and_a_small_one_as_served() {
        let pad = "p".repeat(pill_proto::command::LAZY_SLIM_OVER);
        let large = json!({
            "type": "object",
            "required": ["title"],
            "properties": {
                "title": {"type": "string", "description": "What it is.", "pattern": "^t"},
                "description": {"type": ["string", "null"], "description": pad},
                "kind": {"type": "string", "enum": ["a", "b"], "description": "Which."},
                "holder": {"anyOf": [{"oneOf": [{"type": "object", "description": "One.", "properties": {"kind": {"const": "agent"}, "role": {"type": "string", "pattern": "^rol_"}}, "required": ["kind"]}]}, {"type": "null"}]},
                "waits_on": {"type": "array", "items": {"type": "object", "description": "A wait: `{on}`."}},
                "lease": {"type": "integer", "default": 1_800_000, "description": "Milliseconds."}
            }
        });
        let (said, slim) = said_schema(&tool("item_file", large.clone()), Core::Hive).unwrap();
        assert!(slim, "{said}");
        let said: serde_json::Value = serde_json::from_str(&said).unwrap();
        assert_eq!(said["required"], json!(["title"]));
        assert_eq!(said["properties"]["title"], json!({"type": "string", "description": "What it is.", "pattern": "^t"}));
        assert_eq!(said["properties"]["description"], json!({"type": ["string", "null"]}), "a field named `description` is a name");
        assert_eq!(said["properties"]["kind"], json!({"type": "string", "enum": ["a", "b"]}));
        assert_eq!(said["properties"]["holder"], json!({"anyOf": [{"oneOf": [{"type": "object", "properties": {"kind": {"const": "agent"}, "role": {"type": "string"}}, "required": ["kind"]}]}, {"type": "null"}]}));
        assert_eq!(said["properties"]["waits_on"], json!({"type": "array", "items": {"type": "object", "description": "A wait: `{on}`."}}), "an opaque object keeps its words");
        assert_eq!(said["properties"]["lease"], json!({"type": "integer", "default": 1_800_000}));
        // At 2 KB or less: as served, its words and all.
        let small = json!({"type": "object", "properties": {"note": {"type": "string", "description": "Why.", "pattern": "^n"}}});
        assert_eq!(said_schema(&tool("item_close", small.clone()), Core::Hive), Some((serde_json::to_string(&small).unwrap(), false)));
        let note_said = note("antigravity", "pill", true, &[tool("item_close", small)]).unwrap();
        assert!(note_said.starts_with("Complete input schemas of your most used `pill` tools: "), "{note_said}");
        // Said slim to a Hive (its list holds the marker) alone.
        let marker = pill_proto::command::HIVE_TIER_MARKER.replace('.', "_");
        let note_said = note("antigravity", "pill", true, &[tool("item_file", large), tool(&marker, json!({"type": "object"}))]).unwrap();
        assert!(note_said.starts_with("Complete input schemas of your most used `pill` tools (the largest without their optional fields' words, which their schema files say): "), "{note_said}");
    }
}
