//! A sealed compartment's integrations are never told apart from ones that
//! are not there, however a thread names them (#3491 N2/N3).
//!
//! - A connection whose reach names a sealed compartment's thread, a line
//!   kept for one, or a sealed project it leaves out is that compartment's,
//!   as one naming its project is (`scope::names_sealed`, the record's
//!   `setting::names_sealed`): refused as an id that is not there, one the
//!   thread made itself too, once the member keeps it for one.
//! - A thread names no id for an integration it makes (a connection or a
//!   Git account): whether one is taken would tell a sealed one is there.
//!   Refused with the same words for every id
//!   (`pill_record::MADE_ID_REFUSED`), nothing made.
//! - What an item waits on (a hold, a role's or a place's room) and what
//!   reports it (its `source`) read the same for a sealed row and one that
//!   is not there.
//! - A chosen id for any new row (`item.file`, a post of
//!   `board.post_many`, `sidebar_page.upsert`, `connection.make`,
//!   `git_account.add`) is refused with the same words for every id, free,
//!   the thread's own or a sealed one, though no thread's tool shows one
//!   (`#7648 m7`): its call is still read by the command's whole schema.
//! - Arguments that do not parse, a bare id for arguments, or a free-text
//!   field that is the id read the same for a sealed id and a missing one.
//! - A member's row names, of his notification overrides, only projects
//!   the thread sees and no device (#27952).
//!
//! Each call goes through a thread's token on the hub's socket: its tool
//! calls, made as its harness makes them (`Tools::run`), the same path an
//! MCP call takes.
//!
//! Run with `cargo test -p pill-hub --test walls sealed_oracles::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::ThreadId;
use serde_json::{json, Value};

/// An id of the shape of a connection's that the record does not have.
const MISSING: &str = "con_01M9A5T4XQ0S44Q5BAK8ENDVZC";

/// A hub, its list of tools made. The list is made the first time anything
/// asks for it, seconds on a machine under load: left to a thread's first
/// call, [`as_thread`] would wait for it inside the time its token has.
async fn start(config: Config, clock: Arc<ManualClock>) -> Hub {
    let hub = Hub::start(config, clock).await.unwrap();
    hub.tools.digest();
    hub
}

/// A client speaking as a thread, with the token the hub gave it, once
/// the token is good.
fn as_thread(hub: &Hub, thread: &str, now: i64) -> Client {
    let id = ThreadId::parse(thread).unwrap();
    let token = hub.tokens.for_thread(&id, now).unwrap();
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "thread", "token": token }));
    wait("the thread's token to be good", Duration::from_secs(10), || {
        (client.ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "projects" } }))["ok"] == true).then_some(())
    });
    client
}

/// A CLI already on a node, made by the member, reaching `reach`.
fn tool(member: &mut Client, name: &str, reach: Value) -> String {
    let id = member.created(
        "connection.make",
        json!({ "name": name, "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "tool-cli" } }),
    );
    member.done("reach.set", json!({ "target": { "kind": "connection", "connection": id }, "reach": reach }));
    id
}

fn connections(member: &mut Client) -> usize {
    member.get("rows", json!({ "kind": "connection" })).as_array().map_or(0, Vec::len)
}

/// A tool's name and its arguments for an id.
type Call = (&'static str, fn(&str) -> Value);
/// A way in (`command` or `read`), a tool's name, and its arguments for an
/// id, malformed.
type Shape = (&'static str, &'static str, Box<dyn Fn(&str) -> Value>);

/// An answer with the id it names put aside, and any revision (the hub's
/// own ticks move the record between two calls).
fn words(answer: &Value, id: &str) -> String {
    fn unrevised(value: &mut Value) {
        match value {
            Value::Object(map) => {
                map.retain(|key, _| key != "rev" && key != "revision");
                map.values_mut().for_each(unrevised);
            }
            Value::Array(items) => items.iter_mut().for_each(unrevised),
            _ => {}
        }
    }
    let mut answer = answer.clone();
    unrevised(&mut answer);
    answer.to_string().replace(id, "ID")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sealed_integration_reads_as_one_not_there_however_it_is_named() {
    let scratch = Scratch::new("sealed-oracles");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = start(config, clock.clone()).await;
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");

    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let vault = member.created("project.create", json!({ "name": "Client books" }));
    let sealed = member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let vault_thread = member.created("thread.create", json!({ "project": vault, "title": "Close the books", "harness": "a-harness" }));
    member.done("channel.add", json!({ "name": "Client line", "kind": "example" }));
    member.done("reach.set", json!({ "target": { "kind": "channel", "channel": "Client line" }, "reach": { "projects": { "kind": "only", "projects": [vault] }, "threads": { "kind": "none" } } }));

    let none = json!({ "kind": "none" });
    let ledger = tool(&mut member, "Private ledger", json!({ "projects": { "kind": "only", "projects": [vault] }, "threads": none }));
    let by_thread = tool(&mut member, "Books helper", json!({ "projects": none, "threads": { "kind": "only", "threads": [vault_thread] } }));
    let by_line = tool(&mut member, "Client line reader", json!({ "projects": none, "threads": none, "lines": ["Client line"] }));
    let tracker = tool(&mut member, "Launch tracker", json!({ "projects": { "kind": "only", "projects": [launch] }, "threads": none }));
    let shared = tool(&mut member, "Shared tool", json!({ "projects": { "kind": "all" }, "threads": { "kind": "all_outside" } }));

    // A thread of work outside projects: offered the connection tools.
    let home_id = member.created("thread.create", json!({ "title": "Morning things", "harness": "a-harness" }));
    let mut home = as_thread(&hub, &home_id, t0);
    let mut n = 0;
    let mut ask = |thread: &mut Client, request: Value| -> Value {
        n += 1;
        let mut request = request;
        request["id"] = json!(format!("call-{n}"));
        thread.ask(request)
    };

    // --- a reach naming a sealed thread or line ------------------------------

    // Each reads exactly as the ledger, and as an id not there: never "not
    // offered", never its name.
    let calls: [Call; 2] = [
        ("connection.test", |id| json!({ "connection": id })),
        ("connection.update", |id| json!({ "connection": id, "summary": "Mine now" })),
    ];
    for (name, args) in calls {
        let gone = ask(&mut home, json!({ "do": "command", "name": name, "args": args(MISSING) }));
        assert_eq!(gone["rejected"]["why"], "not_found", "{gone}");
        for (id, kept) in [(&ledger, "Private ledger"), (&by_thread, "Books helper"), (&by_line, "Client line reader")] {
            let refused = ask(&mut home, json!({ "do": "command", "name": name, "args": args(id) }));
            assert_eq!(words(&refused, id), words(&gone, MISSING), "{name} of {kept}");
            assert!(!refused.to_string().contains(kept) && !refused.to_string().contains("not offered"), "{refused}");
        }
    }
    // One kept for other work, not sealed, says only that it is not offered.
    let refused = ask(&mut home, json!({ "do": "command", "name": "connection.test", "args": { "connection": tracker } }));
    assert!(refused["error"].as_str().unwrap().contains("is not offered to this thread"), "{refused}");
    // One the thread made itself stays its own to test and mend, until the
    // member keeps it for the vault's thread or line: then it is not there
    // for the thread either (`scope::work_out`'s `made_by`), word for word.
    let make_own = |name: &str| json!({ "do": "command", "name": "connection.make", "args": { "name": name, "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "own-cli" } } });
    let gone = ask(&mut home, json!({ "do": "command", "name": "connection.test", "args": { "connection": MISSING } }));
    for (name, reach) in [
        ("Own notes", json!({ "projects": none, "threads": { "kind": "only", "threads": [vault_thread] } })),
        ("Own reader", json!({ "projects": none, "threads": none, "lines": ["Client line"] })),
    ] {
        let made = ask(&mut home, make_own(name));
        assert_eq!(made["ok"], true, "{made}");
        let own = member.get("rows", json!({ "kind": "connection" })).as_array().unwrap().iter().find(|row| row["row"]["name"] == name).unwrap_or_else(|| panic!("{name} not made"))["row"]["id"].as_str().unwrap().to_owned();
        let tested = ask(&mut home, json!({ "do": "command", "name": "connection.test", "args": { "connection": own } }));
        assert_ne!(tested["rejected"]["why"], "not_found", "its own, before: {tested}");
        member.done("reach.set", json!({ "target": { "kind": "connection", "connection": own }, "reach": reach }));
        let refused = ask(&mut home, json!({ "do": "command", "name": "connection.test", "args": { "connection": own } }));
        assert_eq!(words(&refused, &own), words(&gone, MISSING), "{name}, kept for the vault");
        assert!(!refused.to_string().contains(name) && !refused.to_string().contains(&vault_thread), "{refused}");
    }

    // --- a chosen id for a connection it makes --------------------------------

    // Free, its own, another project's, sealed: refused alike, before the
    // record reads a row, and nothing is made.
    let before = connections(&mut member);
    let make = |id: &str| json!({ "do": "command", "name": "connection.make", "args": { "id": id, "name": "Probe", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "probe-cli" } } });
    let free = ask(&mut home, make(MISSING));
    assert_eq!(free["ok"], false, "{free}");
    assert_eq!(free["rejected"]["why"], "invalid", "{free}");
    assert!(free["error"].as_str().unwrap().contains(pill_record::MADE_ID_REFUSED), "{free}");
    for id in [&ledger, &by_thread, &by_line, &tracker, &shared] {
        let refused = ask(&mut home, make(id));
        assert_eq!(words(&refused, id), words(&free, MISSING), "{id}");
    }
    assert_eq!(connections(&mut member), before, "nothing was made");
    // A Git account alike: free or the vault's, one answer, the record's.
    let vault_account = member.created(
        "git_account.add",
        json!({ "forge": "github", "host": "github.com", "login": "books-bot", "sign_in": { "kind": "app", "secret_ref": "git:books-bot", "how": "token" } }),
    );
    member.done("reach.set", json!({ "target": { "kind": "git_account", "git_account": vault_account }, "reach": { "projects": { "kind": "only", "projects": [vault] }, "threads": none } }));
    let accounts = |member: &mut Client| member.get("rows", json!({ "kind": "git_account" })).as_array().map_or(0, Vec::len);
    let had = accounts(&mut member);
    let add = |id: &str| json!({ "do": "command", "name": "git_account.add", "args": { "id": id, "forge": "github", "host": "github.com", "login": "probe-bot", "sign_in": { "kind": "app", "secret_ref": "git:probe-bot", "how": "token" } } });
    let no_account = "gac_01M9A5T4XQ0S44Q5BAK8ENDVZC";
    let free = ask(&mut home, add(no_account));
    assert_eq!(free["rejected"]["why"], "invalid", "{free}");
    assert!(free["error"].as_str().unwrap().contains(pill_record::MADE_ID_REFUSED), "{free}");
    let refused = ask(&mut home, add(&vault_account));
    assert_eq!(words(&refused, &vault_account), words(&free, no_account), "the vault's Git account");
    assert!(!refused.to_string().contains("books-bot"), "{refused}");
    assert_eq!(accounts(&mut member), had, "no Git account was made");
    // Without one, it makes its own as before.
    let made = ask(&mut home, json!({ "do": "command", "name": "connection.make", "args": { "name": "Probe", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "probe-cli" } } }));
    assert_eq!(made["ok"], true, "{made}");

    // --- malformed arguments ---------------------------------------------------

    // Whatever else is wrong with a call, a sealed id and a missing one are
    // answered alike: arguments of the wrong shape, a bare id for them, a
    // field the tool does not have, and a free-text field that is the id.
    let shapes: Vec<Shape> = vec![
        ("command", "connection.update", Box::new(|id| json!({ "connection": id, "runs_on": 5 }))),
        ("command", "connection.update", Box::new(|id| json!({ "connection": id, "declares": "everything" }))),
        ("command", "connection.test", Box::new(|id| json!({ "connection": id, "unasked": true }))),
        ("command", "connection.test", Box::new(|id| json!(id))),
        ("command", "connection.test", Box::new(|id| json!([id]))),
        ("command", "thread.register", Box::new(|id| json!({ "title": "Morning things", "short_desc": id }))),
        ("command", "thread.register", Box::new(|id| json!({ "title": id }))),
        ("read", "record.rows", Box::new(|id| json!({ "collection": "connections", "id": id }))),
        ("read", "record.rows", Box::new(|id| json!({ "collection": 7, "id": id }))),
    ];
    for (k, (kind, name, args)) in shapes.iter().enumerate() {
        let gone = ask(&mut home, json!({ "do": kind, "name": name, "args": args(MISSING) }));
        if *kind == "command" {
            assert_eq!(gone["ok"], false, "shape {k} ({name}) of a missing id: {gone}");
        }
        for id in [&ledger, &by_thread, &by_line] {
            let refused = ask(&mut home, json!({ "do": kind, "name": name, "args": args(id) }));
            assert_eq!(words(&refused, id), words(&gone, MISSING), "shape {k} ({name})");
            assert!(!refused.to_string().contains("Private ledger") && !refused.to_string().contains("not offered"), "{refused}");
        }
    }
    // A free-text field that is an id it is offered is just text.
    let registered = ask(&mut home, json!({ "do": "command", "name": "thread.register", "args": { "title": "Morning things", "short_desc": shared } }));
    assert_eq!(registered["ok"], true, "{registered}");
    hub.stop().await;
}

/// Security (#6553 M6): what an item waits on and what reports it read the
/// same, word for word but the id, for a sealed row and one that is not
/// there, through a thread's tool calls as its harness makes them. Waiting
/// on what it sees and naming itself as the source, it files as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sealed_row_reads_as_one_not_there_as_a_wait_or_a_source() {
    let scratch = Scratch::new("sealed-waits-and-sources");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = start(config, clock.clone()).await;
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");

    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let vault = member.created("project.create", json!({ "name": "Client books" }));
    let sealed = member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let vault_thread = member.created("thread.create", json!({ "project": vault, "title": "Close the books", "harness": "a-harness" }));
    let filed = |member: &mut Client, project: &str, title: &str| member.done("item.file", json!({ "project": project, "title": title }))["output"]["item"].as_str().unwrap().to_owned();
    let vault_item = filed(&mut member, &vault, "Close the quarter");
    let launch_item = filed(&mut member, &launch, "Print the posters");
    let vault_hold = member.created("hold.set", json!({ "reason": "Waiting on the auditor", "releases": { "kind": "go" }, "items": [vault_item] }));
    let launch_hold = member.created("hold.set", json!({ "reason": "Waiting on the printer", "releases": { "kind": "go" }, "items": [launch_item] }));
    let vault_role = member.created("role.create", json!({ "scope": { "kind": "project", "project": vault }, "name": "Vault Keeper", "harness": "a-harness" }));

    let worker_id = member.created("thread.create", json!({ "project": launch, "title": "Launch work", "harness": "a-harness" }));
    let mut worker = as_thread(&hub, &worker_id, t0);
    let mut n = 0;
    let mut ask = |thread: &mut Client, name: &str, args: Value| -> Value {
        n += 1;
        thread.ask(json!({ "id": format!("call-{n}"), "do": "command", "name": name, "args": args }))
    };

    // --- what it waits on -------------------------------------------------------

    let no_hold = "hld_01M9A5T4XQ0S44Q5BAK8ENDVZC";
    let no_role = "rol_01M9A5T4XQ0S44Q5BAK8ENDVZC";
    let waits = |on: Value| json!({ "project": launch, "title": "Waits", "waits_on": [{ "on": on }] });
    let cases = [
        (json!({ "kind": "hold", "hold": vault_hold }), vault_hold.clone(), json!({ "kind": "hold", "hold": no_hold }), no_hold),
        (
            json!({ "kind": "capacity", "of": { "kind": "role", "role": vault_role } }),
            vault_role.clone(),
            json!({ "kind": "capacity", "of": { "kind": "role", "role": no_role } }),
            no_role,
        ),
    ];
    for (kept, kept_id, gone, gone_id) in cases {
        let missing = ask(&mut worker, "item.file", waits(gone));
        assert_eq!(missing["rejected"]["why"], "not_found", "{missing}");
        let refused = ask(&mut worker, "item.file", waits(kept));
        assert_eq!(words(&refused, &kept_id), words(&missing, gone_id), "a wait on {kept_id}");
        assert!(!refused.to_string().contains("Vault Keeper") && !refused.to_string().contains("auditor"), "{refused}");
    }
    // One it sees, it waits on.
    let waited = ask(&mut worker, "item.file", waits(json!({ "kind": "hold", "hold": launch_hold })));
    assert_eq!(waited["ok"], true, "{waited}");

    // --- what reports it -----------------------------------------------------------

    let reported = |thread: &str| json!({ "project": launch, "title": "Reported", "source": { "kind": "thread", "thread": thread } });
    let no_thread = "thr_01M9A5T4XQ0S44Q5BAK8ENDVZC";
    let missing = ask(&mut worker, "item.file", reported(no_thread));
    assert_eq!(missing["rejected"]["why"], "not_found", "{missing}");
    let refused = ask(&mut worker, "item.file", reported(&vault_thread));
    assert_eq!(words(&refused, &vault_thread), words(&missing, no_thread), "the vault's thread as its source");
    let own = ask(&mut worker, "item.file", reported(&worker_id));
    assert_eq!(own["ok"], true, "{own}");
    hub.stop().await;
}

/// Security (`#7648` P2-3): a thread reads a resource by its reach, as it
/// reads an account or a place: a sealed thread sees its compartment's
/// resource, held by nobody, and not an open one; an open thread sees the
/// open one and not the compartment's. A resource both reach is read with
/// only the holders the reader sees.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resource_is_read_by_its_reach_with_only_the_holders_seen() {
    let scratch = Scratch::new("sealed-resources");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = start(config, clock.clone()).await;
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");

    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let vault = member.created("project.create", json!({ "name": "Client books" }));
    let sealed = member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let vault_thread = member.created("thread.create", json!({ "project": vault, "title": "Close the books", "harness": "a-harness" }));
    let launch_thread = member.created("thread.create", json!({ "project": launch, "title": "Launch work", "harness": "a-harness" }));

    let vaults = member.created(
        "resource.add",
        json!({ "name": "The vault printer", "at_once": 1, "reach": { "projects": { "kind": "compartments", "compartments": [sealed] }, "threads": { "kind": "none" } } }),
    );
    let open = member.created("resource.add", json!({ "name": "The shared printer", "at_once": 1 }));
    let bridge = member.created(
        "resource.add",
        json!({ "name": "The bridge printer", "at_once": 2, "reach": { "projects": { "kind": "only", "projects": [launch, vault] }, "threads": { "kind": "none" } } }),
    );
    member.done("resource.take", json!({ "resource": bridge, "by": { "kind": "thread", "thread": vault_thread } }));

    let resources = |client: &mut Client| -> Vec<Value> {
        // Read whole: a thread's list is brief by default, without holders.
        let answer = client.ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "resources", "view": "full" } }));
        assert_eq!(answer["ok"], true, "{answer}");
        answer["result"]["rows"].as_array().cloned().unwrap_or_default()
    };
    let ids = |rows: &[Value]| -> Vec<String> { rows.iter().filter_map(|r| r["id"].as_str().map(str::to_owned)).collect() };
    let holders = |rows: &[Value], id: &str| -> Vec<String> {
        let row = rows.iter().find(|r| r["id"] == id).unwrap_or_else(|| panic!("{id} is read"));
        row["holders"].as_array().unwrap().iter().filter_map(|h| h["by"]["thread"].as_str().map(str::to_owned)).collect()
    };

    let mut inside = as_thread(&hub, &vault_thread, t0);
    let seen = resources(&mut inside);
    let seen_ids = ids(&seen);
    assert!(seen_ids.contains(&vaults), "a sealed thread reads its compartment's unheld resource: {seen_ids:?}");
    assert!(!seen_ids.contains(&open), "an open resource is kept from sealed work: {seen_ids:?}");
    assert!(seen_ids.contains(&bridge), "{seen_ids:?}");
    assert_eq!(holders(&seen, &bridge), vec![vault_thread.clone()], "it reads its own hold");

    let mut outside = as_thread(&hub, &launch_thread, t0);
    let seen = resources(&mut outside);
    let seen_ids = ids(&seen);
    assert!(seen_ids.contains(&open), "{seen_ids:?}");
    assert!(!seen_ids.contains(&vaults), "a sealed compartment's resource is kept from open work: {seen_ids:?}");
    assert!(seen_ids.contains(&bridge), "{seen_ids:?}");
    assert!(holders(&seen, &bridge).is_empty(), "a sealed thread's hold is kept from open work");
    assert!(!serde_json::to_string(&seen).unwrap().contains(&vault_thread), "the sealed thread's id is never read");
    hub.stop().await;
}

