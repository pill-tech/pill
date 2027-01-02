//! What a task is fitted to, and what `integration_suggest` says of it.

use super::*;

/// F5-2 Wave 2e: the suggestion tool says when to call it (before one is
/// offered), that each match's own `next` is what to do of it, and that
/// no match, or a vendor nobody named, is no offer; access is asked for
/// only where the record takes the ask, an integration connected and not
/// granted (one not connected is refused:
/// `reduce::integrations::request_access`). Each is whole within what a
/// description holds.
#[test]
fn the_suggestion_tool_defers_to_next_and_access_is_asked_only_of_a_connected_one() {
    let specs = specs();
    let described = |name: &str| specs.iter().find(|spec| spec.name == name).unwrap().description.as_str();
    let (suggest, access) = (described(SUGGEST_TOOL), described(REQUEST_ACCESS_TOOL));
    for said in ["or offering one. Do what the match's `next` says, no setup questions.", "Never guess an unnamed vendor; if nothing general or named fits, offer nothing."] {
        assert!(suggest.contains(said), "{said}: {suggest}");
    }
    assert!(!suggest.contains(REQUEST_ACCESS_TOOL), "`next` alone says when: {suggest}");
    assert!(access.contains("a connected integration") && access.contains("Never one not connected yet: suggest connecting it."), "{access}");
    for text in [suggest, access] {
        assert!(text.chars().count() <= crate::tools::TOOL_DESCRIPTION_CHARS, "{text}");
    }
}

