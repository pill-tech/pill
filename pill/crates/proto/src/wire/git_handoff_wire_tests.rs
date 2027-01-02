use super::*;

#[test]
fn ref_names_that_could_be_options_ranges_or_reflogs_are_refused() {
    for ok in ["main", "feat/sandbox-branch-handoff", "fix/a.b", "release-1.2", "refs/pill/handoffs/feat/x", "a_b/c-d"] {
        assert!(check_git_ref_name(ok).is_ok(), "{ok}");
    }
    for bad in [
        "", "-delete", "--upload-pack=evil", "a..b", "main@{1}", "@", "has space", "tab\there", "nul\0x", "new\nline", "HEAD", "refs/heads/HEAD", "/lead", "trail/", "a//b", "end.", ".hidden", "a/.b", "x.lock", "a/b.lock/c", "a~1", "a^", "a:b", "a?", "a*", "a[b", "a\\b",
    ] {
        assert!(check_git_ref_name(bad).is_err(), "{bad:?}");
    }
    assert!(check_git_ref_name(&"a".repeat(256)).is_err());
}

#[test]
fn a_handoff_lands_only_under_its_own_refs_a_branch_origins_tracking_refs_or_a_tag() {
    for good in ["refs/pill/handoffs/feat/x", "refs/heads/review/x", "refs/remotes/origin/main", "refs/remotes/origin/feat/x", "refs/tags/v1", "refs/tags/release/2.0"] {
        assert!(check_handoff_target_ref(good).is_ok(), "{good}");
    }
    for bad in [
        "refs/pill/handoffs/", "refs/heads/", "refs/tags/", "refs/remotes/origin/", "refs/remotes/upstream/main", "refs/remotes/main", "refs/notes/x", "refs/pull/1/head", "main", "HEAD", "refs/heads/HEAD", "refs/remotes/origin/HEAD", "refs/pill/handoffs/../heads/main",
        "-refs/heads/x", "refs/heads/a b", "refs/tags/a..b",
    ] {
        assert!(check_handoff_target_ref(bad).is_err(), "{bad}");
    }
    // Origin's tracking refs and tags are the new node's alone.
    assert!(needs_git_fetch_refs("refs/remotes/origin/x") && needs_git_fetch_refs("refs/tags/v1"));
    assert!(!needs_git_fetch_refs("refs/pill/handoffs/origin/x") && !needs_git_fetch_refs("refs/heads/x"));
    assert!(WIRE_FEATURES.contains(&GIT_FETCH_REFS_FEATURE) && known_features().contains(&GIT_FETCH_REFS_FEATURE));
}

#[test]
fn commit_ids_and_digests_are_exact_hex() {
    assert!(check_commit_sha(&"a".repeat(40)).is_ok());
    for bad in ["A".repeat(40), "a".repeat(39), "a".repeat(41), format!("-{}", "a".repeat(39)), "g".repeat(40)] {
        assert!(check_commit_sha(&bad).is_err(), "{bad}");
    }
    assert!(check_commit_prefix("abc1234").is_ok() && check_commit_prefix("ABC1234").is_ok());
    assert!(check_commit_prefix("abc123").is_err() && check_commit_prefix("abc123x").is_err() && check_commit_prefix(&"a".repeat(41)).is_err() && check_commit_prefix("-abc1234").is_err());
    assert!(check_sha256_hex(&"0".repeat(64)).is_ok());
    assert!(check_sha256_hex(&"0".repeat(63)).is_err() && check_sha256_hex(&"F".repeat(64)).is_err());
}

#[test]
fn remote_addresses_lose_their_user_and_key() {
    assert_eq!(git_url_without_credentials("https://x-access-token:ghp_secret@github.com/o/r.git"), "https://github.com/o/r.git");
    assert_eq!(git_url_without_credentials("https://user@host:8443/a/b"), "https://host:8443/a/b");
    assert_eq!(git_url_without_credentials("https://github.com/o/r.git"), "https://github.com/o/r.git");
    assert_eq!(git_url_without_credentials("git@github.com:o/r.git"), "git@github.com:o/r.git");
    assert_eq!(git_url_without_credentials("  git@github.com:o/r.git\n"), "git@github.com:o/r.git");
    assert_eq!(git_url_without_credentials("ssh://git@github.com/o/r.git"), "ssh://github.com/o/r.git");
    assert_eq!(git_url_without_credentials("/srv/a:b@c/r.git"), "/srv/a:b@c/r.git");
    assert_eq!(git_url_without_credentials("file:///srv/r.git"), "file:///srv/r.git");
    // An `@` in a path is read as a key's end: said short, never long.
    assert_eq!(git_url_without_credentials("https://github.com/o/r@v1"), "https://v1");
}

