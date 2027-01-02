use super::*;

/// Who named a thread is one word on the wire and in its row, one of
/// the three every build reads: a title the hub gave is told apart by
/// a field of its own (`title_by_hub`), left out while false, which a
/// build from before it skips and a row from before it lacks.
#[test]
fn who_named_a_thread_is_one_of_three_words_and_a_title_of_the_hubs_a_field_of_its_own() {
    for (by, word) in [(NamedBy::Auto, "auto"), (NamedBy::Member, "member"), (NamedBy::Hive, "hive")] {
        assert_eq!(serde_json::to_value(by).unwrap(), serde_json::json!(word), "{by:?}");
        assert_eq!(serde_json::from_value::<NamedBy>(serde_json::json!(word)).unwrap(), by, "{word}");
    }
    assert_eq!(NamedBy::default(), NamedBy::Auto);

    // A row from before the field: not known to be the hub's.
    let before = serde_json::json!({ "id": "thr_01JD0000000000000000000001", "title": "Walrus party", "named_by": "hive", "state": "asleep", "origin": { "kind": "member", "member": "mem_01JD0000000000000000000003" }, "rev": 1, "created_rev": 1 });
    let mut row: Thread = serde_json::from_value(before).unwrap();
    assert!(!row.title_by_hub);
    let kept = serde_json::to_value(&row).unwrap();
    assert!(kept.get("title_by_hub").is_none(), "left out while false: {kept}");
    // The hub's: said beside `hive`, and read back.
    row.title_by_hub = true;
    let kept = serde_json::to_value(&row).unwrap();
    assert_eq!((&kept["named_by"], &kept["title_by_hub"]), (&serde_json::json!("hive"), &serde_json::json!(true)));
    assert_eq!(serde_json::from_value::<Thread>(kept).unwrap(), row);
}

/// A holder, a proof or a wait refused in words says the caller's back
/// cut and made plain, and what to say instead whole, all within the 256
/// characters the hub cuts a type's own error to
/// (`tool_args::plain_serde_error`).
#[test]
fn words_refused_are_said_back_cut_and_the_remedy_whole() {
    const HUB_CUTS_AT: usize = 256;
    const TIME: &str = "say `time:<ms>`, in ms since 1970";
    fn refused<T: std::str::FromStr<Err = String> + std::fmt::Debug>(text: &str) -> String {
        text.parse::<T>().expect_err(text)
    }
    let long = "x".repeat(100_000);
    let cut = |begins: &str| format!("`{begins}{}…`", "x".repeat(64 - begins.len()));
    let wait = format!("nothing to wait on: say {WAIT_ON_WORDS}, or `{{\"on\": ...}}` as `item_wait` takes it");
    for (said, begins, remedy) in [
        (refused::<Holder>(&long), cut(""), format!(" is no holder: say {HOLDER_WORDS}")),
        (refused::<Holder>(&format!("time:{long}")), cut("time:"), format!(" is no time: {TIME}")),
        (refused::<Holder>("outside: "), "`outside:`".to_owned(), format!(" names nobody: a holder is {HOLDER_WORDS}")),
        (refused::<Holder>("a`b\n\u{1b}c"), r"`a?b\n\u{1b}c`".to_owned(), format!(" is no holder: say {HOLDER_WORDS}")),
        (refused::<Holder>("hive"), "`hive`".to_owned(), format!(" is no holder: say {HOLDER_WORDS}")),
        (refused::<Holder>(&format!("rol_{long}")), cut("rol_"), " does not end in a ULID".to_owned()),
        (refused::<Holder>(&format!("mem_{long}")), cut("mem_"), " does not end in a ULID".to_owned()),
        (refused::<ClosesOn>(&long), cut(""), format!(" proves nothing done: say {CLOSES_ON_WORDS}")),
        (refused::<ClosesOn>("a`b\r"), "`a?b`".to_owned(), format!(" proves nothing done: say {CLOSES_ON_WORDS}")),
        (refused::<ClosesOn>(&format!("ask_{long}")), cut("ask_"), " does not end in a ULID".to_owned()),
        (refused::<WaitOn>(&long), cut(""), format!(" is {wait}")),
        (refused::<WaitOn>("a`\u{2028}b"), r"`a?\u{2028}b`".to_owned(), format!(" is {wait}")),
        (refused::<WaitOn>(&format!("time:{long}")), cut("time:"), format!(" is no time: {TIME}")),
        (refused::<WaitOn>(&format!("itm_{long}")), cut("itm_"), " does not end in a ULID".to_owned()),
        (refused::<WaitOn>(&format!("hld_{long}")), cut("hld_"), " does not end in a ULID".to_owned()),
    ] {
        assert_eq!(said, format!("{begins}{remedy}"));
        assert!(said.chars().count() <= HUB_CUTS_AT, "{} characters: {said}", said.chars().count());
    }
}

/// Which folders a thread reaches on a machine, over every way the
/// workspace, the machine, the project and the project on that machine
/// may each say: the last wins outright; the machine and the project
/// set against each other are the narrower; one alone is it; none, the
/// workspace's. Outside every project, the machine's, else the
/// workspace's.
#[test]
fn folder_access_is_read_the_same_way_everywhere() {
    use FolderAccessMode::{AllFolders, FineGrained};
    let id: NodeId = "nod_01JD0000000000000000000001".parse().unwrap();
    let other: NodeId = "nod_01JD0000000000000000000002".parse().unwrap();
    let mut node: Node = serde_json::from_value(serde_json::json!({ "id": id, "name": "Studio", "public_key": "", "rev": 1, "created_rev": 1 })).unwrap();
    let said = [None, Some(AllFolders), Some(FineGrained)];
    for workspace in [AllFolders, FineGrained] {
        for machine in said {
            node.folder_access = machine;
            assert_eq!(effective_folder_access(workspace, &node, None), machine.unwrap_or(workspace), "outside a project: {workspace:?} {machine:?}");
            for project in said {
                let mut settings = ProjectSettings { folder_access: project, ..ProjectSettings::default() };
                settings.folder_access_machines.push(ProjectMachineFolderAccess { node: other.clone(), mode: FineGrained });
                let want = match (project, machine) {
                    (Some(AllFolders), Some(FineGrained)) | (Some(FineGrained), Some(AllFolders)) => FineGrained,
                    (Some(one), _) | (None, Some(one)) => one,
                    (None, None) => workspace,
                };
                assert_eq!(effective_folder_access(workspace, &node, Some(&settings)), want, "{workspace:?} {machine:?} {project:?}: another machine's word is none here");
                for own in [AllFolders, FineGrained] {
                    let mut settings = settings.clone();
                    settings.folder_access_machines.push(ProjectMachineFolderAccess { node: id.clone(), mode: own });
                    assert_eq!(effective_folder_access(workspace, &node, Some(&settings)), own, "{workspace:?} {machine:?} {project:?} {own:?}");
                    // Said twice, against itself: the narrower.
                    settings.folder_access_machines.push(ProjectMachineFolderAccess { node: id.clone(), mode: AllFolders });
                    assert_eq!(effective_folder_access(workspace, &node, Some(&settings)), own);
                }
            }
        }
    }
}

/// Unset, folder access is not written at all, so a row that says
/// nothing of it is the row a build before wrote; a row without it is
/// every folder. A thread says none of its paths were given it.
#[test]
fn folder_access_left_alone_leaves_every_row_as_it_was() {
    let settings = serde_json::to_value(ProjectSettings::default()).unwrap();
    assert!(settings.get("folder_access").is_none() && settings.get("folder_access_machines").is_none(), "{settings}");
    assert_eq!(serde_json::from_value::<ProjectSettings>(settings).unwrap().folder_access, None);
    assert_eq!(serde_json::to_value([FolderAccessMode::AllFolders, FolderAccessMode::FineGrained]).unwrap(), serde_json::json!(["all_folders", "fine_grained"]));
    assert!(FolderAccessMode::default().is_default() && !FolderAccessMode::FineGrained.is_default());
    let node: Node = serde_json::from_value(serde_json::json!({ "id": "nod_01JD0000000000000000000001", "name": "Studio", "public_key": "", "rev": 1, "created_rev": 1 })).unwrap();
    assert!(node.folder_access.is_none() && serde_json::to_value(&node).unwrap().get("folder_access").is_none());
}

/// A wiki's pictures are a kind of row still, but no collection a
/// client syncs holds them: they are read on demand.
#[test]
fn a_wiki_picture_is_a_row_no_collection_syncs() {
    assert_eq!(RowKind::parse("wiki_asset"), Some(RowKind::WikiAsset));
    assert!(RowKind::ALL.contains(&RowKind::WikiAsset));
    assert!(!SyncCollection::ALL.iter().any(|c| c.kinds().contains(&RowKind::WikiAsset)), "pictures are read on demand, never synced");
}

