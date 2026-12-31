//! Stories about a wiki of a project of several repositories: a page
//! watches a path in one of them (`owner/name:path`) or in any, a change
//! says which it was in, and a mark made by mistake is withdrawn with
//! `wiki.clear_review`, which is never a check that the page is true.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

const PLAN: &str = "plan/rebuild/start-paths.v1.json";

/// A project of `repos`, and a thread of it.
fn project_of(w: &mut World, repos: &[&str]) -> (ProjectId, Actor) {
    let p = w.project("Exchange");
    let account: GitAccountId = made(&w.ok(
        w.member(),
        Command::GitAccountAdd(GitAccountAdd {
            id: None,
            forge: Forge::Github,
            host: "github.com".into(),
            base_url: None,
            login: "docs-bot".into(),
            sign_in: GitSignIn::App { secret_ref: "git:docs-bot".into(), how: GitAuth::Token },
            token: None,
        }),
    ));
    let repos = repos.iter().map(|repo| RepoLink { repo: (*repo).into(), git_account: Some(account.clone()), profile: None, no_ai_attribution: false }).collect();
    w.ok(w.member(), Command::ProjectSetRepos(ProjectSetRepos { project: p.clone(), repos }));
    let agent = World::agent(&w.thread(Some(&p), "Agent"));
    (p, agent)
}

fn owned(list: &[&str]) -> Vec<String> {
    list.iter().map(|one| (*one).to_owned()).collect()
}

fn watching(p: &ProjectId, slug: &str, watch: &[&str]) -> Command {
    Command::WikiWrite(WikiWrite {
        project: Some(p.clone()),
        slug: slug.into(),
        title: Some(format!("The {slug}")),
        summary: Some(format!("About {slug}")),
        body: format!("All about {slug}."),
        watch_paths: Some(owned(watch)),
        ..Default::default()
    })
}

fn check(repo: Option<&str>, paths: &[&str], commit: Option<&str>) -> Command {
    Command::WikiCheckWatchPaths(WikiCheckWatchPaths { project: None, paths: owned(paths), repo: repo.map(Into::into), commit: commit.map(Into::into) })
}

fn page(w: &World, p: &ProjectId, slug: &str) -> WikiPage {
    w.store.wiki_page_by_slug(p, slug).unwrap().unwrap()
}

/// The marks of each page, by its slug.
fn marks(w: &World, p: &ProjectId, slugs: &[&str]) -> Vec<Vec<String>> {
    slugs
        .iter()
        .map(|slug| {
            let page = page(w, p, slug);
            assert_eq!(page.needs_review, !page.review_paths.is_empty(), "{slug}");
            page.review_paths
        })
        .collect()
}

fn skipped(applied: &Applied) -> String {
    match &applied.output {
        Output::Skipped { reason } => reason.clone(),
        other => panic!("not skipped: {other:?}"),
    }
}