/// The node opens a local `origin`: an `@` in its path is no key's end.
#[test]
fn a_local_path_with_an_at_in_it_is_left_whole() {
    for path in [
        "file:///own/ws/job@2/repo",
        "FILE:///own/ws/job@2/repo",
        "file://localhost/own/ws/job@2/repo",
        r"C:\ws\job@2\repo",
        "C:/ws/job@2/repo",
        "/own/ws/job@2/repo",
        "../job@2/repo",
        // Verbatim, device, share and root-relative Windows paths.
        r"\\?\C:\ws\job@2\r",
        r"\\.\C:\ws\job@2\r",
        r"\\?\UNC\server\share\job@2\r",
        r"\\server\share\job@2\r",
        r"\\server\share\a%3Ab@2\r",
        r"\ws\job@2\r",
    ] {
        assert_eq!(git_url_without_credentials(path), path);
    }
    // Another host's `file://`, a drive's letter as a scheme, or a
    // one-letter user is no local path: its key still goes.
    for (url, said) in [
        ("file://user:KEY@host/srv/r.git", "file://host/srv/r.git"),
        ("file://localhost:KEY@host/srv/r.git", "file://host/srv/r.git"),
        ("ghp_KEY@file:///srv/r.git", "file:///srv/r.git"),
        ("u://x:KEY@host/o/r", "u://host/o/r"),
        ("u:/KEY@host:o/r", "host:o/r"),
        ("u:KEY@host:o/r", "host:o/r"),
        // A `\` in front makes no path of an address with a key in it.
        (r"\u:KEY@host:o/r", "host:o/r"),
        (r"\\u:KEY@host:o/r", "host:o/r"),
        (r"\\?\u:KEY@host:o/r", "host:o/r"),
        (r"\\?\u:\KEY@host:o/r", "host:o/r"),
        (r"\u%3AKEY@host:o/r", "host:o/r"),
        (r"\\?\https://u:KEY@host/o/r", r"\\?\https://host/o/r"),
    ] {
        assert_eq!(git_url_without_credentials(url), said, "{url}");
    }
}

/// A key that holds what ends an authority, or a quote, or comes before
/// the scheme, is taken out whole: no part of it is ever said.
#[test]
fn a_remote_key_with_a_slash_a_quote_or_a_scheme_in_it_goes_whole() {
    for (url, said) in [
        ("https://x-access-token:ghp_LE/AK@github.com/o/r.git", "https://github.com/o/r.git"),
        ("https://u:pa/ss/word@ghe.corp:8443/o/r", "https://ghe.corp:8443/o/r"),
        ("https://u:it's@github.com/o/r", "https://github.com/o/r"),
        ("https://u:k\"q@github.com/o/r", "https://github.com/o/r"),
        ("https://u:k`q@github.com/o/r", "https://github.com/o/r"),
        ("https://u:pa?ss@github.com/o/r", "https://github.com/o/r"),
        ("https://u:pa#ss@github.com/o/r", "https://github.com/o/r"),
        ("https://u:pa://ss@github.com/o/r", "https://github.com/o/r"),
        ("https://u:p@ss@github.com/o/r", "https://github.com/o/r"),
        ("ghp_LEAK@https://github.com/acme/site", "https://github.com/acme/site"),
        ("x:ghp_LEAK@https://u:k/ey@github.com/acme/site", "https://github.com/acme/site"),
        ("https::https://u:ghp_LEAK@github.com/o/r", "https::https://github.com/o/r"),
        ("user:ghp_LEAK@github.com:o/r.git", "github.com:o/r.git"),
        ("user%3Aghp_LEAK@github.com:o/r.git", "github.com:o/r.git"),
    ] {
        let got = git_url_without_credentials(url);
        assert_eq!(got, said, "{url}");
        for secret in ["ghp_", "LE", "AK", "pa", "ss", "it's", "k\"q", "k`q", "u:", "x-access-token", "user"] {
            assert!(!got.contains(secret), "{url} -> {got} says {secret:?}");
        }
    }
}

