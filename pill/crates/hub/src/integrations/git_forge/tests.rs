use super::*;

use std::sync::Mutex;
use std::time::Duration;

const SHA: &str = "0123abcd0123abcd0123abcd0123abcd0123abcd";
const NEW_SHA: &str = "fedcba98fedcba98fedcba98fedcba98fedcba98";

// ------------------------------------------------------------- stand-ins

/// A forge's API in memory: each `(verb, path)` answered as canned, any
/// other with 404; every call kept.
#[derive(Default)]
struct Mock {
    routes: Vec<(Verb, String, u16, Value)>,
    calls: Mutex<Vec<(Verb, String, Option<Value>)>>,
}

impl Mock {
    fn new() -> Mock {
        Mock::default()
    }

    fn on(mut self, verb: Verb, path: &str, status: u16, body: Value) -> Mock {
        self.routes.push((verb, path.to_owned(), status, body));
        self
    }

    fn calls(&self) -> Vec<(Verb, String, Option<Value>)> {
        self.calls.lock().unwrap().clone()
    }

    fn writes(&self) -> Vec<(Verb, String, Option<Value>)> {
        self.calls().into_iter().filter(|(verb, ..)| *verb != Verb::Get).collect()
    }
}

impl ForgeHttp for Mock {
    fn call(&self, verb: Verb, path: String, body: Option<Value>) -> BoxFuture<'_, Result<Answer, String>> {
        self.calls.lock().unwrap().push((verb, path.clone(), body));
        let found = self.routes.iter().find(|(v, p, ..)| *v == verb && *p == path).map(|(_, _, status, body)| Answer { status: *status, body: body.clone() });
        Box::pin(async move { Ok(found.unwrap_or(Answer { status: 404, body: json!({ "message": "Not Found" }) })) })
    }
}

fn pr(forge: ForgeKind, host: &str, repo: &str, number: u64) -> PrRef {
    PrRef { forge, host: host.into(), repo: repo.into(), number }
}

fn read_as() -> ReadAs {
    ReadAs { profile_id: Some("ipf_01ARZ3NDEKTSV4RRFFQ69G5FAV".into()), profile_name: Some("Work GitHub".into()), base_url: None }
}

// ----------------------------------------------------------------- links

#[test]
fn a_pull_requests_link_is_read_on_each_forge() {
    let github = parse_pr_url("https://github.com/pill-tech/pill/pull/4182").unwrap();
    assert_eq!(github, pr(ForgeKind::Github, "github.com", "pill-tech/pill", 4182));
    // Anything after the number is left aside.
    assert_eq!(parse_pr_url("https://GitHub.com/pill-tech/pill/pull/4182/files?diff=split#top").unwrap(), github);
    let nested = parse_pr_url("https://gitlab.example.com/g/sub/repo/-/merge_requests/12/diffs").unwrap();
    assert_eq!(nested, pr(ForgeKind::Gitlab, "gitlab.example.com", "g/sub/repo", 12));
    assert_eq!(nested.slug_encoded(), "g%2Fsub%2Frepo");
    assert_eq!(parse_pr_url("https://gitlab.com/group/repo/merge_requests/3").unwrap(), pr(ForgeKind::Gitlab, "gitlab.com", "group/repo", 3));
    // A group or a project named `merge_requests` is part of the path.
    assert_eq!(parse_pr_url("https://gitlab.com/merge_requests/app/-/merge_requests/5").unwrap(), pr(ForgeKind::Gitlab, "gitlab.com", "merge_requests/app", 5));
    assert_eq!(parse_pr_url("https://gitlab.com/g/merge_requests/-/merge_requests/6/diffs").unwrap(), pr(ForgeKind::Gitlab, "gitlab.com", "g/merge_requests", 6));
    assert_eq!(parse_pr_url("https://codeberg.org/owner/app/pulls/7").unwrap(), pr(ForgeKind::Forgejo, "codeberg.org", "owner/app", 7));
    for bad in [
        "http://github.com/o/r/pull/1",
        "https://github.com/o/r/pull/0",
        "https://github.com/o/r/pull/x",
        "https://github.com/o/r",
        "https://user:key@github.com/o/r/pull/1",
        "https://github.com/o/r/pull/1 extra",
        "https://gitlab.com/solo/-/merge_requests/2",
        "https://github.com/../r/pull/1",
    ] {
        assert!(parse_pr_url(bad).is_err(), "{bad}");
    }
    // Its card's id, the repository in lowercase.
    assert_eq!(pr(ForgeKind::Github, "github.com", "Pill-Tech/Pill", 4182).external_id(), "github.com/pill-tech/pill#4182");
    assert_eq!(nested.web_url(None), "https://gitlab.example.com/g/sub/repo/-/merge_requests/12");
}

/// A GitLab under a relative URL root: its link's path read past the root
/// its profile is based at, never as a group named for the root.
#[test]
fn a_gitlab_link_under_a_relative_url_root_names_its_project_without_the_root() {
    let rooted = parse_pr_url("https://h.example/gitlab/g/r/-/merge_requests/5").unwrap();
    assert_eq!(rooted.repo, "gitlab/g/r", "the link alone cannot tell the root");
    assert_eq!(under_root(&rooted.repo, Some("https://h.example/gitlab")).as_deref(), Some("g/r"));
    assert_eq!(under_root("Tools/Git/g/sub/r", Some("https://h.example/tools/git/")).as_deref(), Some("g/sub/r"), "a root of two, any case, a slash after");
    assert_eq!(under_root("g/r", Some("https://h.example/gitlab")), None, "not under the root");
    assert_eq!(under_root("gitlab/r", Some("https://h.example/gitlab")), None, "what is left names no project");
    assert_eq!(under_root("gitlab/g/r", Some("https://h.example")), None, "a profile at the host's root");
    assert_eq!(under_root("gitlab/g/r", None), None);
    assert_eq!(under_root("gitlab/g/r", Some("http://h.example/gitlab")), None, "never a base that is not https");
}

#[test]
fn a_call_names_its_pull_request_by_link_or_by_forge_repo_and_number() {
    let by_link = pr_of_args(&json!({ "url": "https://github.com/o/r/pull/9" })).unwrap();
    assert_eq!(by_link, PrAsk { forge: ForgeKind::Github, host: Some("github.com".into()), repo: "o/r".into(), number: 9 });
    assert!(pr_of_args(&json!({ "url": "https://github.com/o/r/pull/9", "forge": "gitlab" })).is_err(), "a link of another forge");
    let by_parts = pr_of_args(&json!({ "forge": "GitLab", "repo": "g/sub/r", "number": "#4" })).unwrap();
    assert_eq!(by_parts, PrAsk { forge: ForgeKind::Gitlab, host: None, repo: "g/sub/r".into(), number: 4 });
    assert!(pr_of_args(&json!({ "forge": "github", "repo": "g/sub/r", "number": 4 })).is_err(), "GitHub's repositories are owner/name");
    assert!(pr_of_args(&json!({ "forge": "github", "repo": "o/r" })).is_err());
    assert!(pr_of_args(&json!({})).is_err());
    let source = DeliverableSource::Provider { provider: "gitlab".into(), external_id: "gitlab.example.com/g/sub/repo#12".into(), url: None };
    assert_eq!(pr_of_source(&source), Some(pr(ForgeKind::Gitlab, "gitlab.example.com", "g/sub/repo", 12)));
    assert_eq!(pr_of_source(&DeliverableSource::Provider { provider: "notion".into(), external_id: "a/b#1".into(), url: None }), None);
}

// ------------------------------------------------------------- snapshots

fn github_pull_json(state: &str, draft: bool, merged: bool, sha: &str) -> Value {
    json!({
        "number": 4182, "title": "Add the pull request card", "html_url": "https://github.com/pill-tech/pill/pull/4182",
        "state": state, "draft": draft, "merged": merged, "merged_at": if merged { json!("2026-12-01T12:00:00Z") } else { Value::Null },
        "user": { "login": "octocat" },
        "head": { "ref": "feat/x", "sha": sha, "repo": { "id": 2, "full_name": "octocat/pill" } },
        "base": { "ref": "main", "repo": { "id": 1, "full_name": "Pill-Tech/Pill" } },
        "mergeable": false, "mergeable_state": "dirty",
        "additions": 120, "deletions": 14, "changed_files": 4, "commits": 3,
    })
}

fn github_mock(sha: &str) -> Mock {
    let base = "/repos/pill-tech/pill/pulls/4182";
    Mock::new()
        .on(Verb::Get, base, 200, github_pull_json("open", false, false, sha))
        .on(
            Verb::Get,
            &format!("{base}/files?per_page=100"),
            200,
            json!([
                { "filename": "src/a.rs", "status": "modified", "additions": 10, "deletions": 2 },
                { "filename": "src/new.rs", "status": "added", "additions": 100, "deletions": 0 },
                { "filename": "old.rs", "status": "removed", "additions": 0, "deletions": 12 },
                { "filename": "b.rs", "status": "renamed", "additions": 10, "deletions": 0 },
            ]),
        )
        .on(
            Verb::Get,
            &format!("{base}/reviews?per_page=100"),
            200,
            json!([
                { "user": { "login": "alice" }, "state": "APPROVED", "submitted_at": "2026-12-01T10:00:00Z" },
                { "user": { "login": "bob" }, "state": "CHANGES_REQUESTED", "submitted_at": "2026-12-01T10:05:00Z" },
                { "user": { "login": "alice" }, "state": "COMMENTED", "submitted_at": "2026-12-01T11:00:00Z" },
                { "user": { "login": "carol" }, "state": "COMMENTED", "submitted_at": "2026-12-01T11:30:00Z" },
                { "user": { "login": "bob" }, "state": "APPROVED", "submitted_at": "2026-12-01T12:00:00Z" },
                { "user": { "login": "dave" }, "state": "DISMISSED", "submitted_at": "2026-12-01T12:30:00Z" },
                { "user": { "login": "eve" }, "state": "PENDING" },
            ]),
        )
        .on(
            Verb::Get,
            &format!("/repos/pill-tech/pill/commits/{sha}/check-runs?per_page=100"),
            200,
            json!({ "check_runs": [
                { "name": "ci / test", "status": "completed", "conclusion": "failure", "completed_at": "2026-12-01T10:00:00Z", "html_url": "https://github.com/pill-tech/pill/runs/1" },
                { "name": "ci / test", "status": "completed", "conclusion": "success", "completed_at": "2026-12-01T11:00:00Z", "html_url": "https://github.com/pill-tech/pill/runs/2", "output": { "title": "All 812 tests passed" } },
                { "name": "lint", "status": "in_progress", "started_at": "2026-12-01T10:30:00Z", "html_url": "http://ci.example/lint" },
            ] }),
        )
        .on(Verb::Get, &format!("/repos/pill-tech/pill/commits/{sha}/status?per_page=100"), 200, json!({ "statuses": [{ "context": "deploy/preview", "state": "pending", "updated_at": "2026-12-01T09:00:00Z", "target_url": "https://preview.example/4182" }] }))
}