#[test]
fn a_watched_path_keeps_its_repository_by_one_name() {
    let mut w = World::new();
    let (p, agent) = project_of(&mut w, &["acme/api", "acme/web"]);
    let given = ["Acme/API:plan/x.json", "https://github.com/Acme/API.git:/plan/x.json", "git@github.com:acme/web:crates/{hub,record}/src/**", "docs/", "C:/notes"];
    w.ok(agent.clone(), watching(&p, "kept", &given));
    assert_eq!(page(&w, &p, "kept").watch_paths, ["acme/api:plan/x.json", "acme/web:crates/{hub,record}/src/**", "docs", "C:/notes"]);

    // Refused, and never said back: it may hold a key.
    for bad in [
        "https://user:ghp_SECRET@github.com/acme/api:src/**",
        "https://user:pa/ghp_SECRET@github.com/acme/api:src/**",
        "https://user:ghp_SECRET@github.com/acme/api",
        "https://github.com/acme/api?access_token=ghp_SECRET:src/**",
        "https://github.com/acme/api#ghp_SECRET:src",
        "ghp_SECRET@github.com/acme/api:src",
        "ghp_SECRET@https://github.com/acme/api:src",
    ] {
        let why = w.refused(agent.clone(), watching(&p, "bad", &[bad])).to_string();
        assert!(!why.contains("ghp_") && !why.contains("SECRET"), "{why}");
        let why = w.refused(agent.clone(), check(Some(bad.trim_end_matches(":src/**").trim_end_matches(":src")), &["src/a.rs"], None));
        assert!(!format!("{why:?}").contains("SECRET"), "{why:?}");
        let why = w.refused(agent.clone(), check(None, &[bad], None));
        assert!(!format!("{why:?}").contains("SECRET"), "{why:?}");
        let clear = Command::WikiClearReview(WikiClearReview { repo: Some(bad.into()), ..Default::default() });
        let why = w.refused(agent.clone(), clear);
        assert!(!format!("{why:?}").contains("SECRET"), "{why:?}");
    }
    // An address with no path, or one that reads as none, however it starts;
    // `..` in it, too.
    for bad in [
        "ghp_SECRET@github.com:acme/api",
        "ghp_SECRET@github.com/acme/api",
        "user:pa/ghp_SECRET@github.com:acme/api:src",
        "user::pa/ghp_SECRET@github.com:acme/api",
        "ghp_SECRET@github.com:repo:src",
        "git@github.com:acme/api",
        "ghp_SECRET@github.com:acme/api/..",
        "./ghp_SECRET@github.com/acme/api",
        "acme/api:/ghp_SECRET@github.com/acme/api",
        "acme/api:https://user:ghp_SECRET@github.com/acme/api",
    ] {
        for command in [watching(&p, "bad", &[bad]), check(None, &[bad], None), check(Some("acme/api"), &[bad], None), Command::WikiClearReview(WikiClearReview { paths: owned(&[bad]), ..Default::default() })] {
            let why = w.refused(agent.clone(), command);
            assert!(why.to_string().contains("relative to its repository") && !format!("{why:?}").contains("SECRET"), "{bad}: {why:?}");
        }
    }
    let why = w.refused(agent.clone(), watching(&p, "bad", &["ghp_SECRET/../x"]));
    assert!(!format!("{why:?}").contains("SECRET"), "{why:?}");
    // Kept as it is read back, whatever is before it.
    w.ok(agent.clone(), watching(&p, "starts", &["/Acme/API:src", "./docs/a:b", "././docs/a:c", "@scope/pkg/index.ts", "img/icon@2x.png"]));
    assert_eq!(page(&w, &p, "starts").watch_paths, ["acme/api:src", "docs/a:b", "docs/a:c", "@scope/pkg/index.ts", "img/icon@2x.png"]);
    let why = w.refused(agent.clone(), watching(&p, "bad", &["/acme/api#ghp_SECRET:src"]));
    assert!(!format!("{why:?}").contains("SECRET"), "{why:?}");

    for (bad, says) in [("acme/api:", "cannot be empty"), ("acme/api:src/../../x", "stays inside the repository"), ("../x", "stays inside the repository"), ("https://github.com/acme/api", "relative to its repository")] {
        let why = w.refused(agent.clone(), watching(&p, "bad", &[bad])).to_string();
        assert!(why.contains(says), "{bad}: {why}");
    }
    assert!(w.store.wiki_page_by_slug(&p, "bad").unwrap().is_none());
}

