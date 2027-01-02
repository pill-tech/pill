//! One integration's rows that do not read never hold up another's ([`Unread`], [`UnreadHub`]).

use super::*;

/// What a thread may use of an integration, and what its opening tells it
/// of, is read past another's policy, or its own Allow once of another,
/// that does not read. One whose own does not is an error asked of alone,
/// and left out of the opening alone. A store that does not answer is an
/// error for both.
#[test]
fn a_thread_is_told_of_its_integrations_past_one_whose_access_does_not_read() {
    const ALL: [&str; 3] = ["docker", "github", "wacli"];
    let mut w = Unread::new("told-past", &ALL);
    ALL.iter().for_each(|integration| w.once(integration));
    let (w, runtime) = (&w, w.runtime());
    let told = || usable_clis(&w.store, &w.row, catalog(), Unread::NOW).map(|clis| clis.into_iter().map(|cli| (cli.id, cli.profiles)).collect::<Vec<_>>());
    let but = |one: &str| ALL.into_iter().filter(|of| *of != one).map(|of| (of.to_owned(), vec![("work".to_owned(), CapabilityTier::Standard)])).collect::<Vec<_>>();
    let used = |of: &str, profiles: &[IntegrationProfileRow]| usable(&w.store, &w.row.id, of, profiles, Some(&runtime), Unread::NOW).map(|used| used.into_iter().map(|(_, access)| access.capability_tier).collect::<Vec<_>>());
    assert_eq!(told().unwrap(), but("none"), "the premise: each by its Allow once");
    let profiles = ALL.map(|of| w.profiles(of));
    for table in [Unread::POLICIES, Unread::GRANTS] {
        for integration in ALL {
            w.spoiled(table, integration, || {
                assert_eq!(told().unwrap(), but(integration), "{integration}'s {table}");
                assert!(has_usable_cli(&w.store, &w.row, catalog(), Unread::NOW).unwrap(), "{integration}'s {table}: another is found");
                for (of, profiles) in ALL.into_iter().zip(&profiles) {
                    let said = used(of, profiles);
                    if of == integration {
                        assert!(matches!(&said, Err(err) if crate::mcp_proxy::is_unreadable_row_error(err)), "{of}'s own {table}: {said:?}");
                    } else {
                        assert_eq!(said.unwrap(), [CapabilityTier::Standard], "{of}, past {integration}'s {table}");
                    }
                }
            });
            assert_eq!(told().unwrap(), but("none"), "{integration}'s {table}: read again");
        }
        w.refused_without(table, told);
        w.refused_without(table, || used("github", &profiles[1]));
    }
    // Asked of alone, one is read past another's connection too.
    w.spoiled(Unread::CONNECTIONS, "docker", || assert_eq!(used("github", &profiles[1]).unwrap(), [CapabilityTier::Standard]));
    w.refused_without(Unread::CONNECTIONS, || used("github", &profiles[1]));
}

/// A routine's use of an integration, and whether the owner's assistant
/// may be told of one, are read past another's rows that do not read; its
/// own that do not are an error.
#[test]
fn a_routines_use_and_what_the_assistant_is_told_are_read_past_another_integrations_rows() {
    let w = Unread::new("routine-past", &["github", "docker"]);
    let (scope, runtime) = (pill_proto::Scope::Project { project: w.project.clone() }, w.runtime());
    let used = || routine_use(&w.store, &scope, "github", "work", Some(&runtime), Unread::NOW).map(|used| used.map(|used| (used.profile.unwrap().slug, used.access.capability_tier)));
    let sees = || assistant_sees_integration(&w.store, "github");
    let given = Some(("work".to_owned(), CapabilityTier::ReadOnly));
    assert_eq!((used().unwrap(), sees().unwrap()), (given.clone(), true), "the premise");
    for table in [Unread::POLICIES, Unread::PROFILES, Unread::CONNECTIONS] {
        w.spoiled(table, "docker", || assert_eq!((used().unwrap(), sees().unwrap()), (given.clone(), true), "another's {table}"));
        w.spoiled(table, "github", || assert!(used().is_err(), "its own {table}"));
        w.refused_without(table, used);
    }
    w.spoiled(Unread::POLICIES, "github", || assert!(sees().is_err(), "its own policy"));
    w.refused_without(Unread::POLICIES, sees);
}