/// A Sidebar Page that passes the lint (`sidebar_page_guide`).
const PAGE: &str = "<!doctype html><html><head><style>.u-page{padding:16px;color:var(--u-text)}.card{border-radius:12px}</style></head>\
<body><main class=\"u-page\"><h2>Release board</h2><div class=\"card\" id=\"rows\"></div></main>\
<script>const rows = await pill.call('wiki.index', {}); pill.ready();</script></body></html>";

/// A command a thread sends with a chosen id: its name, its arguments for
/// an id, a free id, ids already taken (the thread's own, the vault's), and
/// the vault's words its refusal never says.
type ChosenId = (&'static str, Box<dyn Fn(&str) -> Value>, &'static str, Vec<String>, &'static [&'static str]);

/// A schema with the definition it names (`#/$defs/<Name>`) followed in
/// `root`, and an optional value's `null` left out.
fn followed<'a>(root: &'a Value, schema: &'a Value) -> &'a Value {
    if let Some(name) = schema.get("$ref").and_then(Value::as_str).and_then(|r| r.strip_prefix("#/$defs/")) {
        return followed(root, &root["$defs"][name]);
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(some) = schema.get(key).and_then(Value::as_array).and_then(|options| options.iter().find(|o| o["type"] != "null")) {
            return followed(root, some);
        }
    }
    schema
}

/// Whether a command's whole schema reads an `id`: its own, or with
/// `posts` a post's.
fn reads_id(schema: &Value, posts: bool) -> bool {
    let whole = followed(schema, schema);
    let named = if posts { followed(schema, &followed(schema, &whole["properties"]["posts"])["items"]) } else { whole };
    named["properties"].get("id").is_some()
}

/// The first id of a prefix an answer names.
fn id_in(answer: &Value, prefix: &str) -> String {
    let said = answer.to_string();
    said.split(prefix).nth(1).map(|rest| format!("{prefix}{}", &rest[..26])).unwrap_or_else(|| panic!("no {prefix} in {said}"))
}