#[test]
fn a_change_in_one_repository_marks_its_pages_and_those_of_any_and_never_anothers() {
    let mut w = World::new();
    let (p, agent) = project_of(&mut w, &["acme/api", "acme/web"]);
    let slugs = ["api", "web", "any"];
    for (slug, watch) in [("api", format!("acme/api:{PLAN}")), ("web", format!("Acme/Web:{PLAN}")), ("any", PLAN.to_owned())] {
        w.ok(agent.clone(), watching(&p, slug, &[&watch]));
    }
    let api = format!("acme/api:{PLAN}");
    let checked = w.ok(agent.clone(), check(Some("https://github.com/Acme/API.git"), &[PLAN], Some("abc1234")));
    let events = events_of(&checked.events, EventKind::WikiNeedsReview);
    assert_eq!(events.len(), 2);
    for event in events {
        assert_eq!((&event.detail["repo"], &event.detail["paths"]), (&serde_json::json!("acme/api"), &serde_json::json!([api])));
    }
    assert_eq!(marks(&w, &p, &slugs), [vec![api.clone()], vec![], vec![api.clone()]]);

    // Each path in the repository it names itself.
    let web = format!("acme/web:{PLAN}");
    let checked = w.ok(agent.clone(), check(None, &[&web], None));
    assert!(events_of(&checked.events, EventKind::WikiNeedsReview)[0].detail.get("repo").is_none(), "the call named none");
    assert_eq!(marks(&w, &p, &slugs), [vec![api.clone()], vec![web.clone()], vec![api.clone(), web.clone()]]);

    // With none named, no repository's own page is marked.
    for slug in slugs {
        w.ok(agent.clone(), Command::WikiVerify(WikiVerify { project: Some(p.clone()), slug: slug.into(), ..Default::default() }));
    }
    w.ok(agent.clone(), check(None, &[PLAN], None));
    assert_eq!(marks(&w, &p, &slugs), [vec![], vec![], vec![PLAN.to_owned()]]);

    // Where only a repository's own pages watch it, it says to name one.
    w.ok(agent.clone(), Command::WikiArchive(WikiOnPage { project: Some(p.clone()), contact: None, slug: "any".into() }));
    let said = skipped(&w.ok(agent.clone(), check(None, &[PLAN], None)));
    assert_eq!(said, "no unscoped wiki page watches those paths; pass `repo` (`owner/name`) to check repository-scoped watch paths");
    // Nor is one the project does not have: its name may be wrong.
    let said = skipped(&w.ok(agent.clone(), check(Some("github.com/acme/api"), &[PLAN], None)));
    assert!(said.contains("not one of the project's repositories") && !said.contains("github.com"), "{said}");
    for none in [check(None, &["other.md"], None), check(Some("acme/api"), &["other.md"], None), check(None, &[&format!("acme/other:{PLAN}")], None)] {
        assert_eq!(skipped(&w.ok(agent.clone(), none)), "no wiki page of the project watches those paths");
    }

    // A path naming another repository than the call's is refused.
    let why = w.refused(agent.clone(), check(Some("acme/api"), &[&web], None)).to_string();
    assert!(why.contains("another repository than `repo`"), "{why}");
    w.ok(agent, check(Some("acme/web"), &[&web], None));
    assert_eq!(marks(&w, &p, &["api", "web"]), [vec![], vec![web]]);
}

/// In a project of one repository a call needs to name none: a page
/// watching a path there is marked, the path said as it always was.
#[test]
fn a_projects_only_repository_need_not_be_named() {
    let mut w = World::new();
    let (p, agent) = project_of(&mut w, &["https://github.com/Acme/API.git"]);
    w.ok(agent.clone(), watching(&p, "api", &["acme/api:src/**"]));
    w.ok(agent.clone(), watching(&p, "web", &["acme/web:src/**"]));
    let checked = w.ok(agent.clone(), check(None, &["src/a.rs"], None));
    assert!(events_of(&checked.events, EventKind::WikiNeedsReview)[0].detail.get("repo").is_none());
    assert_eq!(marks(&w, &p, &["api", "web"]), [vec!["src/a.rs".to_owned()], vec![]]);
    // Its own pages were looked at: naming it would find no more.
    assert_eq!(skipped(&w.ok(agent.clone(), check(None, &["lib/a.rs"], None))), "no wiki page of the project watches those paths");
    w.ok(agent.clone(), watching(&p, "elsewhere", &["acme/web:lib/**"]));
    assert_eq!(skipped(&w.ok(agent.clone(), check(None, &["lib/a.rs"], None))), "no wiki page of the project watches those paths");
    // Withdrawn by the same path, said with its repository or without.
    let clear = Command::WikiClearReview(WikiClearReview { paths: owned(&["src/a.rs"]), repo: Some("acme/api".into()), ..Default::default() });
    w.ok(agent, clear);
    assert_eq!(marks(&w, &p, &["api"]), [Vec::<String>::new()]);
}