/// An opening lists the command-line integrations a thread may use, and
/// whether any has an event to wait on, past one whose connection or
/// profile does not read, an MCP server it never asks of among them; one
/// whose own does not is left out alone. A store that does not answer is
/// an error.
#[test]
fn an_opening_lists_past_an_integration_whose_connection_or_profile_does_not_read() {
    const CLIS: [&str; 3] = ["docker", "github", "wacli"];
    let w = Unread::new("opened-past", &["docker", "exa", "github", "wacli"]);
    assert!(is_mcp(catalog().get("exa").unwrap()), "the premise");
    let opened = || opening_integrations(&w.store, &w.row, catalog(), Unread::NOW, true, true).map(|opened| (opened.clis.into_iter().map(|cli| cli.id).collect::<Vec<_>>(), opened.has_events));
    let any = || has_usable_cli(&w.store, &w.row, catalog(), Unread::NOW);
    let events = || has_usable_events(&w.store, &w.row, catalog(), Unread::NOW);
    let all = (CLIS.map(str::to_owned).to_vec(), true);
    assert_eq!((opened().unwrap(), any().unwrap(), events().unwrap()), (all.clone(), true, true), "the premise");
    for table in [Unread::CONNECTIONS, Unread::PROFILES] {
        for integration in ["docker", "exa", "github", "wacli"] {
            w.spoiled(table, integration, || {
                // At read-only, GitHub alone of them has an event to wait on.
                let but: Vec<&str> = CLIS.into_iter().filter(|of| *of != integration).collect();
                let (clis, has_events) = opened().unwrap();
                assert_eq!((clis, has_events), (but.iter().map(|id| (*id).to_owned()).collect(), integration != "github"), "{integration}'s {table}");
                assert_eq!((any().unwrap(), events().unwrap()), (true, integration != "github"), "{integration}'s {table}");
            });
            assert_eq!(opened().unwrap(), all, "{integration}'s {table}: read again");
        }
        w.refused_without(table, opened);
        w.refused_without(table, any);
    }
}

/// An integration whose own policy, or the thread's Allow once of it, does
/// not read is told of as one the thread may use nothing of; another's
/// changes nothing. A store that does not answer is an error.
#[test]
fn an_integration_whose_access_does_not_read_is_told_of_as_one_not_given() {
    let mut w = Unread::new("described-closed", &["docker", "github"]);
    ["docker", "github"].iter().for_each(|integration| w.once(integration));
    let runtime = w.runtime();
    let (connection, profiles) = rows_of(&w.store, "github").unwrap();
    let told = || described(&w.store, catalog().get("github").unwrap(), &w.row.id, Some(&runtime), connection.as_slice(), &profiles, None, Unread::NOW);
    let whole = told().unwrap();
    assert_eq!((&whole["connected"], whole["usable"].as_array().unwrap().len()), (&json!(true), 1), "the premise: {whole}");
    let closed = {
        let mut closed = whole.clone();
        closed["usable"] = json!([]);
        closed
    };
    for table in [Unread::POLICIES, Unread::GRANTS] {
        w.spoiled(table, "docker", || assert_eq!(told().unwrap(), whole, "another's {table}"));
        w.spoiled(table, "github", || assert_eq!(told().unwrap(), closed, "its own {table}"));
        assert_eq!(told().unwrap(), whole, "{table}: read again");
        w.refused_without(table, told);
    }
}

/// What every use of a thread's is resolved from is no integration's own:
/// its project's row, or its compartment's, that does not read is an error
/// of what it is told, never each integration told of as one not given.
#[test]
fn a_shared_row_that_does_not_read_is_no_integrations_own() {
    let mut w = Unread::new("described-shared", &["docker", "github"]);
    let compartment = w.owner("compartment.create", json!({ "name": "Clients" }));
    w.owner("project.set_compartment", json!({ "project": w.project, "compartment": compartment }));
    let runtime = w.runtime();
    let (connection, profiles) = rows_of(&w.store, "github").unwrap();
    let told = |runtime: Option<&EffectiveRuntime>| described(&w.store, catalog().get("github").unwrap(), &w.row.id, runtime, connection.as_slice(), &profiles, None, Unread::NOW);
    let whole = told(Some(&runtime)).unwrap();
    assert_eq!((&whole["connected"], whole["usable"].as_array().unwrap().len()), (&json!(true), 1), "the premise: {whole}");
    for (table, id) in [("r_project", w.project.as_str()), ("r_compartment", compartment.as_str())] {
        w.spoiled_row(table, id, || {
            let said = told(Some(&runtime));
            assert!(matches!(&said, Err(err) if crate::mcp_proxy::is_unreadable_row_error(err)), "{table}: {said:?}");
            // One whose runtime is not known uses nothing, whatever its reach.
            assert_eq!(told(None).unwrap()["usable"], json!([]), "{table}");
        });
        assert_eq!(told(Some(&runtime)).unwrap(), whole, "{table}: read again");
    }
    let nobody: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
    let said = described(&w.store, catalog().get("github").unwrap(), &nobody, Some(&runtime), connection.as_slice(), &profiles, None, Unread::NOW).unwrap();
    assert_eq!((&said["connected"], &said["usable"]), (&json!(true), &json!([])), "a thread that is not there uses nothing");
}