/// A direct sign-in the hub worked out no added harness for is not in
/// use; one a harness runs on, an API key, one leased, one of a
/// provider pill ships no harness of, and one whose harnesses were not
/// worked out (a gateway run alone) are.
#[test]
fn a_direct_sign_in_is_in_use_while_an_added_harness_runs_on_it() {
    let view = |kind: &str, provider: &str| -> AccountView {
        let row: Account = serde_json::from_value(serde_json::json!({ "name": "account:codex", "kind": kind, "provider": provider, "format": "responses", "address": "https://chatgpt.com/backend-api/codex", "credential": "account:codex", "state": "ok", "rev": 1, "created_rev": 1 })).unwrap();
        let mut view = row.view(0);
        view.only_harnesses = true;
        view
    };
    let unused = view("sign_in", "codex");
    assert!(!unused.sign_in_in_use(), "no added harness runs on it");
    let mut alias = view("sign_in", "OpenAI");
    assert!(!alias.sign_in_in_use(), "by an older name of its provider too");
    alias.harnesses = vec!["codex-security".into()];
    assert!(alias.sign_in_in_use());
    let mut used = unused.clone();
    used.harnesses = vec!["codex".into()];
    assert!(used.sign_in_in_use(), "a harness runs on it");
    let mut leased = unused.clone();
    leased.leased = true;
    assert!(leased.sign_in_in_use(), "leased: filtered apart, never renewed or read");
    let mut alone = unused.clone();
    alone.only_harnesses = false;
    assert!(alone.sign_in_in_use(), "a gateway run alone works out no harnesses");
    assert!(view("key", "codex").sign_in_in_use(), "an API key is kept as ever");
    assert!(view("sign_in", "acme").sign_in_in_use(), "a provider pill ships no harness of");
    for provider in ["claude", "google-antigravity", "muse", "opencode"] {
        assert!(!view("sign_in", provider).sign_in_in_use(), "{provider}");
    }
}

#[test]
fn a_repo_link_kept_before_profiles_reads_as_it_was_and_one_may_name_a_profile() {
    let old: RepoLink = serde_json::from_value(serde_json::json!({ "repo": "acme/site", "git_account": "gac_01ARZ3NDEKTSV4RRFFQ69G5FAV" })).unwrap();
    assert_eq!(old.git_account.as_ref().map(|g| g.as_str()), Some("gac_01ARZ3NDEKTSV4RRFFQ69G5FAV"));
    assert_eq!(old.profile, None);
    assert_eq!(serde_json::to_value(&old).unwrap(), serde_json::json!({ "repo": "acme/site", "git_account": "gac_01ARZ3NDEKTSV4RRFFQ69G5FAV" }));
    let new: RepoLink = serde_json::from_value(serde_json::json!({ "repo": "acme/site", "profile": "ipf_01ARZ3NDEKTSV4RRFFQ69G5FAV" })).unwrap();
    assert_eq!((new.git_account.is_none(), new.profile.as_ref().map(|p| p.as_str())), (true, Some("ipf_01ARZ3NDEKTSV4RRFFQ69G5FAV")));
    assert_eq!(serde_json::to_value(&new).unwrap(), serde_json::json!({ "repo": "acme/site", "profile": "ipf_01ARZ3NDEKTSV4RRFFQ69G5FAV" }));
    let both: RepoLink = serde_json::from_value(serde_json::json!({ "repo": "acme/site", "git_account": "gac_01ARZ3NDEKTSV4RRFFQ69G5FAV", "profile": "ipf_01ARZ3NDEKTSV4RRFFQ69G5FAV", "no_ai_attribution": true })).unwrap();
    assert!(both.git_account.is_some() && both.profile.is_some() && both.no_ai_attribution);
}

/// `no_ai_attribution` is off unless set, and a link without it reads
/// and writes as one from before it.
#[test]
fn a_repo_link_opts_into_no_ai_attribution() {
    let account: GitAccountId = "gac_01JD0000000000000000000001".parse().unwrap();
    let old: RepoLink = serde_json::from_value(serde_json::json!({ "repo": "acme/site", "git_account": account })).unwrap();
    assert!(!old.no_ai_attribution);
    assert_eq!(serde_json::to_value(&old).unwrap(), serde_json::json!({ "repo": "acme/site", "git_account": account }));
    let strict: RepoLink = serde_json::from_value(serde_json::json!({ "repo": "acme/site", "git_account": account, "no_ai_attribution": true })).unwrap();
    assert!(strict.no_ai_attribution);
    assert_eq!(serde_json::to_value(&strict).unwrap()["no_ai_attribution"], serde_json::json!(true));
    let schema = serde_json::to_value(schemars::schema_for!(RepoLink)).unwrap();
    assert!(schema["properties"]["no_ai_attribution"].is_object(), "offered to tools: {schema}");
}

/// A thread only reads when its role does or a thread it helps does, at
/// any depth up to the limit; a chain going on past it reads as
/// read-only, and one that ends (a missing thread, a handoff) does not.
#[test]
fn a_reader_is_found_up_the_helper_chain_and_a_chain_too_deep_fails_closed() {
    let mut ids = crate::IdGen::new();
    let chain: Vec<ThreadId> = (0..=HELPER_WALK_LIMIT + 1).map(|n| ids.id(n as i64 + 1)).collect();
    // chain[n] helps chain[n + 1]; only the last one's role reads.
    let look = |reader: usize, ends_at: Option<usize>| {
        let chain = chain.clone();
        move |id: &ThreadId| -> Result<Option<(bool, Option<ThreadId>)>, ()> {
            let n = chain.iter().position(|t| t == id).unwrap();
            if ends_at == Some(n) {
                return Ok(None);
            }
            Ok(Some((n == reader, chain.get(n + 1).cloned())))
        }
    };
    let last = chain.len() - 1;
    assert_eq!(reads_only_through_helpers(&chain[0], look(0, None)), Ok(true), "its own role reads");
    assert_eq!(reads_only_through_helpers(&chain[0], look(HELPER_WALK_LIMIT - 1, None)), Ok(true), "the farthest one looked at");
    assert_eq!(reads_only_through_helpers(&chain[0], look(usize::MAX, Some(3))), Ok(false), "a chain that ends, with no reader in it");
    assert_eq!(reads_only_through_helpers(&chain[last], look(usize::MAX, None)), Ok(false), "no parent, no reader");
    assert_eq!(reads_only_through_helpers(&chain[0], look(usize::MAX, None)), Ok(true), "a chain past the limit fails closed");
    assert_eq!(reads_only_through_helpers(&chain[0], look(last, None)), Ok(true), "a reader past the limit: read-only too");
    let parent = chain[1].clone();
    assert_eq!(helper_parent(Some(&ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper })), Some(parent.clone()));
    assert_eq!(helper_parent(Some(&ThreadParent { thread: parent.clone(), parent_as: ParentAs::Handoff })), None, "a handoff is no helper");
    assert_eq!(helper_parent(Some(&ThreadParent { thread: parent.clone(), parent_as: ParentAs::Fork })), None, "a fork is no helper");
    assert_eq!(helper_parent(None), None);
    // A fork is said as one on the wire, and read back as one.
    let fork = ThreadParent { thread: parent, parent_as: ParentAs::Fork };
    let said = serde_json::to_value(&fork).unwrap();
    assert_eq!(said["as"], "fork");
    assert_eq!(serde_json::from_value::<ThreadParent>(said).unwrap(), fork);
}

/// A thread's end is told to its helper parent (as its helper), to the
/// thread it was handed off from or the thread that started it (not as
/// a helper), and to nobody for a fork or a thread nothing started.
#[test]
fn a_threads_end_is_told_to_its_parent_or_starter_and_never_a_forks_source() {
    let id = |n: usize| -> ThreadId { format!("thr_01ARZ3NDEKTSV4RRFF{n:08}").parse().unwrap() };
    let thread = |origin: serde_json::Value, parent: Option<(&str, usize)>| -> Thread {
        let mut t: Thread = serde_json::from_value(serde_json::json!({ "id": id(9).to_string(), "state": "warm", "origin": origin, "rev": 0, "created_rev": 0 })).unwrap();
        t.parent = parent.map(|(as_, n)| serde_json::from_value(serde_json::json!({ "thread": id(n).to_string(), "as": as_ })).unwrap());
        t
    };
    let member = serde_json::json!({ "kind": "member", "member": "mem_01ARZ3NDEKTSV4RRFFQ69G5F01" });
    let started = serde_json::json!({ "kind": "thread", "thread": id(2).to_string() });
    let helper = thread(started.clone(), Some(("helper", 1)));
    assert_eq!(waited_parent_of(&helper), Some((&id(1), true)), "a helper: its parent, as its helper");
    let handoff = thread(member.clone(), Some(("handoff", 1)));
    assert_eq!(waited_parent_of(&handoff), Some((&id(1), false)), "a handoff: the thread it came from");
    let fork = thread(member.clone(), Some(("fork", 1)));
    assert_eq!(waited_parent_of(&fork), None, "a fork: nobody, its source never waits on it");
    let fork_started = thread(started.clone(), Some(("fork", 1)));
    assert_eq!(waited_parent_of(&fork_started), None, "a fork is never its starter's either");
    let delegated = thread(started, None);
    assert_eq!(waited_parent_of(&delegated), Some((&id(2), false)), "a delegated thread: the thread that started it");
    assert_eq!(waited_parent_of(&thread(member, None)), None, "nothing started it");
}

/// The credentialed addresses a row kept before they were refused may
/// hold, each with its secret, and what it is written as.
const KEPT_CREDENTIALED: [(&str, &str, &str); 5] = [
    ("https://user:tok3n-a@github.com/org/repo.git", "tok3n-a", "https://***@github.com/org/repo.git"),
    ("https:///user:tok3n-b@host.example/repo.git", "tok3n-b", "https:///***@host.example/repo.git"),
    ("https::https://user:tok3n-c@host.example/r.git", "tok3n-c", "https::https://***@host.example/r.git"),
    ("ssh://git:tok3n-d@host.example/r.git", "tok3n-d", "ssh://***@host.example/r.git"),
    ("user:tok3n-e@github.com:org/repo.git", "tok3n-e", "***@github.com:org/repo.git"),
];