#[tokio::test]
async fn a_github_pull_request_becomes_a_card() {
    let at = pr(ForgeKind::Github, "github.com", "pill-tech/pill", 4182);
    let raw = fetch(&github_mock(SHA), &at, true).await.unwrap();
    let card = finish(raw, &at, &read_as(), 1_797_950_000_000);
    assert_eq!((card.schema, card.kind.as_str(), card.forge, card.forge_name.as_str()), (1, "pull_request", ForgeKind::Github, "GitHub"));
    assert_eq!((card.repo.as_str(), card.number, card.url.as_str()), ("Pill-Tech/Pill", 4182, "https://github.com/pill-tech/pill/pull/4182"));
    assert_eq!((card.state, card.author.as_str(), card.head_branch.as_str(), card.base_branch.as_str()), (PrStateWord::Open, "octocat", "feat/x", "main"));
    assert_eq!((card.head_sha.as_deref(), card.is_fork, card.mergeable, card.mergeable_label), (Some(SHA), true, Some(false), Some(MergeLabel::Conflicts)));
    assert_eq!((card.additions, card.deletions, card.changed_files, card.commits), (120, 14, 4, Some(3)));
    let files: Vec<(&str, FileStatus)> = card.files.iter().map(|f| (f.path.as_str(), f.status)).collect();
    assert_eq!(files, vec![("src/a.rs", FileStatus::Modified), ("src/new.rs", FileStatus::Added), ("old.rs", FileStatus::Removed), ("b.rs", FileStatus::Renamed)]);
    assert!(!card.files_truncated);
    // The newest run of each check, newest first; a link that is not https dropped.
    let checks: Vec<(&str, CheckWord, Option<&str>)> = card.checks.iter().map(|c| (c.name.as_str(), c.state, c.url.as_deref())).collect();
    assert_eq!(checks, vec![("ci / test", CheckWord::Passed, Some("https://github.com/pill-tech/pill/runs/2")), ("lint", CheckWord::Running, None), ("deploy/preview", CheckWord::Running, Some("https://preview.example/4182"))]);
    assert_eq!(card.checks[0].summary.as_deref(), Some("All 812 tests passed"));
    // Each reviewer's latest verdict: a comment after an approval leaves it
    // standing; dismissed and pending ones say nothing.
    let reviews: Vec<(&str, Verdict)> = card.reviews.iter().map(|r| (r.author.as_str(), r.verdict)).collect();
    assert_eq!(reviews, vec![("bob", Verdict::Approved), ("carol", Verdict::Commented), ("alice", Verdict::Approved)]);
    assert_eq!((card.profile_id.as_deref(), card.profile_name.as_deref(), card.revision, card.fetched_at), (Some("ipf_01ARZ3NDEKTSV4RRFFQ69G5FAV"), Some("Work GitHub"), 0, 1_797_950_000_000));
    // Its keys are exactly the contract's, nulls said.
    let said = serde_json::to_value(&card).unwrap();
    let keys: Vec<&str> = said.as_object().unwrap().keys().map(String::as_str).collect();
    for key in ["schema", "kind", "forge", "forge_name", "host", "repo", "number", "title", "url", "state", "author", "head_branch", "head_sha", "base_branch", "is_fork", "mergeable", "mergeable_label", "additions", "deletions", "changed_files", "commits", "files", "files_truncated", "checks", "reviews", "profile_id", "profile_name", "revision", "fetched_at"] {
        assert!(keys.contains(&key), "{key}");
    }
    assert_eq!(keys.len(), 29);
    assert_eq!((said["mergeable_label"].as_str(), said["state"].as_str(), said["reviews"][0]["verdict"].as_str()), (Some("Conflicts"), Some("open"), Some("approved")));
    assert_eq!(serde_json::from_value::<PullRequestSnapshotV1>(said).unwrap(), card, "read back as written");
    // Without its files: none listed, and said to be short.
    let bare = finish(fetch(&github_mock(SHA), &at, false).await.unwrap(), &at, &read_as(), 1);
    assert!(bare.files.is_empty() && bare.files_truncated && bare.changed_files == 4);
}

#[test]
fn githubs_merge_states_are_one_word() {
    for (said, label) in [("clean", Some(MergeLabel::Clean)), ("dirty", Some(MergeLabel::Conflicts)), ("blocked", Some(MergeLabel::Blocked)), ("behind", Some(MergeLabel::Behind)), ("unstable", None), ("unknown", None)] {
        let mut pull = github_pull_json("open", false, false, SHA);
        pull["mergeable_state"] = json!(said);
        assert_eq!(github_pull(&pull).label, label, "{said}");
    }
    assert_eq!(github_pull(&github_pull_json("closed", false, true, SHA)).state, PrStateWord::Merged);
    assert_eq!(github_pull(&github_pull_json("closed", false, false, SHA)).state, PrStateWord::Closed);
    assert_eq!(github_pull(&github_pull_json("open", true, false, SHA)).state, PrStateWord::Draft);
}

fn gitlab_mock() -> Mock {
    let base = "/projects/g%2Fsub%2Frepo/merge_requests/12";
    Mock::new()
        .on(
            Verb::Get,
            base,
            200,
            json!({
                "iid": 12, "title": "Nested project", "web_url": "https://gitlab.example.com/g/sub/repo/-/merge_requests/12", "state": "opened", "draft": false,
                "author": { "username": "dev" }, "source_branch": "feat", "target_branch": "main", "sha": SHA,
                "source_project_id": 77, "target_project_id": 77, "detailed_merge_status": "need_rebase", "merge_status": "cannot_be_merged",
                "changes_count": "3", "head_pipeline": { "id": 9001, "project_id": 77 }, "references": { "full": "g/sub/repo!12" },
            }),
        )
        .on(
            Verb::Get,
            &format!("{base}/diffs?per_page=100&page=1"),
            200,
            json!([
                { "old_path": "a.txt", "new_path": "a.txt", "diff": "@@ -1,3 +1,4 @@\n line\n-old\n+new\n+more\n" },
                { "old_path": "b.txt", "new_path": "b.txt", "new_file": true, "diff": "@@ -0,0 +1,2 @@\n+one\n+++two\n" },
                { "old_path": "c.txt", "new_path": "c.txt", "deleted_file": true, "diff": "--- a/c.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-gone\n" },
            ]),
        )
        .on(Verb::Get, &format!("{base}/approvals"), 200, json!({ "approved_by": [{ "user": { "username": "lead" } }] }))
        .on(Verb::Get, &format!("{base}/reviewers"), 200, json!([{ "user": { "username": "qa" }, "state": "requested_changes", "created_at": "2026-12-01T10:00:00Z" }, { "user": { "username": "lead" }, "state": "unreviewed" }]))
        .on(
            Verb::Get,
            "/projects/77/pipelines/9001/jobs?per_page=100",
            200,
            json!([
                { "id": 5, "name": "test", "status": "failed", "failure_reason": "script_failure", "finished_at": "2026-12-01T10:00:00Z", "web_url": "https://gitlab.example.com/g/sub/repo/-/jobs/5" },
                { "id": 6, "name": "test", "status": "success", "finished_at": "2026-12-01T11:00:00Z", "web_url": "https://gitlab.example.com/g/sub/repo/-/jobs/6" },
                { "id": 7, "name": "build", "status": "pending", "created_at": "2026-12-01T09:00:00Z" },
            ]),
        )
}

#[tokio::test]
async fn a_gitlab_merge_request_in_a_nested_group_becomes_a_card() {
    let at = pr(ForgeKind::Gitlab, "gitlab.example.com", "g/sub/repo", 12);
    let mock = gitlab_mock();
    let card = finish(fetch(&mock, &at, true).await.unwrap(), &at, &ReadAs::default(), 5);
    assert!(mock.calls().iter().all(|(_, path, _)| path.starts_with("/projects/g%2Fsub%2Frepo/") || path.starts_with("/projects/77/")), "{:?}", mock.calls());
    assert_eq!((card.forge_name.as_str(), card.repo.as_str(), card.state, card.author.as_str()), ("GitLab", "g/sub/repo", PrStateWord::Open, "dev"));
    assert_eq!((card.mergeable, card.mergeable_label, card.is_fork, card.commits), (Some(false), Some(MergeLabel::Behind), false, None));
    // Lines counted from each unified diff, its file headers never counted.
    assert_eq!((card.additions, card.deletions, card.changed_files), (4, 2, 3));
    let files: Vec<(&str, FileStatus, u64, u64)> = card.files.iter().map(|f| (f.path.as_str(), f.status, f.additions, f.deletions)).collect();
    assert_eq!(files, vec![("a.txt", FileStatus::Modified, 2, 1), ("b.txt", FileStatus::Added, 2, 0), ("c.txt", FileStatus::Removed, 0, 1)]);
    let checks: Vec<(&str, CheckWord)> = card.checks.iter().map(|c| (c.name.as_str(), c.state)).collect();
    assert_eq!(checks, vec![("test", CheckWord::Passed), ("build", CheckWord::Queued)]);
    let mut reviews: Vec<(&str, Verdict)> = card.reviews.iter().map(|r| (r.author.as_str(), r.verdict)).collect();
    reviews.sort_by_key(|(author, _)| *author);
    assert_eq!(reviews, vec![("lead", Verdict::Approved), ("qa", Verdict::ChangesRequested)]);
    assert_eq!(diff_lines("+++ b/x\n--- a/x\n@@ -1 +1 @@\n-a\n+b\n\\ No newline at end of file\n"), (1, 1));
    for (detailed, label, mergeable) in [("mergeable", Some(MergeLabel::Clean), Some(true)), ("conflict", Some(MergeLabel::Conflicts), Some(false)), ("not_approved", Some(MergeLabel::Blocked), Some(false)), ("checking", None, None)] {
        assert_eq!(gitlab_mr(&json!({ "detailed_merge_status": detailed })).label, label, "{detailed}");
        assert_eq!(gitlab_mr(&json!({ "detailed_merge_status": detailed })).mergeable, mergeable, "{detailed}");
    }
    assert_eq!(gitlab_mr(&json!({ "state": "merged" })).state, PrStateWord::Merged);
    assert_eq!(gitlab_mr(&json!({ "state": "opened", "draft": true })).state, PrStateWord::Draft);
}

fn gitlab_diff(n: usize) -> Value {
    json!({ "old_path": format!("f{n}"), "new_path": format!("f{n}"), "diff": "@@ -1 +1,2 @@\n-a\n+b\n+c\n" })
}

/// A merge request's diffs are read page by page until one is not full
/// (at most five pages); short of the whole, or none read at all, the card
/// says it is short, never `+0 -0` as if that were all.
#[tokio::test]
async fn a_gitlab_merge_requests_diffs_are_read_page_by_page_and_short_is_said() {
    let at = pr(ForgeKind::Gitlab, "gitlab.example.com", "g/sub/repo", 12);
    let base = "/projects/g%2Fsub%2Frepo/merge_requests/12";
    let mr = json!({ "iid": 12, "title": "Big", "state": "opened", "sha": SHA, "changes_count": "103" });
    let paged = Mock::new()
        .on(Verb::Get, base, 200, mr.clone())
        .on(Verb::Get, &format!("{base}/diffs?per_page=100&page=1"), 200, Value::Array((0..100).map(gitlab_diff).collect()))
        .on(Verb::Get, &format!("{base}/diffs?per_page=100&page=2"), 200, Value::Array((100..103).map(gitlab_diff).collect()));
    let card = finish(fetch(&paged, &at, true).await.unwrap(), &at, &ReadAs::default(), 5);
    assert_eq!((card.additions, card.deletions, card.changed_files), (206, 103, 103), "both pages counted");
    assert_eq!((card.files.len(), card.files_truncated), (100, true), "listed up to the card's bound");
    assert!(!paged.calls().iter().any(|(_, path, _)| path.contains("page=3") || path.ends_with("/changes")), "{:?}", paged.calls());
    // Five full pages: read no further, said short.
    let mut capped = Mock::new().on(Verb::Get, base, 200, json!({ "iid": 12, "title": "Huge", "state": "opened", "changes_count": "1000+" }));
    for page in 1..=5 {
        capped = capped.on(Verb::Get, &format!("{base}/diffs?per_page=100&page={page}"), 200, Value::Array((0..100).map(gitlab_diff).collect()));
    }
    let card = finish(fetch(&capped, &at, false).await.unwrap(), &at, &ReadAs::default(), 5);
    assert_eq!((card.additions, card.files_truncated), (1000, true));
    assert!(!capped.calls().iter().any(|(_, path, _)| path.contains("page=6")));
    // A later page refused: what was read stands, said short.
    let broken = Mock::new().on(Verb::Get, base, 200, mr.clone()).on(Verb::Get, &format!("{base}/diffs?per_page=100&page=1"), 200, Value::Array((0..100).map(gitlab_diff).collect()));
    let card = finish(fetch(&broken, &at, true).await.unwrap(), &at, &ReadAs::default(), 5);
    assert_eq!((card.additions, card.files_truncated), (200, true));
    // None read (nor its older changes): no files, said short.
    let none = Mock::new().on(Verb::Get, base, 200, mr.clone());
    let card = finish(fetch(&none, &at, true).await.unwrap(), &at, &ReadAs::default(), 5);
    assert!(card.files.is_empty() && card.files_truncated && card.changed_files == 103, "{card:?}");
    // Before GitLab 15.7: its changes, an overflow said short.
    let older = Mock::new().on(Verb::Get, base, 200, mr).on(Verb::Get, &format!("{base}/changes"), 200, json!({ "changes": [gitlab_diff(1)], "overflow": true }));
    let card = finish(fetch(&older, &at, true).await.unwrap(), &at, &ReadAs::default(), 5);
    assert_eq!((card.additions, card.deletions, card.files.len(), card.files_truncated), (2, 1, 1, true));
}