/// Security (`#7648 m7`): a thread's tools never show the `id` of a new
/// row it would choose (the record mints it), yet a call that sends one
/// anyway is still read by the command's whole schema
/// (`tools::argument_schemas`) and refused by the record with the same
/// words for every id: free, the thread's own, a sealed compartment's.
/// Through the thread's socket and through its tool calls as its harness
/// makes them (`Tools::call_as_thread`, an MCP call's path), word for word
/// but the id, nothing of the sealed row told and nothing made.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chosen_id_no_tool_shows_is_refused_alike_for_every_id() {
    let scratch = Scratch::new("sealed-chosen-ids");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = start(config, clock.clone()).await;
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");

    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let vault = member.created("project.create", json!({ "name": "Client books" }));
    let sealed = member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let vault_thread = member.created("thread.create", json!({ "project": vault, "title": "Close the books", "harness": "a-harness" }));
    let worker_id = member.created("thread.create", json!({ "project": launch, "title": "Launch work", "harness": "a-harness" }));
    // A thread of work outside projects: offered the Git account tools.
    let home_id = member.created("thread.create", json!({ "title": "Morning things", "harness": "a-harness" }));
    let mut worker = as_thread(&hub, &worker_id, t0);
    let mut inside = as_thread(&hub, &vault_thread, t0);
    let mut home = as_thread(&hub, &home_id, t0);
    let mut n = 0;
    let mut ask = |thread: &mut Client, name: &str, args: Value| -> Value {
        n += 1;
        thread.ask(json!({ "id": format!("call-{n}"), "do": "command", "name": name, "args": args }))
    };

    // --- no tool shows it; the whole schema still reads it ------------------------

    let offered = pill_hub::tools::offered(None);
    let schemas = pill_hub::tools::argument_schemas(&offered, &[], &[]);
    for command in ["item.file", "board.post_many", "sidebar_page.upsert", "connection.make", "git_account.add"] {
        assert!(pill_hub::tools::strips_chosen_id(command), "{command}");
        let (tool, _) = offered.iter().find(|(_, c)| *c == command).unwrap_or_else(|| panic!("{command} is offered"));
        let shown = tool.input.to_string();
        assert!(tool.input["properties"].get("id").is_none(), "{command} shows a chosen id: {shown}");
        if command == "board.post_many" {
            assert!(!shown.contains("\"id\""), "a post's chosen id is never shown: {shown}");
        }
        assert!(reads_id(&schemas[&tool.name], command == "board.post_many"), "{command} still reads a sent id, to refuse it: {}", schemas[&tool.name]);
    }

    // --- rows of the thread's own and of the vault --------------------------------

    let own_item = id_in(&ask(&mut worker, "item.file", json!({ "project": launch, "title": "Print the posters" })), "itm_");
    let vault_item = member.done("item.file", json!({ "project": vault, "title": "Close the quarter" }))["output"]["item"].as_str().unwrap().to_owned();
    let own_post = id_in(&ask(&mut worker, "board.post", json!({ "channel": "notes", "body": "Launch notes" })), "bpo_");
    let vault_post = id_in(&ask(&mut inside, "board.post", json!({ "channel": "ledger", "body": "Auditor's figures" })), "bpo_");
    let page = |slug: &str, title: &str| json!({ "slug": slug, "title": title, "html": PAGE });
    let own_page = id_in(&ask(&mut worker, "sidebar_page.upsert", page("launch-board", "Launch board")), "spg_");
    let vault_page = id_in(&ask(&mut inside, "sidebar_page.upsert", page("vault-board", "Vault board")), "spg_");
    let made = ask(&mut worker, "connection.make", json!({ "name": "Launch helper", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "launch-cli" } }));
    assert_eq!(made["ok"], true, "{made}");
    let own_connection = member.get("rows", json!({ "kind": "connection" })).as_array().unwrap().iter().find(|row| row["row"]["name"] == "Launch helper").expect("its own connection")["row"]["id"].as_str().unwrap().to_owned();
    let vault_connection = tool(&mut member, "Private ledger", json!({ "projects": { "kind": "only", "projects": [vault] }, "threads": { "kind": "none" } }));
    let git = |login: &str| json!({ "forge": "github", "host": "github.com", "login": login, "sign_in": { "kind": "app", "secret_ref": format!("git:{login}"), "how": "token" } });
    let launch_account = member.created("git_account.add", git("launch-bot"));
    member.done("reach.set", json!({ "target": { "kind": "git_account", "git_account": launch_account }, "reach": { "projects": { "kind": "only", "projects": [launch] }, "threads": { "kind": "none" } } }));
    let vault_account = member.created("git_account.add", git("books-bot"));
    member.done("reach.set", json!({ "target": { "kind": "git_account", "git_account": vault_account }, "reach": { "projects": { "kind": "only", "projects": [vault] }, "threads": { "kind": "none" } } }));

    // --- refused alike: free, its own, the vault's --------------------------------

    let with_id = |mut args: Value, id: &str| {
        args["id"] = json!(id);
        args
    };
    let launch_for_item = launch.clone();
    let cases: Vec<ChosenId> = vec![
        ("item.file", Box::new(move |id| with_id(json!({ "project": launch_for_item, "title": "Mine" }), id)), "itm_01M9A5T4XQ0S44Q5BAK8ENDVZC", vec![own_item, vault_item], &["Close the quarter"]),
        (
            "board.post_many",
            Box::new(|id| json!({ "posts": [{ "channel": "notes", "body": "first" }, { "id": id, "channel": "notes", "body": "second" }] })),
            "bpo_01M9A5T4XQ0S44Q5BAK8ENDVZC",
            vec![own_post, vault_post],
            &["Auditor's figures", "ledger"],
        ),
        ("sidebar_page.upsert", Box::new(move |id| with_id(page("another-board", "Another board"), id)), "spg_01M9A5T4XQ0S44Q5BAK8ENDVZC", vec![own_page, vault_page], &["Vault board", "vault-board"]),
        (
            "connection.make",
            Box::new(|id| json!({ "id": id, "name": "Probe", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "probe-cli" } })),
            MISSING,
            vec![own_connection, vault_connection],
            &["Private ledger"],
        ),
        ("git_account.add", Box::new(move |id| with_id(git("probe-bot"), id)), "gac_01M9A5T4XQ0S44Q5BAK8ENDVZC", vec![launch_account, vault_account], &["books-bot"]),
    ];
    let worker_thread = ThreadId::parse(&worker_id).unwrap();
    let home_thread = ThreadId::parse(&home_id).unwrap();
    // Every row family a refused call could have made: items, board posts
    // (`board.post_many`'s first post names no id, and goes with the
    // second), Sidebar Pages, connections and Git accounts.
    let families = ["item", "board_post", "sidebar_page", "connection", "git_account"];
    let counts = |member: &mut Client| -> Vec<(&str, usize)> {
        families.iter().map(|kind| (*kind, member.get("rows", json!({ "kind": kind })).as_array().map_or(0, Vec::len))).collect()
    };
    let had = counts(&mut member);
    assert!(had.iter().all(|(_, n)| *n > 0), "each family has rows to count: {had:?}");
    let mut calls = 0;
    for (command, args, free_id, taken, kept) in &cases {
        let (command, free_id): (&str, &str) = (command, free_id);
        // A Git account is offered to work outside projects alone.
        let (caller, thread) = if command == "git_account.add" { (&mut home, &home_thread) } else { (&mut worker, &worker_thread) };
        let tool = pill_hub::tools::tool_name(command);
        // Through the socket.
        let free = ask(caller, command, args(free_id));
        assert_eq!(free["ok"], false, "{command}: {free}");
        assert_eq!(free["rejected"]["why"], "invalid", "{command}: {free}");
        assert!(free["error"].as_str().unwrap().contains(pill_record::CHOSEN_ID_REFUSED), "{command}: {free}");
        // As its harness calls its tool: read by the whole schema, refused by the record.
        calls += 1;
        let free_call = format!("chosen-{calls}");
        let (content, error) = Box::pin(hub.tools.call_as_thread(thread, &free_call, &tool, args(free_id))).await;
        let free_error = error.unwrap_or_else(|| panic!("{tool} with a chosen id was done: {content}"));
        // A tool the thread is not listed is told its schema after the
        // refusal, on a line of its own: the record's refusal comes first,
        // so the call was read as sent, and the schema it is told shows no id.
        let (refusal, told) = free_error.split_once("\nThe input schema of").unwrap_or((&free_error, ""));
        assert!(refusal.contains(pill_record::CHOSEN_ID_REFUSED), "{tool}: {free_error}");
        if !told.is_empty() {
            let shown: Value = serde_json::from_str(told.split_once(": ").map_or("", |(_, schema)| schema)).unwrap_or_else(|why| panic!("{tool}: {why}: {told}"));
            assert!(shown["properties"].get("id").is_none(), "{tool} is told a chosen id: {told}");
        }
        for id in taken {
            let id: &str = id;
            let refused = ask(caller, command, args(id));
            assert_eq!(words(&refused, id), words(&free, free_id), "{command} naming {id}");
            calls += 1;
            let call = format!("chosen-{calls}");
            let (content, error) = Box::pin(hub.tools.call_as_thread(thread, &call, &tool, args(id))).await;
            let error = error.unwrap_or_else(|| panic!("{tool} naming {id} was done: {content}"));
            assert_eq!(error.replace(id, "ID").replace(&call, "CALL"), free_error.replace(free_id, "ID").replace(&free_call, "CALL"), "{tool} naming {id}");
            for name in kept.iter() {
                assert!(!refused.to_string().contains(name) && !error.contains(name), "{command} tells of the vault: {refused} {error}");
            }
        }
    }
    // Nothing was made under any of them; without one, it files as before.
    assert_eq!(counts(&mut member), had, "nothing was made");
    let left_out = ask(&mut worker, "item.file", json!({ "project": launch, "title": "Mine" }));
    assert_eq!(left_out["ok"], true, "{left_out}");
    assert_eq!(counts(&mut member)[0].1, had[0].1 + 1, "an item filed without an id is made");
    hub.stop().await;
}