/// As many as are asked for are looked for, and no more: none, nothing is
/// asked of; the last found, none after it.
#[test]
fn what_a_thread_may_use_is_looked_for_no_further_than_asked() {
    let w = Unread::new("usable-most", &["docker", "github"]);
    let asked = std::cell::RefCell::new(Vec::new());
    let found = |most: usize| {
        asked.borrow_mut().clear();
        let wanted = |entry: &Entry| {
            asked.borrow_mut().push(entry.id.clone());
            true
        };
        usable_up_to(&w.store, &w.row, catalog(), Unread::NOW, most, wanted, |entry, _| Some(entry.id.clone())).unwrap()
    };
    let all = found(usize::MAX);
    assert_eq!(all.len(), 2, "the premise: {all:?}");
    assert_eq!((found(1), asked.borrow().last().cloned()), (all[..1].to_vec(), Some(all[0].clone())), "none after the one found");
    assert_eq!((found(0), asked.borrow().len()), (Vec::new(), 0));
}

/// `integration_catalog` and `integration_suggest` answer past another
/// integration's connection, profile or policy that does not read. One
/// whose own connection or profile does not is left out alone; one whose
/// own policy does not is told of as one the thread may use nothing of. A
/// store that does not answer is an error for both.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_catalog_and_what_is_suggested_are_told_past_an_integration_whose_rows_do_not_read() {
    const ALL: [&str; 3] = ["docker", "github", "wacli"];
    let w = UnreadHub::new("listed-past", &ALL).await;
    let listed = async |args: Value| super::list(&w.hub.way, &w.thread, &args).await.map(|mut said| said["integrations"].take());
    let github = async || listed(json!({ "query": "github" })).await;
    let suggested = async || super::suggest(&w.hub.way, &w.thread, &json!({ "task": "open a github pull request" })).await.map(|mut said| said["suggestions"].take());
    let one = |rows: &Value, id: &str| rows.as_array().unwrap().iter().find(|row| row["id"] == id).cloned();
    let but = |rows: &Value, id: &str| Value::Array(rows.as_array().unwrap().iter().filter(|row| row["id"] != id).cloned().collect());
    // The room one leaves in an answer goes to more of what is said of the
    // others, so those of a listing are held to their line of its index.
    let index_but = |rows: &Value, id: &str| Value::Array(but(rows, id).as_array().unwrap().iter().map(|row| super::index_row(row, &["id", "name", "connected", "usable"])).collect());
    let usable = async || {
        let rows = listed(json!({ "usable_only": true })).await.unwrap();
        let mut ids: Vec<String> = rows.as_array().unwrap().iter().map(|row| row["id"].as_str().unwrap().to_owned()).collect();
        ids.sort();
        ids
    };
    let (said, offered) = (github().await.unwrap(), suggested().await.unwrap());
    assert_eq!(usable().await, ALL, "the premise");
    for rows in [&said, &offered] {
        let own = one(rows, "github").unwrap_or_else(|| panic!("the premise: {rows}"));
        assert_eq!(own["usable"].as_array().unwrap().len(), 1, "the premise: {own}");
    }
    for table in [Unread::CONNECTIONS, Unread::PROFILES, Unread::POLICIES] {
        let (now, then, given) = w.spoiled(table, "docker", async { (github().await, suggested().await, usable().await) }).await;
        assert_eq!((now.unwrap(), then.unwrap()), (said.clone(), offered.clone()), "another's {table}");
        assert_eq!(given, ["github", "wacli"], "docker's {table}");

        let (now, then, given) = w.spoiled(table, "github", async { (github().await.unwrap(), suggested().await.unwrap(), usable().await) }).await;
        assert_eq!(given, ["docker", "wacli"], "its own {table}");
        assert_eq!((index_but(&now, "github"), but(&then, "github")), (index_but(&said, "github"), but(&offered, "github")), "its own {table}: the rest");
        for rows in [&now, &then] {
            match one(rows, "github") {
                Some(own) => assert_eq!((table, &own["connected"], &own["usable"]), (Unread::POLICIES, &json!(true), &json!([])), "{own}"),
                None => assert_ne!(table, Unread::POLICIES, "told of still: {rows}"),
            }
        }

        let (now, then) = w.without(table, async { (github().await, suggested().await) }).await;
        assert!(now.is_err() && then.is_err(), "no {table}: {now:?} {then:?}");
        assert_eq!((github().await.unwrap(), suggested().await.unwrap()), (said.clone(), offered.clone()), "{table}: read again");
    }
    w.end().await;
}