/// Native MCP pictures: the feature is said and known, and a
/// `ToolResult`'s `images` are left out when empty, read as empty when
/// absent (a hub from before), and round-trip when there are some.
#[test]
fn tool_result_images_are_optional_on_the_wire() {
    assert!(WIRE_FEATURES.contains(&TOOL_RESULT_IMAGES_FEATURE) && known_features().contains(&TOOL_RESULT_IMAGES_FEATURE));
    let thread = ThreadId::parse("thr_01JD0000000000000000000009").unwrap();
    let plain = ToolResult { id: "r".into(), call: "c".into(), thread: thread.clone(), content: "{}".into(), error: None, images: Vec::new() };
    let text = serde_json::to_value(HubFrame::ToolResult(plain.clone())).unwrap();
    assert!(text.get("images").is_none(), "{text}");
    assert_eq!(serde_json::from_value::<HubFrame>(text).unwrap(), HubFrame::ToolResult(plain));
    let before = serde_json::json!({ "frame": "tool_result", "id": "r", "call": "c", "thread": thread, "content": "x" });
    let HubFrame::ToolResult(old) = serde_json::from_value::<HubFrame>(before).unwrap() else { panic!("a tool result") };
    assert!(old.images.is_empty());
    let shown = ToolResult { images: vec![ToolResultImage { media_type: "image/webp".into(), data: "UklGRg==".into() }], ..old };
    let text = serde_json::to_value(HubFrame::ToolResult(shown.clone())).unwrap();
    assert_eq!(text["images"][0]["media_type"], "image/webp");
    assert_eq!(serde_json::from_value::<HubFrame>(text).unwrap(), HubFrame::ToolResult(shown));
}