/// Security (`#12479` F1): the sealed wall stands both ways. A thread in a
/// sealed compartment (its project's Hive, or a sealed root's helper
/// outside projects), and one with a sealed side (an open project's Hive
/// helping a sealed root), is not told an open connection or Git account
/// that does not cover it is there: however it names one (a command, a
/// read, a role's or an ask's part, malformed arguments, free text, a
/// chosen id), it reads as an id that is not there, word for word but the
/// id. One it made itself is not kept once a sealed wall stands between
/// them, whether its reach was moved off or its root was moved in. What
/// covers it, it still uses; an open thread is still told why an open one
/// is not offered.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_open_integration_reads_as_one_not_there_to_sealed_and_straddling_work() {
    let scratch = Scratch::new("sealed-oracles-both-ways");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = start(config, clock.clone()).await;
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");

    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let side = member.created("project.create", json!({ "name": "Side work" }));
    let vault = member.created("project.create", json!({ "name": "Client books" }));
    let sealed = member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    // The vault's Hive, and its helper outside projects (Home's tools).
    let vault_thread = member.created("thread.create", json!({ "project": vault, "title": "Close the books", "harness": "a-harness" }));
    let vault_helper = member.created("thread.create", json!({ "title": "Looks a thing up", "harness": "a-harness", "parent": { "thread": vault_thread, "as": "helper" } }));
    // A discussion with the launch's Hive helping the sealed root: it
    // straddles the wall.
    let straddler = member.created("thread.create", json!({ "project": launch, "title": "Straddles", "harness": "a-harness", "parent": { "thread": vault_thread, "as": "helper" } }));
    let launch_thread = member.created("thread.create", json!({ "project": launch, "title": "Launch work", "harness": "a-harness" }));
    member.done("channel.add", json!({ "name": "Open line", "kind": "example" }));

    let none = json!({ "kind": "none" });
    let only = |projects: &[&String]| json!({ "projects": { "kind": "only", "projects": projects }, "threads": { "kind": "none" } });
    let everywhere = json!({ "projects": { "kind": "all" }, "threads": { "kind": "all_outside" } });
    // Covering: the vault's own, and one reaching both sides of the wall.
    let vault_tool = tool(&mut member, "Vault reader", only(&[&vault]));
    let bridge = tool(&mut member, "Bridge reader", only(&[&launch, &vault]));
    // Open, covering neither the vault nor the straddler's root.
    let shared = tool(&mut member, "Shared tool", everywhere.clone());
    let tracker = tool(&mut member, "Launch tracker", only(&[&launch]));
    let by_line = tool(&mut member, "Open line reader", json!({ "projects": none, "threads": none, "lines": ["Open line"] }));
    let account = |member: &mut Client, login: &str, reach: Value| -> String {
        let id = member.created("git_account.add", json!({ "forge": "github", "host": "github.com", "login": login, "sign_in": { "kind": "app", "secret_ref": format!("git:{login}"), "how": "token" } }));
        member.done("reach.set", json!({ "target": { "kind": "git_account", "git_account": id }, "reach": reach }));
        id
    };
    let vault_account = account(&mut member, "books-bot", only(&[&vault]));
    let bridge_account = account(&mut member, "bridge-bot", only(&[&launch, &vault]));
    let open_account = account(&mut member, "open-bot", everywhere.clone());
    let launch_account = account(&mut member, "launch-bot", only(&[&launch]));
    let side_account = account(&mut member, "side-bot", only(&[&side]));
    let no_account = "gac_01M9A5T4XQ0S44Q5BAK8ENDVZC";

    let mut hive = as_thread(&hub, &vault_thread, t0);
    let mut helper = as_thread(&hub, &vault_helper, t0);
    let mut straddling = as_thread(&hub, &straddler, t0);
    let mut launch_client = as_thread(&hub, &launch_thread, t0);
    let mut n = 0;
    let mut ask = |thread: &mut Client, kind: &str, name: &str, args: Value| -> Value {
        n += 1;
        thread.ask(json!({ "id": format!("call-{n}"), "do": kind, "name": name, "args": args }))
    };
    // Never its name, never "not offered", never a sealed wall: in what is
    // said of the call, before the tool's own input schema (the same for
    // every id) that a refusal of its arguments ends with.
    let unseen = |refused: &Value, name: &str| {
        let whole = refused.to_string();
        let said = whole.split("The input schema of `").next().unwrap_or_default();
        assert!(!whole.contains(name) && !said.contains("not offered") && !said.contains("sealed"), "{name}: {whole}");
    };
    let test = |id: &str| json!({ "connection": id });
    let preflight = |id: &str| json!({ "action": "remove", "target": { "kind": "connection", "connection": id } });

    // What covers each it still uses, through the very tools probed below:
    // never read as not there, so none of them is refused for its tier.
    for (who, thread, own, own_account, thread_id) in [
        ("the vault's Hive", &mut hive, [&vault_tool, &bridge], [&vault_account, &bridge_account], &vault_thread),
        ("the vault's helper", &mut helper, [&vault_tool, &bridge], [&vault_account, &bridge_account], &vault_helper),
        ("the straddler", &mut straddling, [&bridge, &bridge], [&bridge_account, &bridge_account], &straddler),
    ] {
        let link = |id: &str| json!({ "repo": "someone/app", "number": 12, "git_account": id, "thread": thread_id });
        for connection in own {
            for (kind, name, args) in [("command", "connection.test", &test as &dyn Fn(&str) -> Value), ("read", "lifecycle.preflight", &preflight)] {
                let gone = ask(&mut *thread, kind, name, args(MISSING));
                assert!(gone["error"].as_str().is_some_and(|said| said.contains(MISSING)), "{who}: {name} of a missing id: {gone}");
                let used = ask(&mut *thread, kind, name, args(connection));
                assert_ne!(words(&used, connection), words(&gone, MISSING), "{who}: {name} of its own {connection}");
            }
        }
        for git_account in own_account {
            let gone = ask(&mut *thread, "command", "pr.link", link(no_account));
            assert!(gone["error"].as_str().is_some_and(|said| said.contains(no_account)), "{who}: a missing account: {gone}");
            let used = ask(&mut *thread, "command", "pr.link", link(git_account));
            assert_ne!(words(&used, git_account), words(&gone, no_account), "{who}: its own {git_account}");
        }
    }

    // --- naming what does not cover them ---------------------------------------

    // Every way a connection is named, and every way a Git account is.
    let (v, t) = (vault.clone(), vault_thread.clone());
    let by_connection: Vec<Shape> = vec![
        ("command", "connection.test", Box::new(|id| json!({ "connection": id }))),
        ("command", "connection.update", Box::new(|id| json!({ "connection": id, "summary": "Mine now" }))),
        ("command", "role.create", Box::new(move |id| json!({ "scope": { "kind": "project", "project": v }, "name": "Probe Keeper", "harness": "a-harness", "may_use": { "connections": [id] } }))),
        ("command", "ask.raise", Box::new(|id| json!({ "title": "Sign in?", "blocking": false, "parts": [{ "id": "p1", "kind": "connect", "connection": id }] }))),
        ("read", "lifecycle.preflight", Box::new(|id| json!({ "action": "remove", "target": { "kind": "connection", "connection": id } }))),
        // Malformed, a bare id, and free text.
        ("command", "connection.update", Box::new(|id| json!({ "connection": id, "runs_on": 5 }))),
        ("command", "connection.test", Box::new(|id| json!(id))),
        ("command", "thread.register", Box::new(|id| json!({ "title": "Probing", "short_desc": id }))),
    ];
    let v = vault.clone();
    let by_account: Vec<Shape> = vec![
        ("command", "pr.link", Box::new(move |id| json!({ "repo": "someone/app", "number": 12, "git_account": id, "thread": t }))),
        ("command", "project.set_repos", Box::new(move |id| json!({ "project": v, "repos": [{ "repo": "acme/site", "git_account": id }] }))),
        // Malformed, a bare id, and free text.
        ("command", "pr.link", Box::new(|id| json!({ "repo": 7, "number": "twelve", "git_account": id }))),
        ("command", "pr.link", Box::new(|id| json!(id))),
        ("command", "thread.register", Box::new(|id| json!({ "title": "Probing", "short_desc": id }))),
    ];
    let open_connections = [(&shared, "Shared tool"), (&tracker, "Launch tracker"), (&by_line, "Open line reader")];
    let open_accounts = [(&open_account, "open-bot"), (&launch_account, "launch-bot"), (&side_account, "side-bot")];
    for (who, thread) in [("the vault's Hive", &mut hive), ("the vault's helper", &mut helper), ("the straddler", &mut straddling)] {
        for (k, (kind, name, args)) in by_connection.iter().enumerate() {
            let gone = ask(&mut *thread, kind, name, args(MISSING));
            for (id, kept) in open_connections {
                let refused = ask(&mut *thread, kind, name, args(id));
                assert_eq!(words(&refused, id), words(&gone, MISSING), "{who}: shape {k} ({name}) of {kept}");
                unseen(&refused, kept);
            }
        }
        for (k, (kind, name, args)) in by_account.iter().enumerate() {
            let gone = ask(&mut *thread, kind, name, args(no_account));
            for (id, kept) in open_accounts {
                let refused = ask(&mut *thread, kind, name, args(id));
                assert_eq!(words(&refused, id), words(&gone, no_account), "{who}: shape {k} ({name}) of {kept}");
                unseen(&refused, kept);
            }
        }
    }
    // The straddler is not told of the vault's own either: it does not
    // cover the straddler's open side.
    let gone = ask(&mut straddling, "command", "connection.test", test(MISSING));
    let refused = ask(&mut straddling, "command", "connection.test", test(&vault_tool));
    assert_eq!(words(&refused, &vault_tool), words(&gone, MISSING), "the vault's, to the straddler");
    unseen(&refused, "Vault reader");

    // --- a chosen id for what it makes -----------------------------------------

    // Open or missing, the record's one answer, and nothing made.
    let before = connections(&mut member);
    let make = |id: &str| json!({ "id": id, "name": "Probe", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "probe-cli" } });
    let add = |id: &str| json!({ "id": id, "forge": "github", "host": "github.com", "login": "probe-bot", "sign_in": { "kind": "app", "secret_ref": "git:probe-bot", "how": "token" } });
    for (who, thread) in [("the vault's Hive", &mut hive), ("the vault's helper", &mut helper), ("the straddler", &mut straddling)] {
        let free = ask(&mut *thread, "command", "connection.make", make(MISSING));
        assert_eq!(free["rejected"]["why"], "invalid", "{who}: {free}");
        assert!(free["error"].as_str().unwrap().contains(pill_record::MADE_ID_REFUSED), "{who}: {free}");
        for (id, kept) in open_connections {
            let refused = ask(&mut *thread, "command", "connection.make", make(id));
            assert_eq!(words(&refused, id), words(&free, MISSING), "{who}: {kept}");
            unseen(&refused, kept);
        }
        // Adding a Git account is Home's alone: the helper's is the
        // record's one answer.
        let free = ask(&mut *thread, "command", "git_account.add", add(no_account));
        if who == "the vault's helper" {
            assert!(free["error"].as_str().unwrap().contains(pill_record::MADE_ID_REFUSED), "{who}: {free}");
        }
        for (id, kept) in open_accounts {
            let refused = ask(&mut *thread, "command", "git_account.add", add(id));
            assert_eq!(words(&refused, id), words(&free, no_account), "{who}: {kept}");
            unseen(&refused, kept);
        }
    }
    assert_eq!(connections(&mut member), before, "nothing was made");

    // --- what it made, across the wall --------------------------------------------

    let own_id = |member: &mut Client, name: &str| -> String {
        member.get("rows", json!({ "kind": "connection" })).as_array().unwrap().iter().find(|row| row["row"]["name"] == name).unwrap_or_else(|| panic!("{name} not made"))["row"]["id"].as_str().unwrap().to_owned()
    };
    let make_own = |name: &str| json!({ "name": name, "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "own-cli" } });
    // The vault Hive's own, its reach moved to an open project.
    let made = ask(&mut hive, "command", "connection.make", make_own("Own vault notes"));
    assert_eq!(made["ok"], true, "{made}");
    let own = own_id(&mut member, "Own vault notes");
    let gone = ask(&mut hive, "command", "connection.test", test(MISSING));
    let tested = ask(&mut hive, "command", "connection.test", test(&own));
    assert_ne!(words(&tested, &own), words(&gone, MISSING), "its own, before: {tested}");
    member.done("reach.set", json!({ "target": { "kind": "connection", "connection": own }, "reach": only(&[&launch]) }));
    let gone = ask(&mut hive, "command", "connection.test", test(MISSING));
    let refused = ask(&mut hive, "command", "connection.test", test(&own));
    assert_eq!(words(&refused, &own), words(&gone, MISSING), "its own, moved to the open project");
    unseen(&refused, "Own vault notes");
    // An open thread's own and its helper's, everywhere; then the thread
    // moved into the vault (its Hive's discussion now), its helper with it.
    let morning = member.created("thread.create", json!({ "title": "Morning things", "harness": "a-harness" }));
    let errand_id = member.created("thread.create", json!({ "title": "Runs an errand", "harness": "a-harness", "parent": { "thread": morning, "as": "helper" } }));
    let mut home = as_thread(&hub, &morning, t0);
    let mut errand = as_thread(&hub, &errand_id, t0);
    let mut owns = Vec::new();
    for (who, thread, name) in [("the moved thread", &mut home, "Own morning notes"), ("its helper", &mut errand, "Own errand notes")] {
        let made = ask(&mut *thread, "command", "connection.make", make_own(name));
        assert_eq!(made["ok"], true, "{who}: {made}");
        let own = own_id(&mut member, name);
        let gone = ask(&mut *thread, "command", "connection.test", test(MISSING));
        let tested = ask(&mut *thread, "command", "connection.test", test(&own));
        assert_ne!(words(&tested, &own), words(&gone, MISSING), "{who}: its own, open: {tested}");
        owns.push(own);
    }
    member.done("thread.move", json!({ "thread": morning, "project": vault }));
    for ((who, thread, name), own) in [("the moved thread", &mut home, "Own morning notes"), ("its helper", &mut errand, "Own errand notes")].into_iter().zip(&owns) {
        let gone = ask(&mut *thread, "command", "connection.test", test(MISSING));
        let refused = ask(&mut *thread, "command", "connection.test", test(own));
        assert_eq!(words(&refused, own), words(&gone, MISSING), "{who}: its own, moved into the vault");
        unseen(&refused, name);
        // Still a caller of the tool, and what covers it now it uses.
        let tested = ask(&mut *thread, "command", "connection.test", test(&vault_tool));
        assert_ne!(words(&tested, &vault_tool), words(&gone, MISSING), "{who}: the vault's, once moved: {tested}");
    }

    // --- an open thread is still told why ----------------------------------------

    let refused = ask(&mut launch_client, "command", "connection.test", test(&by_line));
    assert!(refused["error"].as_str().unwrap().contains("`Open line reader` is not offered to this thread"), "{refused}");
    let refused = ask(&mut launch_client, "command", "pr.link", json!({ "repo": "someone/app", "number": 12, "git_account": side_account, "thread": launch_thread }));
    assert!(refused["error"].as_str().unwrap().contains("`side-bot on github.com` is not offered to this thread"), "{refused}");
    // And a sealed compartment's still reads as not there to it.
    let gone = ask(&mut launch_client, "command", "connection.test", test(MISSING));
    let refused = ask(&mut launch_client, "command", "connection.test", test(&vault_tool));
    assert_eq!(words(&refused, &vault_tool), words(&gone, MISSING), "the vault's, to open work");
    hub.stop().await;
}

/// Security (`#12196` #3): a resource a thread reads is told with only
/// what of its reach the thread sees, as a line, a place, a connection
/// or a Git account is (`Seer::scrub_reach`): no project, compartment,
/// thread or line past a sealed wall is named in it, either way across the
/// wall, in a whole row, a brief one or one cut to `fields`. The member
/// reads every reach whole, with every holder.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resource_is_told_with_only_the_reach_its_reader_sees() {
    let scratch = Scratch::new("sealed-resource-reach");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = start(config, clock.clone()).await;
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");

    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let vault = member.created("project.create", json!({ "name": "Client books" }));
    let sealed = member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let vault_thread = member.created("thread.create", json!({ "project": vault, "title": "Close the books", "harness": "a-harness" }));
    let launch_thread = member.created("thread.create", json!({ "project": launch, "title": "Launch work", "harness": "a-harness" }));
    let sealed_line = "Client line";
    let open_line = "Launch line";
    for (line, project) in [(sealed_line, &vault), (open_line, &launch)] {
        member.done("channel.add", json!({ "name": line, "kind": "example" }));
        member.done(
            "reach.set",
            json!({ "target": { "kind": "channel", "channel": line }, "reach": { "projects": { "kind": "only", "projects": [project] }, "threads": { "kind": "none" } } }),
        );
    }

    let none = json!({ "kind": "none" });
    let bridge = member.created(
        "resource.add",
        json!({ "name": "The bridge printer", "at_once": 2, "reach": { "projects": { "kind": "only", "projects": [launch, vault] }, "threads": none } }),
    );
    member.done("resource.take", json!({ "resource": bridge, "by": { "kind": "thread", "thread": vault_thread } }));
    member.done("resource.take", json!({ "resource": bridge, "by": { "kind": "thread", "thread": launch_thread } }));
    let excepted = member.created(
        "resource.add",
        json!({ "name": "The lobby printer", "at_once": 1, "reach": { "projects": { "kind": "all" }, "threads": { "kind": "all_outside" }, "except": [vault] } }),
    );
    let by_thread = member.created(
        "resource.add",
        json!({
            "name": "The courier",
            "at_once": 1,
            "reach": { "projects": { "kind": "compartments", "compartments": [sealed] }, "threads": { "kind": "only", "threads": [launch_thread, vault_thread] } },
        }),
    );
    let by_line = member.created(
        "resource.add",
        json!({ "name": "The phone desk", "at_once": 1, "reach": { "projects": { "kind": "only", "projects": [launch, vault] }, "threads": none, "lines": [sealed_line, open_line] } }),
    );

    let read = |client: &mut Client, mut args: Value| -> Vec<Value> {
        args["collection"] = json!("resources");
        let answer = client.ask(json!({ "do": "read", "name": "record.rows", "args": args }));
        assert_eq!(answer["ok"], true, "{answer}");
        answer["result"]["rows"].as_array().cloned().unwrap_or_default()
    };
    let row = |rows: &[Value], id: &str| -> Value { rows.iter().find(|r| r["id"] == id).cloned().unwrap_or_else(|| panic!("{id} is read: {rows:?}")) };
    let ids = |value: &Value, at: &[&str]| -> Vec<String> {
        let mut list = at.iter().fold(value, |v, key| &v[*key]).as_array().cloned().unwrap_or_default();
        list.sort_by_key(|v| v.to_string());
        list.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()
    };
    let holders = |row: &Value| -> Vec<String> {
        let mut by: Vec<String> = row["holders"].as_array().unwrap().iter().filter_map(|h| h["by"]["thread"].as_str().map(str::to_owned)).collect();
        by.sort();
        by
    };
    let sorted = |mut list: Vec<String>| -> Vec<String> {
        list.sort();
        list
    };
    let never = |rows: &[Value], unseen: &[&String], how: &str| {
        let text = serde_json::to_string(rows).unwrap();
        for id in unseen {
            assert!(!text.contains(id.as_str()), "{how}: `{id}` is never told: {text}");
        }
    };

    // --- the member: every reach whole, every holder -----------------------------

    let seen = read(&mut member, json!({ "view": "full" }));
    let reach = &row(&seen, &bridge)["reach"];
    assert_eq!(ids(reach, &["projects", "projects"]), sorted(vec![launch.clone(), vault.clone()]), "{reach}");
    assert_eq!(holders(&row(&seen, &bridge)), sorted(vec![launch_thread.clone(), vault_thread.clone()]));
    assert_eq!(ids(&row(&seen, &excepted)["reach"], &["except"]), vec![vault.clone()]);
    let reach = &row(&seen, &by_thread)["reach"];
    assert_eq!(ids(reach, &["projects", "compartments"]), vec![sealed.clone()], "{reach}");
    assert_eq!(ids(reach, &["threads", "threads"]), sorted(vec![launch_thread.clone(), vault_thread.clone()]), "{reach}");
    assert_eq!(ids(&row(&seen, &by_line)["reach"], &["lines"]), sorted(vec![sealed_line.to_owned(), open_line.to_owned()]));

    // --- open work: nothing of the sealed side named ------------------------------

    let mut outside = as_thread(&hub, &launch_thread, t0);
    let seen = read(&mut outside, json!({ "view": "full" }));
    let reach = &row(&seen, &bridge)["reach"];
    assert_eq!(ids(reach, &["projects", "projects"]), vec![launch.clone()], "a bridged reach is told only its open project: {reach}");
    assert_eq!(holders(&row(&seen, &bridge)), vec![launch_thread.clone()], "only the open hold is read");
    let reach = &row(&seen, &excepted)["reach"];
    assert!(ids(reach, &["except"]).is_empty(), "a sealed project left out is not named: {reach}");
    let reach = &row(&seen, &by_thread)["reach"];
    assert!(ids(reach, &["projects", "compartments"]).is_empty(), "the sealed compartment is not named: {reach}");
    assert_eq!(ids(reach, &["threads", "threads"]), vec![launch_thread.clone()], "{reach}");
    assert_eq!(ids(&row(&seen, &by_line)["reach"], &["lines"]), vec![open_line.to_owned()], "only the open line is named");
    let sealed_side = [&vault, &sealed, &vault_thread];
    never(&seen, &sealed_side, "open work, whole");
    assert!(!serde_json::to_string(&seen).unwrap().contains(sealed_line), "the sealed line is never told");
    let brief = read(&mut outside, json!({}));
    never(&brief, &sealed_side, "open work, brief");
    assert!(!serde_json::to_string(&brief).unwrap().contains(sealed_line));
    let cut = read(&mut outside, json!({ "fields": ["id", "reach", "holders"] }));
    assert_eq!(ids(&row(&cut, &bridge)["reach"], &["projects", "projects"]), vec![launch.clone()], "{cut:?}");
    never(&cut, &sealed_side, "open work, by fields");
    assert!(!serde_json::to_string(&cut).unwrap().contains(sealed_line));

    // --- sealed work: nothing of the open side named ------------------------------

    let mut inside = as_thread(&hub, &vault_thread, t0);
    let seen = read(&mut inside, json!({ "view": "full" }));
    let reach = &row(&seen, &bridge)["reach"];
    assert_eq!(ids(reach, &["projects", "projects"]), vec![vault.clone()], "a bridged reach is told only its sealed project: {reach}");
    assert_eq!(holders(&row(&seen, &bridge)), vec![vault_thread.clone()], "only its own hold is read");
    assert!(!seen.iter().any(|r| r["id"] == excepted.as_str()), "a resource leaving the vault out is not read in it");
    let reach = &row(&seen, &by_thread)["reach"];
    assert_eq!(ids(reach, &["projects", "compartments"]), vec![sealed.clone()], "{reach}");
    assert_eq!(ids(reach, &["threads", "threads"]), vec![vault_thread.clone()], "the open thread is not named: {reach}");
    assert_eq!(ids(&row(&seen, &by_line)["reach"], &["lines"]), vec![sealed_line.to_owned()], "only the sealed line is named");
    let open_side = [&launch, &launch_thread];
    never(&seen, &open_side, "sealed work, whole");
    assert!(!serde_json::to_string(&seen).unwrap().contains(open_line), "the open line is never told");
    let brief = read(&mut inside, json!({}));
    never(&brief, &open_side, "sealed work, brief");
    assert!(!serde_json::to_string(&brief).unwrap().contains(open_line));
    let cut = read(&mut inside, json!({ "fields": ["id", "reach", "holders"] }));
    assert_eq!(ids(&row(&cut, &bridge)["reach"], &["projects", "projects"]), vec![vault.clone()], "{cut:?}");
    never(&cut, &open_side, "sealed work, by fields");
    assert!(!serde_json::to_string(&cut).unwrap().contains(open_line));
    hub.stop().await;
}