/// A suggestion's entry offers what a direct call's card offers: the best
/// fit alone where it is not connected, and nothing where it is; the ones
/// the agent named, whatever was ranked; and the agent's own words as its
/// reason. Nothing to offer says nothing. The client's `readSuggestion` is
/// held to the same cases (`integrations-wave-b-thread.test.mjs`).
#[test]
fn a_suggestion_is_said_as_the_card_of_a_direct_call_offers_it() {
    let found = |rows: &[Value]| Suggested { rows: rows.to_vec(), ..Default::default() };
    let github = json!({ "id": "github", "connected": true, "usable": [] });
    let notion = json!({ "id": "notion", "connected": false });
    let asana = json!({ "id": "asana", "connected": false });
    let ranked = found(&[github.clone(), notion.clone(), asana.clone(), json!({ "id": "  ", "connected": false })]);
    let open = |integrations: &[&str], connected: &[&str], reason: &str| pill_proto::transcript::EntryBody::IntegrationSuggest {
        integrations: integrations.iter().map(|id| (*id).to_owned()).collect(),
        connected: connected.iter().map(|id| (*id).to_owned()).collect(),
        reason: reason.into(),
        state: Some("open".into()),
    };
    let (all, none) = (|_: &str| true, |_: &str| false);
    // The best fit is connected: none further down is offered for it.
    assert_eq!(suggestion_entry(&json!({ "task": "track issues" }), &ranked, all), None, "the best fit is connected");
    let messaged = found(&[json!({ "id": "telegram", "connected": true }), json!({ "id": "emails", "connected": true }), json!({ "id": "hospitable", "connected": false })]);
    assert_eq!(suggestion_entry(&json!({ "task": "message @made_up_handle on Telegram" }), &messaged, all), None, "no Connect Hospitable?");
    assert_eq!(suggestion_entry(&json!({ "summary": "s" }), &found(&[github.clone(), json!({ "id": "slack", "connected": true })]), all), None, "every one connected");
    // It is not: it alone, whatever follows.
    let best = found(&[notion.clone(), github.clone(), asana.clone()]);
    assert_eq!(suggestion_entry(&json!({ "task": "  track issues " }), &best, all), Some(open(&["notion"], &[], "track issues")), "the best fit, alone");
    assert_eq!(suggestion_entry(&json!({ "task": "t" }), &found(&[json!({ "id": "notion" }), github.clone()]), all), Some(open(&["notion"], &[], "t")), "not said connected is not connected");
    assert_eq!(serde_json::to_value(suggestion_entry(&json!({}), &best, all).unwrap()).unwrap()["kind"], "integration_suggest");
    assert_eq!(suggestion_entry(&json!({ "task": "x" }), &found(&[]), all), None);
    assert_eq!(suggestion_entry(&json!({ "task": "x" }), &found(&[json!({ "name": "no id" }), notion.clone()]), all), None, "one with no id is not passed over either");
    // Those the agent named.
    assert_eq!(
        suggestion_entry(&json!({ "task": "t", "integrations": ["asana", "github", "asana"] }), &ranked, all),
        Some(open(&["asana", "github"], &["github"], "t")),
        "the ones it named, once each, those connected said so"
    );
    assert_eq!(suggestion_entry(&json!({ "integration": "better-stack", "reason": "errors", "task": "t" }), &ranked, all), Some(open(&["better-stack"], &[], "errors")), "one named; its reason before its task");
    // One held back is never shown, though the agent named it; alone, no
    // card, and never another in its place.
    assert_eq!(suggestion_entry(&json!({ "task": "t", "integrations": ["microsoft-sentinel", "notion", "dev.pill.quickbooks"] }), &ranked, all), Some(open(&["notion"], &[], "t")));
    assert_eq!(suggestion_entry(&json!({ "task": "t", "integration": "quickbooks" }), &best, all), None);
    // A staged one is shown where the hub offers it, and nowhere else.
    assert_eq!(suggestion_entry(&json!({ "task": "t", "integration": "flyctl" }), &ranked, all), Some(open(&["flyctl"], &[], "t")));
    assert_eq!(suggestion_entry(&json!({ "task": "t", "integration": "dev.pill.flyctl" }), &ranked, none), None);
    // Each staged one by its own feature, whatever the other's says.
    let only = |one: &'static str| move |feature: &str| feature == one;
    let both = json!({ "task": "t", "integrations": ["flyctl", "vdirsyncer"] });
    assert_eq!(suggestion_entry(&both, &ranked, only(VDIRSYNCER_SIGN_IN)), Some(open(&["vdirsyncer"], &[], "t")));
    assert_eq!(suggestion_entry(&both, &ranked, only(DEV_CLIS_SIGN_IN)), Some(open(&["flyctl"], &[], "t")));
    assert_eq!(suggestion_entry(&both, &ranked, none), None);
    // Nor is one whose own rows do not read, nor one a member said Not now
    // to in this thread, by either of its ids.
    let asana_id = BTreeSet::from(["asana".to_owned()]);
    for left_out in [Suggested { unread: asana_id.clone(), ..best.clone() }, Suggested { dismissed: asana_id, ..best.clone() }] {
        assert_eq!(suggestion_entry(&json!({ "task": "t", "integrations": ["dev.pill.Asana", "asana", "notion"] }), &left_out, all), Some(open(&["notion"], &[], "t")));
        assert_eq!(suggestion_entry(&json!({ "task": "t", "integration": "asana" }), &left_out, all), None);
        assert_eq!(suggestion_entry(&json!({ "task": "t" }), &left_out, all), Some(open(&["notion"], &[], "t")), "the best fit is another");
    }
    // The best fit is one not read, so not among the rows: none of them is
    // offered in its place, and the ones the agent named are as ever.
    let best_unread = Suggested { unread: BTreeSet::from(["linear".to_owned()]), best_unread: true, ..best.clone() };
    assert_eq!(suggestion_entry(&json!({ "task": "t" }), &best_unread, all), None, "a weaker one is never offered for it");
    assert_eq!(suggestion_entry(&json!({ "task": "t", "integration": "notion" }), &best_unread, all), Some(open(&["notion"], &[], "t")));
    let further = Suggested { best_unread: false, ..best_unread };
    assert_eq!(suggestion_entry(&json!({ "task": "t" }), &further, all), Some(open(&["notion"], &[], "t")), "one further down not read");
    let dismissed = Suggested { dismissed: BTreeSet::from(["notion".to_owned()]), ..best };
    assert_eq!(suggestion_entry(&json!({ "task": "t" }), &dismissed, all), None, "never another in its place");
}