#[test]
fn a_mistaken_mark_is_withdrawn_and_the_page_is_not_verified() {
    let mut w = World::new();
    let (p, agent) = project_of(&mut w, &["acme/api", "acme/web"]);
    for slug in ["one", "two", "three"] {
        w.ok(agent.clone(), watching(&p, slug, &["src/", "docs/"]));
    }
    w.ok(agent.clone(), Command::WikiFlagStale(WikiFlagStale { project: Some(p.clone()), slug: "one".into(), reason: "The port moved".into(), ..Default::default() }));
    let before = page(&w, &p, "one");
    w.pass(DAY);
    w.ok(agent.clone(), check(Some("acme/api"), &["src/a.rs", "docs/a.md"], Some("aaaaaaa1111")));
    w.ok(agent.clone(), check(Some("acme/web"), &["src/a.rs"], Some("bbbbbbb2222")));
    let (api, docs, web) = ("acme/api:src/a.rs".to_owned(), "acme/api:docs/a.md".to_owned(), "acme/web:src/a.rs".to_owned());
    assert_eq!(page(&w, &p, "one").review_paths, [api.clone(), docs.clone(), web.clone()]);

    // One path of one page: the others stay, and so it needs review still.
    let clear = |slug: Option<&str>, paths: &[&str], repo: Option<&str>, commit: Option<&str>| {
        Command::WikiClearReview(WikiClearReview { project: None, slug: slug.map(Into::into), paths: owned(paths), repo: repo.map(Into::into), commit: commit.map(Into::into), reason: Some(" Another repository's ".into()) })
    };
    let cleared = w.ok(agent.clone(), clear(Some("one"), &["/src/a.rs"], Some("Acme/Web"), Some("BBBBBBB")));
    assert!(events_of(&cleared.events, EventKind::WikiVerified).is_empty());
    let events = events_of(&cleared.events, EventKind::WikiReviewCleared);
    assert_eq!(events.len(), 1);
    let detail = &events[0].detail;
    assert_eq!(
        (&detail["slug"], &detail["cleared_paths"], &detail["remaining_paths"], &detail["needs_review"], &detail["commit"], &detail["reason"]),
        (&serde_json::json!("one"), &serde_json::json!([web]), &serde_json::json!([api, docs]), &serde_json::json!(true), &serde_json::json!("BBBBBBB"), &serde_json::json!("Another repository's"))
    );
    assert!(detail["by"].is_object() && detail["project"] == p.as_str(), "{detail}");
    let one = page(&w, &p, "one");
    assert_eq!((one.needs_review, &one.review_paths, &one.source_commits), (true, &vec![api.clone(), docs.clone()], &owned(&["aaaaaaa1111"])));
    assert_eq!(page(&w, &p, "two").source_commits, ["aaaaaaa1111", "bbbbbbb2222"], "no other page");

    // A repository's marks on every page.
    let cleared = w.ok(agent.clone(), clear(None, &[], Some("acme/web"), None));
    assert_eq!(events_of(&cleared.events, EventKind::WikiReviewCleared).len(), 2);
    assert_eq!(marks(&w, &p, &["one", "two", "three"]), vec![vec![api.clone(), docs.clone()]; 3]);
    // Paths on every page, each naming its repository.
    w.ok(agent.clone(), clear(None, &[&docs], None, None));
    assert_eq!(marks(&w, &p, &["one", "two", "three"]), vec![vec![api.clone()]; 3]);
    // A path without the repository it was marked in withdraws nothing.
    assert!(skipped(&w.ok(agent.clone(), clear(None, &["src/a.rs"], None, None))).contains("as the page's `review_paths` lists it"));
    assert!(skipped(&w.ok(agent.clone(), clear(Some("one"), &[" "], None, None))).contains("`review_paths`"), "a blank path is never every path");
    // A page whole.
    w.ok(agent.clone(), clear(Some("one"), &[], None, None));
    let after = page(&w, &p, "one");
    assert!(!after.needs_review && after.review_paths.is_empty());
    assert_eq!((after.verified_at, after.stale_reason.as_deref(), after.stale_at, after.version, after.updated_at), (before.verified_at, Some("The port moved"), before.stale_at, before.version, before.updated_at));
    assert!(after.source_commits.is_empty() && after.review_commits.is_empty(), "no one looked at the page for it: {:?}", after.source_commits);
    assert_eq!(after.freshness(w.now), WikiFreshness::Stale, "stale as it was said to be");
    assert_eq!(marks(&w, &p, &["two", "three"]), vec![vec![api]; 2]);

    // Nothing left to withdraw, nothing named, and a page not there.
    assert_eq!(skipped(&w.ok(agent.clone(), clear(Some("one"), &[], None, None))), "the page is not marked for review");
    for nothing in [clear(None, &[], None, None), clear(None, &[], Some(" "), Some("aaaaaaa"))] {
        assert!(w.refused(agent.clone(), nothing).to_string().contains("name the marks to withdraw"));
    }
    w.refused(agent.clone(), clear(Some("missing"), &[], None, None));
    let many: Vec<String> = (0..1_001).map(|n| format!("src/{n}.rs")).collect();
    assert!(w.refused(agent.clone(), Command::WikiClearReview(WikiClearReview { paths: many, ..Default::default() })).to_string().contains("at most 1000"));
    w.ok(agent.clone(), Command::WikiArchive(WikiOnPage { project: Some(p.clone()), contact: None, slug: "two".into() }));
    assert!(w.refused(agent, clear(Some("two"), &[], None, None)).to_string().contains("archived"));
    assert!(page(&w, &p, "two").needs_review, "left as it was");
}