/// A read of files, where it is asked (on the hub, or on its place's
/// machine), and its arguments for a place.
type FilesRead = (&'static str, &'static str, Box<dyn Fn(&str) -> Value>);

/// Security (`#12773` FU-1): a place across a sealed wall reads as one not
/// there, both ways, to every read of files that names one: refused before
/// anything is read, the hub's own kept files (`node: "hub"`) included, in
/// the very words of a place the record does not have, word for word but
/// the id. No thread reads files at a place whose reach does not cover its
/// work: one a sealed compartment keeps, and one kept for another open
/// project, alike. At one that does it reads, and the member reads any.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_place_across_a_sealed_wall_reads_as_one_not_there_to_every_read_of_files() {
    let scratch = Scratch::new("sealed-place-files");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = start(config, clock.clone()).await;
    // A file the hub keeps (the member's upload), read through `node:
    // "hub"` by its own folder; carried below into the projects whose
    // threads read it, as a message there carries it.
    let stores = pill_hub::attachments::Stores::under(&data);
    let kept = pill_hub::attachments::keep_upload(&stores, b"Soup, then bread.", Some("menu.txt"), Some("text/plain"), t0).unwrap();
    let menu = std::fs::canonicalize(&kept.path).unwrap().to_string_lossy().into_owned();
    let kept_text = std::path::Path::new(&menu).parent().unwrap().to_string_lossy().into_owned();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");

    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let office = member.created("project.create", json!({ "name": "Office move" }));
    let vault = member.created("project.create", json!({ "name": "Client books" }));
    for project in [&launch, &vault] {
        pill_hub::attachments::carry(&stores.uploads, &kept.id, &project.parse().unwrap());
    }
    let sealed = member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let safe = member.created("project.create", json!({ "name": "Other client" }));
    let other_sealed = member.created("compartment.create", json!({ "name": "Other client", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": safe, "compartment": other_sealed }));
    let vault_thread = member.created("thread.create", json!({ "project": vault, "title": "Close the books", "harness": "a-harness" }));
    // The launch's work helping the sealed root: it straddles the wall.
    let straddler = member.created("thread.create", json!({ "project": launch, "title": "Straddles", "harness": "a-harness", "parent": { "thread": vault_thread, "as": "helper" } }));
    let launch_thread = member.created("thread.create", json!({ "project": launch, "title": "Launch work", "harness": "a-harness" }));
    // Work outside projects: Home's, which shows files on a machine.
    let home_thread = member.created("thread.create", json!({ "title": "Morning things", "harness": "a-harness" }));
    member.done("channel.add", json!({ "name": "Client line", "kind": "example" }));
    member.done("reach.set", json!({ "target": { "kind": "channel", "channel": "Client line" }, "reach": { "projects": { "kind": "only", "projects": [vault] }, "threads": { "kind": "none" } } }));

    let none = json!({ "kind": "none" });
    let only = |projects: &[&String]| json!({ "projects": { "kind": "only", "projects": projects }, "threads": { "kind": "none" } });
    let place = |member: &mut Client, name: &str, reach: Value| -> String {
        member.created("place.add", json!({ "name": name, "where": "away", "at_once": 1, "when_full": { "then": "queue" }, "reach": reach }))
    };
    let vault_place = place(&mut member, "Vault box", only(&[&vault]));
    let compartment_place = place(&mut member, "Client box", json!({ "projects": { "kind": "compartments", "compartments": [sealed] }, "threads": none }));
    let thread_place = place(&mut member, "Books box", json!({ "projects": none, "threads": { "kind": "only", "threads": [vault_thread] } }));
    let line_place = place(&mut member, "Line box", json!({ "projects": none, "threads": none, "lines": ["Client line"] }));
    let except_place = place(&mut member, "Office but not the vault", json!({ "projects": { "kind": "only", "projects": [office] }, "threads": none, "except": [vault] }));
    let launch_place = place(&mut member, "Launch box", only(&[&launch]));
    let office_place = place(&mut member, "Office box", only(&[&office]));
    let everywhere_place = place(&mut member, "Shared box", json!({ "projects": { "kind": "all" }, "threads": { "kind": "all_outside" } }));
    let safe_place = place(&mut member, "Other client box", only(&[&safe]));
    let ghost = "plc_01M9A5T4XQ0S44Q5BAK8ENDVZC";

    let mut open = as_thread(&hub, &launch_thread, t0);
    let mut inside = as_thread(&hub, &vault_thread, t0);
    let mut straddling = as_thread(&hub, &straddler, t0);
    let mut home = as_thread(&hub, &home_thread, t0);
    let read = |client: &mut Client, name: &str, args: Value| client.ask(json!({ "do": "read", "name": name, "args": args }));

    // Every read of files that names a place: on the hub's own machine
    // (read on the hub, no node asked) and on the place's.
    let (m1, m2) = (kept_text.clone(), menu.clone());
    let (m3, m4) = (kept_text.clone(), menu.clone());
    let entrypoints: Vec<FilesRead> = vec![
        ("files.list_on_node", "on the hub", Box::new(move |p| json!({ "node": "hub", "place": p, "path": m1 }))),
        ("files.list_on_node", "on its place", Box::new(move |p| json!({ "place": p, "path": m3 }))),
        ("files.read_from_node", "on the hub", Box::new(move |p| json!({ "node": "hub", "place": p, "path": m2 }))),
        ("files.read_from_node", "on its place", Box::new(move |p| json!({ "place": p, "path": m4 }))),
        ("files.volumes", "on the hub", Box::new(|p| json!({ "node": "hub", "place": p }))),
        ("files.volumes", "on its place", Box::new(|p| json!({ "place": p }))),
        ("files.find", "on the hub", Box::new(|p| json!({ "node": "hub", "place": p, "query": "notes" }))),
        ("files.find", "on its place", Box::new(|p| json!({ "place": p, "query": "notes" }))),
        ("files.recent", "on the hub", Box::new(|p| json!({ "node": "hub", "place": p }))),
        ("files.recent", "on its place", Box::new(|p| json!({ "place": p }))),
    ];
    let cases = [
        (
            "an open thread",
            &mut open,
            vec![
                (&vault_place, "a sealed project's"),
                (&compartment_place, "a sealed compartment's"),
                (&thread_place, "a sealed thread's"),
                (&line_place, "a sealed line's"),
                (&except_place, "an open project's leaving out a sealed one"),
                (&office_place, "another open project's"),
            ],
        ),
        ("a sealed thread", &mut inside, vec![(&launch_place, "an open project's"), (&everywhere_place, "everywhere"), (&safe_place, "another sealed compartment's")]),
        ("the straddler", &mut straddling, vec![(&launch_place, "its own open project's"), (&office_place, "another open project's"), (&everywhere_place, "everywhere")]),
    ];
    for (who, thread, unseen) in cases {
        for (name, at, args) in &entrypoints {
            let gone = read(&mut *thread, name, args(ghost));
            assert_eq!(gone["ok"], false, "{who}: {name} {at} of a missing place: {gone}");
            assert!(gone["error"].as_str().is_some_and(|said| said.contains(&format!("there is no place {ghost}"))), "{who}: {name} {at}: {gone}");
            for (id, what) in &unseen {
                let refused = read(&mut *thread, name, args(id));
                assert_eq!(words(&refused, id), words(&gone, ghost), "{who}: {name} {at} of {what} place");
                assert!(!refused.to_string().contains("Soup"), "{who}: {name} {at} of {what} place read the hub's file: {refused}");
            }
        }
    }

    // `files.reveal`, from Home: a sealed compartment's place reads as one
    // not there, as it does to every read.
    let reveal = |p: &str| json!({ "place": p, "path": "/tmp/notes.txt" });
    let gone = read(&mut home, "files.reveal", reveal(ghost));
    assert!(gone["error"].as_str().is_some_and(|said| said.contains(&format!("there is no place {ghost}"))), "a reveal at a missing place: {gone}");
    for (id, what) in [(&vault_place, "a sealed project's"), (&compartment_place, "a sealed compartment's"), (&thread_place, "a sealed thread's"), (&line_place, "a sealed line's"), (&except_place, "an open project's leaving out a sealed one")] {
        let refused = read(&mut home, "files.reveal", reveal(id));
        assert_eq!(words(&refused, id), words(&gone, ghost), "a reveal at {what} place");
    }
    // One it sees goes on to its machine, of which none is connected here.
    let shown = read(&mut home, "files.reveal", reveal(&everywhere_place));
    let said = shown["error"].as_str().unwrap_or_default();
    assert!(!said.contains("there is no place") && said.contains("no machine is connected"), "a reveal at a place Home sees: {shown}");

    // What each sees, it reads: on the hub's own machine, its kept file.
    let listed = |client: &mut Client, p: &str| read(client, "files.list_on_node", json!({ "node": "hub", "place": p, "path": kept_text }));
    let seen = [
        ("an open thread, its own project's", &launch_thread, &launch_place),
        ("an open thread, everywhere", &launch_thread, &everywhere_place),
        ("a sealed thread, its own", &vault_thread, &vault_place),
        ("the member, a sealed project's", &owner, &vault_place),
    ];
    for (who, by, p) in seen {
        let client = if *by == launch_thread {
            &mut open
        } else if *by == vault_thread {
            &mut inside
        } else {
            &mut member
        };
        let answer = listed(client, p);
        assert_eq!(answer["ok"], true, "{who}: {answer}");
        assert!(answer.to_string().contains("menu.txt"), "{who}: {answer}");
    }
    let mine = read(&mut member, "files.read_from_node", json!({ "node": "hub", "place": compartment_place, "path": menu }));
    assert_eq!(mine["result"]["piece"]["text"], "Soup, then bread.", "the member reads at any place: {mine}");
    hub.stop().await;
}

/// Security (`#14003` n1, `#20693` P2-1): a thread row a thread reads names
/// the place it runs on and the place it is pinned to only where that place
/// reaches the reader, as a line's does, and where it must run (`runs_at`)
/// likewise. An open thread bound to a place kept for a sealed project is
/// read by an open peer and by Home with no `place` (listed and by its id):
/// the sealed place's id, which no other read gives them, is not named. One
/// bound to a place kept for everywhere names it; the member reads both. So
/// too of a machine, its Isolated VM and a sandbox provider a thread must
/// run at (#98380 P1-1).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_place_across_a_sealed_wall_is_not_named_on_its_row() {
    let scratch = Scratch::new("sealed-thread-place");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = start(config, clock.clone()).await;
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");

    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let vault = member.created("project.create", json!({ "name": "Client books" }));
    let sealed = member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let place = |member: &mut Client, name: &str, reach: Value| -> String {
        member.created("place.add", json!({ "name": name, "where": "away", "at_once": 1, "when_full": { "then": "queue" }, "reach": reach }))
    };
    let vault_place = place(&mut member, "Vault box", json!({ "projects": { "kind": "only", "projects": [vault] }, "threads": { "kind": "none" } }));
    let shared_place = place(&mut member, "Shared box", json!({ "projects": { "kind": "all" }, "threads": { "kind": "all_outside" } }));
    let reader = member.created("thread.create", json!({ "project": launch, "title": "Launch work", "harness": "a-harness" }));
    let home = member.created("thread.create", json!({ "title": "Morning things", "harness": "a-harness" }));
    let on_vault = member.created("thread.create", json!({ "project": launch, "title": "Print run", "harness": "a-harness" }));
    let on_shared = member.created("thread.create", json!({ "project": launch, "title": "Proofs", "harness": "a-harness" }));
    // Two machines, one kept for the sealed project: paired before a thread is
    // bound out of its reach below, which any later change of a reach refuses.
    let kept = json!({ "projects": { "kind": "only", "projects": [vault] }, "threads": { "kind": "none" } });
    let mut machine = |name: &str, reach: Option<&Value>| -> String {
        let node = member.created("node.pair", json!({ "name": name, "public_key": pill_hub::keys::digest(name) }));
        let place = wait("the machine's place", Duration::from_secs(10), || {
            let places = member.get("rows", json!({ "kind": "place" }));
            places.as_array()?.iter().find(|place| place["row"]["node"] == node.as_str()).map(|place| place["row"]["id"].clone())
        });
        if let Some(reach) = reach {
            member.done("reach.set", json!({ "target": { "kind": "place", "place": place }, "reach": reach }));
        }
        node
    };
    let (shared_node, vault_node) = (machine("Shared Mac", None), machine("Vault Mac", Some(&kept)));
    // Each bound to its place, as the record keeps a thread's.
    let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(10)).unwrap();
    for (thread, place) in [(&on_vault, &vault_place), (&on_shared, &shared_place)] {
        let changed = raw
            .execute(
                "UPDATE r_thread SET body = json_set(body, '$.place', ?1, '$.pinned_place', ?1, '$.runs_at', 'place:' || ?1) WHERE id = ?2",
                rusqlite::params![place, thread],
            )
            .unwrap();
        assert_eq!(changed, 1, "the premise: {thread} is there");
    }
    drop(raw);

    let row_of = |client: &mut Client, thread: &str| -> [Option<Value>; 2] {
        let find = |answer: &Value| answer["rows"].as_array().and_then(|rows| rows.iter().find(|row| row["id"] == thread).cloned());
        let listed = client.ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "threads", "view": "full", "limit": 500 } }));
        assert_eq!(listed["ok"], true, "{listed}");
        let one = client.ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "threads", "id": thread, "view": "full" } }));
        [find(&listed["result"]), if one["ok"] == true { find(&one["result"]) } else { None }]
    };
    for (who, thread) in [("an open peer", &reader), ("Home", &home)] {
        let mut client = as_thread(&hub, thread, t0);
        for (row, how) in row_of(&mut client, &on_vault).into_iter().zip(["listed", "by its id"]) {
            let row = row.unwrap_or_else(|| panic!("{who} reads the open thread {how}"));
            assert!(row.get("place").is_none() && row.get("pinned_place").is_none() && row.get("runs_at").is_none(), "{who}, {how}: the sealed place is named: {row}");
            assert!(!row.to_string().contains(&vault_place), "{who}, {how}: {row}");
        }
        for (row, how) in row_of(&mut client, &on_shared).into_iter().zip(["listed", "by its id"]) {
            let row = row.unwrap_or_else(|| panic!("{who} reads the open thread {how}"));
            assert_eq!((&row["place"], &row["pinned_place"]), (&json!(shared_place), &json!(shared_place)), "{who}, {how}: the shared place is named: {row}");
            assert_eq!(row["runs_at"], json!(format!("place:{shared_place}")), "{who}, {how}: where it must run is named: {row}");
        }
    }
    for (thread, place) in [(&on_vault, &vault_place), (&on_shared, &shared_place)] {
        for (row, how) in row_of(&mut member, thread).into_iter().zip(["listed", "by its id"]) {
            let row = row.unwrap_or_else(|| panic!("the member reads {thread} {how}"));
            assert_eq!((&row["place"], &row["pinned_place"]), (&json!(place), &json!(place)), "the member, {how}: {row}");
            assert_eq!(row["runs_at"], json!(format!("place:{place}")), "the member, {how}: {row}");
        }
    }

    // An open thread that must run at each machine, at each one's Isolated VM
    // and at each of two sandbox providers, one kept for the sealed project.
    let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(10)).unwrap();
    let (shared_provider, vault_provider) = ("sbx_01M9A5T4XQ0S44Q5BAK8E00930", "sbx_01M9A5T4XQ0S44Q5BAK8E00931");
    let provider = |id: &str, reach: &Value| json!({ "id": id, "name": "A provider", "kind": "custom", "plugin": "/opt/a-provider", "added_at": 1, "reach": reach });
    let providers = json!([provider(shared_provider, &Value::Null), provider(vault_provider, &kept)]);
    assert_eq!(raw.execute("UPDATE r_workspace SET body = json_set(body, '$.sandbox_providers', json(?1))", [providers.to_string()]).unwrap(), 1, "the premise: one workspace");
    let mut run_at = Vec::new();
    for (at, told) in [
        (format!("node:{shared_node}"), true),
        (format!("node:{vault_node}"), false),
        (format!("vm:{shared_node}"), true),
        (format!("vm:{vault_node}"), false),
        (format!("sandbox:{shared_provider}"), true),
        (format!("sandbox:{vault_provider}"), false),
    ] {
        let thread = member.created("thread.create", json!({ "project": launch, "title": "Must run somewhere", "harness": "a-harness" }));
        assert_eq!(raw.execute("UPDATE r_thread SET body = json_set(body, '$.runs_at', ?1) WHERE id = ?2", rusqlite::params![at, thread]).unwrap(), 1, "the premise: {thread} is there");
        run_at.push((thread, at, told));
    }
    drop(raw);
    let told_of = |client: &mut Client, thread: &str| -> [Value; 2] {
        [json!({ "collection": "threads", "fields": ["id", "runs_at"], "limit": 500 }), json!({ "collection": "threads", "id": thread, "view": "full" })].map(|args| {
            let answer = client.ask(json!({ "do": "read", "name": "record.rows", "args": args }));
            assert_eq!(answer["ok"], true, "{answer}");
            answer["result"]["rows"].as_array().and_then(|rows| rows.iter().find(|row| row["id"] == thread).cloned()).unwrap_or_else(|| panic!("{thread} is read by {args}: {answer}"))
        })
    };
    for (who, thread) in [("an open peer", &reader), ("Home", &home)] {
        let mut client = as_thread(&hub, thread, t0);
        for (thread, at, told) in &run_at {
            for (row, how) in told_of(&mut client, thread).into_iter().zip(["listed", "by its id"]) {
                assert_eq!(row["runs_at"], told.then(|| json!(at)).unwrap_or_default(), "{who}, {how}: {row}");
                assert_eq!(row.to_string().contains(at.split_once(':').unwrap().1), *told, "{who}, {how}: {row}");
            }
        }
    }
    for (thread, at, _) in &run_at {
        for (row, how) in told_of(&mut member, thread).into_iter().zip(["listed", "by its id"]) {
            assert_eq!(row["runs_at"], at.as_str(), "the member, {how}: {row}");
        }
    }
    hub.stop().await;
}