/// A member's Not now on a Connect card (`integration.suggest_dismiss`)
/// says nothing in the conversation and starts nothing; the thread is offered
/// no card for that integration again, ranked or named, and its agent is told
/// so, while another thread's is as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn not_now_is_kept_silently_and_offers_it_no_more_in_that_thread() {
    let w = UnreadHub::new("suggest-not-now", &["github"]).await;
    let other = w.outsider().await;
    let task = json!({ "task": "search Linear issues" });
    let named = json!({ "task": "plan the sprint", "integrations": ["dev.pill.Linear"] });
    let found = async |thread: &ThreadId, args: &Value| super::suggested_for(&w.hub.way, thread, args).await.unwrap();
    let card = |args: &Value, found: &Suggested| suggestion_entry(args, found, |_| true);
    for args in [&task, &named] {
        let before = found(&w.thread, args).await;
        assert!(before.dismissed.is_empty() && card(args, &before).is_some(), "the premise: {before:?}");
    }
    assert!(super::suggest(&w.hub.way, &w.thread, &task).await.unwrap().get("dismissed").is_none(), "the premise");
    let row = async || {
        let id = w.thread.clone();
        w.hub.record.read(move |store| store.find::<Thread>(id.as_str())).await.unwrap().unwrap()
    };
    let said = || w.hub.way.transcripts.view(&w.thread).map(|view| (view.last_seq, view.last_line));
    let (was, entries) = (serde_json::to_value(row().await).unwrap(), said());

    w.owner("not-now", "integration.suggest_dismiss", json!({ "thread": w.thread, "integrations": ["dev.pill.linear"] })).await;

    let is = row().await;
    assert_eq!(is.suggestions_dismissed, ["linear"]);
    let is = serde_json::to_value(is).unwrap();
    let changed: Vec<&String> = is.as_object().unwrap().iter().filter(|(field, now)| was.get(*field) != Some(now)).map(|(field, _)| field).filter(|field| !matches!(field.as_str(), "rev" | "updated_at")).collect();
    assert_eq!(changed, ["suggestions_dismissed"], "no message, no queue, no turn");
    assert_eq!(said(), entries, "nothing in the conversation");

    for args in [&task, &named] {
        let after = found(&w.thread, args).await;
        assert_eq!(after.dismissed, BTreeSet::from(["linear".to_owned()]));
        assert_eq!(card(args, &after), None, "no card again");
        assert!(after.rows.iter().filter(|one| one["id"] == "linear").all(|one| one["next"].as_str().unwrap().contains("Not now")), "{after:?}");
        let elsewhere = found(&other, args).await;
        assert!(elsewhere.dismissed.is_empty() && card(args, &elsewhere).is_some(), "another thread's: {elsewhere:?}");
    }
    let (text, why) = super::call(&w.hub.way, &w.thread, SUGGEST_TOOL, &task).await;
    assert_eq!(why, None);
    assert!(text.starts_with(r#"{"dismissed":["linear"],"suggestions":["#), "{text}");
    // One of another integration is offered as before.
    let notion = json!({ "task": "update the Notion wiki page" });
    assert!(card(&notion, &found(&w.thread, &notion).await).is_some());
    // One connected and signed out is said to be that, whatever Not now said
    // of connecting it; still no card.
    w.owner("not-now-github", "integration.suggest_dismiss", json!({ "thread": w.thread, "integrations": ["github"] })).await;
    w.finds("signed-out", &w.profile("github").await, ProfileAuthState::Expired, None).await;
    let pull = json!({ "task": "open a github pull request" });
    let signed_out = found(&w.thread, &pull).await;
    let github = signed_out.rows.iter().find(|one| one["id"] == "github").unwrap();
    assert!(signed_out.dismissed.contains("github") && github["state"] == "not_ready", "the premise: {github}");
    assert!(github["next"].as_str().unwrap().contains("signed in"), "{github}");
    assert_eq!(card(&pull, &signed_out), None);
    w.end().await;
}

/// A task that names an integration is fitted to no other by words that one
/// has too: what a property manager or a mailbox says of messages is no
/// second answer to messaging on Telegram. One with a word of its own stays,
/// as does one that says it works with the one named.
#[test]
fn a_task_that_names_one_is_not_fitted_to_others_by_its_words() {
    let ids = |task: &str| rank(catalog(), task).into_iter().map(|(_, e)| e.id.clone()).collect::<Vec<_>>();
    for task in ["message @made_up_handle on Telegram", "send a message to the group on Telegram", "telegram message"] {
        let ranked = ids(task);
        assert_eq!(ranked.first().map(String::as_str), Some("telegram"), "{task:?}: {ranked:?}");
        assert!(!ranked.iter().any(|id| id == "hospitable"), "{task:?}: {ranked:?}");
    }
    let both = ids("move the Telegram messages to Notion");
    assert!(both.iter().any(|id| id == "telegram") && both.iter().any(|id| id == "notion"), "{both:?}");
    let own = ids("send a Telegram message to guests about their vacation rentals booking");
    assert!(own.iter().any(|id| id == "hospitable"), "with words of its own: {own:?}");
    let unnamed = ids("message my guests about their reservations");
    assert_eq!(unnamed.first().map(String::as_str), Some("hospitable"), "{unnamed:?}");
}

/// A task's places: the longest name said wins, a state within its
/// country, and "Polish" only where it is no verb, in any case.
#[test]
fn a_task_names_its_places_as_written() {
    let places = |task: &str| Asked::new(task).places.into_iter().collect::<Vec<_>>();
    assert_eq!(places("New Mexico court opinions"), ["us", "us-nm"]);
    assert_eq!(places("the Indian Child Welfare Act"), ["us"]);
    assert_eq!(places("Indian Gaming Regulatory Act"), ["us"]);
    assert_eq!(places("Indian Penal Code"), ["in"]);
    assert_eq!(places("Northern Irish law"), ["uk"]);
    assert_eq!(places("North Korean criminal law"), ["kp"]);
    assert_eq!(places("Polish law"), ["eu", "pl"]);
    assert_eq!(places("polish law on employment contracts"), ["eu", "pl"]);
    assert_eq!(places("POLISH constitution article 5"), ["eu", "pl"]);
    assert_eq!(places("Polish and German law"), ["de", "eu", "pl"]);
    assert_eq!(places("Polish and North Korean law"), ["eu", "kp", "pl"]);
    assert_eq!(places("polish or German law"), ["de", "eu", "pl"]);
    assert!(places("help me polish and shorten my summary of court opinions").is_empty());
    assert!(places("polish and tighten this summary").is_empty());
    assert!(places("polish for clarity: summary of court opinions").is_empty());
    assert!(places("polish and").is_empty());
    assert!(places("polish this summary").is_empty());
    assert!(places("Polish this summary of court opinions").is_empty());
    assert!(places("POLISH IT UP").is_empty());
    assert!(places("give the draft a polish").is_empty());
    assert!(places("polishes the draft").is_empty());
    // Joined to a law of no place the table names, still Poland's.
    for task in [
        "Polish and English contract law",
        "polish and English contract law",
        "POLISH AND ENGLISH CONTRACT LAW",
        "Polish and international tax law",
        "compare Polish and foreign statutes on inheritance",
        "Polish or New York contract law",
        "Polish and Belarusian statutes on inheritance",
    ] {
        assert_eq!(places(task), ["eu", "pl"], "{task}");
    }
    // Before a noun: a law's is Poland's, a text's one polishes; inside
    // a sentence a capital is a name's.
    for task in ["polish employment law", "polish personal data protection act", "Polish tenancy rules", "Polish draft law on AI", "translate this Polish legal brief", "polish my brief on Polish employment law"] {
        assert_eq!(places(task), ["eu", "pl"], "{task}");
    }
    // A text of a statute is a statute's place's, and "the" or "this"
    // right before it makes it no verb.
    for task in ["Polish law summary", "polish statutes report", "Polish employment act summary", "summarize the polish law report", "translate this polish brief"] {
        assert_eq!(places(task), ["eu", "pl"], "{task}");
    }
    // But not before a noun of neither: "the polish pass" is the verb's.
    for task in ["tighten this, polish wording in my summary", "give the draft a polish now", "polish and local copy in my summary", "do the polish pass on my case law summary", "run the polish round on the court opinion brief"] {
        assert!(places(task).is_empty(), "{task}");
    }
    assert!(places("my American Express bill").is_empty());
    for task in [
        "polish legal brief citing court opinions on fair use",
        "Polish legal brief citing court opinions on fair use",
        "POLISH LEGAL BRIEF CITING COURT OPINIONS",
        "polish wording in my summary of court opinions",
        "polish slides citing court opinions",
        "polish court opinion summary",
        "Polish and Slack my summary",
        "Two steps. Polish wording, then send it",
    ] {
        assert!(places(task).is_empty(), "{task}");
    }
    for task in ["Bureau of Indian Affairs regulations", "Indian Health Service court cases", "Indian Civil Rights Act", "Indian Reorganization Act of 1934", "Indian Self-Determination Act", "Indian Removal Act", "Indian Claims Commission", "Indian tribes"] {
        assert_eq!(places(task), ["us"], "{task}");
    }
    for task in ["Indian Contract Act", "Indian Supreme Court judgments", "Indian reservation policy"] {
        assert_eq!(places(task), ["in"], "{task}");
    }
    assert_eq!(places("search the Congressional Record"), ["us"]);
    // "polish" as the verb names no place, and is still no law's subject.
    assert!(Asked::new("polish this paragraph").place_stems.contains("polish"));
    for word in ["law", "laws", "legal", "articles", "section", "Act", "codes", "statutes", "constitution", "regulations", "legislation"] {
        assert!(generic_law(&stem(&word.to_lowercase())), "{word}");
    }
    for word in ["court", "opinions", "labour", "employment", "public"] {
        assert!(!generic_law(&stem(word)), "{word}");
    }
}

/// A bill for money, by what it is of or whose it is, is no bill in
/// Congress; one beside a word of law, or a legislature's, is none.
#[test]
fn a_household_bill_is_a_bill_for_money_and_no_law() {
    for task in [
        "research why my gas bill went up",
        "cable bill",
        "the notice about the overdue water bills",
        "the credit card bill",
        "our last energy bill",
        "research the bill from the electric company",
        "find the rule for splitting the water bill",
        "in case my phone bill is late",
        "in any case, research my gas bill",
        "research why my gas bill went up in this case",
        "research the court fee on my parking bill",
        "the court costs and court fines on my towing bill",
        "our childcare bill",
    ] {
        assert!(Asked::new(task).household_bill, "{task}");
    }
    for task in [
        "federal regulations on my medical bills",
        "my court case over an unpaid water bill",
        "case law on hospital bills",
        "take me to court over an unpaid water bill",
        "research cases on unpaid medical bills",
        "the case about my hospital bill",
        "search PACER for suits over unpaid medical bills",
        "the us code on medical bills",
        "42 USC 1395 on my hospital bill",
        "42 U.S.C. § 1395 on my hospital bill",
        "45 C.F.R. 149 on my hospital bill",
        "regulatory compliance for hospital bills",
        "compliance rules for our medical bills",
        "the regulatory notice on our medical bills",
        "FCC rules on phone bills",
        "the bipartisan dental bill",
        "research the childcare bill",
        "research the infrastructure bill",
        "research the right to repair bill",
        "research the water infrastructure bill",
        "research my senator's bill on crypto",
        "my notes on the bill",
        "email my congressional representative about a bill",
        "look up the statute cited in my court case",
        "AWS billing alerts",
        "bill",
    ] {
        assert!(!Asked::new(task).household_bill, "{task}");
    }
}

/// A parenthetical of how it runs is no word of what it does; any other
/// parenthetical stays.
#[test]
fn a_kind_note_says_no_word() {
    let kept = |text: &str| without_kind_notes(text).0;
    assert_eq!(without_kind_notes("GovInfo (MCP): US federal statutes"), ("GovInfo : US federal statutes".to_owned(), "MCP ".to_owned()));
    assert_eq!(without_kind_notes("EUR-Lex (read-only): fetch EU acts (hosted, public)"), ("EUR-Lex : fetch EU acts ".to_owned(), "read-only hosted, public ".to_owned()));
    assert_eq!(kept("Nextcloud (stdio MCP, WebDAV tools only): files"), "Nextcloud (stdio MCP, WebDAV tools only): files");
    assert_eq!(kept("Reminders (remindctl, macOS EventKit)"), "Reminders (remindctl, macOS EventKit)");
    assert_eq!(without_kind_notes("an open ( paren"), ("an open ( paren".to_owned(), String::new()));
}

/// Wave AMN-4: a hint said not to be supported is never told to
/// agents, though the Settings read shows the manifest as written; one
/// supported reaches a suggestion whole and the catalog as a marker.
/// (Every built-in is checked in `tests/integrations_suggest.rs`.)
#[test]
fn an_agent_managed_node_hint_not_supported_is_never_told_to_agents() {
    let catalog = bundled();
    let aws = catalog.get("aws").unwrap();
    let whole = serde_json::to_value(aws.manifest.agent_hints.agent_managed_node.as_ref().unwrap()).unwrap();
    assert_eq!(guidance(aws).get("agent_managed_node"), Some(&whole));
    assert_eq!(catalog_note(aws).get("agent_managed_node"), Some(&json!({ "transports": ["ssh_tunnel", "outbound_join"] })));
    let mut raw = aws.raw.read();
    raw["agent_hints"]["agent_managed_node"]["supported"] = json!(false);
    let manifest = IntegrationManifest::from_json(&raw.to_string()).expect("it reads");
    assert!(manifest.check(None, true).is_err(), "the validator refuses a hint not supported");
    let off = Entry { id: "aws".into(), manifest, raw: raw.into(), package_dir: None };
    assert!(agent_managed_node(&off).is_none() && agent_managed_node_marker(&off).is_none());
    assert!(!guidance(&off).contains_key("agent_managed_node") && !catalog_note(&off).contains_key("agent_managed_node"));
    assert_eq!(catalog_entry(&off)["agent_managed_node"]["supported"], json!(false));
}

/// An agent is sent to `integration_suggest` only for what that offers:
/// never for a hidden one, nor a staged one where the hub withholds it.
#[test]
fn one_not_connected_is_suggested_only_where_it_is_offered() {
    let suggested = |id: &str, offered: &[&str]| not_connected(id, is_withheld_built_in(id, |feature| offered.contains(&feature))).contains("`integration_suggest`");
    let all = [DEV_CLIS_SIGN_IN, VDIRSYNCER_SIGN_IN];
    for (id, feature) in STAGED_BUILT_IN_INTEGRATIONS {
        let others: Vec<&str> = all.into_iter().filter(|one| one != feature).collect();
        assert!(!suggested(id, &[]) && !suggested(id, &others) && suggested(id, &[feature]) && suggested(id, &all), "{id}");
    }
    assert!(HIDDEN_BUILT_IN_INTEGRATIONS.iter().all(|id| !suggested(id, &all) && !suggested(id, &[])));
    assert!(suggested("github", &all) && suggested("github", &[]));
}

/// Fix Wave L7-A (#77237, 7): an agent shown examples that name files is
/// told which folder those names are in, for every built-in program.
#[test]
fn examples_that_name_files_say_which_folder_they_are_in() {
    for (names, example) in [
        (true, "pandoc notes.md -o notes.docx"),
        (true, "lighthouse https://example.com --output-path=./report.json"),
        (true, "opa test ./policies -v"),
        (true, "squawk check migrations/0042_add_status.sql"),
        (false, "gh pr list --state open"),
        (false, "agent-browser open https://example.com"),
        (false, "kubectl events -n prod --for deployment/api"),
        (false, "gleif lookup example.com"),
        (false, "ba --session shot01 session.save"),
        (false, "datasets download genome accession GCF_000005845.2"),
        (false, "ncbi --filename /absolute/path/ecoli.zip"),
    ] {
        assert_eq!(names_a_file(example), names, "{example}");
    }
    let catalog = bundled();
    let hint = |id: &str| usage_hints(catalog.get(id).unwrap(), true).get("files").and_then(Value::as_str).unwrap_or_default().to_owned();
    for id in ["bruno", "mlflow", "pandoc", "ffmpeg", "typst"] {
        assert!(hint(id).contains("this thread's folder"), "{id}");
    }
    // A built-in with no `run_folder` names files by full path in its
    // examples (`audit-integrations.mjs` holds it), so has none to explain.
    for id in ["blender", "jupyter", "opa", "kicad", "lighthouse", "seqkit", "github", "kubectl", "agent-browser", "better-stack"] {
        assert_eq!(hint(id), "", "{id}");
    }
    // A custom plugin's may still name one beside it.
    let mut beside = catalog.get("jupyter").unwrap().clone();
    beside.manifest.agent_hints.quick_examples = vec!["jupyter-nbconvert --to html notebook.ipynb".into()];
    assert!(files_hint(&beside).is_some_and(|said| said.contains("full paths")));
}

/// What signs in with a pasted code alone (Google Cloud, Firebase) is
/// told to an agent only where its owner can connect it, or has.
#[test]
fn an_integration_its_owner_cannot_connect_here_is_not_told_to_an_agent() {
    assert!(pill_proto::features::PRODUCT_FEATURES.iter().any(|f| f.id == CODE_SIGN_IN));
    let none = BTreeSet::new();
    let left_out: Vec<&str> = catalog().iter().filter(|e| !told_of(e, false, &none)).map(|e| e.id.as_str()).collect();
    assert_eq!(left_out, ["firebase", "gcp"], "no other integration is");
    assert!(catalog().iter().all(|e| told_of(e, true, &none)), "a hub that offers it tells of all");
    let connected = BTreeSet::from(["gcp".to_owned()]);
    let gcp = catalog().get("gcp").expect("gcp");
    assert!(told_of(gcp, false, &connected) && !told_of(catalog().get("firebase").expect("firebase"), false, &connected));

    let task = "list the projects in my Google Cloud account";
    let ids = |offered: bool, connected: &BTreeSet<String>| rank_among(catalog(), task, |e| told_of(e, offered, connected)).into_iter().map(|(_, e)| e.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(true, &none), rank(catalog(), task).into_iter().map(|(_, e)| e.id.clone()).collect::<Vec<_>>());
    assert!(ids(true, &none).contains(&"gcp".to_owned()) && ids(false, &connected).contains(&"gcp".to_owned()));
    assert!(!ids(false, &none).contains(&"gcp".to_owned()));
}