/// What a run uses, and a request for more, are worked out past another
/// integration's connection or profile that does not read, and an id
/// nothing has is refused in the same words; its own that does not is an
/// error.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_and_a_request_for_access_are_worked_out_past_another_integrations_rows() {
    let w = UnreadHub::new("run-as-past", &["docker", "github"]).await;
    let way = &w.hub.way;
    let runs = async || super::run_profile(way, &w.thread, "github", None).await.map(|profile| profile.map(|profile| profile.slug));
    let asks = async |integration: &str| super::request_access(way, &w.thread, &json!({ "integration": integration, "tier": "standard", "reason": "To open one issue." })).await.map(|said| said["asked"].clone());
    let unknown = asks("no-such-one").await.unwrap_err();
    assert_eq!((runs().await, asks("github").await), (Ok(Some("work".to_owned())), Ok(json!(true))), "the premise");
    for table in [Unread::CONNECTIONS, Unread::PROFILES] {
        let said = w.spoiled(table, "docker", async { (runs().await, asks("github").await, asks("no-such-one").await) }).await;
        assert_eq!(said, (Ok(Some("work".to_owned())), Ok(json!(true)), Err(unknown.clone())), "another's {table}");
        let said = w.spoiled(table, "github", async { (runs().await, asks("github").await) }).await;
        assert!(said.0.as_ref().is_err_and(|why| why.contains("could not check") && why.contains("retry this same call")) && said.1.is_err(), "its own {table}: {said:?}");
    }
    w.end().await;
}

/// Settings' catalog for a thread counts what it lists: one whose own rows
/// do not read is said to be left out for that, never as one cut for room
/// that asking by its id would show, nor as one nothing matched.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_setup_catalog_says_which_it_could_not_read_as_that() {
    let w = UnreadHub::new("setup-past", &["github", "wacli"]).await;
    let asks = async |args: Value| catalog_for_thread(&w.hub.way, &w.thread, &args).await.unwrap();
    let ids = |said: &Value| ["entries", "plugins"].iter().flat_map(|list| said[*list].as_array().unwrap()).map(|one| one["id"].as_str().unwrap().to_owned()).collect::<BTreeSet<_>>();
    let note = |said: &Value| said["note"].as_str().unwrap_or_default().to_owned();
    const LEFT_OUT: &str = "1 matching integration could not be read from the record";
    // By its id, alone.
    let alone = json!({ "setup": true, "query": "wacli" });
    // Beside one that reads.
    let beside = json!({ "setup": true, "query": "github" });
    let index = json!({ "setup": true });
    let (one, some, every) = (asks(alone.clone()).await, asks(beside.clone()).await, asks(index.clone()).await);
    assert_eq!((ids(&one), &one["total"]), (BTreeSet::from(["wacli".to_owned()]), &json!(1)), "the premise");
    assert!(ids(&some).contains("github") && some["truncated"].is_null(), "the premise: {some}");
    assert!([&one, &some, &every].iter().all(|said| !note(said).contains("could not be read")), "the premise");
    for table in [Unread::CONNECTIONS, Unread::PROFILES] {
        let said = w.spoiled(table, "wacli", asks(alone.clone())).await;
        assert_eq!((ids(&said).len(), &said["total"], &said["truncated"]), (0, &json!(0), &Value::Null), "its own {table}: {said}");
        assert!(note(&said).contains(LEFT_OUT) && !note(&said).contains("pass its id") && !note(&said).contains("No integration matches"), "its own {table}: {}", note(&said));

        let said = w.spoiled(table, "github", asks(beside.clone())).await;
        let mut rest = ids(&some);
        rest.remove("github");
        assert_eq!((ids(&said), &said["total"], &said["truncated"]), (rest, &json!(some["total"].as_u64().unwrap() - 1), &Value::Null), "{table}");
        assert!(note(&said).contains(LEFT_OUT), "{table}: {}", note(&said));
        assert_eq!(w.spoiled(table, "wacli", asks(beside.clone())).await, some, "another's {table}");

        let said = w.spoiled(table, "github", asks(index.clone())).await;
        assert_eq!(said["total"], json!(every["total"].as_u64().unwrap() - 1), "the index, {table}");
        assert!(!ids(&said).contains("github") && note(&said).contains(LEFT_OUT), "the index, {table}: {}", note(&said));
    }
    w.end().await;
}