/// Another project's thread withdraws no mark.
#[test]
fn a_mark_is_its_own_projects_to_withdraw() {
    let mut w = World::new();
    let (p, agent) = project_of(&mut w, &["acme/api"]);
    w.ok(agent.clone(), watching(&p, "api", &["src/"]));
    w.ok(agent, check(None, &["src/a.rs"], None));
    let other = w.project("Elsewhere");
    let stranger = World::agent(&w.thread(Some(&other), "Stranger"));
    w.refused(stranger, Command::WikiClearReview(WikiClearReview { project: Some(p.clone()), slug: Some("api".into()), ..Default::default() }));
    assert!(page(&w, &p, "api").needs_review);
}

/// A mark brings the scheduled review forward; withdrawn, with no other
/// page left to act on, the review goes back to the member's slot.
#[test]
fn a_withdrawn_mark_puts_the_review_back_on_the_members_grid() {
    let mut w = World::new();
    let (p, agent) = project_of(&mut w, &["acme/api", "acme/web"]);
    for slug in ["one", "two"] {
        w.ok(agent.clone(), watching(&p, slug, &[&format!("{slug}/")]));
    }
    w.ok(w.member(), Command::WikiReviewScheduleSet(WikiReviewScheduleSet { project: p.clone(), cadence: Some(WikiReviewCadence::EveryDay), skip_when_inactive: None, incremental_debounce_mins: None, max_context_tokens: None, warm_compact: None, warm_compact_over: None }));
    let t0 = w.now;
    let next = |w: &World| w.store.find::<WikiReviewSchedule>(p.as_str()).unwrap().unwrap().next_run_at;
    let clear = |slug: &str| Command::WikiClearReview(WikiClearReview { slug: Some(slug.into()), ..Default::default() });
    assert_eq!(next(&w), Some(t0 + DAY));

    w.ok(agent.clone(), check(Some("acme/api"), &["one/a", "two/a"], None));
    let wake = t0 + 30 * MINUTE;
    assert_eq!(next(&w), Some(wake));
    w.pass(MINUTE);
    w.ok(agent.clone(), clear("one"));
    assert_eq!(next(&w), Some(wake), "another page still waits on it");
    w.ok(agent.clone(), clear("two"));
    assert_eq!(next(&w), Some(t0 + DAY), "the slot, never a day from now");
    w.pass(30 * MINUTE);
    assert!(events_of(&w.tick(), EventKind::WikiReviewStarted).is_empty());

    // A slot that has passed while the wake waited is still run.
    w.ok(agent.clone(), check(Some("acme/api"), &["one/a"], None));
    let wake = next(&w);
    assert!(wake < Some(t0 + DAY));
    w.pass(DAY);
    w.ok(agent.clone(), clear("one"));
    assert_eq!(next(&w), wake);

    // Turned off, it stays off.
    w.ok(w.member(), Command::WikiReviewScheduleSet(WikiReviewScheduleSet { project: p.clone(), cadence: Some(WikiReviewCadence::Off), skip_when_inactive: None, incremental_debounce_mins: None, max_context_tokens: None, warm_compact: None, warm_compact_over: None }));
    w.ok(agent.clone(), check(Some("acme/api"), &["one/a"], None));
    w.ok(agent, clear("one"));
    assert_eq!(next(&w), None);
}

/// `slug`, marked for `paths` of `repo`, withdrawn: all of it with neither.
fn clear(slug: Option<&str>, paths: &[&str], repo: Option<&str>) -> Command {
    Command::WikiClearReview(WikiClearReview { slug: slug.map(Into::into), paths: owned(paths), repo: repo.map(Into::into), ..Default::default() })
}