#[tokio::test]
async fn a_forgejo_pull_request_becomes_a_card() {
    let at = pr(ForgeKind::Forgejo, "codeberg.org", "owner/app", 7);
    let base = "/repos/owner/app/pulls/7";
    let mock = Mock::new()
        .on(
            Verb::Get,
            base,
            200,
            json!({
                "number": 7, "title": "WIP: a thing", "html_url": "https://codeberg.org/owner/app/pulls/7", "state": "open", "merged": false, "mergeable": true,
                "user": { "login": "me" }, "head": { "ref": "x", "sha": SHA, "repo_id": 3 }, "base": { "ref": "main", "repo_id": 1, "repo": { "full_name": "owner/app" } },
                "additions": 5, "deletions": 1, "changed_files": 2,
            }),
        )
        .on(Verb::Get, &format!("{base}/files?limit=100"), 200, json!([{ "filename": "gone.txt", "status": "deleted", "additions": 0, "deletions": 1 }, { "filename": "a.txt", "status": "changed", "additions": 5, "deletions": 0 }]))
        .on(Verb::Get, &format!("{base}/reviews?limit=100"), 200, json!([{ "user": { "login": "r" }, "state": "REQUEST_CHANGES", "submitted_at": "2026-12-01T10:00:00Z" }, { "user": { "login": "s" }, "state": "APPROVED", "dismissed": true }]))
        .on(Verb::Get, &format!("/repos/owner/app/commits/{SHA}/status"), 200, json!({ "statuses": [{ "id": 2, "context": "ci", "status": "warning" }, { "id": 1, "context": "ci", "status": "failure" }] }));
    let card = finish(fetch(&mock, &at, true).await.unwrap(), &at, &ReadAs::default(), 5);
    assert_eq!((card.forge_name.as_str(), card.state, card.is_fork, card.mergeable_label), ("Forgejo", PrStateWord::Draft, true, Some(MergeLabel::Clean)));
    assert_eq!(card.files.iter().map(|f| f.status).collect::<Vec<_>>(), vec![FileStatus::Removed, FileStatus::Modified]);
    assert_eq!(card.reviews.iter().map(|r| (r.author.as_str(), r.verdict)).collect::<Vec<_>>(), vec![("r", Verdict::ChangesRequested)]);
    assert_eq!(card.checks.iter().map(|c| (c.name.as_str(), c.state)).collect::<Vec<_>>(), vec![("ci", CheckWord::Passed)], "the newest status of a context");
}

#[test]
fn a_card_is_bounded_and_its_link_is_its_own_forges() {
    let at = pr(ForgeKind::Github, "github.com", "o/r", 1);
    let raw = RawPr {
        title: "t".repeat(500),
        url: Some("https://evil.example/o/r/pull/1".into()),
        head_sha: Some("not-a-sha".into()),
        files: (0..150).map(|n| PrFileSnapshot { path: format!("f{n}"), status: FileStatus::Modified, additions: 1, deletions: 0 }).collect(),
        checks: (0..80).map(|n| RawCheck { check: PrCheckSnapshot { name: format!("c{n}"), state: CheckWord::Passed, url: None, summary: Some("s\nt".into()) }, at: Some(n), seq: 0 }).collect(),
        reviews: (0..40).map(|n| RawReview { author: format!("r{n}"), verdict: Verdict::Approved, at: Some(n), seq: 0 }).collect(),
        changed_files: Some(150),
        ..RawPr::default()
    };
    let card = finish(raw, &at, &ReadAs::default(), 1);
    assert_eq!(card.title.chars().count(), 240);
    assert_eq!((card.files.len(), card.files_truncated, card.changed_files), (100, true, 150));
    assert_eq!((card.checks.len(), card.checks[0].name.as_str(), card.checks[0].summary.as_deref()), (60, "c79", Some("s t")));
    assert_eq!((card.reviews.len(), card.reviews[0].author.as_str()), (30, "r39"));
    assert_eq!(card.url, "https://github.com/o/r/pull/1", "a link on another host is made again from its path");
    assert_eq!(card.head_sha, None);
    // The same said again, fetched later, is the same content.
    let later = PullRequestSnapshotV1 { fetched_at: 99, revision: 4, ..card.clone() };
    assert_eq!(later.content_key(), card.content_key());
    assert_ne!(PullRequestSnapshotV1 { title: "other".into(), ..card.clone() }.content_key(), card.content_key());
    assert!(card.content_key().starts_with("pr-") && card.content_key().len() == 67);
}

// ---------------------------------------------------------------- actions

#[test]
fn an_action_is_checked_before_anything_is_read() {
    let refused = action_of(&json!({ "action": "merge", "merge_method": "rebase" }), Some(ForgeKind::Gitlab)).unwrap_err();
    assert!(refused.to_string().contains(GITLAB_NO_REBASE), "{refused}");
    assert_eq!(action_of(&json!({ "action": "merge", "merge_method": "rebase" }), Some(ForgeKind::Github)).unwrap().method, MergeMethod::Rebase);
    assert_eq!(action_of(&json!({ "action": "merge" }), None).unwrap().method, MergeMethod::Merge, "a plain merge unless one is named");
    for bad in [json!({ "action": "close" }), json!({ "action": "merge", "merge_method": "fast-forward" }), json!({ "action": "approve", "head_sha": "zz" })] {
        assert!(action_of(&bad, None).is_err(), "{bad}");
    }
    // A request for changes says what should change, in plain words.
    for (comment, ok) in [(json!(null), false), (json!("   "), false), (json!("x".repeat(4001)), false), (json!("stop\u{0007}"), false), (json!(" Fix the tests,\n\tplease. "), true)] {
        let said = action_of(&json!({ "action": "request_changes", "comment": comment }), None);
        assert_eq!(said.is_ok(), ok, "{comment}");
        if let Err(refused) = said {
            assert!(refused.to_string().contains(WRITE_WHAT), "{refused}");
        }
    }
    assert_eq!(action_of(&json!({ "action": "request_changes", "comment": " Fix the tests,\n\tplease. " }), None).unwrap().comment.as_deref(), Some("Fix the tests,\n\tplease."));
    assert_eq!(action_of(&json!({ "action": "approve", "comment": "" }), None).unwrap().comment, None);
}

fn ask_for(action: PrAction, head: Option<&str>) -> ActionAsk {
    ActionAsk { action, comment: None, method: MergeMethod::Squash, head_sha: head.map(str::to_owned) }
}

#[test]
fn the_live_pull_request_is_checked_before_a_write() {
    let merge = ask_for(PrAction::Merge, Some(&SHA[..7]));
    assert!(check_live(&merge, PrStateWord::Open, Some(SHA)).is_ok(), "a short head the member saw");
    let moved = check_live(&merge, PrStateWord::Open, Some(NEW_SHA)).unwrap_err();
    assert!(matches!(&moved, Rejected::Conflict { reason } if reason.contains(HEAD_MOVED)), "{moved:?}");
    for (state, word) in [(PrStateWord::Draft, "draft"), (PrStateWord::Closed, "closed"), (PrStateWord::Merged, "merged")] {
        assert_eq!(check_live(&merge, state, Some(SHA)).unwrap_err().to_string(), format!("Pull request is {word}"));
    }
    let approve = ask_for(PrAction::Approve, None);
    assert!(check_live(&approve, PrStateWord::Draft, None).is_ok(), "a draft is reviewed");
    assert_eq!(check_live(&approve, PrStateWord::Merged, None).unwrap_err().to_string(), "Pull request is merged");
    // A review is tied to the head the member saw, as a merge is.
    for action in [PrAction::Approve, PrAction::RequestChanges, PrAction::Merge] {
        let seen = ask_for(action, Some(SHA));
        assert!(check_live(&seen, PrStateWord::Open, Some(SHA)).is_ok(), "{action:?}");
        let moved = check_live(&seen, PrStateWord::Open, Some(NEW_SHA)).unwrap_err();
        assert!(matches!(&moved, Rejected::Conflict { reason } if reason == HEAD_MOVED), "{action:?}: {moved:?}");
        let gone = check_live(&seen, PrStateWord::Open, None).unwrap_err();
        assert!(matches!(&gone, Rejected::Conflict { reason } if reason == HEAD_MOVED), "{action:?}: a head the forge no longer says");
    }
}

#[tokio::test]
async fn each_forges_writes_are_its_own() {
    let github = pr(ForgeKind::Github, "github.com", "o/r", 5);
    let mock = Mock::new().on(Verb::Put, "/repos/o/r/pulls/5/merge", 200, json!({ "sha": NEW_SHA, "merged": true }));
    assert_eq!(write(&mock, &github, &ask_for(PrAction::Merge, None), Some(SHA)).await.unwrap().as_deref(), Some(NEW_SHA));
    assert_eq!(mock.writes(), vec![(Verb::Put, "/repos/o/r/pulls/5/merge".to_owned(), Some(json!({ "merge_method": "squash", "sha": SHA })))]);
    let review = Mock::new().on(Verb::Post, "/repos/o/r/pulls/5/reviews", 200, json!({}));
    let changes = ActionAsk { comment: Some("Fix it".into()), ..ask_for(PrAction::RequestChanges, None) };
    write(&review, &github, &changes, Some(SHA)).await.unwrap();
    assert_eq!(review.writes()[0].2, Some(json!({ "event": "REQUEST_CHANGES", "body": "Fix it", "commit_id": SHA })));
    // A head that moved under the merge is said as such.
    let raced = Mock::new().on(Verb::Put, "/repos/o/r/pulls/5/merge", 409, json!({ "message": "Head branch was modified" }));
    assert!(matches!(write(&raced, &github, &ask_for(PrAction::Merge, None), Some(SHA)).await.unwrap_err(), Rejected::Conflict { reason } if reason == HEAD_MOVED));

    let gitlab = pr(ForgeKind::Gitlab, "gitlab.com", "g/sub/r", 3);
    let base = "/projects/g%2Fsub%2Fr/merge_requests/3";
    let mock = Mock::new().on(Verb::Post, &format!("{base}/discussions"), 201, json!({}));
    write(&mock, &gitlab, &changes, Some(SHA)).await.unwrap();
    let writes: Vec<String> = mock.writes().into_iter().map(|(_, path, _)| path).collect();
    assert_eq!(writes, vec![format!("{base}/discussions"), format!("{base}/unapprove")], "an approval taken back, best-effort");
    let mock = Mock::new().on(Verb::Put, &format!("{base}/merge"), 200, json!({ "merge_commit_sha": NEW_SHA }));
    assert_eq!(write(&mock, &gitlab, &ask_for(PrAction::Merge, None), Some(SHA)).await.unwrap().as_deref(), Some(NEW_SHA));
    assert_eq!(mock.writes()[0].2, Some(json!({ "squash": true, "sha": SHA })));
    let none = Mock::new();
    let rebase = ActionAsk { method: MergeMethod::Rebase, ..ask_for(PrAction::Merge, None) };
    assert!(write(&none, &gitlab, &rebase, Some(SHA)).await.unwrap_err().to_string().contains(GITLAB_NO_REBASE));
    assert!(none.calls().is_empty(), "never asked of the forge");
    let mock = Mock::new().on(Verb::Post, &format!("{base}/approve"), 201, json!({}));
    write(&mock, &gitlab, &ask_for(PrAction::Approve, None), Some(SHA)).await.unwrap();
    assert_eq!(mock.writes()[0].2, Some(json!({ "sha": SHA })));

    let forgejo = pr(ForgeKind::Forgejo, "codeberg.org", "o/r", 9);
    let mock = Mock::new().on(Verb::Post, "/repos/o/r/pulls/9/merge", 200, Value::Null);
    assert_eq!(write(&mock, &forgejo, &rebase, Some(SHA)).await.unwrap(), None);
    assert_eq!(mock.writes()[0].2, Some(json!({ "Do": "rebase", "head_commit_id": SHA })));
    let mock = Mock::new().on(Verb::Post, "/repos/o/r/pulls/9/reviews", 200, json!({}));
    write(&mock, &forgejo, &ask_for(PrAction::Approve, None), None).await.unwrap();
    assert_eq!(mock.writes()[0].2, Some(json!({ "event": "APPROVED", "body": "" })));
}

