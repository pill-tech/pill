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

/// The modules `source` declares in files of their own (`mod name;`), its
/// tests left out.
fn declared_modules(source: &str) -> Vec<&str> {
    let (mut modules, mut test) = (Vec::new(), false);
    for line in source.lines() {
        let name = line.strip_prefix("pub ").unwrap_or(line).strip_prefix("mod ").and_then(|rest| rest.strip_suffix(';'));
        if let (Some(name), false) = (name, test) {
            modules.push(name);
        }
        test = line == "#[cfg(test)]";
    }
    modules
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

    // Every file the commands are in: `command.rs` and each module it declares.
    let root = include_str!("../command.rs");
    let domains = [
        ("account", include_str!("account.rs")),
        ("ask", include_str!("ask.rs")),
        ("channel", include_str!("channel.rs")),
        ("project", include_str!("project.rs")),
        ("sandbox", include_str!("sandbox.rs")),
        ("thread", include_str!("thread.rs")),
    ];
    let declared = declared_modules(root);
    for name in &declared {
        assert!(domains.iter().any(|(domain, _)| domain == name), "command.rs declares `mod {name};`: add command/{name}.rs to the files scanned here");
    }
    for (name, _) in &domains {
        assert!(declared.contains(name), "command/{name}.rs is scanned here but command.rs does not declare `mod {name};`");
    }
    let (mut helpers, mut flattens) = (0, 0);
    for (file, source) in std::iter::once(("command.rs".to_string(), root)).chain(domains.iter().map(|(name, source)| (format!("command/{name}.rs"), *source))) {
        let commands = scan(source);
        helpers += commands.iter().filter(|f| serde_says(&f.attrs).2).count();
        flattens += commands.iter().filter(|f| serde_says(&f.attrs).1).count();
        let (missing, flattened) = null_problems(&commands, None);
        assert!(missing.is_empty(), "defaulted fields with no null_as_* helper in {file}: {missing:#?}");
        assert!(flattened.is_empty(), "flattened fields with a null_as_* helper in {file}: {flattened:#?}");
    }
    assert!(helpers >= 180 && flattens >= 4, "the scan reads command.rs and its modules: {helpers} helpers, {flattens} flattened");

    let asks = scan(include_str!("../ask.rs"));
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
    // So does one a held thread sent; an older hub says nothing of it.
    assert_eq!(read.sender_hold, None);
    let held = SteerFolded { sender_hold: Some(crate::RoutineId::parse("rtn_01ARZ3NDEKTSV4RRFFQ69G5FA1").unwrap()), ..read.clone() };
    let json = serde_json::to_value(&held).unwrap();
    assert_eq!(json["sender_hold"], "rtn_01ARZ3NDEKTSV4RRFFQ69G5FA1");
    assert_eq!(serde_json::from_value::<SteerFolded>(json).unwrap(), held);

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
        ("vault", vec!["source_probe", "source_add", "source_update", "source_delete", "source_sync", "conflict_resolve", "item_retake", "lock_status", "password_enable", "password_change", "password_disable", "password_set_options", "settings_unlock", "settings_lock", "unlock_for_ask", "replace_secret_for_ask"]),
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
            vec!["connect", "update", "disconnect", "profile_add", "profile_update", "profile_remove", "set_access", "revoke_once", "install", "profile_secret_set", "profile_secret_clear", "plugin_add", "plugin_approve", "plugin_remove", "resolve_access_request", "session_stop", "suggest_dismiss"],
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
    // `vault.item_retake` (+1, a login that can't be read taken again).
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
    // `integration.suggest_dismiss` (+1, a Connect card's Not now).
    assert_eq!(wanted.len(), 498);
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

/// Where the hub says a write's words may have come from is its own: taken
/// out as sent (of each post of a `board.post_many`), beside what else it
/// fills in, so a write told again once its thread called another
/// integration is still that write. All the caller said stays.
#[test]
fn a_writes_retention_sources_are_taken_out_as_sent() {
    let tags = vec![crate::RetentionSource { integration_id: "dev.pill.google-workspace".into(), profile_id: None, at: 5 }];
    let item: ItemId = "itm_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
    let ask: AskId = "ask_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
    let post = |body: &str| BoardPostArgs { body: body.into(), ..BoardPostArgs::default() };
    let update = |body: &str| Command::ItemUpdate(ItemUpdate { item: item.clone(), title: None, body: Some(body.into()), epoch: Some(2), retention_sources: Vec::new() });
    for (bare, places) in [
        (update("The spec"), 1),
        (Command::WikiWrite(WikiWrite { slug: "plan".into(), body: "The plan".into(), ..WikiWrite::default() }), 1),
        (Command::BoardPost(post("Moved")), 1),
        (Command::BoardPostMany(BoardPostMany { project: None, posts: vec![post("One"), post("Two")] }), 2),
        (Command::AskWithdraw(AskWithdraw { retention_sources: Vec::new(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask, note: "Not now.".into() }), 1),
    ] {
        assert!(matches!(bare.as_sent(), std::borrow::Cow::Borrowed(_)), "nothing of the hub's: as it came");
        assert_eq!((bare.retention_sources().len(), bare.as_sent_with_retention_sources()), (places, None));
        let mut stamped = bare.clone();
        for sources in stamped.retention_sources_mut() {
            sources.clone_from(&tags);
        }
        assert_ne!(stamped, bare);
        assert_eq!(stamped.retention_sources(), vec![&tags; places]);
        assert_eq!(*stamped.as_sent(), bare);
        assert_eq!(stamped.as_sent_with_retention_sources(), Some(stamped.clone()), "nothing else of the hub's in it");
    }
    assert_ne!(*update("The spec").as_sent(), *update("Another spec").as_sent());
    assert!(Command::HubIntegrationGrantsExpire(Default::default()).retention_sources().is_empty(), "one that never says");
}

/// As an older record hashed a write, its `retention_sources` are still in
/// and what else the hub fills in is out, each told apart from the other.
#[test]
fn a_writes_retention_sources_alone_stay_as_an_older_record_hashed_it() {
    let tags = vec![crate::RetentionSource { integration_id: "dev.pill.google-workspace".into(), profile_id: None, at: 5 }];
    let file: crate::assistant::AttachmentMeta =
        serde_json::from_value(serde_json::json!({ "id": "att_01ARZ3NDEKTSV4RRFFQ69G5F01", "sha256": "00", "size": 1, "mime": "text/plain", "name": "notes.txt", "class": "text", "path": "/uploads/notes.txt" })).unwrap();
    let withdraw = |kept_files: &[crate::assistant::AttachmentMeta], retention_sources: &[crate::RetentionSource]| {
        Command::AskWithdraw(AskWithdraw {
            retention_sources: retention_sources.to_vec(),
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: kept_files.to_vec(),
            ask: "ask_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap(),
            note: "Not now.".into(),
        })
    };
    let kept = [file];
    let filled = withdraw(&kept, &tags);
    assert_eq!(*filled.as_sent(), withdraw(&[], &[]), "both the hub's: out as sent");
    assert_eq!(filled.as_sent_with_retention_sources(), Some(withdraw(&[], &tags)), "its tags stay, the files the hub kept do not");
    let untagged = withdraw(&kept, &[]);
    assert_eq!((untagged.as_sent().into_owned(), untagged.as_sent_with_retention_sources()), (withdraw(&[], &[]), None), "no tags: the same either way");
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