/// A check for the wrong repository, withdrawn without its commit, leaves
/// the right one's check of that commit to mark the page: nobody looked at
/// the page for it. A commit a write or a check of the page named stays.
#[test]
fn a_withdrawn_checks_commit_is_checked_again() {
    let mut w = World::new();
    let (p, agent) = project_of(&mut w, &["acme/api", "acme/web"]);
    let Command::WikiWrite(write) = watching(&p, "any", &["src/"]) else { unreachable!() };
    w.ok(agent.clone(), Command::WikiWrite(WikiWrite { source_commits: owned(&["1111111"]), ..write }));
    w.ok(agent.clone(), check(Some("acme/web"), &["src/a.rs"], Some("abc1234")));
    w.ok(agent.clone(), check(Some("acme/web"), &["src/b.rs"], Some("1111111aaaa")));
    let marked = page(&w, &p, "any");
    assert_eq!((marked.review_commits, marked.source_commits.len()), (owned(&["abc1234"]), 3));
    // Marks are left: so are their commits.
    w.ok(agent.clone(), clear(None, &["src/b.rs"], Some("acme/web")));
    assert_eq!(page(&w, &p, "any").review_commits, ["abc1234"]);
    w.ok(agent.clone(), clear(Some("any"), &[], None));
    let cleared = page(&w, &p, "any");
    assert!(!cleared.needs_review && cleared.review_commits.is_empty());
    assert_eq!(cleared.source_commits, ["1111111", "1111111aaaa"], "its own stays");
    w.ok(agent.clone(), check(Some("acme/api"), &["src/a.rs"], Some("abc1234")));
    assert_eq!(marks(&w, &p, &["any"]), [["acme/api:src/a.rs"]]);
    assert!(skipped(&w.ok(agent.clone(), clear(None, &[], Some("acme/web")))).contains("`review_paths`"));

    // Verified for it, the page has seen it: never marked for it again, nor
    // when a later mark is withdrawn.
    w.ok(agent.clone(), Command::WikiVerify(WikiVerify { project: Some(p.clone()), slug: "any".into(), ..Default::default() }));
    assert!(page(&w, &p, "any").review_commits.is_empty());
    w.ok(agent.clone(), check(Some("acme/api"), &["src/c.rs"], Some("def5678")));
    w.ok(agent.clone(), clear(Some("any"), &[], None));
    assert!(skipped(&w.ok(agent, check(Some("acme/api"), &["src/a.rs"], Some("abc1234")))).contains("already up to date"));
}

/// One commit named by its short SHA and by its full one, in either order, is
/// one commit: withdrawn without it, a later check for it marks the page again.
#[test]
fn a_withdrawn_commit_goes_by_its_short_and_its_full_sha() {
    let (short, full) = ("abc1234", "abc1234def5678900000000000000000000000ff");
    for (first, second) in [(short, full), (full, short)] {
        for again in [short, full] {
            let mut w = World::new();
            let (p, agent) = project_of(&mut w, &["acme/api", "acme/web"]);
            w.ok(agent.clone(), watching(&p, "any", &["src/"]));
            w.ok(agent.clone(), check(Some("acme/web"), &["src/a.rs"], Some(first)));
            w.ok(agent.clone(), check(Some("acme/web"), &["src/b.rs"], Some(second)));
            assert_eq!(page(&w, &p, "any").source_commits, [first, second]);
            w.ok(agent.clone(), clear(Some("any"), &[], None));
            assert!(page(&w, &p, "any").source_commits.is_empty(), "{first}, {second}");
            w.ok(agent, check(Some("acme/api"), &["src/a.rs"], Some(again)));
            assert_eq!(marks(&w, &p, &["any"]), [["acme/api:src/a.rs"]], "{first}, {second}, {again}");
        }
    }
}

/// In a project of one repository, that one's marks withdrawn leave those of
/// a repository it does not have: withdrawn by their own path or repository.
#[test]
fn a_projects_only_repository_withdraws_no_mark_of_another() {
    let mut w = World::new();
    let (p, agent) = project_of(&mut w, &["acme/api"]);
    w.ok(agent.clone(), watching(&p, "any", &["src/", "acme/web:src/"]));
    let web = "acme/web:src/real.rs";
    for by in [clear(None, &[web], None), clear(None, &[], Some("acme/web")), clear(None, &["src/real.rs"], Some("acme/web"))] {
        w.ok(agent.clone(), check(None, &["src/a.rs", web], None));
        assert_eq!(marks(&w, &p, &["any"]), [["src/a.rs", web]]);
        w.ok(agent.clone(), clear(None, &[], Some("acme/api")));
        assert_eq!(marks(&w, &p, &["any"]), [[web]], "its own alone");
        assert!(skipped(&w.ok(agent.clone(), clear(None, &[], Some("acme/api")))).contains("`review_paths`"));
        w.ok(agent.clone(), by);
        assert_eq!(marks(&w, &p, &["any"]), [Vec::<String>::new()]);
    }
}