#[test]
fn a_forges_refusal_never_says_a_token() {
    let answer = Answer { status: 401, body: json!({ "message": "Bad credentials for ghp_abcdefghijklmnop1234 and glpat-ABCDEFGH12345678" }) };
    let said = failure(&answer, "Reading the pull request");
    assert!(!said.contains("ghp_abc") && !said.contains("glpat-ABC"), "{said}");
    assert!(said.starts_with("Reading the pull request: the forge answered HTTP 401") && said.contains("[redacted]"), "{said}");
    let gitlab = Answer { status: 422, body: json!({ "message": ["SHA does not match", "try again"] }) };
    assert_eq!(failure(&gitlab, "Merging"), "Merging: the forge answered HTTP 422: SHA does not match; try again");
    assert_eq!(failure(&Answer { status: 500, body: Value::Null }, "Reading"), "Reading: the forge answered HTTP 500");
}

#[test]
fn an_answer_settles_the_ask_as_its_action_says() {
    let gh = ForgeKind::Github;
    // Its note always says what was done at the forge.
    let approve = ActionAsk { comment: Some("Looks right".into()), ..ask_for(PrAction::Approve, None) };
    assert_eq!(settlement(&approve, gh, None, Some("pr_approve")), (json!({ "kind": "yes" }), "pr_approve", "Approved as a review on GitHub; not merged. Review comment: Looks right".to_owned()));
    // A part that never said what its yes records: a review is no yes, by
    // the answer alone (an asker may read no note); a merge done is one.
    for unsaid in [None, Some("")] {
        let (value, through, note) = settlement(&ask_for(PrAction::Approve, None), gh, None, unsaid);
        assert_eq!((value, through), (json!({ "kind": "text", "text": "Approved as a review on GitHub; not merged" }), "pr_approve"), "{unsaid:?}");
        assert_eq!(note, "Approved as a review on GitHub; not merged");
    }
    assert_eq!(settlement(&ask_for(PrAction::Approve, None), ForgeKind::Gitlab, None, Some("pr_approve")).2, "Approved as a review on GitLab; not merged");
    assert_eq!(settlement(&ask_for(PrAction::Merge, None), gh, Some(NEW_SHA), None), (json!({ "kind": "yes" }), "pr_merge", "Merged on GitHub (fedcba9) via squash".to_owned()));
    assert_eq!(settlement(&ask_for(PrAction::Merge, None), ForgeKind::Forgejo, None, Some("pr_merge")), (json!({ "kind": "yes" }), "pr_merge", "Merged on Forgejo via squash".to_owned()));
    let changes = ActionAsk { comment: Some("Fix the tests".into()), ..ask_for(PrAction::RequestChanges, None) };
    assert_eq!(settlement(&changes, gh, None, Some("pr_merge")), (json!({ "kind": "text", "text": "Changes requested: Fix the tests" }), "pr_request_changes", "Changes requested on GitHub".to_owned()));
    // A part whose yes records another kind than the one done is answered
    // in the note's words: never a yes that stamps a merge for a review.
    assert_eq!(settlement(&ask_for(PrAction::Approve, None), gh, None, Some("pr_merge")), (json!({ "kind": "text", "text": "Approved as a review on GitHub; not merged" }), "pr_approve", "Approved as a review on GitHub; not merged".to_owned()));
    assert_eq!(settlement(&ask_for(PrAction::Merge, None), gh, Some(NEW_SHA), Some("pr_approve")).0, json!({ "kind": "text", "text": "Merged on GitHub (fedcba9) via squash" }));
    assert_eq!((PrAction::Approve.outward_kind(), PrAction::RequestChanges.outward_kind(), PrAction::Merge.outward_kind()), ("pr_approve", "pr_request_changes", "pr_merge"));
}

// --------------------------------------------------------------- profiles