/// A thread's catalog and what is suggested to it are an error where its
/// project's row does not read: nothing is told of as one it was not given.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_catalog_and_what_is_suggested_are_an_error_where_a_shared_row_does_not_read() {
    let w = UnreadHub::new("listed-shared", &["docker", "github"]).await;
    let listed = async || super::list(&w.hub.way, &w.thread, &json!({ "query": "github" })).await;
    let suggested = async || super::suggest(&w.hub.way, &w.thread, &json!({ "task": "open a github pull request" })).await;
    let whole = (listed().await.unwrap(), suggested().await.unwrap());
    // Where the thread runs is read without its project, so what is
    // refused is its use of them.
    let runs = async || {
        let thread = w.thread.clone();
        w.hub.record.read(move |store| crate::access_policy::runtime_of(store, &store.find::<Thread>(thread.as_str())?.unwrap())).await
    };
    let (now, then, at) = w.spoiled_row("r_project", w.project.as_str(), async { (listed().await, suggested().await, runs().await) }).await;
    assert!(matches!(at, Ok(Some(_))), "the premise: {at:?}");
    assert!(now.is_err() && then.is_err(), "{now:?} {then:?}");
    assert_eq!((listed().await.unwrap(), suggested().await.unwrap()), whole, "read again");
    w.end().await;
}

/// One connected whose policy does not read is suggested with that said,
/// never to ask for more of it; one whose own connection or profiles do
/// not is offered on no card to connect, though the agent named it and its
/// task matches others.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_suggestion_never_asks_for_or_connects_one_that_could_not_be_read() {
    let w = UnreadHub::new("suggested-unread", &["docker", "github"]).await;
    let suggested = async |args: Value| super::suggested_for(&w.hub.way, &w.thread, &args).await.unwrap();
    let next = |rows: &[Value]| rows.iter().find(|row| row["id"] == "github").map(|row| row["next"].as_str().unwrap().to_owned());
    let task = json!({ "task": "open a github pull request" });
    assert_eq!(next(&suggested(task.clone()).await.rows).as_deref(), Some("use it: `integration_exec`"), "the premise");
    let Suggested { rows, unread, .. } = w.spoiled(Unread::POLICIES, "github", suggested(task.clone())).await;
    let said = next(&rows).unwrap();
    assert!(said.contains("could not be read") && !said.contains(REQUEST_ACCESS_TOOL), "{said}");
    assert!(unread.is_empty(), "told of still: {unread:?}");
    let found = w.spoiled(Unread::POLICIES, "docker", suggested(task.clone())).await;
    assert_eq!(next(&found.rows).as_deref(), Some("use it: `integration_exec`"), "another's");

    for args in [json!({ "task": "open a github pull request", "integration": "github" }), json!({ "task": "send a whatsapp message", "integrations": ["dev.pill.GitHub"] })] {
        let card = |found: &Suggested| suggestion_entry(&args, found, |_| true);
        let found = suggested(args.clone()).await;
        assert!(found.unread.is_empty() && card(&found).is_some(), "the premise");
        for table in [Unread::CONNECTIONS, Unread::PROFILES] {
            let found = w.spoiled(table, "github", suggested(args.clone())).await;
            assert_eq!((next(&found.rows), &found.unread), (None, &BTreeSet::from(["github".to_owned()])), "its own {table}");
            assert_eq!(card(&found), None, "its own {table}");
            let found = w.spoiled(table, "docker", suggested(args.clone())).await;
            assert!(found.unread.is_empty() && card(&found).is_some(), "another's {table}");
        }
    }
    w.end().await;
}

/// What `integration_suggest` answers names those it could not read, by the
/// catalog's own ids however the agent named them, so the card of a direct
/// call offers none of them; with none, it says nothing of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_suggestions_answer_names_those_that_could_not_be_read_and_only_those() {
    let w = UnreadHub::new("suggest-unreadable", &["docker", "github"]).await;
    let suggested = async |args: &Value| super::suggest(&w.hub.way, &w.thread, args).await.unwrap();
    for args in [json!({ "task": "open a github pull request" }), json!({ "task": "send a whatsapp message", "integrations": ["dev.pill.GitHub"] })] {
        let whole = suggested(&args).await;
        assert!(whole["suggestions"].is_array() && whole.get("unreadable").is_none(), "the premise: {whole}");
        for table in [Unread::CONNECTIONS, Unread::PROFILES] {
            let said = w.spoiled(table, "github", suggested(&args)).await;
            assert_eq!(said["unreadable"], json!(["github"]), "its own {table}: {said}");
            assert_eq!(w.spoiled(table, "docker", suggested(&args)).await, whole, "another's {table}");
        }
        // One whose access alone does not read is told of still.
        let said = w.spoiled(Unread::POLICIES, "github", suggested(&args)).await;
        assert!(said.get("unreadable").is_none(), "{said}");
    }
    w.end().await;
}