/// One path refused among many is told by its place, never by its text.
#[test]
fn a_path_that_may_hold_a_key_is_told_by_its_place() {
    let mut w = World::new();
    let (p, agent) = project_of(&mut w, &["acme/api", "acme/web"]);
    for bad in ["ghp_SECRET@github.com/acme/api", "https://user:ghp_SECRET@github.com/acme/api:src"] {
        let given = ["src/a.rs", "src/b.rs", bad, "src/c.rs"];
        for (list, command) in [("watch_paths", watching(&p, "bad", &given)), ("paths", check(None, &given, None)), ("paths", clear(None, &given, None))] {
            let why = w.refused(agent.clone(), command);
            assert!(why.to_string().contains(&format!("entry 3 of `{list}`: ")) && !format!("{why:?}").contains("SECRET"), "{why:?}");
        }
    }
    // Of the call's own repository, no place is said.
    let why = w.refused(agent, check(Some("ghp_SECRET@github.com/acme/api"), &["src/a.rs"], None));
    assert!(!why.to_string().contains("entry") && !format!("{why:?}").contains("SECRET"), "{why:?}");
}

/// A mark is withdrawn by its own text, though its path has an `@` and the
/// project has no such repository.
#[test]
fn a_mark_with_an_at_sign_is_withdrawn_by_its_own_text() {
    let files = ["@scope/pkg/index.ts", "img/pack@2x/a.png"];
    for repos in [vec![], vec!["acme/web"], vec!["acme/web", "acme/app"], vec!["acme/api"]] {
        let mut w = World::new();
        let (p, agent) = project_of(&mut w, &repos);
        w.ok(agent.clone(), watching(&p, "any", &["@scope/", "img/"]));
        w.ok(agent.clone(), check(Some("acme/api"), &files, None));
        let said: Vec<String> = files.iter().map(|file| format!("acme/api:{file}")).collect();
        assert_eq!(marks(&w, &p, &["any"]), std::slice::from_ref(&said), "{repos:?}");
        w.ok(agent.clone(), clear(None, &[&said[0]], None));
        assert_eq!(marks(&w, &p, &["any"]), [said[1..].to_vec()], "{repos:?}");
        w.ok(agent, clear(Some("any"), &[&said[1]], None));
        assert_eq!(marks(&w, &p, &["any"]), [Vec::<String>::new()], "{repos:?}");
    }
}

/// A page keeps its newest marks alone, so a mistaken check of many paths
/// may push a true one out: withdrawn by their repository, they leave the
/// page to be looked at, until it is cleared whole.
#[test]
fn a_mark_pushed_out_by_mistaken_ones_is_not_withdrawn_with_them() {
    for many in [31, 32] {
        let mut w = World::new();
        let (p, agent) = project_of(&mut w, &["acme/api", "acme/web"]);
        w.ok(agent.clone(), watching(&p, "any", &["src/"]));
        w.ok(agent.clone(), check(Some("acme/api"), &["src/true.rs"], Some("abc1234")));
        let paths: Vec<String> = (0..many).map(|n| format!("src/{n}.rs")).collect();
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        w.ok(agent.clone(), check(Some("acme/web"), &paths, None));
        assert_eq!(page(&w, &p, "any").review_paths.len(), 32);
        // In two steps: the second finds a list no longer full.
        w.ok(agent.clone(), clear(Some("any"), &paths[..20], Some("acme/web")));
        w.ok(agent.clone(), clear(None, &[], Some("acme/web")));
        let left = page(&w, &p, "any");
        assert!(left.needs_review, "{many}: the true mark still stands");
        assert_eq!(left.review_paths, if many == 31 { owned(&["acme/api:src/true.rs"]) } else { vec![] }, "{many}");
        assert_eq!(left.review_commits, ["abc1234"]);
        w.ok(agent.clone(), clear(Some("any"), &[], None));
        let done = page(&w, &p, "any");
        assert!(!done.needs_review && !done.review_paths_cut && done.source_commits.is_empty(), "{many}");
        w.ok(agent.clone(), check(Some("acme/web"), &["src/1.rs"], None));
        w.ok(agent, clear(None, &[], Some("acme/web")));
        assert!(!page(&w, &p, "any").needs_review, "{many}: nothing is hidden now");
    }
}