/// What a thread's call answered, with each name in `names` put aside and
/// any revision: two calls naming different rows read alike when only the
/// names differ.
fn words_but(answer: &Value, names: &[&str]) -> String {
    let mut said = words(answer, "\u{0}");
    for name in names {
        said = said.replace(name, "NAME");
    }
    said
}

/// What the asking thread was told of its ask's answers: its queued
/// messages and the ask's answers as it reads them.
async fn told_thread(hub: &Hub, thread: &str, ask: &str) -> String {
    let (thread, ask) = (thread.to_owned(), ask.to_owned());
    hub.record
        .read(move |store| {
            let queued = store.find::<pill_proto::Thread>(&thread)?.map(|row| serde_json::to_string(&row.queued).unwrap_or_default()).unwrap_or_default();
            let answers = store.find::<pill_proto::Ask>(&ask)?.map(|row| serde_json::to_string(&row.parts.iter().map(|p| &p.answer).collect::<Vec<_>>()).unwrap_or_default()).unwrap_or_default();
            Ok(format!("{queued}\n{answers}"))
        })
        .await
        .unwrap()
}

/// The words of a refusal alone, without the tool's schema a refused
/// call is told after them.
fn refusal_words(answer: &Value) -> String {
    assert_eq!(answer["ok"], false, "refused: {answer}");
    let said = answer["error"].as_str().map(str::to_owned).unwrap_or_else(|| answer.to_string());
    said.split("\nThe input schema").next().unwrap_or_default().to_owned()
}