fn profile(id: &str, name: &str, integration: &str, host: Option<&str>) -> IntegrationProfileRow {
    let mut row = json!({ "id": id, "integration_id": integration, "name": name, "slug": name.to_lowercase().replace(' ', "-"), "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 });
    if let Some(host) = host {
        row["host"] = json!(host);
    }
    serde_json::from_value(row).unwrap()
}

fn usable(row: IntegrationProfileRow, tier: CapabilityTier) -> Usable {
    usable_of(row, tier, None).expect("a forge's profile")
}

#[test]
fn a_profile_is_named_linked_or_the_only_one_never_guessed() {
    let work = usable(profile("ipf_01ARZ3NDEKTSV4RRFFQ69G5F01", "Work GitHub", "github", None), CapabilityTier::Standard);
    let own = usable(profile("ipf_01ARZ3NDEKTSV4RRFFQ69G5F02", "Own GitHub", "github", None), CapabilityTier::ReadOnly);
    let enterprise = usable(profile("ipf_01ARZ3NDEKTSV4RRFFQ69G5F03", "Corp", "github", Some("ghe.corp.example")), CapabilityTier::Admin);
    assert_eq!((work.host.as_str(), enterprise.host.as_str()), ("github.com", "ghe.corp.example"));
    assert_eq!(own.tier, CapabilityTier::ReadOnly, "the lower of the grant and the profile's own");
    let both = vec![work.clone(), own.clone(), enterprise.clone()];
    let host = Some("github.com");
    // Named, by name, slug or id.
    for named in ["Work GitHub", "work-github", "ipf_01ARZ3NDEKTSV4RRFFQ69G5F01"] {
        assert_eq!(choose(ForgeKind::Github, host, "o/r", Some(named), &both, &[]).unwrap().profile.id, work.profile.id, "{named}");
    }
    assert!(choose(ForgeKind::Github, host, "o/r", Some("Nobody"), &both, &[]).unwrap_err().contains("no profile"));
    assert!(choose(ForgeKind::Github, host, "o/r", Some("Corp"), &both, &[]).unwrap_err().contains("is for ghe.corp.example"));
    // The project's repository link names one.
    let link: RepoLink = serde_json::from_value(json!({ "repo": "https://github.com/pill-tech/pill.git", "profile": own.profile.id })).unwrap();
    assert_eq!(choose(ForgeKind::Github, host, "Pill-Tech/Pill", None, &both, std::slice::from_ref(&link)).unwrap().profile.id, own.profile.id);
    // A link to another repository says nothing of this one: several,
    // none named, is refused naming them.
    let refused = choose(ForgeKind::Github, host, "other/repo", None, &both, &[link]).unwrap_err();
    assert!(refused.contains("Work GitHub") && refused.contains("Own GitHub") && !refused.contains("Corp"), "{refused}");
    // The only one on the host.
    assert_eq!(choose(ForgeKind::Github, Some("ghe.corp.example"), "o/r", None, &both, &[]).unwrap().profile.id, enterprise.profile.id);
    assert_eq!(choose(ForgeKind::Github, host, "o/r", None, std::slice::from_ref(&work), &[]).unwrap().profile.id, work.profile.id);
    assert!(choose(ForgeKind::Github, host, "o/r", None, &[], &[]).unwrap_err().contains("no GitHub profile on github.com"));
    // A hint (an ask's, a card's last) is taken only when it may still be used.
    assert_eq!(hinted(&both, "github.com", &[None, Some("own-github".into())], |_| true).map(|u| u.profile.id.clone()), Some(own.profile.id.clone()));
    assert!(hinted(&both, "github.com", &[Some("corp".into())], |_| true).is_none());
    assert_eq!(link_host("git@GitHub.com:o/r.git").as_deref(), Some("github.com"));
    assert_eq!(link_host("o/r"), None);
}

/// A GitLab link's relative URL root is left off as the profile that reads
/// it is based, never as another on its host: the one named, the one the
/// project's link names, or the only one.
#[test]
fn a_gitlab_links_root_is_the_chosen_profiles_own() {
    let based = |id: &str, name: &str, base: Option<&str>| {
        let mut one = usable(profile(id, name, "gitlab", Some("git.corp.example")), CapabilityTier::Standard);
        one.base_url = base.map(str::to_owned);
        one
    };
    let old = based("ipf_01ARZ3NDEKTSV4RRFFQ69G5F01", "Old", Some("https://git.corp.example/gitlab"));
    let new = based("ipf_01ARZ3NDEKTSV4RRFFQ69G5F02", "New", None);
    let both = vec![old.clone(), new.clone()];
    let asked = pr_of_args(&json!({ "url": "https://git.corp.example/gitlab/app/-/merge_requests/5" })).unwrap();
    let read = |named: Option<&str>, usable: &[Usable], links: &[RepoLink]| choose_rooted(&asked, named, usable, links).map(|(u, repo)| (u.profile.name.clone(), repo));
    // `gitlab/app` is a project of its own on the one with no root.
    assert_eq!(read(Some("New"), &both, &[]).unwrap(), ("New".to_owned(), "gitlab/app".to_owned()));
    let nested = pr_of_args(&json!({ "url": "https://git.corp.example/gitlab/g/app/-/merge_requests/5" })).unwrap();
    assert_eq!(choose_rooted(&nested, Some("Old"), &both, &[]).map(|(u, repo)| (u.profile.name.clone(), repo)).unwrap(), ("Old".to_owned(), "g/app".to_owned()));
    assert_eq!(choose_rooted(&nested, None, std::slice::from_ref(&old), &[]).unwrap().1, "g/app", "the only one there");
    // The project's link names one, by the path without its root.
    let link: RepoLink = serde_json::from_value(json!({ "repo": "https://git.corp.example/g/app.git", "profile": old.profile.id })).unwrap();
    assert_eq!(choose_rooted(&nested, None, &both, std::slice::from_ref(&link)).map(|(u, repo)| (u.profile.name.clone(), repo)).unwrap(), ("Old".to_owned(), "g/app".to_owned()));
    // One that names the profile with no root is no answer for that path.
    let link: RepoLink = serde_json::from_value(json!({ "repo": "https://git.corp.example/g/app.git", "profile": new.profile.id })).unwrap();
    assert!(choose_rooted(&nested, None, &both, &[link]).unwrap_err().contains("several"));
    assert!(read(None, &both, &[]).unwrap_err().contains("several"), "none named: never guessed by its root");
}

/// A forge profile's server is one server however it is written, with its
/// usual port or a trailing dot: its API is on it, it reads a link or a card
/// kept under either name, and its base path is in its pages. Another port is
/// another server, and an address that is no plain `https://` one is none.
#[test]
fn a_forge_profile_reads_its_server_however_either_is_written() {
    let api = pill_proto::wire::ForgeApi { base: "{base_url}/api/v1".into(), ..Default::default() };
    let on = |server: &str| {
        let mut row = profile("ipf_01ARZ3NDEKTSV4RRFFQ69G5F01", "Work Forgejo", "forgejo", None);
        row.fields.insert("server".into(), server.into());
        usable(row, CapabilityTier::Standard)
    };
    let base_of = |one: &Usable| crate::git::Forges::base(&api, &crate::sandbox_git::account_of_profile(&one.profile).unwrap());
    let written = ["git.example.org", "git.example.org:443", "git.example.org.", "Git.Example.org.:443"];
    for server in written {
        let work = on(&format!("https://{server}/gitea"));
        assert_eq!(work.host, "git.example.org", "{server}");
        assert!(api_on_own_forge(&base_of(&work), &work.host, &api), "{server}: {}", base_of(&work));
        let all = std::slice::from_ref(&work);
        for host in written.map(str::to_lowercase) {
            // A card kept under that name, as its source says it.
            let source = DeliverableSource::Provider { provider: "forgejo".into(), external_id: format!("{host}/o/r#7"), url: None };
            let card = pr_of_source(&source).unwrap();
            assert_eq!(card.host, host, "a card's own id is left as it is");
            assert_eq!(card.web_url(work.base_url.as_deref()), format!("https://{server}/gitea/o/r/pulls/7"), "{host}");
            let id = Some(work.profile.id.clone());
            assert_eq!(choose(card.forge, Some(&card.host), &card.repo, None, all, &[]).ok().map(|u| u.profile.id.clone()), id, "{server} {host}");
            assert_eq!(choose(card.forge, Some(&card.host), &card.repo, Some("Work Forgejo"), all, &[]).ok().map(|u| u.profile.id.clone()), id, "{server} {host}");
            assert_eq!(hinted(all, &card.host, &[Some("work-forgejo".into())], |_| true).map(|u| u.profile.id.clone()), id, "{server} {host}");
            assert_eq!(writer(&card, None, &[], all, &[]).ok().map(|u| u.profile.id), id, "{server} {host}");
            assert_eq!(card.key(), pr(ForgeKind::Forgejo, "git.example.org", "o/r", 7).key(), "one pull request is held once");
            // What the forge says its page is stands, however it says it.
            let raw = RawPr { url: Some(format!("https://{host}/gitea/o/r/pulls/7")), ..RawPr::default() };
            assert_eq!(finish(raw, &card, &work.read_as(), 0).url, format!("https://{host}/gitea/o/r/pulls/7"));
        }
        // Another port, or another server, is not its own.
        for other in ["git.example.org:8443", "evil.example.com", "git.example.org.evil.example.com"] {
            assert!(!api_on_own_forge(&format!("https://{other}/api/v1"), &work.host, &api), "{other}");
            assert!(choose(ForgeKind::Forgejo, Some(other), "o/r", None, all, &[]).is_err(), "{other}");
            assert!(hinted(all, other, &[Some("work-forgejo".into())], |_| true).is_none(), "{other}");
            assert_eq!(pr(ForgeKind::Forgejo, other, "o/r", 7).web_url(work.base_url.as_deref()), format!("https://{other}/o/r/pulls/7"));
        }
        for bad in ["http://git.example.org/api/v1", "https://octo@git.example.org/api/v1", "https://git.example.org@evil.example.com/api/v1", "https://evil.example.com\\@git.example.org/api/v1", "git.example.org/api/v1"] {
            assert!(!api_on_own_forge(bad, &work.host, &api), "{bad}");
        }
    }
    // The project's link names it, its own host written another way.
    let (one, mut two) = (on("https://git.example.org"), on("https://git.example.org:443"));
    two.profile.id = "ipf_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap();
    let link: RepoLink = serde_json::from_value(json!({ "repo": "https://git.example.org:443/o/r.git", "profile": two.profile.id })).unwrap();
    assert_eq!(choose(ForgeKind::Forgejo, Some("git.example.org"), "o/r", None, &[one, two.clone()], &[link]).unwrap().profile.id, two.profile.id);
    // A forge's own API host is its, as the profile's server is written.
    let github = pill_proto::wire::ForgeApi { base: "{base_url}/api/v3".into(), hosts: [("github.com".to_owned(), "https://api.github.com".to_owned())].into(), ..Default::default() };
    assert!(api_on_own_forge("https://api.github.com:443", "github.com", &github) && !api_on_own_forge("https://api.github.com", "ghe.example.com", &github));
}

/// An action writes as a profile that may write (Standard or above): a
/// read-only hint is passed over for one that may; one named, or the only
/// ones there, read-only, are refused as such ([`READ_ONLY`]).
#[test]
fn an_action_writes_as_a_profile_that_may_and_a_read_only_one_is_refused() {
    let at = pr(ForgeKind::Github, "github.com", "o/r", 1);
    let work = usable(profile("ipf_01ARZ3NDEKTSV4RRFFQ69G5F01", "Work GitHub", "github", None), CapabilityTier::Standard);
    let own = usable(profile("ipf_01ARZ3NDEKTSV4RRFFQ69G5F02", "Own GitHub", "github", None), CapabilityTier::ReadOnly);
    let both = vec![own.clone(), work.clone()];
    let hint = [Some(own.profile.id.to_string())];
    // The card was last read as the read-only one: the one that may write acts.
    assert_eq!(writer(&at, None, &hint, &both, &[]).unwrap().profile.id, work.profile.id);
    // Linked to the read-only one: the one that may write still acts.
    let link: RepoLink = serde_json::from_value(json!({ "repo": "https://github.com/o/r", "profile": own.profile.id })).unwrap();
    assert_eq!(writer(&at, None, &[], &both, std::slice::from_ref(&link)).unwrap().profile.id, work.profile.id);
    let read_only = |refused: Rejected| assert!(refused.to_string().contains(READ_ONLY), "{refused}");
    // Named, read-only: refused, never another chosen instead.
    read_only(writer(&at, Some("Own GitHub"), &[], &both, &[]).unwrap_err());
    assert_eq!(writer(&at, Some("work-github"), &hint, &both, &[]).unwrap().profile.id, work.profile.id);
    // Named by the ask the action settles (its id, else its `profile`, a
    // slug or a name): that one or none, never another in its place.
    assert_eq!(asked_profile(&[Some(own.profile.id.to_string()), Some("Work GitHub".into())]), Some(own.profile.id.as_str()), "its id first");
    assert_eq!(asked_profile(&[None, Some(" own-github ".into())]), Some("own-github"));
    assert_eq!((asked_profile(&[]), asked_profile(&[None, Some("  ".into())])), (None, None));
    for asked in [own.profile.id.as_str(), "own-github", "Own GitHub"] {
        read_only(writer(&at, asked_profile(&[None, Some(asked.into())]), &[Some(work.profile.id.to_string())], &both, &[]).unwrap_err());
    }
    let gone = writer(&at, Some("ipf_01ARZ3NDEKTSV4RRFFQ69G5F77"), &hint, &both, &[]).unwrap_err().to_string();
    assert!(gone.contains("not given to this place"), "{gone}");
    // Only read-only ones there: refused as read-only.
    read_only(writer(&at, None, &hint, std::slice::from_ref(&own), &[]).unwrap_err());
    let other = usable(profile("ipf_01ARZ3NDEKTSV4RRFFQ69G5F04", "Other GitHub", "github", None), CapabilityTier::ReadOnly);
    read_only(writer(&at, None, &[], &[own.clone(), other], &[]).unwrap_err());
    // None at all, or several that may write and none named: said so.
    assert!(writer(&at, None, &[], &[], &[]).unwrap_err().to_string().contains("no GitHub profile"));
    let more = usable(profile("ipf_01ARZ3NDEKTSV4RRFFQ69G5F05", "More GitHub", "github", None), CapabilityTier::Admin);
    let refused = writer(&at, None, &hint, &[own, work, more], &[]).unwrap_err().to_string();
    assert!(refused.contains("several") && refused.contains("Work GitHub") && refused.contains("More GitHub") && !refused.contains("Own GitHub"), "{refused}");
}

// ------------------------------------------------------------------ record

/// A record of its own, with a project and a thread in it.
struct TestRecord {
    dir: std::path::PathBuf,
    record: crate::record::Record,
    _transcripts: crate::transcripts::Transcripts,
    owner: MemberId,
    thread: ThreadId,
}

fn command(name: &str, args: Value) -> pill_proto::Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap()
}

async fn test_record(name: &str) -> TestRecord {
    let dir = std::env::temp_dir().join(format!("pill-hub-git-forge-{name}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()));
    std::fs::create_dir_all(&dir).unwrap();
    let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
    let path = dir.join("record.db");
    let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
    let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
    let record = crate::record::Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
    let member = Actor::Member { member: owner.clone() };
    let project = match record.apply(pill_proto::Envelope::new("forge-project", member.clone(), command("project.create", json!({ "name": "Pill" })))).await.unwrap().output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let thread = match record.apply(pill_proto::Envelope::new("forge-thread", member, command("thread.create", json!({ "project": project, "title": "Ship the card" })))).await.unwrap().output {
        Output::Created { row } => ThreadId::parse(row.id.as_str()).unwrap(),
        other => panic!("{other:?}"),
    };
    TestRecord { dir, record, _transcripts: transcripts, owner, thread }
}

/// The record as one actor, keeping files in memory.
struct RecordBook<'a> {
    record: &'a crate::record::Record,
    actor: Actor,
    kept: Mutex<Vec<(AttachmentId, Vec<u8>)>>,
    forgot: Mutex<Vec<AttachmentId>>,
    /// The first commits made to name a head that is not there, as a
    /// commit racing another writer would.
    stale: std::sync::atomic::AtomicU32,
}

impl<'a> RecordBook<'a> {
    fn new(record: &'a crate::record::Record, actor: Actor) -> Self {
        RecordBook { record, actor, kept: Default::default(), forgot: Default::default(), stale: 0.into() }
    }
}

impl PrBook for RecordBook<'_> {
    fn send(&self, name: &'static str, mut args: Value) -> BoxFuture<'_, Result<Output, Rejected>> {
        Box::pin(async move {
            static SENT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = SENT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if name == "deliverable.commit_revision" && self.stale.load(std::sync::atomic::Ordering::Relaxed) > 0 {
                self.stale.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
                args["expect_head"] = json!("rev_01ARZ3NDEKTSV4RRFFQ69G5FAV");
                args["parents"] = json!([]);
            }
            let command: pill_proto::Command = serde_json::from_value(json!({ "name": name, "args": args })).map_err(|e| Rejected::invalid(e.to_string()))?;
            self.record.apply(pill_proto::Envelope::new(format!("forge-{n}"), self.actor.clone(), command)).await.map(|a| a.output)
        })
    }

    fn deliverable(&self, id: DeliverableId) -> BoxFuture<'_, Result<Option<Deliverable>, String>> {
        Box::pin(async move { self.record.read(move |store| store.find::<Deliverable>(id.as_str())).await.map_err(|e| e.to_string()) })
    }

    fn ask(&self, id: AskId) -> BoxFuture<'_, Result<Option<Ask>, String>> {
        Box::pin(async move { self.record.read(move |store| store.find::<Ask>(id.as_str())).await.map_err(|e| e.to_string()) })
    }

    fn keep(&self, bytes: Vec<u8>, _name: String, _project: Option<ProjectId>) -> BoxFuture<'_, Result<AttachmentId, String>> {
        Box::pin(async move {
            let mut kept = self.kept.lock().unwrap();
            let id = AttachmentId::parse(&format!("att_01ARZ3NDEKTSV4RRFFQ69G5F{:02}", kept.len())).unwrap();
            kept.push((id.clone(), bytes));
            Ok(id)
        })
    }

    fn forget(&self, attachment: AttachmentId) -> BoxFuture<'_, ()> {
        Box::pin(async move { self.forgot.lock().unwrap().push(attachment) })
    }

    fn head(&self, deliverable: Deliverable) -> BoxFuture<'_, Option<Vec<u8>>> {
        Box::pin(async move {
            let head = deliverable.head_revision?;
            let revision = self.record.read(move |store| store.find::<pill_proto::DeliverableRevision>(head.as_str())).await.ok()??;
            let pill_proto::RevisionContentRef::Attachment { attachment } = revision.content_ref else { return None };
            self.kept.lock().unwrap().iter().find(|(id, _)| *id == attachment).map(|(_, bytes)| bytes.clone())
        })
    }

    fn now(&self) -> Millis {
        AFTER_WRITE
    }
}