/// With none named, a best fit whose own rows do not read leaves no card: the
/// next best is a weaker one, never offered in its place, and the answer says
/// so, as the best is not among what it lists. One further down that does not
/// read leaves the best fit's card as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_weaker_match_is_never_offered_for_a_best_fit_that_could_not_be_read() {
    let w = UnreadHub::new("suggest-best-unread", &["docker", "github"]).await;
    let asked = async |args: &Value| (super::suggested_for(&w.hub.way, &w.thread, args).await.unwrap(), super::suggest(&w.hub.way, &w.thread, args).await.unwrap());
    let ids = |found: &Suggested| found.rows.iter().map(|row| row["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    let offered = |args: &Value, found: &Suggested| match suggestion_entry(args, found, |_| true) {
        Some(pill_proto::transcript::EntryBody::IntegrationSuggest { integrations, .. }) => integrations,
        _ => Vec::new(),
    };
    // Neither names one outright, so those that share its words stay ranked.
    let (best, further) = (json!({ "task": "review the open pull requests and failing ci checks in our repos" }), json!({ "task": "the ci pipeline is failing on the merge requests in our repos" }));
    let (first, then) = (ids(&asked(&best).await.0), ids(&asked(&further).await.0));
    assert!(first.len() > 1 && first[0] == "github", "the premise: {first:?}");
    assert!(then[0] == "gitlab" && then.iter().any(|id| id == "github"), "the premise: {then:?}");
    for table in [Unread::CONNECTIONS, Unread::PROFILES] {
        let (found, said) = w.spoiled(table, "github", asked(&best)).await;
        assert_eq!(ids(&found), first[1..], "its own {table}: not listed");
        assert_eq!(found.rows[0]["connected"], false, "the premise: the next best could be connected");
        assert!(found.best_unread, "its own {table}");
        assert_eq!(offered(&best, &found), [""; 0], "its own {table}: no weaker one in its place");
        assert_eq!((&said["unreadable"], &said["best_unreadable"]), (&json!(["github"]), &json!(true)), "its own {table}: {said}");
        // What the agent names is its ask, whatever ranks first.
        let named = json!({ "task": best["task"], "integrations": ["forgejo"] });
        let (found, _) = w.spoiled(table, "github", asked(&named)).await;
        assert_eq!(offered(&named, &found), ["forgejo"], "named, its own {table}");

        let (found, said) = w.spoiled(table, "github", asked(&further)).await;
        assert!(!found.best_unread && found.unread.contains("github"), "further down, {table}: {found:?}");
        assert_eq!(offered(&further, &found), ["gitlab"], "further down, {table}");
        assert_eq!((&said["unreadable"], said.get("best_unreadable")), (&json!(["github"]), None), "further down, {table}: {said}");

        let (found, said) = w.spoiled(table, "docker", asked(&best)).await;
        assert!(!found.best_unread && said.get("best_unreadable").is_none(), "another's {table}: {said}");
    }
    w.end().await;
}