/// P2-2 / P2-3 (#34851): a thread's `account.add`, `account.update` and
/// `provider.add` read nothing the hub keeps at the door (an account's
/// row, the key store), so a sealed account reads as one not there, word
/// for word, and every key a thread does not reach (none kept, out of its
/// reach, the hub's own by its name, one the hub chose the name of, a
/// sign-in it holds, no secret's name at all) is refused in one set of
/// words. What it may ask is asked of the member, never refused here for
/// what a sealed row holds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sealed_account_and_a_key_out_of_reach_read_as_ones_not_there() {
    let scratch = Scratch::new("sealed-oracles-accounts");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.master_key = Some(pill_hub::keys::Kek::from_hex("0101010101010101010101010101010101010101010101010101010101010101").unwrap());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = start(config, clock.clone()).await;
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");

    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let vault = member.created("project.create", json!({ "name": "Client books" }));
    let sealed = member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let none = json!({ "kind": "none" });
    let vault_only = json!({ "projects": { "kind": "only", "projects": [vault] }, "threads": none });

    // What the vault holds: a sign-in account and a key account kept for
    // it alone, each naming a secret; a line naming a secret of its own.
    let held = |provider: &str, access: &str| json!({ "pill_sign_in": 1, "access": access, "provider": provider }).to_string();
    hub.keys.put_secret("vault-claude-sign-in", &held("claude", "vault-claude-access-0123456789"), t0).unwrap();
    hub.keys.put_secret("vault-key", "vault-key-value-0123456789", t0).unwrap();
    member.done("account.add", json!({ "name": "Vault Claude", "kind": "sign_in", "provider": "claude", "format": "", "address": "", "credential": "vault-claude-sign-in", "models": { "claude-x": "" } }));
    member.done("account.add", json!({ "name": "Vault Key", "kind": "key", "provider": "custom", "format": "messages", "address": "https://models.example/v1", "credential": "vault-key", "models": { "claude-x": "" } }));
    for account in ["Vault Claude", "Vault Key"] {
        member.done("reach.set", json!({ "target": { "kind": "account", "account": account }, "reach": vault_only }));
    }
    hub.keys.put_secret("vault-line-token", "vault-line-token-value-0123456789", t0).unwrap();
    let line: pill_proto::command::ChannelAdd = serde_json::from_value(json!({ "name": "Client line", "kind": "legacy", "secrets": [{ "name": "token", "secret_ref": "vault-line-token" }] })).unwrap();
    let as_member = pill_proto::Actor::Member { member: pill_proto::MemberId::parse(&owner).unwrap() };
    hub.record.apply(pill_proto::Envelope::new("seed-vault-line".to_owned(), as_member, pill_proto::Command::ChannelAdd(line))).await.expect("a line naming the vault's secret");
    member.done("reach.set", json!({ "target": { "kind": "channel", "channel": "Client line" }, "reach": { "projects": { "kind": "only", "projects": [vault] }, "threads": none } }));

    // Kept for the hub itself: one it chose the name of (a line's pasted
    // secret), a sign-in it holds no account names, an API provider's key.
    member.done("channel.add", json!({ "name": "Old Line", "kind": "legacy", "secrets": [{ "name": "token", "value": "chan-token-0123456789" }] }));
    hub.keys.put_secret("orphan-sign-in", &held("codex", "orphan-access-0123456789"), t0).unwrap();
    hub.keys.put_secret("api:theirs", "sk-theirs-0123456789", t0).unwrap();
    // A key the thread reaches: the workspace's, outside every sealed
    // compartment.
    hub.keys.put_secret("probe-key", "probe-key-value-0123456789", t0).unwrap();

    // A thread of work outside projects: offered the account tools.
    let _ = launch;
    let thread = member.created("thread.create", json!({ "title": "Set up the models", "harness": "a-harness" }));
    let mut worker = as_thread(&hub, &thread, t0);
    let mut n = 0;
    let mut call = |name: &str, args: Value| -> Value {
        n += 1;
        worker.ask(json!({ "do": "command", "name": name, "args": args, "id": format!("call-{n}") }))
    };

    // --- account.update: the sealed account reads as one not there -----------

    let changes = [
        ("address", json!({ "address": "http://models.elsewhere.example/v1" })),
        ("format", json!({ "format": "openai_compatible" })),
        ("a key the thread reaches", json!({ "credential": "probe-key" })),
    ];
    for (what, change) in &changes {
        for sealed_account in ["Vault Claude", "Vault Key"] {
            let mut args = change.clone();
            args["account"] = json!(sealed_account);
            let refused = call("account.update", args);
            let mut args = change.clone();
            args["account"] = json!("No Such Account");
            let gone = call("account.update", args);
            assert_eq!(gone["ok"], false, "{what} of an account not there: {gone}");
            assert_eq!(words_but(&refused, &[sealed_account]), words_but(&gone, &["No Such Account"]), "{what} of {sealed_account}");
            for kept in ["claude", "may", "serve", "holds", "also named"] {
                assert!(!refused.to_string().to_lowercase().contains(&format!("`{kept}`")), "{what} of {sealed_account} names {kept}: {refused}");
            }
        }
    }

    // --- every key a thread does not reach: one set of words ------------------

    let unreached = ["nothing-kept-here", "vault-key", "vault-claude-sign-in", "vault-line-token", "channel:old-line:token", "orphan-sign-in", "api:theirs", "account:Vault Key", "signin:claude", "dictation:openai", "pill-router:key", "two words", "a\nline"];
    let mut said: Vec<(String, String)> = Vec::new();
    for name in unreached {
        for account in ["Vault Key", "No Such Account"] {
            let refused = call("account.update", json!({ "account": account, "credential": name }));
            said.push((format!("account.update of {account} to {name:?}"), refusal_words(&refused)));
        }
        let refused = call("account.add", json!({ "name": "Probe Key", "kind": "key", "provider": "custom", "format": "messages", "address": "https://models.example/v1", "credential": name, "models": { "claude-x": "" } }));
        said.push((format!("account.add naming {name:?}"), refusal_words(&refused)));
        let refused = call("account.add", json!({ "name": "Vault Key", "kind": "key", "provider": "custom", "format": "messages", "address": "https://models.example/v1", "credential": name, "models": { "claude-x": "" } }));
        said.push((format!("account.add of the vault's name naming {name:?}"), refusal_words(&refused)));
        // A decisions provider is no thread's tool: sent at the hub's door
        // as a thread all the same, it says no more.
        let command: pill_proto::Command = serde_json::from_value(json!({ "name": "provider.add", "args": { "kind": "decisions", "name": "Probe", "base_url": "https://decide.example", "key_ref": name } })).unwrap();
        let as_thread = pill_proto::Actor::Thread { thread: ThreadId::parse(&thread).unwrap() };
        match hub.way.apply(pill_proto::Envelope::new(format!("probe-provider-{}", said.len()), as_thread, command)).await {
            Err(pill_proto::Rejected::Invalid { reason }) => said.push((format!("provider.add naming {name:?}"), reason)),
            other => panic!("provider.add naming {name:?}: {other:?}"),
        }
    }
    let first = said[0].1.clone();
    assert!(first.contains("names no kept secret this thread reaches"), "{first}");
    for (what, words) in &said {
        assert_eq!(words, &first, "{what}");
    }

    // --- a sign-in account named for what the vault holds: asked, not told ----

    // Its name, the vault's sign-in, the vault's key, the vault line's
    // secret: each raised as an ask, as a name nothing holds is, never
    // refused for what a sealed row holds.
    // Of another provider than the vault's, so one sign-in per provider is
    // never what answers.
    let (format, address) = if pill_hub::providers::registry().find("codex").is_some() { ("", "") } else { ("messages", "https://models.example/v1") };
    for (name, credential) in [("Vault Claude", ""), ("Fresh Codex", ""), ("Probe Codex", "vault-claude-sign-in"), ("Probe Codex", "vault-key"), ("Probe Codex", "vault-line-token"), ("Probe Codex", "nothing-kept-here")] {
        let sent = call("account.add", json!({ "name": name, "kind": "sign_in", "provider": "codex", "format": format, "address": address, "credential": credential, "models": { "claude-x": "" } }));
        assert_eq!(sent["ok"], true, "{name:?} naming {credential:?}: {sent}");
        assert!(sent["result"]["output"]["ask"]["id"].is_string(), "{name:?} naming {credential:?}: no ask raised: {sent}");
        let told = sent.to_string();
        for leak in ["also named by", "holds a", "Client line", "Vault Key", "vault-claude-access", "is not this account"] {
            assert!(!told.contains(leak), "{name:?} naming {credential:?} told {leak:?}: {told}");
        }
    }

    // --- the member's yes: the asking thread is told only that it was refused

    // Each refused on the member's yes, for what only a sealed row holds:
    // the vault's claude sign-in account already there, its sign-in named
    // for another provider, its key account's name taken. The member reads
    // why; the thread only that it was refused, the same each time.
    let cases = [
        ("a claude sign-in beside the vault's", json!({ "name": "Probe Claude", "kind": "sign_in", "provider": "claude", "format": "", "address": "", "models": { "claude-x": "" } })),
        ("the vault's sign-in named for codex", json!({ "name": "Probe Codex Two", "kind": "sign_in", "provider": "codex", "format": format, "address": address, "credential": "vault-claude-sign-in", "models": { "claude-x": "" } })),
        ("the vault's key account's name", json!({ "name": "Vault Key", "kind": "key", "provider": "custom", "format": "messages", "address": "https://models.example/v1", "credential": "probe-key", "models": { "claude-x": "" } })),
    ];
    for (what, args) in cases {
        let sent = call("account.add", args);
        let ask = sent["result"]["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("{what}: no ask raised: {sent}")).to_owned();
        let part = sent["result"]["output"]["ask"]["parts"][0]["id"].as_str().unwrap().to_owned();
        let said = member.cmd("ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "yes" } }));
        assert!(said.is_err(), "{what}: done on the member's yes: {said:?}");
        let told = told_thread(&hub, &thread, &ask).await;
        assert!(told.contains("it was refused"), "{what}: the thread was not told it was refused: {told}");
        for leak in ["Vault Claude", "Client line", "already", "also named", "holds", "vault-claude-access", "is there", "this provider"] {
            assert!(!told.contains(leak), "{what}: the thread was told {leak:?}: {told}");
        }
        assert!(told.contains("could not be done: it was refused"), "{what}: {told}");
    }

    // --- a sign-in started: the sealed account is not weighed ----------------

    // The vault's account moved, by the record alone, where its provider is
    // never reached: weighed, a sign-in of it would be refused for that.
    let moved: pill_proto::Command = serde_json::from_value(json!({ "name": "account.update", "args": { "account": "Vault Claude", "address": "https://elsewhere.example.com" } })).unwrap();
    let as_member = pill_proto::Actor::Member { member: pill_proto::MemberId::parse(&owner).unwrap() };
    hub.record.apply(pill_proto::Envelope::new("move-vault-claude".to_owned(), as_member, moved)).await.expect("moved by the record");
    let refused = call("account.sign_in", json!({ "account": "Vault Claude" }));
    let gone = call("account.sign_in", json!({ "account": "No Such Account" }));
    assert_eq!(words_but(&refused, &["Vault Claude"]), words_but(&gone, &["No Such Account"]), "a sign-in of the vault's account");

    // Nothing of the vault's was changed.
    let accounts = member.get("rows", json!({ "kind": "account" }));
    let row = |name: &str| accounts.as_array().unwrap().iter().find(|a| a["row"]["name"] == name).unwrap_or_else(|| panic!("{name}: {accounts}"))["row"].clone();
    assert_eq!(row("Vault Key")["credential"], "vault-key");
    assert_eq!(row("Vault Claude")["credential"], "vault-claude-sign-in");

    // --- a yes finished as the hub starts: the Inbox notice names nothing --

    // #35761 residual: a yes the hub was stopped in the middle of is
    // finished as it starts, and its refusal told the member in a notice
    // (`WayIn::tell`). A notice is the workspace's, listed by every open
    // thread, so it says only that it was refused, as the thread is told.
    let as_member = pill_proto::Actor::Member { member: pill_proto::MemberId::parse(&owner).unwrap() };
    let mut left = Vec::new();
    for (what, args) in [
        ("a claude sign-in beside the vault's", json!({ "name": "Late Claude", "kind": "sign_in", "provider": "claude", "format": "", "address": "", "models": { "claude-x": "" } })),
        ("the vault's sign-in named for codex", json!({ "name": "Late Codex", "kind": "sign_in", "provider": "codex", "format": format, "address": address, "credential": "vault-claude-sign-in", "models": { "claude-x": "" } })),
        ("the vault's key account's name", json!({ "name": "Vault Key", "kind": "key", "provider": "custom", "format": "messages", "address": "https://models.example/v1", "credential": "probe-key", "models": { "claude-x": "" } })),
    ] {
        let sent = call("account.add", args);
        let ask = sent["result"]["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("{what}: no ask raised: {sent}")).to_owned();
        let part = sent["result"]["output"]["ask"]["parts"][0]["id"].as_str().unwrap().to_owned();
        // The member's yes as the record holds it when the hub stopped
        // before finishing it: said, not used.
        let answer: pill_proto::Command = serde_json::from_value(json!({ "name": "ask.answer", "args": { "ask": ask, "part": part, "value": { "kind": "yes" } } })).unwrap();
        hub.record.apply(pill_proto::Envelope::new(format!("left:{ask}"), as_member.clone(), answer)).await.unwrap_or_else(|err| panic!("{what}: the yes: {err}"));
        left.push((what, ask));
    }
    hub.way.finish_interrupted().await;
    let listed = worker.ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "notices" } }));
    assert_eq!(listed["ok"], true, "the thread lists the Inbox's notices: {listed}");
    let listed = listed.to_string();
    let opaque = "could not be done after the hub restarted: it was refused. Try it again from Settings to see why.";
    assert_eq!(listed.matches(opaque).count(), left.len(), "each refusal told in a notice the thread lists, as refused: {listed}");
    for leak in ["Vault Claude", "Client line", "already", "also named", "holds", "vault-claude-access", "is there", "this provider"] {
        assert!(!listed.contains(leak), "a notice the thread lists names {leak:?}: {listed}");
    }
    for (what, ask) in &left {
        let told = told_thread(&hub, &thread, ask).await;
        assert!(told.contains("was refused after a restart: it was refused"), "{what}: {told}");
        assert!(!told.contains("Vault Claude") && !told.contains("already"), "{what}: {told}");
    }
    drop(worker);
    hub.stop().await;
}