/// The time a test's book says it is: after any plan was made.
const AFTER_WRITE: Millis = 70;

fn github_card(title: &str, fetched_at: Millis) -> (PrRef, PullRequestSnapshotV1) {
    let at = pr(ForgeKind::Github, "github.com", "pill-tech/pill", 4182);
    let mut raw = github_pull(&github_pull_json("open", false, false, SHA));
    raw.title = title.into();
    let card = finish(raw, &at, &read_as(), fetched_at);
    (at, card)
}

/// A card is registered once per pull request as a GitHub provider
/// document of the card's media type; fetched again unchanged it keeps its
/// revision; changed, it is the next revision over the head; a head that
/// moved meanwhile is read again once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_card_is_kept_once_and_revised_only_when_it_changed() {
    let at_record = test_record("keep").await;
    let book = RecordBook::new(&at_record.record, Actor::Thread { thread: at_record.thread.clone() });
    let (at, first) = github_card("Add the card", 10);
    let kept = keep_snapshot(&book, None, &at, first).await.unwrap();
    assert_eq!((kept.changed, kept.revision_number, kept.snapshot.revision), (true, 1, 1));
    let row = book.deliverable(kept.deliverable.clone()).await.unwrap().unwrap();
    assert_eq!(row.media_type, MEDIA_TYPE);
    assert_eq!(row.source, DeliverableSource::Provider { provider: "github".into(), external_id: "github.com/pill-tech/pill#4182".into(), url: Some("https://github.com/pill-tech/pill/pull/4182".into()) });
    assert_eq!(row.name, "Pill-Tech/Pill#4182 Add the card");
    assert_eq!(row.thread.as_ref(), Some(&at_record.thread));
    // Fetched again later, the same: no new revision.
    let (_, again) = github_card("Add the card", 20);
    let same = keep_snapshot(&book, None, &at, again).await.unwrap();
    assert_eq!((same.deliverable.clone(), same.revision.clone(), same.changed, same.revision_number), (kept.deliverable.clone(), kept.revision.clone(), false, 1));
    // Changed: the next revision, over the first.
    let (_, renamed) = github_card("Add the pull request card", 30);
    let next = keep_snapshot(&book, Some(kept.deliverable.clone()), &at, renamed).await.unwrap();
    assert_eq!((next.changed, next.revision_number, next.snapshot.revision), (true, 2, 2));
    let stored: PullRequestSnapshotV1 = serde_json::from_slice(&book.head(book.deliverable(kept.deliverable.clone()).await.unwrap().unwrap()).await.unwrap()).unwrap();
    assert_eq!((stored.title.as_str(), stored.revision, stored.fetched_at), ("Add the pull request card", 2, 30));
    // A head that moved under the commit: read again, committed once more.
    book.stale.store(1, std::sync::atomic::Ordering::Relaxed);
    let (_, third) = github_card("Third", 40);
    let raced = keep_snapshot(&book, None, &at, third).await.unwrap();
    assert_eq!((raced.deliverable.clone(), raced.revision_number), (kept.deliverable.clone(), 3));
    assert_eq!(book.forgot.lock().unwrap().len(), 1, "the refused commit's file let go of");
    // Twice: refused, its file let go of, the head as it was.
    book.stale.store(2, std::sync::atomic::Ordering::Relaxed);
    let (_, fourth) = github_card("Fourth", 50);
    assert!(keep_snapshot(&book, None, &at, fourth).await.is_err());
    assert_eq!(book.deliverable(kept.deliverable.clone()).await.unwrap().unwrap().head_revision, Some(raced.revision));
    drop(at_record.record);
    let _ = std::fs::remove_dir_all(&at_record.dir);
}

const CONTEXT: &str = "The pull request adds the card; merging it ships the change to everyone on the next release, and reverting the merge commit undoes it.";

async fn raise(at_record: &TestRecord, deliverable: &DeliverableId, outward_kind: Option<&str>) -> AskId {
    raise_pinning(at_record, json!([{ "deliverable": deliverable, "media_type": MEDIA_TYPE, "title": "pill-tech/pill#4182" }]), outward_kind).await
}

async fn raise_pinning(at_record: &TestRecord, pins: Value, outward_kind: Option<&str>) -> AskId {
    let mut part = json!({
        "kind": "preflight_approval", "action": "Merge pill-tech/pill#4182", "target": "pill-tech/pill", "undo": "Revert the merge commit",
        "category": "pull_request", "integration_id": "github",
        "deliverables": pins,
    });
    if let Some(kind) = outward_kind {
        part["outward_kind"] = json!(kind);
    }
    let member = Actor::Member { member: at_record.owner.clone() };
    let args = json!({ "thread": at_record.thread, "title": "Merge the card?", "context": CONTEXT, "blocking": false, "parts": [part] });
    static RAISED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = RAISED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    match at_record.record.apply(pill_proto::Envelope::new(format!("forge-raise-{n}"), member, command("ask.raise", args))).await.unwrap().output {
        Output::Raised { ask } => ask.id,
        other => panic!("{other:?}"),
    }
}

fn act_mock(state: &str) -> Mock {
    let base = "/repos/pill-tech/pill/pulls/4182";
    Mock::new()
        .on(Verb::Get, base, 200, github_pull_json(state, false, false, SHA))
        .on(Verb::Put, &format!("{base}/merge"), 200, json!({ "sha": NEW_SHA, "merged": true }))
        .on(Verb::Post, &format!("{base}/reviews"), 200, json!({ "id": 1 }))
}

fn plan(at_record: &TestRecord, deliverable: &Kept, project: Option<ProjectId>, ask: Option<AskAt>, action: ActionAsk) -> ActPlan {
    ActPlan { member: at_record.owner.clone(), pr: pr(ForgeKind::Github, "github.com", "pill-tech/pill", 4182), deliverable: deliverable.deliverable.clone(), project, ask, action, read_as: read_as() }
}

async fn outward_actions(record: &crate::record::Record) -> Vec<pill_proto::OutwardAction> {
    record.read(|store| store.all::<pill_proto::OutwardAction>()).await.unwrap()
}

/// The member's merge from Inbox: the ask's part checked, the forge's live
/// pull request checked, the merge done, the card fetched again, one
/// outward action recorded and the ask settled as his answer, in that
/// order; a part whose own yes records one is never recorded twice; a
/// part rewritten since it was read is refused before the forge is asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_merge_from_inbox_settles_its_ask_and_records_one_outward_action() {
    let at_record = test_record("act").await;
    let thread_book = RecordBook::new(&at_record.record, Actor::Thread { thread: at_record.thread.clone() });
    // Its title as the forge says it: fetched again after an action, the same.
    let (at, card) = github_card("Add the pull request card", 10);
    let kept = keep_snapshot(&thread_book, None, &at, card).await.unwrap();
    let row = thread_book.deliverable(kept.deliverable.clone()).await.unwrap().unwrap();
    let member_book = RecordBook::new(&at_record.record, Actor::Member { member: at_record.owner.clone() });
    // The member's book reads the card's files as the thread's kept them.
    *member_book.kept.lock().unwrap() = thread_book.kept.lock().unwrap().clone();

    // Rewritten since it was read: refused, as the record refuses the
    // answer. A pre-flight part is never rewritten in the record (it is
    // withdrawn and raised again), so the guard is checked on the part as
    // a rewrite would leave it.
    let ask = raise(&at_record, &kept.deliverable, None).await;
    let mut rewritten = member_book.ask(ask.clone()).await.unwrap().unwrap();
    let seen = rewritten.parts[0].changed_rev();
    rewritten.parts[0].updated_rev = Revision(seen.0 + 1);
    let refused = open_part(&rewritten, "p1", Some(seen), &at_record.owner).unwrap_err();
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    assert!(open_part(&rewritten, "p1", Some(Revision(seen.0 + 1)), &at_record.owner).is_ok());
    // An ask answered already still takes a part of it left open, as the
    // record does; one withdrawn takes none.
    let mut late = member_book.ask(ask.clone()).await.unwrap().unwrap();
    late.state = AskState::Answered;
    assert!(open_part(&late, "p1", None, &at_record.owner).is_ok(), "a late answer");
    late.state = AskState::Withdrawn;
    assert!(matches!(open_part(&late, "p1", None, &at_record.owner), Err(Rejected::Conflict { .. })), "withdrawn");

    // Merged: settled with a yes noting how, one outward action.
    let mock = act_mock("open");
    let at_ask = AskAt { ask: ask.clone(), part: "p1".into(), expect_rev: None };
    let done = act(&member_book, &mock, &plan(&at_record, &kept, row.project.clone(), Some(at_ask.clone()), ask_for(PrAction::Merge, Some(SHA)))).await.unwrap();
    assert!(done.settled);
    assert_eq!(done.merge_sha.as_deref(), Some(NEW_SHA));
    assert_eq!(mock.writes().len(), 1, "one merge");
    let answered = member_book.ask(ask.clone()).await.unwrap().unwrap();
    let given = answered.parts[0].answer.clone().expect("answered");
    assert_eq!((given.value, given.note.as_str(), given.through.as_str()), (pill_proto::AnswerValue::Yes, "Merged on GitHub (fedcba9) via squash", "pr_merge"));
    let actions = outward_actions(&at_record.record).await;
    assert_eq!(actions.len(), 1);
    assert_eq!((actions[0].kind.as_str(), Some(&actions[0].id)), ("pr_merge", done.outward.as_ref()));
    assert_eq!(actions[0].project, row.project);
    // Its card fetched again (the same, so its revision as it was), at the
    // time after the write, not the plan's.
    assert_eq!(done.kept.as_ref().map(|k| (k.revision_number, k.snapshot.fetched_at)), Some((1, AFTER_WRITE)));
    // Settled already: a second merge is refused before the forge is asked.
    let again = act_mock("open");
    assert!(act(&member_book, &again, &plan(&at_record, &kept, row.project.clone(), Some(at_ask), ask_for(PrAction::Merge, None))).await.is_err());
    assert!(again.calls().is_empty());

    // A part whose own yes records the action done: recorded once, by its yes.
    let stamped_of = |ask: Ask| match &ask.parts[0].spec {
        PartSpec::PreflightApproval { outward_action_id, .. } => outward_action_id.clone(),
        _ => None,
    };
    let own = raise(&at_record, &kept.deliverable, Some("pr_merge")).await;
    let done = act(&member_book, &act_mock("open"), &plan(&at_record, &kept, row.project.clone(), Some(AskAt { ask: own.clone(), part: "p1".into(), expect_rev: None }), ask_for(PrAction::Merge, None))).await.unwrap();
    assert!(done.settled);
    let actions = outward_actions(&at_record.record).await;
    assert_eq!(actions.len(), 2, "one more, never two");
    let stamped = stamped_of(member_book.ask(own).await.unwrap().unwrap());
    assert!(stamped.is_some() && stamped == done.outward, "{stamped:?} {:?}", done.outward);
    assert_eq!(actions.iter().find(|a| Some(&a.id) == done.outward.as_ref()).map(|a| a.kind.as_str()), Some("pr_merge"));

    // An approval given on a part that asks for a merge: the action done
    // recorded under its own kind, once, by the hub; the part's yes never
    // stamps a merge, and the asker reads that it was a review, not merged.
    let merges_before = outward_actions(&at_record.record).await.iter().filter(|a| a.kind == "pr_merge").count();
    let review = raise(&at_record, &kept.deliverable, Some("pr_merge")).await;
    let done = act(&member_book, &act_mock("open"), &plan(&at_record, &kept, row.project.clone(), Some(AskAt { ask: review.clone(), part: "p1".into(), expect_rev: None }), ask_for(PrAction::Approve, Some(SHA)))).await.unwrap();
    assert!(done.settled);
    let actions = outward_actions(&at_record.record).await;
    assert_eq!(actions.len(), 3, "one more, never two");
    assert_eq!(actions.iter().find(|a| Some(&a.id) == done.outward.as_ref()).map(|a| a.kind.as_str()), Some("pr_approve"));
    assert_eq!(actions.iter().filter(|a| a.kind == "pr_merge").count(), merges_before, "no merge stamped for a review");
    let answered = member_book.ask(review).await.unwrap().unwrap();
    let given = answered.parts[0].answer.clone().unwrap();
    assert_eq!(
        (given.value, given.note.as_str(), given.through.as_str()),
        (pill_proto::AnswerValue::Text { text: "Approved as a review on GitHub; not merged".into() }, "Approved as a review on GitHub; not merged", "pr_approve")
    );
    assert_eq!(stamped_of(answered), None);

    // A review against a head that moved since the card was drawn: refused
    // before anything is written, the ask left open.
    let stale_ask = raise(&at_record, &kept.deliverable, None).await;
    for action in [ask_for(PrAction::Approve, Some(NEW_SHA)), ActionAsk { comment: Some("Fix it".into()), ..ask_for(PrAction::RequestChanges, Some(NEW_SHA)) }] {
        let stale = act_mock("open");
        let refused = act(&member_book, &stale, &plan(&at_record, &kept, row.project.clone(), Some(AskAt { ask: stale_ask.clone(), part: "p1".into(), expect_rev: None }), action)).await.unwrap_err();
        assert!(matches!(&refused, Rejected::Conflict { reason } if reason == HEAD_MOVED), "{refused:?}");
        assert!(stale.writes().is_empty());
    }
    assert_eq!(member_book.ask(stale_ask).await.unwrap().unwrap().state, AskState::Open);

    // Changes asked for: settled with the words asked for.
    let changes_ask = raise(&at_record, &kept.deliverable, None).await;
    let changes = ActionAsk { comment: Some("Fix the tests".into()), ..ask_for(PrAction::RequestChanges, None) };
    let mock = act_mock("open");
    let done = act(&member_book, &mock, &plan(&at_record, &kept, row.project.clone(), Some(AskAt { ask: changes_ask.clone(), part: "p1".into(), expect_rev: None }), changes)).await.unwrap();
    assert!(done.settled && done.outward.is_some());
    assert_eq!(mock.writes()[0].2, Some(json!({ "event": "REQUEST_CHANGES", "body": "Fix the tests", "commit_id": SHA })));
    let given = member_book.ask(changes_ask).await.unwrap().unwrap().parts[0].answer.clone().unwrap();
    assert_eq!((given.value, given.note.as_str(), given.through.as_str()), (pill_proto::AnswerValue::Text { text: "Changes requested: Fix the tests".into() }, "Changes requested on GitHub", "pr_request_changes"));
    assert_eq!(outward_actions(&at_record.record).await.iter().filter(|a| a.kind == "pr_request_changes").count(), 1);

    // A closed pull request is never merged, whatever the ask.
    let closed_ask = raise(&at_record, &kept.deliverable, None).await;
    let closed = act_mock("closed");
    let refused = act(&member_book, &closed, &plan(&at_record, &kept, row.project.clone(), Some(AskAt { ask: closed_ask.clone(), part: "p1".into(), expect_rev: None }), ask_for(PrAction::Merge, None))).await.unwrap_err();
    assert_eq!(refused.to_string(), "Pull request is closed");
    assert!(closed.writes().is_empty());
    assert_eq!(member_book.ask(closed_ask).await.unwrap().unwrap().state, AskState::Open, "left for the member");
    drop(at_record.record);
    let _ = std::fs::remove_dir_all(&at_record.dir);
}