#[test]
fn handoff_frames_round_trip_and_old_peers_pass_them_over() {
    let thread = ThreadId::parse("thr_01JD0000000000000000000009").unwrap();
    let orders = [
        HubFrame::GitBundleExport(GitBundleExport { id: "g1".into(), thread: thread.clone(), folder: None, branch: Some("feat/x".into()), commit: None, base: None, max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false }),
        HubFrame::GitBundleExport(GitBundleExport { id: "g1b".into(), thread: thread.clone(), folder: None, branch: Some("detached-aaaaaaaaaaaa".into()), commit: Some("a".repeat(40)), base: None, max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false }),
        HubFrame::GitCheckpointBranches(GitCheckpointBranches { id: "g6".into(), thread: thread.clone(), folder: Some("web".into()) }),
        HubFrame::GitBundleReadPiece(GitBundleReadPiece { id: "g2".into(), token: "t".into(), offset: 0, length: ATTACHMENT_PIECE_MOST, release: false }),
        HubFrame::GitBundleCheckBase(GitBundleCheckBase { id: "g3".into(), thread: thread.clone(), folder: None, base_commit: "a".repeat(40), prerequisites: vec![] }),
        HubFrame::GitBundleCheckBase(GitBundleCheckBase { id: "g3b".into(), thread: thread.clone(), folder: None, base_commit: "a".repeat(40), prerequisites: vec!["a".repeat(40), "e".repeat(40)] }),
        HubFrame::GitBundleStagePiece(GitBundleStagePiece { id: "g4".into(), thread: thread.clone(), kind: GitStageKind::BridgePack, token: None, offset: 0, base64: "YWJj".into() }),
        HubFrame::GitBundleApply(GitBundleApply {
            id: "g5".into(),
            thread,
            folder: None,
            branch: "feat/x".into(),
            bundle: GitPayload { base64: Some("YWJj".into()), token: None, sha256: "b".repeat(64) },
            bridge: Some(GitBridge { pack: GitPayload { base64: None, token: Some("t".into()), sha256: "c".repeat(64) }, extra_packs: vec![], new_shallow_roots: vec!["a".repeat(40)], drop_shallow_roots: vec![] }),
            target_ref: "refs/pill/handoffs/feat/x".into(),
            expected_commit: "d".repeat(40),
            checkout: false,
        }),
        HubFrame::GitBundleDiscard(GitBundleDiscard { tokens: vec!["t".into(), "u".into()], all: false }),
        HubFrame::GitBundleDiscard(GitBundleDiscard { tokens: vec![], all: true }),
    ];
    for order in orders {
        let text = serde_json::to_string(&order).unwrap();
        assert_eq!(serde_json::from_str::<HubFrame>(&text).unwrap(), order);
    }
    let answers = [
        NodeFrame::GitBundleExported(GitBundleExported { id: "g1".into(), token: Some("t".into()), ..Default::default() }),
        NodeFrame::GitBundlePiece(GitBundlePiece { id: "g2".into(), size: 3, base64: Some("YWJj".into()), ..Default::default() }),
        NodeFrame::GitBundleBaseChecked(GitBundleBaseChecked { id: "g3".into(), has_base: true, ..Default::default() }),
        NodeFrame::GitBundleBaseChecked(GitBundleBaseChecked { id: "g3b".into(), has_base: true, missing_prerequisites: vec!["e".repeat(40)], prerequisites_checked: true, ..Default::default() }),
        NodeFrame::GitBundleStaged(GitBundleStaged { id: "g4".into(), token: Some("t".into()), received: 3, error: None }),
        NodeFrame::GitBundleApplied(GitBundleApplied { id: "g5".into(), commit: "d".repeat(40), ..Default::default() }),
        NodeFrame::GitCheckpointBranchesResult(GitCheckpointBranchesResult {
            id: "g6".into(),
            branches: vec![GitCheckpointBranch { branch: "wip/x".into(), commit: "a".repeat(40), base_commit: "b".repeat(40), detached: false, dirty: true }],
            omitted: vec!["old".into()],
            partial: true,
            origin_url: Some("https://github.com/o/r".into()),
            error: None,
        }),
        NodeFrame::GitBundleApplied(GitBundleApplied { id: "g5b".into(), commit: "d".repeat(40), shallow: Some(true), ..Default::default() }),
        NodeFrame::GitBundleApplied(GitBundleApplied { id: "g5c".into(), commit: "d".repeat(40), shallow: Some(false), ..Default::default() }),
    ];
    for answer in answers {
        let text = serde_json::to_string(&answer).unwrap();
        assert_eq!(serde_json::from_str::<NodeFrame>(&text).unwrap(), answer);
    }
    // A peer from before reads them as frames it passes over.
    assert_eq!(serde_json::from_str::<HubFrame>(r#"{"frame":"git_bundle_frobnicate","id":"x"}"#).unwrap(), HubFrame::Unknown);
    // A discard that names nothing discards nothing.
    assert_eq!(serde_json::from_str::<HubFrame>(r#"{"frame":"git_bundle_discard"}"#).unwrap(), HubFrame::GitBundleDiscard(GitBundleDiscard::default()));
    assert!(WIRE_FEATURES.contains(&GIT_BUNDLE_DISCARD_FEATURE) && known_features().contains(&GIT_BUNDLE_DISCARD_FEATURE));
    assert!(WIRE_FEATURES.contains(&GIT_ORDER_REPLAY_FEATURE) && known_features().contains(&GIT_ORDER_REPLAY_FEATURE));
    // Prerequisites are left out when there are none, and a frame from
    // before them reads as naming none and checking none.
    let mut plain = serde_json::to_value(HubFrame::GitBundleCheckBase(GitBundleCheckBase { id: "g3".into(), thread: ThreadId::parse("thr_01JD0000000000000000000009").unwrap(), folder: None, base_commit: "a".repeat(40), prerequisites: vec![] })).unwrap();
    assert!(plain.get("prerequisites").is_none(), "{plain}");
    plain.as_object_mut().unwrap().remove("prerequisites");
    let HubFrame::GitBundleCheckBase(old) = serde_json::from_value::<HubFrame>(plain).unwrap() else { panic!("a base check") };
    assert!(old.prerequisites.is_empty());
    let mut answered = serde_json::to_value(NodeFrame::GitBundleBaseChecked(GitBundleBaseChecked { id: "g3".into(), has_base: true, ..Default::default() })).unwrap();
    assert!(answered.get("missing_prerequisites").is_none(), "{answered}");
    answered.as_object_mut().unwrap().remove("prerequisites_checked");
    let NodeFrame::GitBundleBaseChecked(old) = serde_json::from_value::<NodeFrame>(answered).unwrap() else { panic!("a base check's answer") };
    assert!(old.missing_prerequisites.is_empty() && !old.prerequisites_checked && old.has_base);
    // Whether a boundary is left is said only when known, and an answer
    // from before it reads as saying nothing.
    let mut applied = serde_json::to_value(NodeFrame::GitBundleApplied(GitBundleApplied { id: "g5".into(), commit: "d".repeat(40), shallow: Some(true), ..Default::default() })).unwrap();
    assert_eq!(applied.get("shallow"), Some(&serde_json::Value::Bool(true)), "{applied}");
    applied.as_object_mut().unwrap().remove("shallow");
    let NodeFrame::GitBundleApplied(old) = serde_json::from_value::<NodeFrame>(applied).unwrap() else { panic!("an apply's answer") };
    assert_eq!(old.shallow, None);
    let unsaid = serde_json::to_value(NodeFrame::GitBundleApplied(GitBundleApplied { id: "g5".into(), ..Default::default() })).unwrap();
    assert!(unsaid.get("shallow").is_none(), "{unsaid}");
    assert!(WIRE_FEATURES.contains(&GIT_HANDOFF_FEATURE) && known_features().contains(&GIT_HANDOFF_FEATURE));
}

/// A bridge of one pack reads as it did before there were more; those
/// after the first come in order, and only a node that says it takes
/// them is sent any.
#[test]
fn a_bridges_extra_packs_are_left_out_when_there_are_none() {
    let payload = |token: &str, digit: &str| GitPayload { base64: None, token: Some(token.into()), sha256: digit.repeat(64) };
    let one = GitBridge { pack: payload("t", "c"), extra_packs: vec![], new_shallow_roots: vec!["a".repeat(40)], drop_shallow_roots: vec![] };
    let said = serde_json::to_value(&one).unwrap();
    assert_eq!(said, serde_json::json!({ "pack": { "token": "t", "sha256": "c".repeat(64) }, "new_shallow_roots": ["a".repeat(40)], "drop_shallow_roots": [] }));
    assert_eq!(serde_json::from_value::<GitBridge>(said).unwrap(), one);
    let several = GitBridge { extra_packs: vec![payload("u", "d"), payload("v", "e")], ..one };
    let said = serde_json::to_value(&several).unwrap();
    assert_eq!((said["extra_packs"][0]["token"].as_str(), said["extra_packs"][1]["token"].as_str()), (Some("u"), Some("v")));
    assert_eq!(serde_json::from_value::<GitBridge>(said).unwrap(), several);
    assert!(WIRE_FEATURES.contains(&GIT_BRIDGE_MULTIPACK_FEATURE) && known_features().contains(&GIT_BRIDGE_MULTIPACK_FEATURE));
    const { assert!(GIT_HANDOFF_BRIDGE_MOST < GIT_HANDOFF_BRIDGE_SINGLE_MOST && GIT_HANDOFF_BRIDGE_SINGLE_MOST < GIT_HANDOFF_BRIDGE_TOTAL_MOST) };
}

/// The commit an export names is left out when there is none, so an
/// order for a branch reads the same to a node from before it; one from
/// a hub before it names none.
#[test]
fn an_exports_commit_is_optional_and_checkpoint_branches_are_a_feature() {
    let thread = ThreadId::parse("thr_01JD0000000000000000000009").unwrap();
    let plain = serde_json::to_value(HubFrame::GitBundleExport(GitBundleExport { id: "g1".into(), thread: thread.clone(), folder: None, branch: Some("feat/x".into()), commit: None, base: None, max_bytes: 1, skip_dirty: false })).unwrap();
    assert!(plain.get("commit").is_none(), "{plain}");
    let HubFrame::GitBundleExport(old) = serde_json::from_value::<HubFrame>(plain).unwrap() else { panic!("an export") };
    assert_eq!(old.commit, None);
    // So with `skip_dirty`: said only when set, false from a hub before it.
    assert!(!old.skip_dirty);
    let said = serde_json::to_value(HubFrame::GitBundleExport(old.clone())).unwrap();
    assert!(said.get("skip_dirty").is_none(), "{said}");
    let set = GitBundleExport { skip_dirty: true, ..old };
    let said = serde_json::to_value(HubFrame::GitBundleExport(set.clone())).unwrap();
    assert_eq!(said["skip_dirty"], true);
    assert_eq!(serde_json::from_value::<HubFrame>(said).unwrap(), HubFrame::GitBundleExport(set));
    assert_eq!(serde_json::to_value(HubFrame::GitCheckpointBranches(GitCheckpointBranches { id: "g".into(), thread, folder: None })).unwrap()["frame"], "git_checkpoint_branches");
    let bare = serde_json::from_str::<NodeFrame>(r#"{"frame":"git_checkpoint_branches_result","id":"g"}"#).unwrap();
    assert_eq!(bare, NodeFrame::GitCheckpointBranchesResult(GitCheckpointBranchesResult { id: "g".into(), ..Default::default() }));
    assert!(WIRE_FEATURES.contains(&GIT_CHECKPOINT_BRANCHES_FEATURE) && known_features().contains(&GIT_CHECKPOINT_BRANCHES_FEATURE));
}