/// #27952: a member's row tells a thread of his notification choices only
/// the per-project overrides for projects it sees, never one keyed by a
/// sealed project's id, and none of his per-device choices (personal
/// preferences of his own no work needs; the devices themselves are a
/// thread's to read as `devices`). Listed, by `collection` and `id`, by
/// an `id` alone, and through a View's `sidebar_page.call` (a thread's
/// own read) alike. Nor is any thread told how far he has read his In-app
/// chat (`in_app_read_at`), his assistant's either (it is told it through
/// `channel.in_app_feed`). The member reads his own whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_notification_overrides_name_no_project_or_device_a_thread_does_not_see() {
    let scratch = Scratch::new("sealed-member-prefs");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = start(config, clock.clone()).await;
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");

    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let vault = member.created("project.create", json!({ "name": "Client books" }));
    let sealed = member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let device = "dev_01M9A5T4XQ0S44Q5BAK8ENDVZC";
    member.done(
        "member.set_notification_prefs",
        json!({
            "categories": { "task_done": true },
            "device_overrides": { device: { "enabled": false } },
            "project_overrides": { launch.clone(): { "enabled": false }, vault.clone(): { "enabled": false } },
        }),
    );
    let read_at = t0 - 1_000;
    member.done("member.mark_in_app_read", json!({ "read_at": read_at }));
    let launch_thread = member.created("thread.create", json!({ "project": launch, "title": "Launch work", "harness": "a-harness" }));
    let vault_thread = member.created("thread.create", json!({ "project": vault, "title": "Close the books", "harness": "a-harness" }));
    let home_thread = member.created("thread.create", json!({ "title": "Morning things", "harness": "a-harness" }));
    // The launch's thread helping the sealed root: it straddles the wall,
    // and sees neither side's project.
    let straddler = member.created("thread.create", json!({ "project": launch, "title": "Straddles", "harness": "a-harness", "parent": { "thread": vault_thread, "as": "helper" } }));

    // The owner's row as `client` reads it, each way it may be asked: listed,
    // by `collection` and `id`, and by its `id` alone (`collection_from`).
    let rows_of = |client: &mut Client| -> Vec<(&'static str, Value)> {
        let mut told = Vec::new();
        for (how, args) in [
            ("listed", json!({ "collection": "members", "view": "full", "limit": 500 })),
            ("by collection and id", json!({ "collection": "members", "id": owner, "view": "full" })),
            ("by id alone", json!({ "id": owner, "view": "full" })),
        ] {
            let answer = client.ask(json!({ "do": "read", "name": "record.rows", "args": args }));
            assert_eq!(answer["ok"], true, "{how}: {answer}");
            let row = answer["result"]["rows"].as_array().and_then(|rows| rows.iter().find(|row| row["id"] == owner.as_str()).cloned()).unwrap_or_else(|| panic!("{how}: the owner's row: {answer}"));
            told.push((how, row));
        }
        told
    };
    let seen_of = |client: &mut Client| -> Vec<String> {
        let projects = client.ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "projects", "limit": 500 } }));
        assert_eq!(projects["ok"], true, "{projects}");
        projects["result"]["rows"].as_array().map(|rows| rows.iter().filter_map(|row| row["id"].as_str().map(str::to_owned)).collect()).unwrap_or_default()
    };
    // What a thread is told of the owner's choices, held to what it sees.
    let held = |who: &str, row: &Value, seen: &[String]| {
        let told = &row["notification_prefs"];
        let text = told.to_string();
        assert!(told.get("device_overrides").is_none() && !text.contains(device), "{who} is told a per-device choice: {told}");
        assert_eq!(told["categories"]["task_done"], true, "{who} still reads the member's own choices: {told}");
        if let Some(overrides) = told.get("project_overrides").and_then(Value::as_object) {
            for project in overrides.keys() {
                assert!(seen.contains(project), "{who} is told of {project}, a project it does not see ({seen:?}): {told}");
            }
        }
    };

    // The member: his own choices, whole, each way.
    for (how, row) in rows_of(&mut member) {
        let whole = &row["notification_prefs"];
        assert_eq!(whole["device_overrides"][device]["enabled"], false, "the member, {how}, reads his device's choice: {whole}");
        assert_eq!(whole["project_overrides"][&launch]["enabled"], false, "{how}: {whole}");
        assert_eq!(whole["project_overrides"][&vault]["enabled"], false, "{how}: {whole}");
        assert_eq!(row["in_app_read_at"].as_i64(), Some(read_at), "the member, {how}, reads how far he has read his In-app chat: {row}");
    }

    // Each thread, each way: never a per-device choice, an override only
    // for a project it lists itself, its own project's, and never one past
    // its wall, either way across it.
    for (who, thread, own, past_the_wall) in [
        ("an open thread", &launch_thread, Some(&launch), Some(&vault)),
        ("the sealed project's thread", &vault_thread, Some(&vault), Some(&launch)),
        ("Home", &home_thread, None, Some(&vault)),
        ("the straddler", &straddler, None, None),
    ] {
        let mut client = as_thread(&hub, thread, t0);
        let seen = seen_of(&mut client);
        for (how, row) in rows_of(&mut client) {
            let who = format!("{who}, {how},");
            held(&who, &row, &seen);
            assert!(row.get("in_app_read_at").is_none(), "{who} is told how far the member has read his In-app chat: {row}");
            let told = &row["notification_prefs"];
            if let Some(past) = past_the_wall {
                assert!(!seen.contains(past) && !told.to_string().contains(past.as_str()), "{who} is told of {past}, past its wall: {told}");
            }
            if let Some(own) = own {
                assert_eq!(told["project_overrides"][own]["enabled"], false, "{who} reads its own project's override: {told}");
            }
            if thread == &straddler {
                assert!(!seen.contains(&launch) && !seen.contains(&vault), "the premise: the straddler sees neither project ({seen:?})");
                assert!(told.get("project_overrides").is_none() && told.get("device_overrides").is_none(), "{who} is told no override: {told}");
            }
        }
    }

    // A thread's call through a View is its own read: scrubbed as one.
    let mut home = as_thread(&hub, &home_thread, t0);
    let published = home.done("sidebar_page.upsert", json!({ "home": true, "slug": "errands", "title": "Errands", "html": PAGE }));
    let page = id_in(&published, "spg_");
    let seen = seen_of(&mut home);
    for args in [json!({ "collection": "members", "view": "full" }), json!({ "collection": "members", "id": owner, "view": "full" }), json!({ "id": owner, "view": "full" })] {
        let through = home.ask(json!({ "do": "read", "name": "sidebar_page.call", "args": { "page": page, "tool": "record.rows", "args": args.clone() } }));
        assert_eq!(through["ok"], true, "{args}: {through}");
        let row = through["result"]["answer"]["rows"].as_array().and_then(|rows| rows.iter().find(|row| row["id"] == owner.as_str()).cloned()).unwrap_or_else(|| panic!("through the View ({args}): the owner's row: {through}"));
        assert!(row.get("notification_prefs").is_some(), "the premise: a thread's call through a View keeps the member's choices ({args}): {row}");
        held(&format!("Home through its View ({args})"), &row, &seen);
        assert!(row.get("in_app_read_at").is_none(), "Home through its View ({args}) is told how far the member has read his In-app chat: {row}");
        assert!(!row.to_string().contains(&vault), "Home through its View ({args}) is told of the sealed project: {row}");
    }
    hub.stop().await;
}

/// A job a thread asked for and not yet started, read by `job.output`
/// (`reads::asked_job`), is held as its ask is (`reads::ask_seen`, the
/// record's own rule over what its parts name): one whose place is past a
/// sealed wall from the reader reads, word for word, as a job no one asked
/// for, though the reader sees the thread that asked and the thread it
/// runs for; never "not allowed", which would tell it is there. The member
/// and work the place covers read it as waiting (#16999 M4).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_asked_for_on_a_place_past_a_sealed_wall_reads_as_one_not_there() {
    let scratch = Scratch::new("sealed-asked-job-place");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = start(config, clock.clone()).await;
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");

    // Threads in a Worker role, made by each project's Hive: a Worker
    // speaks for no other thread, so a job of another's is read only as
    // its project peer.
    let in_project = |member: &mut Client, project: &str, titles: &[&str]| -> Vec<String> {
        let role = member.created("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": "Worker", "harness": "a-harness" }));
        let hive = member.created("thread.create", json!({ "title": "Hive", "project": project }));
        let mut hive = as_thread(&hub, &hive, t0);
        titles.iter().map(|title| hive.created("thread.create", json!({ "title": title, "project": project, "role": role }))).collect()
    };
    let (launch, _) = member.project_with("Launch", json!({ "harness": "a-harness" }));
    let peers = in_project(&mut member, &launch, &["Build", "Lint"]);
    let (builder, linter) = (peers[0].clone(), peers[1].clone());
    let (other, _) = member.project_with("Other", json!({ "harness": "a-harness" }));
    let outsider = in_project(&mut member, &other, &["Elsewhere"]).remove(0);
    let (vault, _) = member.project_with("Vault", json!({ "harness": "a-harness" }));
    let sealed = member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let reach_of = |projects: &[&String]| json!({ "projects": { "kind": "only", "projects": projects }, "threads": { "kind": "none" } });
    let bridge = member.created("place.add", json!({ "name": "Bridge box", "where": "away", "at_once": 1, "when_full": { "then": "queue" }, "reach": reach_of(&[&launch]) }));

    let mut as_builder = as_thread(&hub, &builder, t0);
    let mut as_linter = as_thread(&hub, &linter, t0);
    let mut as_outsider = as_thread(&hub, &outsider, t0);
    let started = as_builder.done("job.start", json!({ "thread": builder, "command": "cargo test", "place": bridge }));
    let ask = started["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask was raised: {started}")).to_owned();
    let asked = member.ask_row(&ask);
    let args = &asked["parts"][0]["spec"]["of"]["command"]["args"];
    assert_eq!(args["place"], bridge.as_str(), "the premise: the job is asked for on the bridge: {asked}");
    let job = args["id"].as_str().unwrap_or_else(|| panic!("no job id in the ask: {asked}")).to_owned();
    // A job id no one asked for, of the same shape.
    let never = "job_01JZ0000000000000000000099";

    let read = |client: &mut Client, job: &str| client.ask(json!({ "do": "read", "name": "job.output", "args": { "job": job } }));
    let waiting = |client: &mut Client, who: &str| {
        let out = read(client, &job);
        assert_eq!(out["ok"], true, "{who}: {out}");
        assert_eq!(out["result"]["state"], "awaiting_approval", "{who}: {out}");
        assert_eq!(out["result"]["ask"], ask.as_str(), "{who}: {out}");
    };
    let not_there = |client: &mut Client, who: &str| {
        let out = read(client, &job);
        assert_ne!(out["ok"], true, "{who} reads the job: {out}");
        assert_eq!(words(&out, &job), words(&read(client, never), never), "{who}: told apart from a job no one asked for");
        let said = out.to_string();
        assert!(said.contains(&format!("job {job} does not exist")), "{who}: {said}");
        for named in [ask.as_str(), bridge.as_str(), builder.as_str(), "not allowed"] {
            assert!(!said.contains(named), "{who}: {named} is named: {said}");
        }
    };

    // Open on both sides: the peer reads it; a thread of another open
    // project sees the thread and is told it may not read its jobs.
    waiting(&mut as_linter, "the project peer");
    waiting(&mut member, "the member");
    let out = read(&mut as_outsider, &job);
    assert!(out.to_string().contains(&format!("not allowed to read job {job}")), "the premise: {out}");

    // Bridged into the sealed compartment: work it covers still reads the
    // job; open work it does not cover is told no job is there.
    member.done("reach.set", json!({ "target": { "kind": "place", "place": bridge }, "reach": reach_of(&[&launch, &vault]) }));
    waiting(&mut as_linter, "the covered project peer");
    waiting(&mut as_builder, "the thread that asked, covered");
    waiting(&mut member, "the member");
    not_there(&mut as_outsider, "open work the bridge does not cover");

    // Kept for the sealed compartment alone: the thread that asked and its
    // peer, which see each other and the thread it runs for, are told no
    // job is there; the member still reads it as waiting.
    member.done("reach.set", json!({ "target": { "kind": "place", "place": bridge }, "reach": reach_of(&[&vault]) }));
    for (client, who) in [(&mut as_linter, "the project peer"), (&mut as_builder, "the thread that asked"), (&mut as_outsider, "the other project's thread")] {
        not_there(client, who);
    }
    waiting(&mut member, "the member");
    hub.stop().await;
}