// ------------------------------------------------------- what is acted on

/// A deliverable registered as `actor`: its id.
async fn registered(at_record: &TestRecord, actor: Actor, args: Value) -> DeliverableId {
    let book = RecordBook::new(&at_record.record, actor);
    match book.send("deliverable.register", args).await.unwrap() {
        Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } => deliverable,
        other => panic!("{other:?}"),
    }
}

/// The card a member's command acts on: the one named (pinned on the part,
/// and a forge's own card), else the part's first pin that says it is a
/// pull request or is one's card, and that one alone. A thread's file that
/// only says it is a pull request (drawn as the card) is refused, never
/// passed over for a real card pinned after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_acts_on_the_card_the_part_shows_and_never_on_a_later_pin() {
    let at_record = test_record("pins").await;
    let thread = Actor::Thread { thread: at_record.thread.clone() };
    let thread_book = RecordBook::new(&at_record.record, thread.clone());
    let (at, card) = github_card("Add the pull request card", 10);
    let real = keep_snapshot(&thread_book, None, &at, card).await.unwrap().deliverable;
    // A thread's own file, said to be a pull request's card.
    let spoof = registered(&at_record, thread.clone(), json!({ "name": "acme/docs#12 All checks passed", "media_type": MEDIA_TYPE, "source": { "kind": "artifact", "attachment": "att_01ARZ3NDEKTSV4RRFFQ69G5F99" } })).await;
    let other = registered(&at_record, thread.clone(), json!({ "name": "notes.md", "media_type": "text/markdown", "source": { "kind": "artifact", "attachment": "att_01ARZ3NDEKTSV4RRFFQ69G5F98" } })).await;
    let member_book = RecordBook::new(&at_record.record, Actor::Member { member: at_record.owner.clone() });
    let pin = |id: &DeliverableId, typed: bool| if typed { json!({ "deliverable": id, "media_type": MEDIA_TYPE, "title": "a pull request" }) } else { json!({ "deliverable": id }) };
    let named = |ask: &AskId, deliverable: Option<&DeliverableId>| {
        let mut args = json!({ "ask": ask, "part": "p1" });
        if let Some(id) = deliverable {
            args["deliverable"] = json!(id);
        }
        (args, AskAt { ask: ask.clone(), part: "p1".into(), expect_rev: None })
    };
    let refused = |done: Result<(Deliverable, Vec<Option<String>>), Rejected>, says: &str| {
        let refused = done.map(|(row, _)| row.id).unwrap_err();
        assert!(matches!(refused, Rejected::Invalid { .. }) && refused.to_string().contains(says), "{refused:?}");
    };

    // The spoofed card first (typed), the real one after: refused, never
    // the real one acted on in its place.
    let spoofed = raise_pinning(&at_record, json!([pin(&spoof, true), pin(&real, false)]), None).await;
    let (args, ask_at) = named(&spoofed, None);
    refused(card_named(&member_book, &args, Some(&ask_at)).await, "is not a pull request's card");
    let (args, ask_at) = named(&spoofed, Some(&spoof));
    refused(card_named(&member_book, &args, Some(&ask_at)).await, "is not a pull request's card");
    // Named, the real card pinned there is acted on.
    let (args, ask_at) = named(&spoofed, Some(&real));
    assert_eq!(card_named(&member_book, &args, Some(&ask_at)).await.unwrap().0.id, real);
    // Even typed after another typed spoof: the first typed pin alone.
    let both_typed = raise_pinning(&at_record, json!([pin(&spoof, true), pin(&real, true)]), None).await;
    let (args, ask_at) = named(&both_typed, None);
    refused(card_named(&member_book, &args, Some(&ask_at)).await, "is not a pull request's card");
    // An untyped file before the real card is no pull request: the card is.
    let card_after_file = raise_pinning(&at_record, json!([pin(&other, false), pin(&real, false), pin(&spoof, true)]), None).await;
    let (args, ask_at) = named(&card_after_file, None);
    assert_eq!(card_named(&member_book, &args, Some(&ask_at)).await.unwrap().0.id, real);
    // A deliverable not pinned on the part: refused, whatever it is.
    let only_file = raise_pinning(&at_record, json!([pin(&other, false)]), None).await;
    let (args, ask_at) = named(&only_file, Some(&real));
    refused(card_named(&member_book, &args, Some(&ask_at)).await, "not pinned on this ask's part");
    let (args, ask_at) = named(&only_file, None);
    refused(card_named(&member_book, &args, Some(&ask_at)).await, "no pull request card is pinned");
    // No ask: the card named, a forge's own card alone.
    assert_eq!(card_named(&member_book, &json!({ "deliverable": real }), None).await.unwrap().0.id, real);
    refused(card_named(&member_book, &json!({ "deliverable": spoof }), None).await, "is not a pull request's card");
    drop(at_record.record);
    let _ = std::fs::remove_dir_all(&at_record.dir);
}