/// What could not be read is said first in the answer's own text, so one
/// its harness cuts at 4 KB names it still; the answer is the same JSON.
/// With none, the text is as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_suggestions_text_names_those_that_could_not_be_read_before_what_a_harness_cuts() {
    const KEPT: usize = 4096;
    let w = UnreadHub::new("suggest-unreadable-first", &["docker", "github"]).await;
    // Named, and not of its task: the others it suggests are said in full.
    let args = json!({ "task": "read the errors and incidents of a deploy", "integrations": ["dev.pill.GitHub"] });
    let suggested = async || {
        let (text, why) = super::call(&w.hub.way, &w.thread, SUGGEST_TOOL, &args).await;
        assert_eq!(why, None);
        (text, super::suggest(&w.hub.way, &w.thread, &args).await.unwrap())
    };
    let (text, whole) = suggested().await;
    assert_eq!(text, whole.to_string(), "none: as it was");
    for table in [Unread::CONNECTIONS, Unread::PROFILES] {
        let (text, said) = w.spoiled(table, "github", suggested()).await;
        assert!(text.len() > KEPT, "{table}: the premise, {} B: {text}", text.len());
        assert!(text.starts_with(r#"{"unreadable":["github"],"suggestions":["#), "{table}: {text}");
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), said, "{table}: the same answer");
    }
    // Were every built-in named and none read, the list is kept whole.
    let every: BTreeSet<&str> = catalog().iter().map(|entry| entry.id.as_str()).collect();
    let text = super::not_offered_first(json!({ "suggestions": [{ "id": "x" }], "unreadable": every }));
    assert!(text.find(']').unwrap() < KEPT, "{} B", text.find(']').unwrap());
    assert_eq!(super::not_offered_first(json!({ "unreadable": ["x"] })), r#"{"unreadable":["x"]}"#);
    // One the member said Not now to is said there too, after those.
    assert_eq!(super::not_offered_first(json!({ "suggestions": [], "dismissed": ["y"] })), r#"{"dismissed":["y"],"suggestions":[]}"#);
    assert_eq!(super::not_offered_first(json!({ "suggestions": [], "dismissed": ["y"], "unreadable": ["x"] })), r#"{"unreadable":["x"],"dismissed":["y"],"suggestions":[]}"#);
    // Then that the best fit is one of those not read: after both, which a
    // client from before it reads only where the answer begins with them.
    assert_eq!(super::not_offered_first(json!({ "suggestions": [], "best_unreadable": true, "dismissed": ["y"], "unreadable": ["x"] })), r#"{"unreadable":["x"],"dismissed":["y"],"best_unreadable":true,"suggestions":[]}"#);
    w.end().await;
}

/// One connected whose access does not read is marked so in each answer of
/// the catalog, in full or by its line of the index, a thread's setup one
/// too: never one that is not given, nor any other.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_catalog_tells_access_that_could_not_be_read_from_none_given() {
    let w = UnreadHub::new("listed-unreadable", &["docker", "github"]).await;
    let answers = async || {
        let (named, index) = (json!({ "query": "github" }), json!({}));
        let (setup, setup_index) = (json!({ "setup": true, "query": "github" }), json!({ "setup": true }));
        let mut said = Vec::new();
        for args in [&named, &index] {
            said.push(super::list(&w.hub.way, &w.thread, args).await.unwrap());
        }
        for args in [&setup, &setup_index] {
            said.push(catalog_for_thread(&w.hub.way, &w.thread, args).await.unwrap());
        }
        said
    };
    let rows = |said: &Value| ["integrations", "entries", "plugins"].iter().filter_map(|list| said[*list].as_array()).flatten().cloned().collect::<Vec<_>>();
    let github = |said: &Value| rows(said).into_iter().find(|row| row["id"] == "github").unwrap_or_else(|| panic!("told of still: {said}"));
    let marked = |said: &Value| rows(said).iter().filter(|row| row.get(ACCESS_UNREADABLE).is_some()).map(|row| (row["id"].as_str().unwrap().to_owned(), row[ACCESS_UNREADABLE].clone())).collect::<Vec<_>>();
    let whole = answers().await;
    assert!(whole[1]["truncated"] == true && whole[3]["setup_omitted"] == true, "the premise: the index alone");
    assert!(whole.iter().all(|said| marked(said).is_empty() && github(said)["id"] == "github"), "read: none");

    let unread = w.spoiled(Unread::POLICIES, "github", answers()).await;
    for (at, said) in unread.iter().enumerate() {
        assert_eq!(marked(said), [("github".to_owned(), json!(true))], "answer {at}");
    }
    for said in &unread[..2] {
        let own = github(said);
        assert_eq!((&own["connected"], &own["usable"]), (&json!(true), &json!([])), "{own}");
    }
    let another = w.spoiled(Unread::POLICIES, "docker", answers()).await;
    assert!(another.iter().all(|said| github(said).get(ACCESS_UNREADABLE).is_none()), "another's");

    w.owner("access-none", "integration.set_access", json!({ "place": { "kind": "project", "project": w.project }, "integration_id": "github", "all_profiles": false, "max_capability_tier": "standard" })).await;
    let refused = answers().await;
    assert!(refused.iter().all(|said| marked(said).is_empty()), "not given: none");
    let own = github(&refused[0]);
    assert_eq!((&own["connected"], &own["usable"]), (&json!(true), &json!([])), "not given: {own}");
    w.end().await;
}

/// Whether one is connected is looked up only of those it decides are told
/// of: one signed in to with a code alone, where this hub offers no such
/// sign-in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn whether_one_is_connected_is_asked_only_where_it_is_told_of_by_that() {
    let w = UnreadHub::new("connected-asked", &["docker", "gcp"]).await;
    let known = w.hub.way.custom_plugins.for_agents();
    assert!(signs_in_by_code_alone(known.get("gcp").unwrap()), "the premise");
    let connected = async |code_sign_in: bool| super::connected_ids(&w.hub.way, &known, code_sign_in).await.unwrap();
    assert_eq!((connected(true).await, connected(false).await), (BTreeSet::new(), BTreeSet::from(["gcp".to_owned()])));
    assert_eq!(w.spoiled(Unread::CONNECTIONS, "docker", connected(false)).await, BTreeSet::from(["gcp".to_owned()]), "another's");
    assert_eq!(w.spoiled(Unread::CONNECTIONS, "gcp", connected(false)).await, BTreeSet::new(), "its own: taken for not connected");
    w.end().await;
}

/// What acts on one integration reads its rows alone: why a hosted server
/// is not run, the levels a grant is filled in with, a request granted, an
/// extension's setup and what is kept under a plugin's id are each worked
/// out past another's connection or profile that does not read, and never
/// past its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_acts_on_one_integration_is_worked_out_past_another_integrations_rows() {
    let w = UnreadHub::new("acts-past", &["docker", "github", "linear"]).await;
    let way = &w.hub.way;
    // Its project is given less than its profile holds, so there is more to ask for.
    w.owner("access-less", "integration.set_access", json!({ "place": { "kind": "project", "project": w.project }, "integration_id": "github", "all_profiles": true, "max_capability_tier": "read_only" })).await;
    let ask = serde_json::from_value(json!({ "name": "hub.integration_request_access", "args": { "thread": w.thread, "integration_id": "github", "all_profiles": true, "requested_tier": "standard", "reason": "To open one issue." } })).unwrap();
    let pill_proto::Output::Created { row: request } = w.hub.record.hub("ask-github", ask).await.unwrap().output else { panic!("no request") };

    let not_run = async || super::mcp_not_run(way, catalog().get("linear").unwrap()).await;
    let filled = async || {
        let mut args = json!({ "place": { "kind": "project", "project": w.project }, "integration_id": "GitHub", "profiles": [{ "profile": "work" }] });
        super::fill_default_tiers(way, "integration.set_access", &mut args).await;
        args["profiles"][0]["max_capability_tier"].as_str().unwrap().to_owned()
    };
    let granted = async || {
        let mut command = serde_json::from_value(json!({ "name": "integration.resolve_access_request", "args": { "request": request.id, "decision": "allow_once" } })).unwrap();
        super::check_member_command(way, &w.owner, &mut command).await
    };
    // GitHub has no such step: refused in its own words, once its rows are read.
    let paired = async || super::extension_pair_step(way, &w.owner, "github", Some("work"), PairStep::Poll, None).await.unwrap_err();
    let pairs = async || super::pair_row(way, catalog().get("github").unwrap(), "work").await.map(|(row, _)| row.slug);
    let kept = async || super::kept_under(way, "github").await.map(|(connection, profiles)| (connection.is_some(), profiles.len()));

    let (no_step, work) = (paired().await, Some("work".to_owned()));
    assert!(not_run().await.contains("its sign-in is not active"), "the premise: {}", not_run().await);
    assert_eq!((filled().await.as_str(), granted().await, pairs().await, kept().await), ("standard", Ok(()), work.clone(), Ok((true, 1))), "the premise");
    for table in [Unread::CONNECTIONS, Unread::PROFILES] {
        let hosted = w.spoiled(table, "docker", not_run()).await;
        assert!(hosted.contains("its sign-in is not active"), "another's {table}: {hosted}");
        let hosted = w.spoiled(table, "linear", not_run()).await;
        assert!(!hosted.contains("its sign-in is not active"), "its own {table}: {hosted}");

        let said = w.spoiled(table, "docker", async { (filled().await, granted().await, paired().await, pairs().await, kept().await) }).await;
        assert_eq!(said, ("standard".to_owned(), Ok(()), no_step.clone(), work.clone(), Ok((true, 1))), "another's {table}");

        let (level, grant, step, pair, under) = w.spoiled(table, "github", async { (filled().await, granted().await, paired().await, pairs().await, kept().await) }).await;
        assert!(step != no_step && under.is_err(), "its own {table}: {step} {under:?}");
        if table == Unread::CONNECTIONS {
            assert!(grant.is_err(), "its own {table}");
        } else {
            assert_eq!((level.as_str(), pair), ("admin", None), "its own {table}: the most offered, for the record to hold");
        }
    }
    w.end().await;
}