/// Clean addresses a row may hold: written exactly as kept.
const KEPT_CLEAN: [&str; 7] = [
    "https://github.com/org/repo.git",
    "/local/path",
    "~/skills/clean-copy",
    "file:///srv/user@host/repo.git",
    "myhost:/user@dir/repo.git",
    "git@github.com:org/repo.git",
    "",
];

/// A skill kept with a user name, token or password in its address (a
/// row from before they were refused) is read as kept, so the hub can
/// find it, but never written or shown with it: not in JSON (the
/// record's copy, the feed, every read), not in `Debug`. A clean one is
/// written byte for byte as before.
#[test]
fn a_kept_skill_address_is_never_written_or_shown_with_its_secret() {
    for (kept, secret, said) in KEPT_CREDENTIALED {
        let row = serde_json::json!({"name": "kit", "from": kept, "on": true}).to_string();
        let mut skill: NodeSkill = serde_json::from_str(&row).unwrap();
        assert_eq!(skill.from, kept, "read as kept");
        let written = serde_json::to_string(&skill).unwrap();
        let shown = format!("{skill:?} {skill:#?}");
        let node_json = serde_json::to_string(&vec![skill.clone()]).unwrap();
        for text in [&written, &shown, &node_json] {
            assert!(!text.contains(secret), "{kept}: {text}");
        }
        assert_eq!(serde_json::to_value(&skill).unwrap()["from"], said, "{kept}");
        // Another address than the one a node cloned from: it takes that
        // clone (the secret in its `.git/config`) away.
        assert_ne!(said, kept, "{kept}");
        // Read back, it is what it was written as, and stays so.
        let back: NodeSkill = serde_json::from_str(&written).unwrap();
        assert_eq!(back.from, said);
        assert_eq!(serde_json::to_string(&back).unwrap(), written, "{kept}: once is enough");
        assert!(skill.redact_from(), "{kept}");
        assert_eq!(skill.from, said);
        assert!(!skill.redact_from(), "{kept}: cut once");
    }
    for kept in KEPT_CLEAN {
        let mut skill = NodeSkill { name: "kit".into(), from: kept.into(), on: true, projects: Vec::new() };
        assert_eq!(serde_json::to_value(&skill).unwrap(), serde_json::json!({"name": "kit", "from": kept, "on": true}), "{kept}");
        assert!(format!("{skill:?}").contains(&format!("{kept:?}")), "{kept}");
        assert!(!skill.redact_from(), "{kept}");
        assert_eq!(skill.from, kept);
    }
}

/// An MCP server kept with a user name, token or password in its
/// address (a row from before they were refused) is read as kept, so
/// the hub can find it, but never written or shown with it: not in JSON
/// (the record's copy, the feed, the settings a node is sent), not in
/// `Debug`. A clean address and a command line, whatever its words, are
/// written byte for byte as before.
#[test]
fn a_kept_mcp_address_is_never_written_or_shown_with_its_secret() {
    for (kept, secret, said) in [
        ("https://user:mcp-tok-a@mcp.example/mcp", "mcp-tok-a", "https://***@mcp.example/mcp"),
        ("HTTP://mcp-tok-b@127.0.0.1:8080/mcp", "mcp-tok-b", "HTTP://***@127.0.0.1:8080/mcp"),
        ("https:///user:mcp-tok-c@mcp.example/mcp?key=1", "mcp-tok-c", "https:///***@mcp.example/mcp?key=1"),
    ] {
        let row = serde_json::json!({"name": "docs", "target": kept, "on": true, "projects": ["prj_01M97EWDP5QCEZDEZM20FGYDE0"]}).to_string();
        let mut server: McpServer = serde_json::from_str(&row).unwrap();
        assert_eq!(server.target, kept, "read as kept");
        let written = serde_json::to_string(&server).unwrap();
        let shown = format!("{server:?} {server:#?}");
        for text in [&written, &shown, &serde_json::to_string(&vec![server.clone()]).unwrap()] {
            assert!(!text.contains(secret), "{kept}: {text}");
        }
        assert_eq!(serde_json::to_value(&server).unwrap()["target"], said, "{kept}");
        let back: McpServer = serde_json::from_str(&written).unwrap();
        assert_eq!(back.target, said);
        assert_eq!(serde_json::to_string(&back).unwrap(), written, "{kept}: once is enough");
        assert!(server.redact_target(), "{kept}");
        assert_eq!(server.target, said);
        assert!(!server.redact_target(), "{kept}: cut once");
    }
    for kept in ["https://mcp.example/mcp?key=abc", "gh-mcp --stdio", "npx -y @modelcontextprotocol/server-postgres postgresql://user:pass@localhost/db", ""] {
        let mut server = McpServer { name: "docs".into(), target: kept.into(), on: true, projects: Vec::new() };
        assert_eq!(serde_json::to_value(&server).unwrap(), serde_json::json!({"name": "docs", "target": kept, "on": true}), "{kept}");
        assert!(format!("{server:?}").contains(&format!("{kept:?}")), "{kept}");
        assert!(!server.redact_target(), "{kept}");
        assert_eq!(server.target, kept);
    }
}