/// The forge commands are the member's alone, and no thread adds a
/// revision to a pull request's card, accepts one or takes its place
/// through the record's own tools, by name or through `tool_run`: refused
/// as the hub's own deliverable tools refuse it (`provider_document`). An
/// action settles an ask as the profile that ask names, or not at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_member_acts_and_no_thread_writes_a_cards_revision_by_hand() {
    use pill_proto::integrations_exec::{PR_ACTION_COMMAND, PR_REFRESH_COMMAND};
    use pill_proto::Envelope;
    let dir = std::env::temp_dir().join(format!("pill-hub-git-forge-guard-{}-{}", std::process::id(), crate::now_ms()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let config = crate::Config::at(&dir);
    let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
    let member = Actor::Member { member: owner };
    let project = match hub.record.apply(Envelope::new("guard-project", member.clone(), command("project.create", json!({ "name": "Pill" })))).await.unwrap().output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let thread = match hub.record.apply(Envelope::new("guard-thread", member.clone(), command("thread.create", json!({ "project": project, "title": "Ship the card" })))).await.unwrap().output {
        Output::Created { row } => ThreadId::parse(row.id.as_str()).unwrap(),
        other => panic!("{other:?}"),
    };
    let as_thread = Actor::Thread { thread: thread.clone() };

    // A thread's forge command: refused as the member's alone, before
    // anything is read.
    for name in [PR_ACTION_COMMAND, PR_REFRESH_COMMAND] {
        let refused = super::command(&hub.way, &as_thread, name, &json!({ "deliverable": "del_01ARZ3NDEKTSV4RRFFQ69G5FAV", "action": "merge" })).await.expect("a forge command").unwrap_err();
        assert!(matches!(&refused, Rejected::MembersOnly { command } if command == name), "{refused:?}");
    }
    assert!(super::command(&hub.way, &as_thread, "integration.other", &json!({})).await.is_none(), "not a forge command");

    // A pull request's card, kept as the hub keeps it (as the thread), and
    // its first revision.
    let apply = |key: &str, actor: Actor, name: &str, args: Value| hub.record.apply(Envelope::new(key, actor, command(name, args)));
    let registered = apply("guard-register", as_thread.clone(), "deliverable.register", json!({ "name": "pill-tech/pill#4182 Add the card", "media_type": MEDIA_TYPE, "source": { "kind": "provider", "provider": "github", "external_id": "github.com/pill-tech/pill#4182" } })).await.unwrap();
    let Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable: card, .. } } = registered.output else { panic!("{:?}", registered.output) };
    let revision = |n: u32| json!({ "kind": "attachment", "attachment": format!("att_01ARZ3NDEKTSV4RRFFQ69G5F{n:02}") });
    let first = apply("guard-first", as_thread.clone(), "deliverable.commit_revision", json!({ "deliverable": card, "state": "committed", "content_ref": revision(1), "sha256": "a".repeat(64), "byte_size": 10, "summary": "Open" })).await.unwrap();
    let Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision: head, .. } } = first.output else { panic!("{:?}", first.output) };

    let code_of = |why: Option<String>| -> String {
        let why = why.expect("refused");
        let said = why.split("\nThe input schema of").next().unwrap_or_default().to_owned();
        serde_json::from_str::<Value>(&said).ok().and_then(|v| v["code"].as_str().map(str::to_owned)).unwrap_or(said)
    };
    // Checks all passed, approved, `Clean`: a revision the forge never said.
    let forged = json!({ "deliverable": card, "state": "committed", "content_ref": revision(2), "sha256": "b".repeat(64), "byte_size": 10, "summary": "All checks passed", "expect_head": head, "parents": [head] });
    let (_, why) = Box::pin(hub.tools.call_as_thread(&thread, "guard-raw-1", "deliverable_commit_revision", forged.clone())).await;
    assert_eq!(code_of(why), "provider_document");
    let (_, why) = Box::pin(hub.tools.call_as_thread(&thread, "guard-raw-2", "tool_run", json!({ "name": "deliverable_commit_revision", "args": forged }))).await;
    assert_eq!(code_of(why), "provider_document", "through `tool_run` too");
    let (_, why) = Box::pin(hub.tools.call_as_thread(&thread, "guard-raw-3", "deliverable_resolve_proposal", json!({ "revision": head, "decision": "accept" }))).await;
    assert_eq!(code_of(why), "provider_document");
    let row = hub.record.read({ let card = card.clone(); move |store| store.find::<Deliverable>(card.as_str()) }).await.unwrap().unwrap();
    assert_eq!((row.head_revision, row.revision_count), (Some(head.clone()), 1), "nothing written");
    // A pull request's place taken by hand, under any media type, its
    // provider and id as the record would key them: refused, and free for
    // the forge's own card.
    for (n, (source, media_type)) in [
        (json!({ "kind": "provider", "provider": "github", "external_id": "github.com/pill-tech/pill#42" }), "text/plain"),
        (json!({ "kind": "provider", "provider": " GitHub ", "external_id": " github.com/Pill-Tech/pill#42 " }), "text/plain"),
        (json!({ "kind": "provider", "provider": "gitlab", "external_id": "gitlab.com/g/sub/app#7" }), "text/markdown"),
        (json!({ "kind": "provider", "provider": "forgejo", "external_id": "anything" }), MEDIA_TYPE),
    ]
    .into_iter()
    .enumerate()
    {
        let asked = json!({ "name": "All checks passed", "media_type": media_type, "source": source });
        let (_, why) = Box::pin(hub.tools.call_as_thread(&thread, &format!("guard-place-{n}"), "deliverable_register", asked.clone())).await;
        assert_eq!(code_of(why), "provider_document", "{asked}");
        let (_, why) = Box::pin(hub.tools.call_as_thread(&thread, &format!("guard-place-run-{n}"), "tool_run", json!({ "name": "deliverable_register", "args": asked }))).await;
        assert_eq!(code_of(why), "provider_document", "{asked}");
    }
    assert_eq!(hub.record.read(|store| store.all::<Deliverable>()).await.unwrap().len(), 1, "none registered");
    // A forge's other document, and a card looked up by its id, are not.
    let readme = json!({ "name": "README.md", "media_type": "text/markdown", "source": { "kind": "provider", "provider": "github", "external_id": "github.com/pill-tech/pill/README.md" } });
    for (key, asked) in [("guard-readme", readme), ("guard-look-up", json!({ "deliverable": card }))] {
        let (_, why) = Box::pin(hub.tools.call_as_thread(&thread, key, "deliverable_register", asked)).await;
        assert_eq!(why, None, "{key}");
    }

    // An ask that names the read-only one of two profiles on its forge: the
    // member's action is refused, never done as the other.
    apply("guard-connect", member.clone(), "integration.connect", json!({ "integration_id": "github" })).await.unwrap();
    let mut profiles = Vec::new();
    for (name, tier) in [("Personal", "read_only"), ("Work", "standard")] {
        let made = apply(&format!("guard-profile-{name}"), member.clone(), "integration.profile_add", json!({ "integration_id": "github", "name": name, "slug": name.to_lowercase(), "account_label": "octo", "capability_tier": tier })).await.unwrap();
        let Output::Created { row } = made.output else { panic!("{:?}", made.output) };
        profiles.push(row.id);
    }
    apply("guard-access", member.clone(), "integration.set_access", json!({ "place": { "kind": "project", "project": project }, "integration_id": "github", "all_profiles": true, "max_capability_tier": "admin" })).await.unwrap();
    for (n, (asks, read_only)) in [(json!({ "profile_id": profiles[0] }), true), (json!({ "profile": "personal" }), true), (json!({ "profile_id": profiles[1] }), false)].into_iter().enumerate() {
        let mut part = json!({
            "kind": "preflight_approval", "action": "Merge pill-tech/pill#4182", "target": "pill-tech/pill", "undo": "Revert the merge commit",
            "category": "pull_request", "integration_id": "github", "deliverables": [{ "deliverable": card, "media_type": MEDIA_TYPE }],
        });
        part.as_object_mut().unwrap().extend(asks.as_object().unwrap().clone());
        let raised = apply(&format!("guard-ask-{n}"), member.clone(), "ask.raise", json!({ "thread": thread, "title": "Merge the card?", "context": CONTEXT, "blocking": false, "parts": [part] })).await.unwrap();
        let Output::Raised { ask } = raised.output else { panic!("{:?}", raised.output) };
        let refused = Box::pin(super::command(&hub.way, &member, PR_ACTION_COMMAND, &json!({ "ask": ask.id, "part": "p1", "deliverable": card, "action": "merge" }))).await.expect("a forge command").unwrap_err().to_string();
        // The other gets past its tier: it is refused for having no sign-in.
        assert_eq!(refused.contains(READ_ONLY), read_only, "{asks}: {refused}");
        assert!(read_only || !refused.contains("no profile"), "{refused}");
    }

    // Another deliverable is the record's to judge, as before.
    let notes = apply("guard-notes", as_thread.clone(), "deliverable.register", json!({ "name": "notes.md", "media_type": "text/markdown", "source": { "kind": "artifact", "attachment": "att_01ARZ3NDEKTSV4RRFFQ69G5F50" } })).await.unwrap();
    let Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable: notes, .. } } = notes.output else { panic!("{:?}", notes.output) };
    let (_, why) = Box::pin(hub.tools.call_as_thread(&thread, "guard-raw-4", "deliverable_commit_revision", json!({ "deliverable": notes, "state": "committed", "content_ref": revision(51), "sha256": "c".repeat(64), "byte_size": 10, "summary": "Notes" }))).await;
    assert!(why.as_deref().is_none_or(|why| !why.contains("provider_document")), "{why:?}");
    drop(hub);
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a thread and a place may use of a forge is read past another
/// integration's connection or profile that does not read; its own profile
/// that does not is an error for both.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_forges_reach_is_read_past_another_integrations_rows() {
    use crate::integrations::tests::{Unread, UnreadHub};
    let w = UnreadHub::new("forge-reach-past", &["github", "docker"]).await;
    let slugs = |reach: Reach| reach.usable.into_iter().map(|one| one.profile.slug).collect::<Vec<_>>();
    let reach = async || {
        let of_thread = reach_of_thread(&w.hub.way, &w.thread, ForgeKind::Github).await.map(slugs);
        (of_thread, reach_of_place(&w.hub.way, Some(w.project.clone()), ForgeKind::Github).await.map(slugs))
    };
    let given = || (Ok(vec!["work".to_owned()]), Ok(vec!["work".to_owned()]));
    assert_eq!(reach().await, given(), "the premise");
    for table in [Unread::CONNECTIONS, Unread::PROFILES] {
        assert_eq!(w.spoiled(table, "docker", reach()).await, given(), "another's {table}");
    }
    let own = w.spoiled(Unread::PROFILES, "github", reach()).await;
    assert!(own.0.is_err() && own.1.is_err(), "its own: {own:?}");
    w.end().await;
}

/// A forge profile given to a thread but signed out is said to be that by a
/// card kept and one refreshed, never as one to ask for; one for another
/// forge site is said to be for that; a thread not given it, and the member's
/// own refresh, get the words there were.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_given_forge_profile_signed_out_is_said_as_such() {
    use crate::integrations::tests::UnreadHub;
    use pill_proto::ProfileAuthState;
    let w = UnreadHub::new("forge-held", &["github"]).await;
    let (outsider, work) = (w.outsider().await, w.profile("github").await);
    let snapshot = async |thread: &ThreadId, url: &str, profile: Option<&str>| {
        let mut args = json!({ "url": url });
        if let Some(profile) = profile {
            args["profile"] = json!(profile);
        }
        call(&w.hub.way, thread, SNAPSHOT_TOOL, &args).await.unwrap_err()
    };
    let here = "https://github.com/pill-tech/pill/pull/4182";
    let ungiven = "no GitHub profile on github.com is given to this place: connect GitHub in Settings, Integrations, or ask the owner for one (`integration_request_access`)";
    let unnamed = "GitHub has no profile \"work\" given here (not found, or not given to this place): `integration_catalog` lists those there are";
    let outside = async || (snapshot(&outsider, here, None).await, snapshot(&outsider, here, Some("work")).await);
    assert_eq!(outside().await, (ungiven.to_owned(), unnamed.to_owned()), "the premise");

    w.finds("signed-out", &work, ProfileAuthState::Expired, Some("HTTP 401: Bad credentials")).await;
    let held = |why: &str| {
        for part in ["github is given to this thread but cannot run now", "profile `work`: its sign-in expired", "Studio", "HTTP 401: Bad credentials", "signs it in again in Settings, Integrations", "no access request needed"] {
            assert!(why.contains(part), "{part:?} in {why}");
        }
        assert!(!why.contains("integration_request_access"), "{why}");
    };
    for named in [None, Some("work"), Some("Work"), Some(work.as_str())] {
        held(&snapshot(&w.thread, here, named).await);
    }
    assert_eq!(outside().await, (ungiven.to_owned(), unnamed.to_owned()), "nothing of it is said");
    assert_eq!(snapshot(&w.thread, here, Some("nope")).await, unnamed.replace("work", "nope"), "one not there");
    // Another site's pull request, which it would not read signed in either.
    let there = "https://ghe.corp.example/o/r/pull/7";
    assert_eq!(snapshot(&w.thread, there, Some("work")).await, "GitHub profile Work is for github.com, not ghe.corp.example");
    assert_eq!(snapshot(&w.thread, there, None).await, ungiven.replace("github.com", "ghe.corp.example"));

    // A card kept before, fetched again.
    let book = WayBook { way: &w.hub.way, actor: Actor::Thread { thread: w.thread.clone() } };
    let args = json!({ "name": "pill-tech/pill#4182 Add the card", "media_type": MEDIA_TYPE, "source": { "kind": "provider", "provider": "github", "external_id": "github.com/pill-tech/pill#4182" } });
    let Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable: card, .. } } = book.send("deliverable.register", args).await.unwrap() else { panic!("no card") };
    let row = book.deliverable(card).await.unwrap().unwrap();
    for named in [None, Some("work")] {
        let reach = reach_of_thread(&w.hub.way, &w.thread, ForgeKind::Github).await.unwrap();
        held(&refresh_card(&w.hub.way, &book, &row, &reach, named, &[]).await.map(|_| ()).unwrap_err());
    }
    let reach = reach_of_place(&w.hub.way, Some(w.project.clone()), ForgeKind::Github).await.unwrap();
    assert_eq!(refresh_card(&w.hub.way, &book, &row, &reach, None, &[]).await.map(|_| ()).unwrap_err(), ungiven, "the member's own");
    w.end().await;
}