/// A file with a `:` in its name is a path like any other, whether or not
/// the call names its repository, and never refuses the paths beside it.
#[test]
fn a_file_with_a_colon_in_its_name_is_marked_and_withdrawn_whole() {
    let files = ["logs/2026-12-30T10:00:00Z.json", "spec/cassettes/Foo::Bar/list.yml"];
    for repos in [vec![], vec!["acme/api"], vec!["acme/api", "acme/web"]] {
        let mut w = World::new();
        let (p, agent) = project_of(&mut w, &repos);
        w.ok(agent.clone(), watching(&p, "any", &["logs/**", "spec/"]));
        w.ok(agent.clone(), watching(&p, "api", &["acme/api:logs/**", "acme/api:spec/"]));
        w.ok(agent.clone(), watching(&p, "web", &["acme/web:logs/**", "acme/web:spec/"]));
        w.ok(agent.clone(), check(None, &files, None));
        let api = if repos.len() == 1 { owned(&files) } else { vec![] };
        assert_eq!(marks(&w, &p, &["any", "api", "web"]), [owned(&files), api, vec![]], "{repos:?}");
        w.ok(agent.clone(), clear(None, &files, None));
        assert_eq!(marks(&w, &p, &["any", "api"]), [vec![], vec![] as Vec<String>], "{repos:?}");

        w.ok(agent.clone(), check(Some("acme/api"), &files, None));
        let said: Vec<String> = files.iter().map(|file| format!("acme/api:{file}")).collect();
        assert_eq!(marks(&w, &p, &["any", "api", "web"]), [said.clone(), said.clone(), vec![]], "{repos:?}");
        w.ok(agent.clone(), clear(None, &files[..1], Some("acme/api")));
        assert_eq!(marks(&w, &p, &["any", "api"]), [said[1..].to_vec(), said[1..].to_vec()], "{repos:?}");
        w.ok(agent.clone(), clear(None, &[&said[1]], None));
        assert_eq!(marks(&w, &p, &["any", "api"]), [vec![], vec![] as Vec<String>], "{repos:?}");
    }
    // A repository the project has not named is not one of its files' names:
    // an address is, and refused beside another.
    let mut w = World::new();
    let (p, agent) = project_of(&mut w, &["acme/api", "acme/web"]);
    w.ok(agent.clone(), watching(&p, "any", &["src/", "acme/other:src/"]));
    let why = w.refused(agent.clone(), check(Some("acme/api"), &["git@github.com:acme/other:src/a.rs"], None)).to_string();
    assert!(why.contains("another repository than `repo`"), "{why}");
    w.ok(agent, check(None, &["acme/other:src/a.rs"], None));
    assert_eq!(marks(&w, &p, &["any"]), [["acme/other:src/a.rs"]]);
}

/// A page an open ask is about keeps its marks against a thread on its own:
/// it is told so of the page it names, and passes it over among many. The
/// member withdraws them.
#[test]
fn an_open_ask_holds_its_pages_marks_against_a_thread() {
    let mut w = World::new();
    let (p, agent) = project_of(&mut w, &["acme/api", "acme/web"]);
    let me = w.member();
    for slug in ["held", "free"] {
        w.ok(me.clone(), watching(&p, slug, &["src/"]));
    }
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "held".into(), pinned: true }));
    let Command::WikiWrite(write) = watching(&p, "held", &["https://github.com/Acme/API.git:src/"]) else { unreachable!() };
    let asked = w.ok(agent.clone(), Command::WikiWrite(WikiWrite { body: "Another.".into(), expected_version: Some(1), change_summary: "Another".into(), ..write }));
    let Output::Raised { ask } = &asked.output else { panic!("{:?}", asked.output) };
    let PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } = &ask.parts[0].spec else { panic!("{ask:?}") };
    let Command::WikiWrite(kept) = command.as_ref() else { panic!("{command:?}") };
    assert_eq!(kept.watch_paths.as_deref(), Some(&owned(&["acme/api:src"])[..]), "asked as it would be kept");

    w.ok(agent.clone(), check(Some("acme/web"), &["src/a.rs"], None));
    for held in [clear(Some("held"), &[], None), clear(Some("held"), &["src/a.rs"], Some("acme/web"))] {
        assert!(w.refused(agent.clone(), held).to_string().contains("an open ask is about `held`"));
    }
    w.ok(agent.clone(), clear(None, &[], Some("acme/web")));
    let web = owned(&["acme/web:src/a.rs"]);
    assert_eq!(marks(&w, &p, &["held", "free"]), [web.clone(), vec![]]);
    assert!(w.refused(agent.clone(), clear(None, &[], Some("acme/web"))).to_string().contains("an open ask is about `held`"), "it was the only one");
    assert!(skipped(&w.ok(agent.clone(), clear(None, &[], Some("acme/api")))).contains("`review_paths`"), "held, but not marked for it");
    w.ok(me, Command::WikiClearReview(WikiClearReview { project: Some(p.clone()), slug: Some("held".into()), ..Default::default() }));
    assert_eq!(marks(&w, &p, &["held"]), [Vec::<String>::new()]);
}