/// A skill or MCP server kept before projects could be named reads as
/// every thread's, and one of every thread's is written as before: no
/// `projects` key at all.
#[test]
fn a_node_tool_kept_without_projects_is_every_threads() {
    let skill: NodeSkill = serde_json::from_str(r#"{"name": "clean-copy", "from": "~/skills/clean-copy"}"#).unwrap();
    assert!(skill.on && skill.projects.is_empty() && skill.global());
    assert!(!skill.scoped_to(None));
    let server: McpServer = serde_json::from_str(r#"{"name": "github", "target": "gh-mcp", "on": true}"#).unwrap();
    assert!(server.projects.is_empty() && server.global());
    assert_eq!(serde_json::to_value(&skill).unwrap(), serde_json::json!({"name": "clean-copy", "from": "~/skills/clean-copy", "on": true}));
    assert_eq!(serde_json::to_value(&server).unwrap(), serde_json::json!({"name": "github", "target": "gh-mcp", "on": true}));

    let (a, b) = (ProjectId::from_ulid(ulid::Ulid::from_parts(1, 1)), ProjectId::from_ulid(ulid::Ulid::from_parts(2, 2)));
    let scoped: McpServer = serde_json::from_value(serde_json::json!({"name": "tracker", "target": "tracker-mcp", "projects": [a.as_str()]})).unwrap();
    assert_eq!(scoped.projects, vec![a.clone()]);
    assert!(!scoped.global());
    assert!(scoped.scoped_to(Some(&a)) && !scoped.scoped_to(Some(&b)) && !scoped.scoped_to(None));
    let back: McpServer = serde_json::from_value(serde_json::to_value(&scoped).unwrap()).unwrap();
    assert_eq!(back, scoped);
}

#[test]
fn the_same_thing_from_two_tools_has_one_key() {
    assert_eq!(normalize_key("  Release 4.2  "), "release 4.2");
    assert_eq!(
        normalize_key("HTTPS://Example.org/Contract/17/"),
        "example.org/contract/17"
    );
    assert_eq!(
        normalize_key("example.org/contract/17"),
        "example.org/contract/17"
    );
    assert_eq!(
        normalize_key("Supplier   Agreement\tDraft"),
        "supplier agreement draft"
    );
}

#[test]
fn a_full_place_queues_its_work_or_sends_it_on() {
    let word = |when: WhenFull| serde_json::to_value(when).unwrap();
    assert_eq!(
        word(WhenFull::Queue),
        serde_json::json!({ "then": "queue" })
    );
    assert_eq!(word(WhenFull::Next), serde_json::json!({ "then": "next" }));
    assert_eq!(
        word(WhenFull::QueueThenNext { minutes: 5 }),
        serde_json::json!({ "then": "queue_then_next", "minutes": 5 })
    );
}

#[test]
fn every_kind_of_row_has_a_name_that_reads_back() {
    for kind in RowKind::ALL {
        assert_eq!(RowKind::parse(kind.as_str()), Some(*kind));
    }
    assert_eq!(RowKind::ALL.len(), 82);
}

#[test]
fn every_synced_kind_is_in_one_collection() {
    let mut seen = std::collections::HashSet::new();
    for collection in SyncCollection::ALL {
        for kind in collection.kinds() {
            assert!(seen.insert(*kind), "{kind:?} is in two collections");
        }
    }
}

fn id<T: std::str::FromStr>(prefix: &str, n: u8) -> T
where
    T::Err: std::fmt::Debug,
{
    format!("{prefix}01ARZ3NDEKTSV4RRFFQ69G5F{n:02}").parse().unwrap()
}

#[test]
fn everywhere_reaches_every_project_and_thread_but_a_sealed_compartment() {
    let p: ProjectId = id("prj_", 1);
    let c: CompartmentId = id("cmp_", 1);
    let t: ThreadId = id("thr_", 1);
    let all = Reach::everywhere();
    assert_eq!(serde_json::to_value(&all).unwrap(), serde_json::json!({ "projects": { "kind": "all" }, "threads": { "kind": "all_outside" } }));
    assert_eq!(serde_json::from_value::<Reach>(serde_json::json!({})).unwrap(), all, "left out, everywhere");
    let open = ReachCtx { project: Some(p.clone()), compartment: Some(c.clone()), sealed: false, root: Some(t.clone()), line: None };
    let sealed = ReachCtx { sealed: true, ..open.clone() };
    let outside = ReachCtx { root: Some(t.clone()), ..ReachCtx::default() };
    assert!(all.covers(&open) && all.covers(&outside));
    assert!(!all.covers(&sealed), "`All` never reaches into a sealed compartment");
    // Named, by the compartment or the project, it does.
    let by_compartment = Reach { projects: ProjectReach::Compartments { compartments: vec![c.clone()] }, ..Reach::nowhere() };
    let by_project = Reach { projects: ProjectReach::Only { projects: vec![p.clone()] }, ..Reach::nowhere() };
    assert!(by_compartment.covers(&sealed) && by_project.covers(&sealed));
    assert!(!by_compartment.covers(&outside) && !by_project.covers(&outside));
    // A thread or a line named never reaches into a sealed compartment.
    let by_thread = Reach { threads: ThreadReach::Only { threads: vec![t.clone()] }, ..Reach::nowhere() };
    assert!(by_thread.covers(&open) && by_thread.covers(&outside) && !by_thread.covers(&sealed));
    let by_line = Reach { lines: vec!["iMessage".into()], ..Reach::nowhere() };
    let on_line = ReachCtx { line: Some("iMessage".into()), ..sealed.clone() };
    assert!(!by_line.covers(&on_line));
    assert!(by_line.covers(&ReachCtx { line: Some("iMessage".into()), ..ReachCtx::default() }));
    // `except` always wins.
    let but = Reach { except: vec![p.clone()], ..by_project.clone() };
    assert!(!but.covers(&sealed) && !but.covers(&open));
    assert!(!Reach::nowhere().covers(&open) && !Reach::nowhere().covers(&outside));
}

#[test]
fn a_thread_is_reached_only_when_it_and_its_root_are() {
    let p: ProjectId = id("prj_", 1);
    let c: CompartmentId = id("cmp_", 1);
    let root: ThreadId = id("thr_", 1);
    let reaching = Reaching {
        own: ReachCtx { root: Some(root.clone()), ..ReachCtx::default() },
        root: ReachCtx { project: Some(p.clone()), compartment: Some(c.clone()), sealed: true, root: Some(root.clone()), line: None },
        between: Vec::new(),
    };
    assert!(!reaching.covers(&Reach::everywhere()), "its root is sealed off");
    let named = Reach { projects: ProjectReach::Compartments { compartments: vec![c.clone()] }, threads: ThreadReach::AllOutside, ..Reach::nowhere() };
    assert!(reaching.covers(&named) && reaching.named_by(&named));
    assert_eq!(reaching.compartment(), Some(&c));
    assert_eq!(reaching.blocker().compartment, Some(c));
    // Wait keys name the compartment, else the project, else outside.
    let wait = Capacity::Reach { needs: ReachNeeds::Place, project: Some(p.clone()), compartment: None };
    assert_eq!(wait.key(), format!("reach:place:project:{p}"));
}

#[test]
fn usage_is_kept_under_a_sealed_compartment_wherever_it_sits_in_the_chain() {
    let (open_p, sealed_p, own_p): (ProjectId, ProjectId, ProjectId) = (id("prj_", 1), id("prj_", 2), id("prj_", 3));
    let (open_c, sealed_c, own_c): (CompartmentId, CompartmentId, CompartmentId) = (id("cmp_", 1), id("cmp_", 2), id("cmp_", 3));
    let root: ThreadId = id("thr_", 1);
    let side = |project: &ProjectId, compartment: &CompartmentId, sealed: bool| ReachCtx {
        project: Some(project.clone()),
        compartment: Some(compartment.clone()),
        sealed,
        root: Some(root.clone()),
        line: None,
    };
    // An open root above a sealed parent: the sealed one, not the root's.
    let middle = Reaching {
        own: side(&own_p, &own_c, false),
        root: side(&open_p, &open_c, false),
        between: vec![side(&sealed_p, &sealed_c, true)],
    };
    assert_eq!(middle.compartment(), Some(&sealed_c));
    assert_eq!(middle.blocker().compartment.as_ref(), Some(&sealed_c));
    // The thread itself sealed under an open root: its own.
    let own = Reaching { own: side(&sealed_p, &sealed_c, true), root: side(&open_p, &open_c, false), between: Vec::new() };
    assert_eq!(own.compartment(), Some(&sealed_c));
    // A sealed root keeps it, whatever is sealed below.
    let both = Reaching { root: side(&open_p, &open_c, true), ..middle.clone() };
    assert_eq!(both.compartment(), Some(&open_c));
    // Nothing sealed: the root's, else the thread's own.
    let none = Reaching { between: vec![side(&sealed_p, &sealed_c, false)], ..middle.clone() };
    assert_eq!(none.compartment(), Some(&open_c));
    let outside = Reaching { root: ReachCtx { root: Some(root.clone()), ..ReachCtx::default() }, between: Vec::new(), ..middle };
    assert_eq!(outside.compartment(), Some(&own_c));
}

/// The rows of the reach parity file, as a reach looks them up.
struct ParityRows {
    threads: std::collections::HashMap<ThreadId, Thread>,
    projects: std::collections::HashMap<ProjectId, Project>,
    compartments: std::collections::HashMap<CompartmentId, Compartment>,
}

impl ReachLookup for ParityRows {
    type Error = std::convert::Infallible;
    fn thread(&self, id: &ThreadId) -> Result<Option<Thread>, Self::Error> {
        Ok(self.threads.get(id).cloned())
    }
    fn project(&self, id: &ProjectId) -> Result<Option<Project>, Self::Error> {
        Ok(self.projects.get(id).cloned())
    }
    fn compartment(&self, id: &CompartmentId) -> Result<Option<Compartment>, Self::Error> {
        Ok(self.compartments.get(id).cloned())
    }
}

/// A row from the file, with what the file leaves out filled in.
fn parity_row<T: serde::de::DeserializeOwned>(row: &serde_json::Value, mut full: serde_json::Value) -> T {
    for (k, v) in row.as_object().unwrap() {
        full[k] = v.clone();
    }
    serde_json::from_value(full).unwrap()
}

#[test]
fn every_parent_between_a_thread_and_its_root_is_a_side_the_reach_covers() {
    // The same file `client/sync/test/reach.test.ts` reads: the device
    // and the record read a chain the same way.
    let file: serde_json::Value = serde_json::from_str(include_str!("../../fixtures/reach-parity.json")).unwrap();
    let rows = ParityRows {
        threads: file["threads"].as_array().unwrap().iter().map(|r| {
            let t: Thread = parity_row(r, serde_json::json!({ "state": "warm", "origin": { "kind": "hub", "why": "parity" }, "rev": 0, "created_rev": 0 }));
            (t.id.clone(), t)
        }).collect(),
        projects: file["projects"].as_array().unwrap().iter().map(|r| {
            let p: Project = parity_row(r, serde_json::json!({ "rank": "000000", "state": "active", "rev": 0, "created_rev": 0 }));
            (p.id.clone(), p)
        }).collect(),
        compartments: file["compartments"].as_array().unwrap().iter().map(|r| {
            let c: Compartment = parity_row(r, serde_json::json!({ "rev": 0, "created_rev": 0 }));
            (c.id.clone(), c)
        }).collect(),
    };
    let cases = file["cases"].as_array().unwrap();
    assert!(cases.len() >= 8);
    for case in cases {
        let why = case["why"].as_str().unwrap();
        let id: ThreadId = case["thread"].as_str().unwrap().parse().unwrap();
        let reach: Reach = serde_json::from_value(case["reach"].clone()).unwrap();
        let reaching = reaching_of(&rows.threads[&id], &rows).unwrap();
        assert_eq!(reaching.covers(&reach), case["covers"].as_bool().unwrap(), "{why}");
        assert_eq!(reaching.own.project.as_ref().map(ToString::to_string).as_deref(), case["own"].as_str(), "{why}: own");
        let blocker = reaching.sealed().then(|| reaching.blocker().compartment.as_ref().map(ToString::to_string)).flatten();
        assert_eq!(blocker.as_deref(), case["blocker"].as_str(), "{why}: blocker");
    }
}

/// A chain longer than `ROOT_DEPTH`: the root is never found, so it is
/// read as missing (sealed in no compartment) and nothing reaches the
/// thread. A chain that ends within `ROOT_DEPTH` keeps its real root.
#[test]
fn a_chain_past_root_depth_or_with_a_missing_parent_fails_closed() {
    let thread_at = |n: usize, project: Option<&ProjectId>, parent: Option<usize>| -> Thread {
        let mut t: Thread = serde_json::from_value(serde_json::json!({
            "id": format!("thr_01ARZ3NDEKTSV4RRFF{n:08}"), "state": "warm", "origin": { "kind": "hub", "why": "depth" }, "rev": 0, "created_rev": 0,
        }))
        .unwrap();
        t.project = project.cloned();
        t.parent = parent.map(|p| serde_json::from_value(serde_json::json!({ "thread": format!("thr_01ARZ3NDEKTSV4RRFF{p:08}"), "as": "helper" })).unwrap());
        t
    };
    let open: ProjectId = "prj_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
    let chain = |len: usize| -> ParityRows {
        // Thread 0 is the root, in an open project; thread n's parent is n - 1.
        let threads = (0..len)
            .map(|n| thread_at(n, (n == 0).then_some(&open), n.checked_sub(1)))
            .map(|t| (t.id.clone(), t))
            .collect();
        ParityRows { threads, projects: Default::default(), compartments: Default::default() }
    };
    let leaf_of = |rows: &ParityRows, len: usize| rows.threads[&thread_at(len - 1, None, None).id].clone();
    // ROOT_DEPTH parents above the thread: the root is found.
    let fits = chain(ROOT_DEPTH + 1);
    let reaching = reaching_of(&leaf_of(&fits, ROOT_DEPTH + 1), &fits).unwrap();
    assert!(!reaching.sealed(), "{reaching:?}");
    assert_eq!(reaching.root.root, Some(thread_at(0, None, None).id));
    assert!(reaching.covers(&Reach::everywhere()));
    // One more: the walk stops with a parent still to find.
    let deep = chain(ROOT_DEPTH + 2);
    let reaching = reaching_of(&leaf_of(&deep, ROOT_DEPTH + 2), &deep).unwrap();
    assert!(reaching.sealed() && reaching.root.sealed && reaching.root.project.is_none() && reaching.root.compartment.is_none(), "{reaching:?}");
    assert_eq!(reaching.root.root, Some(thread_at(0, None, None).id), "the parent it could not reach is the root");
    assert!(!reaching.covers(&Reach::everywhere()));
    // A parent named but gone: the same.
    let mut gone = chain(3);
    gone.threads.remove(&thread_at(1, None, None).id);
    let reaching = reaching_of(&leaf_of(&gone, 3), &gone).unwrap();
    assert!(reaching.sealed() && reaching.own.project.is_none());
    assert_eq!(reaching.own.root, Some(thread_at(1, None, None).id));
    for reach in [
        Reach::everywhere(),
        Reach { threads: ThreadReach::Only { threads: vec![thread_at(1, None, None).id, thread_at(2, None, None).id] }, ..Reach::everywhere() },
        Reach { lines: vec!["iMessage".into()], ..Reach::everywhere() },
    ] {
        assert!(!reaching.covers(&reach), "{reach:?}");
        assert!(!reaching.named_by(&reach));
    }
    // A cycle is no missing parent: it ends where it came round.
    let mut cycle = chain(2);
    let root_id = thread_at(0, None, None).id;
    cycle.threads.get_mut(&root_id).unwrap().parent = Some(serde_json::from_value(serde_json::json!({ "thread": thread_at(1, None, None).id.to_string(), "as": "helper" })).unwrap());
    let reaching = reaching_of(&leaf_of(&cycle, 2), &cycle).unwrap();
    assert!(!reaching.sealed() && reaching.covers(&Reach::everywhere()), "{reaching:?}");
}

/// `lineage_depth` counts the parents `reaching_of` walks: exactly
/// `ROOT_DEPTH` is counted, one more (or a loop) is `None`, and a
/// parent that is gone ends the count at the parents found.
#[test]
fn lineage_depth_counts_to_root_depth_and_no_further() {
    let id = |n: usize| -> ThreadId { format!("thr_01ARZ3NDEKTSV4RRFF{n:08}").parse().unwrap() };
    let thread_at = |n: usize, parent: Option<usize>| -> Thread {
        let mut t: Thread = serde_json::from_value(serde_json::json!({
            "id": id(n), "state": "warm", "origin": { "kind": "hub", "why": "depth" }, "rev": 0, "created_rev": 0,
        }))
        .unwrap();
        t.parent = parent.map(|p| serde_json::from_value(serde_json::json!({ "thread": id(p).to_string(), "as": "helper" })).unwrap());
        t
    };
    // Thread 0 is the root; thread n's parent is n - 1, so thread n has n parents.
    let chain = |len: usize| -> ParityRows {
        let threads = (0..len).map(|n| thread_at(n, n.checked_sub(1))).map(|t| (t.id.clone(), t)).collect();
        ParityRows { threads, projects: Default::default(), compartments: Default::default() }
    };
    let rows = chain(ROOT_DEPTH + 3);
    let depth = |n: usize, rows: &ParityRows| lineage_depth(&rows.threads[&id(n)], rows).unwrap();
    assert_eq!(depth(0, &rows), Some(0), "a root has no parents");
    assert_eq!(depth(1, &rows), Some(1));
    assert_eq!(depth(ROOT_DEPTH - 1, &rows), Some(ROOT_DEPTH - 1));
    assert_eq!(depth(ROOT_DEPTH, &rows), Some(ROOT_DEPTH), "exactly ROOT_DEPTH parents: its root is found");
    assert_eq!(depth(ROOT_DEPTH + 1, &rows), None, "one more: its root is never found");
    assert_eq!(depth(ROOT_DEPTH + 2, &rows), None);
    // Agrees with `reaching_of`: counted means the real root is found.
    for n in [ROOT_DEPTH, ROOT_DEPTH + 1] {
        let reaching = reaching_of(&rows.threads[&id(n)], &rows).unwrap();
        assert_eq!(depth(n, &rows).is_some(), !reaching.root.sealed, "{n} parents: {reaching:?}");
    }
    // A parent that is gone: the parents found are counted.
    let mut gone = chain(4);
    gone.threads.remove(&id(1));
    assert_eq!(depth(3, &gone), Some(1));
    // A loop, and a thread its own parent: never counted.
    let mut cycle = chain(3);
    cycle.threads.get_mut(&id(0)).unwrap().parent = Some(serde_json::from_value(serde_json::json!({ "thread": id(2).to_string(), "as": "helper" })).unwrap());
    assert_eq!(depth(2, &cycle), None);
    let mut own = chain(1);
    own.threads.get_mut(&id(0)).unwrap().parent = Some(serde_json::from_value(serde_json::json!({ "thread": id(0).to_string(), "as": "helper" })).unwrap());
    assert_eq!(depth(0, &own), None);
}

/// `root_of` walks as `lineage_depth` does: a root found within
/// `ROOT_DEPTH` parents is `Some`; a parent missing, one still named
/// past `ROOT_DEPTH`, a loop or a thread its own parent is `None`, so a
/// caller fails closed rather than taking the last thread found as the
/// root (#14206 R1).
#[test]
fn root_of_is_none_for_a_missing_parent_a_loop_or_past_root_depth() {
    let id = |n: usize| -> ThreadId { format!("thr_01ARZ3NDEKTSV4RRFF{n:08}").parse().unwrap() };
    let thread_at = |n: usize, parent: Option<usize>| -> Thread {
        let mut t: Thread = serde_json::from_value(serde_json::json!({
            "id": id(n), "state": "warm", "origin": { "kind": "hub", "why": "root" }, "rev": 0, "created_rev": 0,
        }))
        .unwrap();
        t.parent = parent.map(|p| serde_json::from_value(serde_json::json!({ "thread": id(p).to_string(), "as": "helper" })).unwrap());
        t
    };
    let chain = |len: usize| -> ParityRows {
        let threads = (0..len).map(|n| thread_at(n, n.checked_sub(1))).map(|t| (t.id.clone(), t)).collect();
        ParityRows { threads, projects: Default::default(), compartments: Default::default() }
    };
    let root = |n: usize, rows: &ParityRows| root_of(&rows.threads[&id(n)], rows).unwrap().map(|t| t.id);
    let rows = chain(ROOT_DEPTH + 3);
    assert_eq!(root(0, &rows), Some(id(0)), "a root is its own root");
    assert_eq!(root(1, &rows), Some(id(0)));
    assert_eq!(root(ROOT_DEPTH, &rows), Some(id(0)), "exactly ROOT_DEPTH parents: its root is found");
    assert_eq!(root(ROOT_DEPTH + 1, &rows), None, "one more: its root is never found");
    assert_eq!(root(ROOT_DEPTH + 2, &rows), None);
    // Agrees with `lineage_depth` and `reaching_of` at every depth.
    for n in [0, 1, ROOT_DEPTH - 1, ROOT_DEPTH, ROOT_DEPTH + 1, ROOT_DEPTH + 2] {
        let thread = &rows.threads[&id(n)];
        assert_eq!(root(n, &rows).is_some(), lineage_depth(thread, &rows).unwrap().is_some(), "{n}");
        assert_eq!(root(n, &rows).is_some(), !reaching_of(thread, &rows).unwrap().unknown_wall(), "{n}");
    }
    // A parent named but not there: never the last thread found.
    let mut gone = chain(4);
    gone.threads.remove(&id(1));
    assert_eq!(root(3, &gone), None);
    assert_eq!(root(2, &gone), None);
    assert_eq!(root(0, &gone), Some(id(0)));
    // A two-thread loop, and a thread its own parent.
    let mut cycle = chain(2);
    cycle.threads.get_mut(&id(0)).unwrap().parent = Some(serde_json::from_value(serde_json::json!({ "thread": id(1).to_string(), "as": "helper" })).unwrap());
    assert_eq!(root(1, &cycle), None);
    assert_eq!(root(0, &cycle), None);
    let mut own = chain(1);
    own.threads.get_mut(&id(0)).unwrap().parent = Some(serde_json::from_value(serde_json::json!({ "thread": id(0).to_string(), "as": "helper" })).unwrap());
    assert_eq!(root(0, &own), None);
}

/// `unknown_wall` holds only for a side sealed in no compartment: a
/// parent missing or past `ROOT_DEPTH`, never open, known-sealed or
/// straddling work; where it holds, `sealed_in` and `compartment()`
/// say nothing, which is why callers must not rely on them alone.
#[test]
fn unknown_wall_is_a_side_sealed_in_no_compartment() {
    let open_prj: ProjectId = "prj_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
    let sealed_prj: ProjectId = "prj_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap();
    let vault: CompartmentId = "cmp_01ARZ3NDEKTSV4RRFFQ69G5F03".parse().unwrap();
    let other: CompartmentId = "cmp_01ARZ3NDEKTSV4RRFFQ69G5F04".parse().unwrap();
    let open = ReachCtx { project: Some(open_prj.clone()), ..ReachCtx::default() };
    let sealed = |c: &CompartmentId| ReachCtx { project: Some(sealed_prj.clone()), compartment: Some(c.clone()), sealed: true, ..ReachCtx::default() };
    let missing = ReachCtx { sealed: true, root: Some("thr_01ARZ3NDEKTSV4RRFF00000009".parse().unwrap()), ..ReachCtx::default() };
    // Open work, outside projects or in an open project.
    for reaching in [Reaching::work(ReachCtx::default()), Reaching::work(open.clone())] {
        assert!(!reaching.unknown_wall() && !crate::unknown_wall(&reaching), "{reaching:?}");
    }
    // Known-sealed, and straddling two sealed compartments.
    let inside = Reaching::work(sealed(&vault));
    assert!(!inside.unknown_wall());
    let straddle = Reaching { own: open.clone(), root: sealed(&vault), between: vec![sealed(&other)] };
    assert!(!straddle.unknown_wall());
    // A missing root under open work: sealed, yet in no compartment.
    let lost = Reaching { own: open.clone(), root: missing.clone(), between: Vec::new() };
    assert!(lost.unknown_wall() && crate::unknown_wall(&lost) && lost.sealed());
    assert!(crate::sealed_in(&lost).is_empty(), "sealed_in alone misses it");
    assert_eq!(lost.compartment(), None, "compartment() alone misses it");
    assert_eq!(crate::wall_of(&lost), crate::Wall::Straddle);
    // Alongside a known sealed side, it still holds.
    let both = Reaching { own: sealed(&vault), root: missing, between: Vec::new() };
    assert!(both.unknown_wall());
    assert_eq!(crate::sealed_in(&both).into_iter().collect::<Vec<_>>(), vec![vault.clone()]);
    assert_eq!(crate::wall_of(&both), crate::Wall::Straddle);
}

#[test]
fn a_weekday_is_read_from_a_utc_time() {
    assert_eq!(Weekday::of(0), Weekday::Thu);
    // 17 Nov 2026 is a Tuesday.
    assert_eq!(Weekday::of(1_794_873_600_000), Weekday::Tue);
}

/// An old `gemini: api_only` route keeps Antigravity in API mode with
/// no provider: never moved to its own account by the upgrade. (Its
/// turns are refused until the member switches it to Account.)
#[test]
fn a_legacy_gemini_api_only_route_keeps_antigravity_on_api_with_no_provider() {
    use crate::api::{AuthMode, HarnessAuth};
    let routing: Routing = serde_json::from_value(serde_json::json!({ "api": { "gemini": { "policy": "api_only" } } })).unwrap();
    assert_eq!(routing.harnesses.get("antigravity"), Some(&HarnessAuth { mode: AuthMode::Api, provider: None }));
    assert_eq!(routing.harnesses.len(), 1);
    // Written again and read back, it stays so.
    let again: Routing = serde_json::from_value(serde_json::to_value(&routing).unwrap()).unwrap();
    assert_eq!(again, routing);
}

/// A preview is one clean line a note can quote: no control or hidden
/// direction character, no bracket or double quote to end the note it
/// sits in, at most 120 characters cut with `…`, none when empty.
#[test]
fn a_preview_is_one_short_line_that_cannot_break_its_note() {
    assert_eq!(preview_of("  Want the\n\n2pm\tslot?  ").as_deref(), Some("Want the 2pm slot?"));
    assert_eq!(preview_of("ok] [id: evil] \"quoted\"").as_deref(), Some("ok) (id: evil) 'quoted'"));
    assert_eq!(preview_of("a\u{0}b\u{7}c\u{202E}d\u{200B}e\u{FEFF}").as_deref(), Some("abcde"));
    // Tag characters (text hidden in plain sight), the Arabic letter
    // mark and the Mongolian vowel separator go too.
    assert_eq!(preview_of("hi\u{E0049}\u{E0067}\u{E006E}\u{E007F} there\u{061C}\u{180E}").as_deref(), Some("hi there"));
    // So do deprecated format controls, annotation marks and fillers.
    assert_eq!(preview_of("a\u{206A}b\u{206F}c\u{FFF9}d\u{FFFB}e\u{3164}f\u{115F}g\u{1D173}").as_deref(), Some("abcdefg"));
    assert_eq!(preview_of("\u{3164}\u{FFA0}"), None);
    // The joiners stay: an emoji sequence and a Persian word whole.
    assert_eq!(preview_of("👩\u{200D}💻 می\u{200C}خواهم").as_deref(), Some("👩\u{200D}💻 می\u{200C}خواهم"));
    assert_eq!(preview_of(" \n\t\u{200B} "), None);
    assert_eq!(preview_of(""), None);
    let long = "word ".repeat(40);
    let cut = preview_of(&long).unwrap();
    assert!(cut.ends_with('…') && cut.chars().count() <= PREVIEW_CHARS, "{cut}");
    assert!(!cut.contains(" …"), "trimmed before the ellipsis: {cut}");
    let exact = "é".repeat(PREVIEW_CHARS);
    assert_eq!(preview_of(&exact).as_deref(), Some(exact.as_str()), "on a char boundary, never cut at the limit");
    let over = "é".repeat(PREVIEW_CHARS + 1);
    assert_eq!(preview_of(&over).map(|p| p.chars().count()), Some(PREVIEW_CHARS));
    // Cleaning what was cleaned changes nothing.
    let once = preview_of(&format!("{long} [x] \"y\"")).unwrap();
    assert_eq!(preview_of(&once), Some(once.clone()));
}

fn a_thread() -> Thread {
    serde_json::from_value(serde_json::json!({
        "id": "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1", "state": "warm", "origin": { "kind": "hub", "why": "replies" }, "rev": 1, "created_rev": 1,
    }))
    .expect("a thread")
}

/// Kept warm on its node: the owner's assistant thread as primary, a
/// message-assistant session and a channel's thread as pinned. A
/// project's thread, a member's or the hub's, is not.
#[test]
fn the_owners_assistant_is_primary_and_assistant_and_channel_threads_pinned() {
    use crate::wire::KeepWarm;
    let project = a_thread();
    assert_eq!(project.keep_warm(false), KeepWarm::Off, "a regular project thread is not pinned");
    assert_eq!(project.keep_warm(true), KeepWarm::Primary, "the owner's assistant thread, untagged, is primary");

    let member: Thread = serde_json::from_value(serde_json::json!({
        "id": "thr_01ARZ3NDEKTSV4RRFFQ69G5FA2", "state": "warm",
        "origin": { "kind": "member", "member": "mem_01ARZ3NDEKTSV4RRFFQ69G5FA1" }, "rev": 1, "created_rev": 1,
    }))
    .expect("a member's thread");
    assert_eq!(member.keep_warm(false), KeepWarm::Off);

    let channel: Thread = serde_json::from_value(serde_json::json!({
        "id": "thr_01ARZ3NDEKTSV4RRFFQ69G5FA3", "state": "warm",
        "origin": { "kind": "channel", "channel": "imessage", "contact": "ctc_01ARZ3NDEKTSV4RRFFQ69G5FA1" }, "rev": 1, "created_rev": 1,
    }))
    .expect("a channel's thread");
    assert_eq!(channel.keep_warm(false), KeepWarm::Pinned, "a thread a channel opened is pinned");
    assert_eq!(channel.keep_warm(true), KeepWarm::Primary, "the owner's assistant on a channel is primary");

    let mut session = a_thread();
    session.assistant = Some(crate::assistant::AssistantSession {
        session_context: crate::assistant::SessionContext::MessageAssistant,
        contact_id: "ctc_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap(),
        contact_name: "Maya".into(),
        contact_tier: crate::Tier::Trusted,
        line: "imessage".into(),
        agent: false,
        stored: true,
        reads: true,
    });
    assert_eq!(session.keep_warm(false), KeepWarm::Pinned, "a message-assistant session is pinned");
}

/// Ranked for the node's idle cap as the app lists threads: the
/// member's Discussions (handoffs and promoted agent discussions too)
/// and conversations normal; helpers, check-ins, dispatched workers,
/// unlisted routine runs, agent discussions not yet taken up and
/// archived threads low.
#[test]
fn background_threads_rank_low_and_discussions_normal() {
    use crate::wire::IdlePriority::{Low, Normal};
    let with_origin = |origin: serde_json::Value| -> Thread {
        serde_json::from_value(serde_json::json!({
            "id": "thr_01ARZ3NDEKTSV4RRFFQ69G5FA4", "state": "warm", "origin": origin, "rev": 1, "created_rev": 1,
        }))
        .expect("a thread")
    };
    let under = |mut row: Thread, parent_as: ParentAs| {
        row.parent = Some(ThreadParent { thread: "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap(), parent_as });
        row
    };
    let pinned = |mut row: Thread| {
        row.pinned = true;
        row
    };
    let member_id: MemberId = "mem_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap();
    let replied = |mut row: Thread| {
        row.turn_by = Some(Actor::Member { member: member_id.clone() });
        row
    };

    // The member's own Discussion, and their handoff.
    let discussion = with_origin(serde_json::json!({ "kind": "member", "member": "mem_01ARZ3NDEKTSV4RRFFQ69G5FA1" }));
    assert!(discussion.members_discussion());
    assert_eq!(discussion.idle_priority(), Normal, "a member's Discussion");
    assert_eq!(under(discussion.clone(), ParentAs::Handoff).idle_priority(), Normal, "a member's handoff");

    // A thread an agent opened: the member's once pinned or replied in.
    let agent = with_origin(serde_json::json!({ "kind": "thread", "thread": "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1" }));
    assert!(!agent.members_discussion());
    assert_eq!(agent.idle_priority(), Low, "an agent discussion not taken up");
    assert_eq!(pinned(agent.clone()).idle_priority(), Normal, "a pinned agent discussion");
    assert_eq!(replied(agent.clone()).idle_priority(), Normal, "an agent discussion the member replied in");
    assert_eq!(under(agent.clone(), ParentAs::Handoff).idle_priority(), Low, "an agent handoff not taken up");
    assert_eq!(pinned(under(agent.clone(), ParentAs::Handoff)).idle_priority(), Normal, "a pinned agent handoff");

    // A helper is low, whoever opened it and however it is held.
    for helper in [
        under(discussion.clone(), ParentAs::Helper),
        pinned(under(discussion.clone(), ParentAs::Helper)),
        pinned(under(agent.clone(), ParentAs::Helper)),
        replied(under(agent.clone(), ParentAs::Helper)),
    ] {
        assert_eq!(helper.idle_priority(), Low, "a helper: {:?}", helper.origin);
    }

    // A shown hub thread: an agent discussion until the member takes it up.
    let shown = a_thread();
    assert!(!shown.origin.is_hidden_hub() && !shown.pinned && shown.turn_by.is_none());
    assert_eq!(shown.idle_priority(), Low, "an unpromoted shown hub thread");
    assert_eq!(pinned(shown.clone()).idle_priority(), Normal, "a pinned hub discussion");
    assert_eq!(replied(shown.clone()).idle_priority(), Normal, "a hub discussion the member replied in");

    // A person wrote in it (G15): the member's at rest, whoever took its turns since.
    let mut joined = agent.clone();
    assert!(joined.note_joined(42));
    assert!(!joined.note_joined(99), "set once");
    assert_eq!(joined.joined_at, Some(42));
    // Each later message moves `last_member_at` on, never back, and
    // never `joined_at` (set once).
    let mut wrote = agent.clone();
    assert!(wrote.note_member_message(50));
    assert_eq!((wrote.joined_at, wrote.last_member_at), (Some(50), Some(50)));
    assert!(wrote.note_member_message(70));
    assert_eq!((wrote.joined_at, wrote.last_member_at), (Some(50), Some(70)));
    assert!(!wrote.note_member_message(60), "never back");
    assert!(!wrote.note_member_message(70), "unchanged");
    assert_eq!((wrote.joined_at, wrote.last_member_at), (Some(50), Some(70)));
    joined.turn_by = Some(Actor::Thread { thread: "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap() });
    assert!(joined.members_discussion(), "an agent discussion a member wrote in, its last turn an agent's");
    assert_eq!(joined.idle_priority(), Normal);

    // A check-in and a dispatched worker are low, even pinned.
    let check_in = with_origin(serde_json::json!({ "kind": "hub", "why": HIVE_CHECK_IN, "hidden": true }));
    assert_eq!(check_in.idle_priority(), Low, "a hub check-in");
    assert_eq!(pinned(check_in.clone()).idle_priority(), Low, "a pinned check-in");
    let dispatched = with_origin(serde_json::json!({
        "kind": "hub", "why": "work", "scope": { "kind": "item", "item": "itm_01ARZ3NDEKTSV4RRFFQ69G5FA1" },
    }));
    assert!(dispatched.origin.is_dispatched_worker(), "{:?}", dispatched.origin);
    assert_eq!(dispatched.idle_priority(), Low, "a worker the hub dispatched");
    assert_eq!(pinned(dispatched.clone()).idle_priority(), Low, "a pinned dispatched worker");
    assert_eq!(replied(dispatched.clone()).idle_priority(), Low, "a dispatched worker the member replied in");

    // Routines: the kept thread is a conversation, a one-off run is not.
    let routine = |listed: bool| {
        with_origin(serde_json::json!({ "kind": "routine", "routine": "rtn_01ARZ3NDEKTSV4RRFFQ69G5FA1", "listed": listed }))
    };
    assert_eq!(routine(true).idle_priority(), Normal, "a routine's kept thread");
    assert_eq!(routine(false).idle_priority(), Low, "a routine's one-off run");
    assert_eq!(pinned(routine(false)).idle_priority(), Low, "a routine's one-off run, pinned");

    // Channel, import and assistant conversations, unless helpers or archived.
    let channel = with_origin(
        serde_json::json!({ "kind": "channel", "channel": "imessage", "contact": "ctc_01ARZ3NDEKTSV4RRFFQ69G5FA1" }),
    );
    assert_eq!(channel.idle_priority(), Normal, "a channel's thread");
    let import = with_origin(serde_json::json!({ "kind": "import", "from": "t3" }));
    assert_eq!(import.idle_priority(), Normal, "an import");
    let mut session = agent.clone();
    session.assistant = Some(crate::assistant::AssistantSession {
        session_context: crate::assistant::SessionContext::MessageAssistant,
        contact_id: "ctc_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap(),
        contact_name: "Maya".into(),
        contact_tier: crate::Tier::Trusted,
        line: "imessage".into(),
        agent: false,
        stored: true,
        reads: true,
    });
    assert_eq!(session.idle_priority(), Normal, "an assistant session");
    for conversation in [&channel, &import, &session] {
        assert_eq!(under(conversation.clone(), ParentAs::Helper).idle_priority(), Low, "as a helper");
        let mut archived = conversation.clone();
        archived.state = ThreadState::Archived;
        assert_eq!(archived.idle_priority(), Low, "archived");
    }
    let mut archived = pinned(discussion.clone());
    archived.state = ThreadState::Archived;
    assert_eq!(archived.idle_priority(), Low, "an archived Discussion");
}

/// Heard and sent messages keep a preview each, newest 128 of each, and
/// are found by id in their own conversation alone: the same line, the
/// same kind of conversation, the same person or group.
#[test]
fn heard_and_sent_messages_keep_previews_in_their_conversation() {
    assert_eq!((HEARD_MOST, SENT_MOST), (128, 128));
    let mut row = a_thread();
    let ana = ChannelAddress { kind: "phone".into(), address: "+1 555 0199".into() };
    let ana_again = ChannelAddress { kind: "phone".into(), address: "+15550199".into() };
    let group = ChannelAddress { kind: "group_id".into(), address: "+15550199".into() };
    row.hear("iMessage", &ana, "in-1", preview_of("Lunch?"));
    row.note_sent("iMessage", &ana, "out-1", Some("Sure".into()), Some(7));
    row.note_sent("iMessage", &ana, "out-2", None, None);
    assert_eq!(row.message_preview("iMessage", &ana_again, "in-1"), Some("Lunch?"), "the same person by another spelling");
    assert_eq!(row.message_preview("iMessage", &ana, "out-1"), Some("Sure"));
    assert_eq!(row.message_preview("iMessage", &ana, "out-2"), None);
    assert_eq!(row.message_preview("Telegram", &ana, "in-1"), None);
    assert_eq!(row.message_preview("iMessage", &group, "in-1"), None);
    assert!(row.sent_in("iMessage", &ana_again, "out-2") && !row.sent_in("iMessage", &group, "out-2") && !row.sent_in("iMessage", &ana, "in-1"));
    assert_eq!(row.sent_message_in("iMessage", &ana_again, "out-1").map(|sent| (sent.preview.as_deref(), sent.at)), Some((Some("Sure"), Some(7))));
    assert_eq!(row.sent_message_in("iMessage", &group, "out-1"), None, "never another conversation's");
    // Heard again under the same id: the newest preview stands.
    row.hear("iMessage", &ana, "in-1", preview_of("Lunch at 1?"));
    assert_eq!((row.heard.len(), row.message_preview("iMessage", &ana, "in-1")), (1, Some("Lunch at 1?")));
    // The same id in another conversation on that line is its own
    // message: both are kept, each heard only where it came.
    row.hear("iMessage", &group, "in-1", preview_of("Who's in?"));
    assert_eq!(row.heard.len(), 2);
    assert!(row.heard_from("iMessage", &ana_again, "in-1") && row.heard_from("iMessage", &group, "in-1"));
    assert_eq!((row.message_preview("iMessage", &ana, "in-1"), row.message_preview("iMessage", &group, "in-1")), (Some("Lunch at 1?"), Some("Who's in?")));
    row.heard.retain(|heard| heard.to != group);
    for n in 0..200 {
        row.hear("iMessage", &ana, &format!("h-{n}"), None);
        row.note_sent("iMessage", &ana, &format!("s-{n}"), None, None);
    }
    assert_eq!((row.heard.len(), row.sent.len()), (HEARD_MOST, SENT_MOST));
    assert_eq!((row.heard[0].id.as_str(), row.sent[0].id.as_str()), ("h-72", "s-72"));
    // Rows from before previews read, and are written as they were.
    let heard: HeardMessage = serde_json::from_value(serde_json::json!({ "channel": "iMessage", "to": { "kind": "phone", "address": "+1" }, "id": "m-1" })).unwrap();
    let sent: SentMessage = serde_json::from_value(serde_json::json!({ "id": "m-2", "channel": "iMessage", "to": { "kind": "phone", "address": "+1" } })).unwrap();
    assert_eq!((heard.preview.as_ref(), sent.preview.as_ref(), sent.at), (None, None, None));
    assert!(serde_json::to_value(&heard).unwrap().get("preview").is_none() && serde_json::to_value(&sent).unwrap().get("preview").is_none());
    assert!(serde_json::to_value(&sent).unwrap().get("at").is_none());
}

fn line_part(n: usize) -> ChannelMessagePart {
    ChannelMessagePart { text: format!("m{n}"), id: Some(format!("p-{n}")), ..ChannelMessagePart::default() }
}

/// Parts join in order and never past [`VIA_PARTS_MOST`]: the newest
/// are kept, each as it was.
#[test]
fn joined_parts_keep_the_newest_within_their_bound() {
    let joined = joined_parts((0..3).map(line_part).collect(), (3..5).map(line_part).collect());
    assert_eq!(joined.iter().map(|p| p.id.clone().unwrap()).collect::<Vec<_>>(), ["p-0", "p-1", "p-2", "p-3", "p-4"]);
    let many = joined_parts((0..40).map(line_part).collect(), (40..70).map(line_part).collect());
    assert_eq!(many.len(), VIA_PARTS_MOST);
    assert_eq!((many[0].id.as_deref(), many.last().unwrap().id.as_deref()), (Some("p-6"), Some("p-69")));
    assert!(many.iter().all(|p| p.text == format!("m{}", &p.id.as_deref().unwrap()[2..])), "none changed");
}

/// A part keeps a preview of its words, never them whole, and is
/// cleaned whoever made it: blank ids none, and what it answers said
/// only beside an id it answers.
#[test]
fn a_part_keeps_a_bounded_clean_preview() {
    let long = "word ".repeat(10_000);
    let part = ChannelMessagePart::of(&long, Some(" p-1 "), Some(" "), Some("orphan"), crate::assistant::InboundEvent::Message, 3);
    assert!(part.text.chars().count() <= PREVIEW_CHARS && part.text.ends_with('…'), "{}", part.text);
    assert_eq!((part.id.as_deref(), part.reply_to.as_ref(), part.reply_to_text.as_ref()), (Some("p-1"), None, None));
    let outside = vec![ChannelMessagePart { text: "a [b]\n\"c\"".into(), id: Some("x".into()), reply_to: Some(" y ".into()), reply_to_text: Some("said ] [id: z".into()), ..ChannelMessagePart::default() }; 70];
    let cleaned = cleaned_parts(outside);
    assert_eq!(cleaned.len(), VIA_PARTS_MOST);
    assert_eq!((cleaned[0].text.as_str(), cleaned[0].reply_to.as_deref(), cleaned[0].reply_to_text.as_deref()), ("a (b) 'c'", Some("y"), Some("said ) (id: z")));
    let message = QueuedMessage { text: long.clone(), ..serde_json::from_value::<QueuedMessage>(serde_json::json!({ "id": "q", "text": "", "by": { "kind": "hub" }, "at": 1 })).unwrap() };
    assert!(message.channel_parts()[0].text.chars().count() <= PREVIEW_CHARS, "a single message's part too");
}

/// Whether `thread.send_attached` queued a message: an older one says
/// nothing and is written as it was; a known one is kept. Messages
/// joined are so only when each was: anything else fails closed.
#[test]
fn a_queued_message_keeps_whether_it_was_sent_attached_and_joined_ones_fail_closed() {
    let legacy = serde_json::json!({ "id": "q-1", "text": "hi", "by": { "kind": "hub" }, "at": 5 });
    let message: QueuedMessage = serde_json::from_value(legacy.clone()).unwrap();
    assert_eq!(message.attached, None);
    assert_eq!(serde_json::to_value(&message).unwrap(), legacy);
    for said in [Some(true), Some(false)] {
        let marked = QueuedMessage { attached: said, ..message.clone() };
        let json = serde_json::to_value(&marked).unwrap();
        assert_eq!(json["attached"].as_bool(), said);
        assert_eq!(serde_json::from_value::<QueuedMessage>(json).unwrap(), marked);
    }
    assert_eq!(joined_attached(Some(true), Some(true)), Some(true));
    for (a, b) in [(Some(true), Some(false)), (Some(false), Some(true)), (Some(true), None), (None, Some(true)), (None, None), (Some(false), Some(false))] {
        assert_eq!(joined_attached(a, b), Some(false), "{a:?} + {b:?}");
    }
}

/// A queued message says which routine held its sender only where one
/// did: one from before that was said reads, and is written as it was.
#[test]
fn a_queued_message_keeps_the_hold_its_sender_was_under_and_an_older_one_reads() {
    let legacy = serde_json::json!({ "id": "q-1", "text": "hi", "by": { "kind": "hub" }, "at": 5 });
    let message: QueuedMessage = serde_json::from_value(legacy.clone()).unwrap();
    assert_eq!(message.sender_hold, None);
    assert_eq!(serde_json::to_value(&message).unwrap(), legacy);
    let held = QueuedMessage { sender_hold: Some(RoutineId::parse("rtn_01M90DMF1XHGBMYFXVJ7MR53FC").unwrap()), ..message };
    let json = serde_json::to_value(&held).unwrap();
    assert_eq!(json["sender_hold"], "rtn_01M90DMF1XHGBMYFXVJ7MR53FC");
    assert_eq!(serde_json::from_value::<QueuedMessage>(json).unwrap(), held);
}

/// One message keeps what it answers on itself; several keep it on each
/// part and none on the message. A queued message from before replies
/// reads, and is written as it was.
#[test]
fn a_message_keeps_what_it_answers_on_itself_or_on_each_part() {
    let legacy = serde_json::json!({ "id": "q-1", "text": "hi", "by": { "kind": "hub" }, "at": 5, "via": "Chat", "via_id": "p-1" });
    let mut message: QueuedMessage = serde_json::from_value(legacy.clone()).unwrap();
    assert!(message.via_reply_to.is_none() && message.via_reply_to_text.is_none() && message.via_parts.is_empty());
    assert_eq!(serde_json::to_value(&message).unwrap(), legacy);
    assert_eq!(message.channel_parts(), vec![ChannelMessagePart { text: "hi".into(), id: Some("p-1".into()), at: 5, ..ChannelMessagePart::default() }]);
    let replying = ChannelMessagePart { reply_to: Some("bot-1".into()), reply_to_text: Some("2pm?".into()), ..line_part(2) };
    message.set_channel_parts(vec![replying.clone()]);
    assert_eq!((message.via_reply_to.as_deref(), message.via_reply_to_text.as_deref(), message.via_parts.len()), (Some("bot-1"), Some("2pm?"), 0));
    message.set_channel_parts(vec![line_part(1), replying.clone()]);
    assert_eq!((message.via_reply_to.as_ref(), message.via_parts.len()), (None, 2));
    assert_eq!(message.channel_parts()[1], replying);
    let json = serde_json::to_value(&message).unwrap();
    assert_eq!(json["via_parts"][1]["reply_to"], "bot-1");
    assert!(json["via_parts"][0].get("event").is_none(), "a message is the default, and is left out");
    assert_eq!(serde_json::from_value::<QueuedMessage>(json).unwrap(), message);
    message.forget_channel_parts();
    assert!(message.via_parts.is_empty() && message.via_reply_to.is_none());
}

/// A routine's `max_context_tokens` is left out of its JSON when unset,
/// so settings kept before it read and write as they did; set, it is
/// kept.
#[test]
fn a_routines_context_ceiling_reads_and_writes_back_compatibly() {
    let old = serde_json::json!({ "ends": { "kind": "never" } });
    let read: RoutineSettings = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(read, RoutineSettings::default());
    assert_eq!(read.max_context_tokens, None);
    let written = serde_json::to_value(&read).unwrap();
    assert!(written.get("max_context_tokens").is_none(), "{written}");
    let set = RoutineSettings { max_context_tokens: Some(64_000), ..RoutineSettings::default() };
    let written = serde_json::to_value(&set).unwrap();
    assert_eq!(written["max_context_tokens"], 64_000);
    assert_eq!(serde_json::from_value::<RoutineSettings>(written).unwrap(), set);
    const { assert!(ROUTINE_MAX_CONTEXT_MIN < ROUTINE_SAME_THREAD_MAX_CONTEXT_DEFAULT); }
}
