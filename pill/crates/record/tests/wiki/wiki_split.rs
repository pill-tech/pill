//! Stories about splitting an oversized wiki page in one step
//! (`wiki.split`): each part a section of the page copied word for word to
//! its own new page, its headings raised; the page itself moved to its
//! overview's slug (its id and history kept, links to it rewritten) and
//! rewritten as the overview, or archived with the live pages still
//! linking to it named; and nothing written at all when any check fails.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

/// The page every story splits: a title and its opening, two sections to
/// split out (one with a subsection and a fenced `#` line), and a section
/// left on the page.
const GUIDE: &str = "# Checkout guide\n\nHow checkout works.\n\n## Payments\n\nCards only.\n\n### Refunds\n\nWithin 14 days.\n\n```sh\n# not a heading\n```\n\n## Shipping\n\nTwo days.\n\n## Notes\n\nKept here.";

fn write(project: &ProjectId, slug: &str, body: &str) -> WikiWrite {
    WikiWrite {
        project: Some(project.clone()),
        slug: slug.into(),
        title: Some(format!("The {slug}")),
        summary: Some(format!("All about {slug}")),
        body: body.into(),
        ..Default::default()
    }
}

fn page(w: &World, project: &ProjectId, slug: &str) -> Option<WikiPage> {
    w.store.all::<WikiPage>().unwrap().into_iter().find(|p| p.project.as_ref() == Some(project) && p.slug == slug)
}

fn need(w: &World, project: &ProjectId, slug: &str) -> WikiPage {
    page(w, project, slug).unwrap_or_else(|| panic!("no page {slug}"))
}

fn part(section: &str, slug: &str) -> WikiSplitPart {
    WikiSplitPart { section: section.into(), slug: slug.into(), ..Default::default() }
}

fn split(project: &ProjectId, slug: &str, version: u32, parts: Vec<WikiSplitPart>, overview: Option<&str>) -> WikiSplit {
    WikiSplit { project: Some(project.clone()), slug: slug.into(), expected_version: version, parts, overview_slug: overview.map(str::to_owned), ..Default::default() }
}

/// A project with the guide (watching a path, flagged stale) and a page
/// linking to it.
fn world() -> (World, ProjectId) {
    let mut w = World::new();
    let p = w.project("Engineering");
    let me = w.member();
    let mut guide = write(&p, "guide", GUIDE);
    guide.watch_paths = Some(vec!["web/checkout".into()]);
    guide.source_commits = vec!["abc123".into()];
    w.ok(me.clone(), Command::WikiWrite(guide));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "architecture", "Read [[guide]] and [the guide](guide#payments).")));
    w.ok(me.clone(), Command::WikiFlagStale(WikiFlagStale { contact: None, project: Some(p.clone()), slug: "guide".into(), reason: "too big".into() }));
    (w, p)
}

#[test]
fn a_page_splits_into_its_sections_and_becomes_their_overview_in_one_step() {
    let (mut w, p) = world();
    let me = w.member();
    let before = need(&w, &p, "guide");
    let mut payments = part("Payments", "guide/payments");
    payments.summary = Some("Card payments and refunds within 14 days".into());
    let done = w.ok(me.clone(), Command::WikiSplit(split(&p, "guide", before.version, vec![payments, part("shipping", "guide/shipping")], Some("guide/index"))));
    let Output::WikiSplit { parts, overview, archived, relinked, inbound_links } = &done.output else { panic!("{:?}", done.output) };
    assert_eq!(parts.iter().map(|p| (p.slug.as_str(), p.version)).collect::<Vec<_>>(), [("guide/payments", 1), ("guide/shipping", 1)]);
    assert!(parts.iter().all(|p| !p.over_soft_limit));
    assert_eq!((archived, inbound_links.len()), (&None, 0));
    assert_eq!(relinked, &["architecture".to_owned()]);

    // Each part: its section word for word, its headings raised, the fenced
    // `#` line as it was; titled by its heading, summarised as given or
    // from its words; the page's watched paths and sources kept.
    let pay = need(&w, &p, "guide/payments");
    assert_eq!(pay.body, "# Payments\n\nCards only.\n\n## Refunds\n\nWithin 14 days.\n\n```sh\n# not a heading\n```");
    assert_eq!((pay.title.as_str(), pay.summary.as_str()), ("Payments", "Card payments and refunds within 14 days"));
    assert_eq!((&pay.watch_paths, &pay.source_commits), (&before.watch_paths, &before.source_commits));
    assert_eq!(parts[0].body_bytes, pay.body.len());
    // Copied words nobody read again: as fresh as the page was, its stale
    // flag kept.
    assert_eq!((pay.verified_at, pay.stale_reason.as_deref(), pay.stale_at, pay.needs_review), (before.verified_at, Some("too big"), before.stale_at, before.needs_review));
    let ship = need(&w, &p, "guide/shipping");
    assert_eq!((ship.body.as_str(), ship.title.as_str()), ("# Shipping\n\nTwo days.", "Shipping"));
    assert!(ship.summary.contains("Two days"), "{}", ship.summary);
    let history = w.store.wiki_history(&me, &WikiHistoryArgs { contact: None, project: Some(p.clone()), slug: "guide/payments".into(), limit: None, bodies: Some(false), before: None }).unwrap();
    assert_eq!(history["revisions"][0]["change_summary"], "Split from `guide` (`## Payments`)");

    // The page itself: the same id, moved, then rewritten as the overview
    // of its parts, keeping what they did not take and, made from it
    // unread, the page's freshness.
    assert!(page(&w, &p, "guide").is_none());
    let index = need(&w, &p, "guide/index");
    assert_eq!((&index.id, index.version), (&before.id, before.version + 2));
    assert_eq!(overview.as_ref().map(|o| (o.id.clone(), o.slug.as_str(), o.version)), Some((before.id.clone(), "guide/index", before.version + 2)));
    assert_eq!(
        index.body,
        "# Checkout guide\n\nHow checkout works.\n\n- [[guide/payments]] — Card payments and refunds within 14 days\n- [[guide/shipping]] — ".to_owned() + &ship.summary + "\n\n## Notes\n\nKept here."
    );
    assert_eq!((index.title.as_str(), index.summary.as_str()), (before.title.as_str(), before.summary.as_str()));
    assert_eq!((index.verified_at, index.stale_reason.as_deref()), (before.verified_at, Some("too big")));
    let history = w.store.wiki_history(&me, &WikiHistoryArgs { contact: None, project: Some(p.clone()), slug: "guide/index".into(), limit: None, bodies: Some(true), before: None }).unwrap();
    let revs = history["revisions"].as_array().unwrap();
    assert_eq!(revs.len(), 3, "its history whole: written, moved, rewritten");
    assert_eq!(revs[0]["change_summary"], "Split into `guide/payments`, `guide/shipping`");
    assert_eq!(revs[1]["change_summary"], "Moved from `guide` to `guide/index`");
    assert_eq!(revs[2]["body"], GUIDE);

    // Links to it follow it, in a revision of their own.
    let arch = need(&w, &p, "architecture");
    assert_eq!((arch.body.as_str(), arch.version), ("Read [[guide/index]] and [the guide](guide/index#payments).", 2));
    assert_eq!(events_of(&done.events, EventKind::WikiMoved).len(), 1);
    assert_eq!(events_of(&done.events, EventKind::WikiWritten).len(), 4, "two parts, the relinked page and the overview");
    // What each version did: a part's words written, the page moved then
    // rewritten, the page linking to it relinked.
    let kinds = |id: &WikiPageId| {
        let mut revs: Vec<WikiRevision> = w.store.all::<WikiRevision>().unwrap().into_iter().filter(|r| r.page == *id).collect();
        revs.sort_by_key(|r| r.version);
        revs.into_iter().map(|r| r.kind).collect::<Vec<_>>()
    };
    assert_eq!(kinds(&pay.id), [Some(WikiRevisionKind::Write)]);
    assert_eq!(kinds(&index.id), [Some(WikiRevisionKind::Write), Some(WikiRevisionKind::Move), Some(WikiRevisionKind::Write)]);
    assert_eq!(kinds(&arch.id), [Some(WikiRevisionKind::Write), Some(WikiRevisionKind::Relink)]);
}

#[test]
fn a_page_split_with_no_overview_is_archived_only_when_its_parts_take_all_of_it() {
    let (mut w, p) = world();
    let me = w.member();
    let v = need(&w, &p, "guide").version;
    // Its opening and `## Notes` would leave the live wiki: refused, naming
    // them and what to do instead, nothing written.
    let no = w.refused(me.clone(), Command::WikiSplit(split(&p, "guide", v, vec![part("## Payments", "checkout/payments"), part("Shipping", "checkout/shipping")], None)));
    let why = no.to_string();
    for wanted in ["archiving `guide` would take what its parts leave", "its opening \"How checkout works.\"", "`## Notes`", "pass `overview_slug`", "`guide` to split it in place"] {
        assert!(why.contains(wanted), "{wanted}: {why}");
    }
    assert!(page(&w, &p, "checkout/payments").is_none() && !need(&w, &p, "guide").archived);
    // A page its parts take all of but its title: archived, the live pages
    // still linking to it named.
    w.ok(me.clone(), Command::WikiWrite(write(&p, "faq", "# FAQ\n\n## Returns\n\nWithin 14 days.\n\n## Delivery\n\nTwo days.")));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "help", "See [[faq]].")));
    let done = w.ok(me.clone(), Command::WikiSplit(split(&p, "faq", 1, vec![part("Returns", "faq-returns"), part("Delivery", "faq-delivery")], None)));
    let Output::WikiSplit { parts, overview, archived, relinked, inbound_links } = &done.output else { panic!("{:?}", done.output) };
    assert_eq!(parts.len(), 2);
    assert_eq!((overview, archived.as_deref(), relinked.len()), (&None, Some("faq"), 0));
    assert_eq!(inbound_links, &["help".to_owned()]);
    let old = need(&w, &p, "faq");
    assert!(old.archived);
    assert_eq!(old.body, "# FAQ\n\n## Returns\n\nWithin 14 days.\n\n## Delivery\n\nTwo days.", "readable as it was");
    assert_eq!(need(&w, &p, "help").version, 1, "never rewritten");
    assert_eq!(need(&w, &p, "faq-delivery").body, "# Delivery\n\nTwo days.");
    assert_eq!(events_of(&done.events, EventKind::WikiArchived).len(), 1);
}

#[test]
fn a_page_split_in_place_keeps_its_slug_and_takes_the_overview_given() {
    let (mut w, p) = world();
    let me = w.member();
    let v = need(&w, &p, "guide").version;
    let before = need(&w, &p, "guide");
    let mut asked = split(&p, "guide", v, vec![part("Payments", "guide-payments")], Some("guide"));
    asked.overview_body = Some("# Checkout guide\n\nSee [[guide-payments]].\n".into());
    asked.overview_summary = Some("Where checkout's pages are".into());
    asked.change_summary = Some("Payments moved out".into());
    let done = w.ok(me.clone(), Command::WikiSplit(asked));
    let Output::WikiSplit { relinked, .. } = &done.output else { panic!("{:?}", done.output) };
    assert!(relinked.is_empty());
    let after = need(&w, &p, "guide");
    assert_eq!((&after.id, after.version), (&before.id, before.version + 1));
    assert_eq!((after.body.as_str(), after.summary.as_str()), ("# Checkout guide\n\nSee [[guide-payments]].", "Where checkout's pages are"));
    // A body the caller wrote is checked as of now; the part copied keeps
    // the page's flag.
    assert_eq!((after.verified_at, after.stale_reason.as_deref()), (w.now, None));
    assert_eq!(need(&w, &p, "guide-payments").stale_reason.as_deref(), Some("too big"));
    assert_eq!(need(&w, &p, "architecture").version, 1);
    let history = w.store.wiki_history(&me, &WikiHistoryArgs { contact: None, project: Some(p.clone()), slug: "guide-payments".into(), limit: None, bodies: Some(false), before: None }).unwrap();
    assert_eq!(history["revisions"][0]["change_summary"], "Payments moved out");
    assert!(events_of(&done.events, EventKind::WikiMoved).is_empty());
}

#[test]
fn a_split_is_refused_whole_before_anything_is_written() {
    let (mut w, p) = world();
    let me = w.member();
    let v = need(&w, &p, "guide").version;
    w.ok(me.clone(), Command::WikiWrite(write(&p, "taken", "Someone's page.")));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "decisions", "What we agreed.")));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "decisions".into(), pinned: true }));
    w.ok(me.clone(), Command::WikiWrite(write(&p, "gone", "## A\n\nOld.")));
    w.ok(me.clone(), Command::WikiArchive(WikiOnPage { contact: None, project: Some(p.clone()), slug: "gone".into() }));
    let ok = |parts: Vec<WikiSplitPart>, overview: Option<&str>| Command::WikiSplit(split(&p, "guide", v, parts, overview));
    let mut overview_only = split(&p, "guide", v, vec![part("Payments", "a/payments")], None);
    overview_only.overview_title = Some("The guide".into());
    let cases: Vec<(Command, &str)> = vec![
        (Command::WikiSplit(split(&p, "rules", 1, vec![part("Ask before", "a/ask")], None)), "Rules page is fixed"),
        (Command::WikiSplit(split(&p, "decisions", 1, vec![part("x", "a/x")], None)), "pinned page is an agreed decision"),
        (Command::WikiSplit(split(&p, "gone", 1, vec![part("A", "a/a")], None)), "archived"),
        (Command::WikiSplit(split(&p, "missing", 1, vec![part("A", "a/a")], None)), "no page `missing`"),
        (ok(Vec::new(), None), "name 1 to 32 parts"),
        (ok(vec![part("Nowhere", "a/nowhere")], None), "no section `Nowhere` on this page; its headings: # Checkout guide, ## Payments, ### Refunds, ## Shipping, ## Notes"),
        (ok(vec![part("Payments", "a/x"), part("Shipping", "a/x")], None), "two pages of this split would take `a/x`"),
        (ok(vec![part("Payments", "a/x")], Some("a/x")), "two pages of this split would take `a/x`"),
        (ok(vec![part("Payments", "a/payments"), part("Shipping", "taken")], None), "has a page `taken` already"),
        (ok(vec![part("Payments", "a/payments"), part("Shipping", "gone")], None), "archived pages count"),
        (ok(vec![part("Payments", "a/payments")], Some("taken")), "pass a free `overview_slug`"),
        (ok(vec![part("Payments", "a/payments"), part("Refunds", "a/refunds")], None), "overlapping sections"),
        (ok(vec![part("Payments", "rules")], None), "fixed Rules page's slug"),
        (ok(vec![part("Payments", "Bad Slug")], None), "part `Bad Slug`"),
        (ok(vec![part("Payments", "a/payments")], Some("rules")), "fixed Rules page's slug"),
        (Command::WikiSplit(overview_only), "pass `overview_slug` with them"),
    ];
    let pages = w.store.all::<WikiPage>().unwrap();
    let revisions = w.store.all::<WikiRevision>().unwrap().len();
    for (command, why) in cases {
        let no = w.refused(me.clone(), command.clone());
        assert!(no.to_string().contains(why), "{command:?}: {no}");
    }
    // A stale version: the page as it is now, handed back.
    let no = w.refused(me.clone(), Command::WikiSplit(split(&p, "guide", v + 1, vec![part("Payments", "a/payments")], None)));
    assert!(matches!(&no, Rejected::WikiConflict { version, .. } if *version == v), "{no:?}");
    assert_eq!(w.store.all::<WikiPage>().unwrap(), pages, "no page written, moved or archived");
    assert_eq!(w.store.all::<WikiRevision>().unwrap().len(), revisions, "no revision kept");
}

/// Of many parts, the one whose watched paths are refused is named by its
/// slug, the path by its place: its text may hold a key.
#[test]
fn a_part_whose_watched_paths_are_refused_is_named() {
    let (mut w, p) = world();
    let me = w.member();
    let v = need(&w, &p, "guide").version;
    let pages = w.store.all::<WikiPage>().unwrap();
    let many: Vec<String> = (0..500).map(|n| format!("src/{n}.rs")).collect();
    let cases: Vec<(Vec<String>, &str)> = vec![
        (vec!["src/a.rs".into(), "src/b.rs".into(), "https://user:ghp_SECRET@github.com/acme/api:src".into()], "part `a/shipping`: entry 3 of `watch_paths`: "),
        (vec!["src/a.rs".into(), "ghp_SECRET/../b.rs".into()], "part `a/shipping`: a watched path stays inside the repository"),
        (vec![" ".into()], "part `a/shipping`: a watched path cannot be empty"),
        (many, "part `a/shipping`: a page watches at most "),
    ];
    for (watch, wanted) in cases {
        let mut fine = part("Payments", "a/payments");
        fine.watch_paths = Some(vec!["src/pay.rs".into()]);
        let mut bad = part("Shipping", "a/shipping");
        bad.watch_paths = Some(watch);
        let no = w.refused(me.clone(), Command::WikiSplit(split(&p, "guide", v, vec![fine, bad], Some("guide"))));
        assert!(no.to_string().contains(wanted) && !format!("{no:?}").contains("SECRET"), "{wanted}: {no:?}");
    }
    assert_eq!(w.store.all::<WikiPage>().unwrap(), pages, "nothing written");
}

/// A page split while marked for a commit passes its marks on. A part that
/// names that commit itself, by its short or its full SHA, keeps it when the
/// marks are withdrawn; a part that does not is marked for it again.
#[test]
fn a_parts_own_commit_stays_when_the_marks_it_inherits_are_withdrawn() {
    let (short, full) = ("abc1234", "abc1234def5678900000000000000000000000ff");
    let other = "9999999";
    for (checked, own) in [(short, full), (full, short), (full, full)] {
        let (mut w, p) = world();
        let me = w.member();
        let check = |commit: &str| {
            Command::WikiCheckWatchPaths(WikiCheckWatchPaths { project: Some(p.clone()), paths: vec!["web/checkout/pay.ts".into()], commit: Some(commit.into()), ..Default::default() })
        };
        w.ok(me.clone(), check(checked));
        w.ok(me.clone(), check(other));
        let before = need(&w, &p, "guide");
        assert_eq!(before.review_commits, [checked, other]);
        let mut payments = part("Payments", "guide/payments");
        payments.source_commits = vec![own.into()];
        w.ok(me.clone(), Command::WikiSplit(split(&p, "guide", before.version, vec![payments, part("Shipping", "guide/shipping")], Some("guide"))));

        // Still marked, as the page was: only whose commit it is differs.
        let (pay, ship) = (need(&w, &p, "guide/payments"), need(&w, &p, "guide/shipping"));
        assert!(pay.needs_review && ship.needs_review);
        assert_eq!((&pay.review_paths, &ship.review_paths), (&before.review_paths, &before.review_paths));
        assert_eq!(pay.review_commits, [other], "{checked}, {own}");
        assert_eq!(ship.review_commits, [checked, other], "{checked}, {own}");

        for slug in ["guide/payments", "guide/shipping"] {
            w.ok(me.clone(), Command::WikiClearReview(WikiClearReview { project: Some(p.clone()), slug: Some(slug.into()), ..Default::default() }));
        }
        let (pay, ship) = (need(&w, &p, "guide/payments"), need(&w, &p, "guide/shipping"));
        assert!(!pay.needs_review && !ship.needs_review);
        assert!(pay.source_commits.iter().any(|c| c == own) && !pay.source_commits.iter().any(|c| c == other), "{checked}, {own}: {:?}", pay.source_commits);
        assert_eq!(ship.source_commits, ["abc123"], "{checked}, {own}");

        w.ok(me.clone(), check(checked));
        assert!(!need(&w, &p, "guide/payments").needs_review, "seen for it already: {checked}, {own}");
        assert!(need(&w, &p, "guide/shipping").needs_review, "nobody looked at it: {checked}, {own}");
    }
}

#[test]
fn a_page_an_open_ask_is_about_is_left_untouched() {
    let (mut w, p) = world();
    let me = w.member();
    let v = need(&w, &p, "guide").version;
    let agent = w.thread(Some(&p), "Agent");
    // A thread asks to pin the guide: the page is the member's to decide on.
    let asked = w.ok(World::agent(&agent), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "guide".into(), pinned: true }));
    assert!(matches!(asked.output, Output::Raised { .. }), "{:?}", asked.output);
    let no = w.refused(me.clone(), Command::WikiSplit(split(&p, "guide", v, vec![part("Payments", "guide/payments")], Some("guide/index"))));
    assert!(no.to_string().contains("an open ask is about `guide`"), "{no}");
    assert!(page(&w, &p, "guide/payments").is_none() && page(&w, &p, "guide").is_some());
}

#[test]
fn a_threads_split_never_rewrites_a_pinned_pages_links_unasked() {
    let (mut w, p) = world();
    let me = w.member();
    let v = need(&w, &p, "guide").version;
    w.ok(me.clone(), Command::WikiWrite(write(&p, "decisions", "We agreed on [[guide]].")));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "decisions".into(), pinned: true }));
    let agent = w.thread(Some(&p), "Agent");
    let no = w.refused(World::agent(&agent), Command::WikiSplit(split(&p, "guide", v, vec![part("Payments", "guide/payments")], Some("guide/index"))));
    assert!(no.to_string().contains("pinned pages link to `guide` (decisions)"), "{no}");
    assert!(page(&w, &p, "guide/payments").is_none());
    // In place, nothing pinned is touched: split at once, the thread a
    // source of what it wrote.
    w.ok(World::agent(&agent), Command::WikiSplit(split(&p, "guide", v, vec![part("Payments", "guide/payments")], Some("guide"))));
    assert_eq!(need(&w, &p, "decisions").body, "We agreed on [[guide]].");
    assert!(need(&w, &p, "guide/payments").source_threads.contains(&agent));
    assert!(need(&w, &p, "guide").body.contains("- [[guide/payments]] — "));
}

/// WB-3F fix round: an open ask about any slug the split takes or lands
/// on (a part's, the overview's, or a folder over a part's) leaves it all
/// untouched.
#[test]
fn an_open_ask_about_a_parts_or_the_overviews_slug_leaves_the_page_untouched() {
    let (mut w, p) = world();
    let me = w.member();
    let v = need(&w, &p, "guide").version;
    for (slug, body) in [("decisions", "What we agreed."), ("team/charter", "Who we are.")] {
        w.ok(me.clone(), Command::WikiWrite(write(&p, slug, body)));
        w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: slug.into(), pinned: true }));
    }
    let agent = w.thread(Some(&p), "Agent");
    // Asked of the member: a pinned page onto `checkout/payments`, and a
    // folder holding a pinned page onto `checkout/team`.
    for (from, to, recursive) in [("decisions", "checkout/payments", false), ("team", "checkout/team", true)] {
        let asked = w.ok(World::agent(&agent), Command::WikiMove(WikiMove { contact: None, project: None, from: from.into(), to: to.into(), recursive, change_summary: None, expect: None }));
        assert!(matches!(asked.output, Output::Raised { .. }), "{from}: {:?}", asked.output);
    }
    let cases = [
        (vec![part("Payments", "checkout/payments")], Some("checkout/index"), "checkout/payments"),
        (vec![part("Payments", "checkout/pay")], Some("checkout/payments"), "checkout/payments"),
        (vec![part("Payments", "checkout/team/payments")], Some("checkout/index"), "checkout/team/payments"),
    ];
    for (parts, overview, on) in cases {
        let no = w.refused(me.clone(), Command::WikiSplit(split(&p, "guide", v, parts, overview)));
        assert!(no.to_string().contains(&format!("an open ask is about `{on}`")), "{on}: {no}");
    }
    assert!(page(&w, &p, "guide").is_some_and(|g| g.version == v) && page(&w, &p, "checkout/pay").is_none());
}

/// WB-3F fix round: an overview body past the most a page holds is refused
/// before anything is written.
#[test]
fn an_overview_past_the_most_a_page_holds_is_refused() {
    let (mut w, p) = world();
    let me = w.member();
    let v = need(&w, &p, "guide").version;
    let mut big = split(&p, "guide", v, vec![part("Payments", "guide-payments")], Some("guide"));
    big.overview_body = Some("x".repeat(WIKI_BODY_MOST + 1));
    let no = w.refused(me.clone(), Command::WikiSplit(big));
    assert!(no.to_string().contains("the overview's body is at most 128 KiB"), "{no}");
    assert!(page(&w, &p, "guide-payments").is_none());
}

fn send(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None })
}

/// A turn of `thread` on the member's own message: it carries his word.
fn his_turn(w: &mut World, thread: &ThreadId, text: &str) {
    let member = w.member();
    w.ok(member, send(thread, text));
    w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false }));
    let head = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().queued.first().map(|m| m.id.clone());
    if let Some(head) = head {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: head })).unwrap();
    }
}

/// WB-3F fix round: on the member's direct word, a thread's split rewrites
/// a pinned page's links to it, and every line it writes (each part, the
/// move, each relinked page, the overview) says whose word it was.
#[test]
fn a_directed_threads_split_rewrites_pinned_links_and_every_line_says_whose_word() {
    let (mut w, p) = world();
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "decisions", "We agreed on [[guide]].")));
    w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(p.clone()), contact: None, slug: "decisions".into(), pinned: true }));
    let v = need(&w, &p, "guide").version;
    let talk = w.discussion(&p, "Tidy the wiki");
    his_turn(&mut w, &talk, "Split the checkout guide");
    let done = w.ok(World::agent(&talk), Command::WikiSplit(split(&p, "guide", v, vec![part("Payments", "guide/payments")], Some("guide/index"))));
    assert_eq!(need(&w, &p, "decisions").body, "We agreed on [[guide/index]].");
    let member = me.member().cloned().unwrap();
    let lines: Vec<&Event> = done.events.iter().filter(|e| matches!(e.kind, EventKind::WikiWritten | EventKind::WikiMoved)).collect();
    assert_eq!(lines.len(), 5, "a part, the move, two relinked pages and the overview: {lines:?}");
    for line in lines {
        assert_eq!(line.detail["directed_by"], member.to_string(), "{line:?}");
    }
}

/// WB-3F residual r4 (m3): a page kept before slugs took their rule now,
/// its slug ending in a dash, splits in place under that same slug.
#[test]
fn a_page_with_a_legacy_trailing_dash_slug_splits_in_place() {
    let dir = std::env::temp_dir().join(format!("pill-wiki-split-legacy-slug-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let p = w.project("Engineering");
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(write(&p, "notes", "# Notes\n\nWhat we keep.\n\n## Deploys\n\nFridays never.\n\n## Kept\n\nStays here.")));
    // As an older record keeps it: a name that ends in a dash.
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute("UPDATE r_wiki_page SET slug = 'notes-', body = json_set(body, '$.slug', 'notes-') WHERE slug = 'notes'", []).unwrap();
    drop(raw);
    let before = need(&w, &p, "notes-");
    let mut deploys = part("Deploys", "notes/deploys");
    deploys.summary = Some("When we deploy".into());
    let done = w.ok(me.clone(), Command::WikiSplit(split(&p, "notes-", before.version, vec![deploys], Some("notes-"))));
    let Output::WikiSplit { overview, relinked, archived, .. } = &done.output else { panic!("{:?}", done.output) };
    assert_eq!(overview.as_ref().map(|o| (o.id.clone(), o.slug.as_str(), o.version)), Some((before.id.clone(), "notes-", before.version + 1)));
    assert_eq!((relinked.len(), archived), (0, &None));
    let after = need(&w, &p, "notes-");
    assert_eq!(after.body, "# Notes\n\nWhat we keep.\n\n- [[notes/deploys]] — When we deploy\n\n## Kept\n\nStays here.");
    assert_eq!(need(&w, &p, "notes/deploys").body, "# Deploys\n\nFridays never.");
    assert!(events_of(&done.events, EventKind::WikiMoved).is_empty(), "in place: never moved");
    let _ = std::fs::remove_dir_all(&dir);
}

/// WB-3F residual r4 (m11): an overview title given with no body of its
/// own takes the place of the page's leftover title heading in the
/// overview made from what its parts left, and is the page's title.
#[test]
fn an_overview_title_replaces_the_leftover_heading_and_the_pages_title() {
    let (mut w, p) = world();
    let me = w.member();
    let before = need(&w, &p, "guide");
    let mut payments = part("Payments", "guide/payments");
    payments.summary = Some("Cards and refunds".into());
    let mut shipping = part("Shipping", "guide/shipping");
    shipping.summary = Some("Two days".into());
    let mut asked = split(&p, "guide", before.version, vec![payments, shipping], Some("guide/index"));
    asked.overview_title = Some("Checkout overview".into());
    w.ok(me.clone(), Command::WikiSplit(asked));
    let index = need(&w, &p, "guide/index");
    assert_eq!(index.body, "# Checkout overview\n\nHow checkout works.\n\n- [[guide/payments]] — Cards and refunds\n- [[guide/shipping]] — Two days\n\n## Notes\n\nKept here.");
    assert!(!index.body.contains("Checkout guide"), "the old title heading is gone: {}", index.body);
    assert_eq!((index.title.as_str(), index.summary.as_str()), ("Checkout overview", before.summary.as_str()));
}

/// WB-3F residual r4: a part whose words, relinked to where the page
/// goes, run past the most a page holds is refused, and nothing is
/// written: no page, no revision.
#[test]
fn a_part_its_relinking_takes_past_the_most_a_page_holds_is_refused_whole() {
    let (mut w, p) = world();
    let me = w.member();
    // At the most a page holds, linking to itself: `[[a]]`, relinked to
    // its overview's longer slug, takes the part past it.
    let mut body = String::from("## Big\n\n[[a]]");
    while body.len() + 6 <= WIKI_BODY_MOST {
        body.push_str(" lorem");
    }
    while body.len() < WIKI_BODY_MOST {
        body.push('x');
    }
    assert_eq!(body.len(), WIKI_BODY_MOST);
    w.ok(me.clone(), Command::WikiWrite(write(&p, "a", &body)));
    let pages = w.store.all::<WikiPage>().unwrap();
    let revisions = w.store.all::<WikiRevision>().unwrap().len();
    let no = w.refused(me.clone(), Command::WikiSplit(split(&p, "a", 1, vec![part("Big", "a-big")], Some("a/overview-of-everything"))));
    let why = no.to_string();
    assert!(why.contains("part `a-big` would hold") && why.contains("over the most a page holds (128 KiB)"), "{why}");
    assert_eq!(w.store.all::<WikiPage>().unwrap(), pages, "no page written, moved or archived");
    assert_eq!(w.store.all::<WikiRevision>().unwrap().len(), revisions, "no revision kept");
    assert!(page(&w, &p, "a-big").is_none() && page(&w, &p, "a/overview-of-everything").is_none() && need(&w, &p, "a").version == 1);
}

/// The guide watching all of `web` and marked for `touched` by one commit,
/// flagged stale only where `stale` says so.
fn marked(touched: &[String], stale: bool) -> (World, ProjectId) {
    let (mut w, p) = world();
    let me = w.member();
    let mut guide = write(&p, "guide", GUIDE);
    guide.expected_version = Some(need(&w, &p, "guide").version);
    guide.watch_paths = Some(vec!["web".into()]);
    guide.change_summary = "Watch all of web".into();
    w.ok(me.clone(), Command::WikiWrite(guide));
    if stale {
        w.ok(me.clone(), Command::WikiFlagStale(WikiFlagStale { contact: None, project: Some(p.clone()), slug: "guide".into(), reason: "too big".into() }));
    }
    w.ok(me, touch(&p, touched));
    let page = need(&w, &p, "guide");
    assert!(page.needs_review && page.stale_reason.is_some() == stale && page.review_commits == ["abc1234"], "{page:?}");
    (w, p)
}

fn touch(p: &ProjectId, paths: &[String]) -> Command {
    Command::WikiCheckWatchPaths(WikiCheckWatchPaths { project: Some(p.clone()), paths: paths.to_vec(), commit: Some("abc1234".into()), ..Default::default() })
}

fn owned(list: &[&str]) -> Vec<String> {
    list.iter().map(|one| (*one).to_owned()).collect()
}

fn watching(section: &str, slug: &str, watch: &[&str]) -> WikiSplitPart {
    WikiSplitPart { watch_paths: Some(owned(watch)), ..part(section, slug) }
}

/// A part given `[]` watches nothing and takes none of the page's marks; one
/// that leaves `watch_paths` out takes the page's paths and marks as before.
#[test]
fn a_part_given_no_watched_paths_watches_none_and_takes_no_marks() {
    let (mut w, p) = marked(&owned(&["web/payments/card.rs"]), false);
    let me = w.member();
    let before = need(&w, &p, "guide");
    w.ok(me.clone(), Command::WikiSplit(split(&p, "guide", before.version, vec![watching("Payments", "guide/payments", &[]), part("Shipping", "guide/shipping")], Some("guide"))));
    let pay = need(&w, &p, "guide/payments");
    assert!(pay.watch_paths.is_empty() && pay.review_paths.is_empty() && pay.review_commits.is_empty() && !pay.needs_review && !pay.review_paths_cut, "{pay:?}");
    assert_eq!((pay.verified_at, &pay.source_commits), (before.verified_at, &owned(&["abc123"])), "no check of it, for that commit or any");
    for slug in ["guide/shipping", "guide"] {
        let kept = need(&w, &p, slug);
        assert_eq!((&kept.watch_paths, &kept.review_paths, &kept.review_commits, kept.needs_review), (&before.watch_paths, &before.review_paths, &before.review_commits, true), "{slug}");
    }
    w.ok(me, touch(&p, &owned(&["web/payments/card.rs", "web/shipping/rate.rs"])));
    assert!(!need(&w, &p, "guide/payments").needs_review, "nothing it watches");
}

/// A part given paths of its own keeps only the marks they meet. With none
/// met it needs no review, and is marked again by a check for the very
/// commit that marked the page: nobody looked at it for that one.
#[test]
fn a_part_given_its_own_watched_paths_keeps_only_the_marks_they_meet() {
    let (mut w, p) = marked(&owned(&["web/payments/card.rs", "web/shipping/rate.rs"]), false);
    let me = w.member();
    let v = need(&w, &p, "guide").version;
    let parts = vec![watching("Payments", "guide/payments", &["web/payments"]), watching("Shipping", "guide/shipping", &["web/returns/**"])];
    w.ok(me.clone(), Command::WikiSplit(split(&p, "guide", v, parts, Some("guide"))));
    let pay = need(&w, &p, "guide/payments");
    assert_eq!((&pay.watch_paths, &pay.review_paths, &pay.review_commits), (&owned(&["web/payments"]), &owned(&["web/payments/card.rs"]), &owned(&["abc1234"])));
    assert!(pay.needs_review && !pay.review_paths_cut);
    let ship = need(&w, &p, "guide/shipping");
    assert_eq!((&ship.watch_paths, ship.review_paths.len(), ship.needs_review), (&owned(&["web/returns/**"]), 0, false));
    assert_eq!((&ship.source_commits, ship.review_commits.len()), (&owned(&["abc123"]), 0));
    w.ok(me, touch(&p, &owned(&["web/returns/form.rs"])));
    assert_eq!(need(&w, &p, "guide/shipping").review_paths, ["web/returns/form.rs"]);
}

/// A full list of marks may have pushed one out: a part still watching some
/// path is looked at though none of those kept meet it, one watching none is
/// not.
#[test]
fn a_part_of_a_page_with_a_full_list_of_marks_still_needs_review() {
    let many: Vec<String> = (0..40).map(|n| format!("web/shipping/{n}.rs")).collect();
    let (mut w, p) = marked(&many, false);
    let me = w.member();
    let v = need(&w, &p, "guide").version;
    let parts = vec![watching("Payments", "guide/payments", &["web/payments"]), watching("Shipping", "guide/shipping", &[])];
    w.ok(me, Command::WikiSplit(split(&p, "guide", v, parts, Some("guide"))));
    let pay = need(&w, &p, "guide/payments");
    assert!(pay.needs_review && pay.review_paths_cut && pay.review_paths.is_empty(), "{pay:?}");
    let ship = need(&w, &p, "guide/shipping");
    assert!(!ship.needs_review && !ship.review_paths_cut && ship.review_paths.is_empty(), "{ship:?}");
}

/// The overview takes the paths given for it, moved or in place, and drops
/// the marks they do not meet; they are refused with no overview to take
/// them, and named as the overview's where one is no path.
#[test]
fn an_overview_takes_the_watched_paths_given_for_it() {
    let parts = || vec![part("Payments", "guide/payments"), part("Shipping", "guide/shipping")];
    for (to, body) in [("guide/index", None), ("guide", None), ("guide/index", Some("# Guide\n\nIts pages.")), ("guide", Some("# Guide\n\nIts pages."))] {
        let (mut w, p) = marked(&owned(&["web/payments/card.rs"]), false);
        let me = w.member();
        let before = need(&w, &p, "guide");
        let given = |watch: &[&str], overview: Option<&str>| WikiSplit { overview_watch_paths: Some(owned(watch)), overview_body: overview.and(body).map(str::to_owned), ..split(&p, "guide", before.version, parts(), overview) };
        let no = w.refused(me.clone(), Command::WikiSplit(given(&[], None)));
        assert!(no.to_string().contains("`overview_watch_paths` describe the overview: pass `overview_slug` with them"), "{no}");
        let no = w.refused(me.clone(), Command::WikiSplit(given(&["web", "ghp_SECRET/../b.rs"], Some(to))));
        assert!(no.to_string().contains("the overview: a watched path stays inside") && !format!("{no:?}").contains("SECRET"), "{no:?}");
        assert_eq!(need(&w, &p, "guide"), before, "nothing written");

        w.ok(me, Command::WikiSplit(given(&[], Some(to))));
        let index = need(&w, &p, to);
        assert!(index.watch_paths.is_empty() && index.review_paths.is_empty() && index.review_commits.is_empty() && !index.needs_review, "{index:?}");
        // One the caller wrote has seen the commit; one made unread has not.
        let seen: &[&str] = if body.is_some() { &["abc123", "abc1234"] } else { &["abc123"] };
        assert_eq!(index.source_commits, seen, "{to}, {body:?}");
        let pay = need(&w, &p, "guide/payments");
        assert_eq!((&pay.watch_paths, &pay.review_paths, pay.needs_review), (&before.watch_paths, &before.review_paths, true), "its parts take the page's still");
    }
}

/// The guide watching `src` in whichever repository of `repos`, its
/// project's, and marked for `touched`, one check each.
fn marked_in(repos: &[&str], touched: &[&str]) -> (World, ProjectId) {
    let (mut w, p) = world();
    let me = w.member();
    let sign_in = GitSignIn::App { secret_ref: "git:docs-bot".into(), how: GitAuth::Token };
    let account: GitAccountId = made(&w.ok(me.clone(), Command::GitAccountAdd(GitAccountAdd { id: None, forge: Forge::Github, host: "github.com".into(), base_url: None, login: "docs-bot".into(), sign_in, token: None })));
    let repos = repos.iter().map(|repo| RepoLink { repo: (*repo).into(), git_account: Some(account.clone()), profile: None, no_ai_attribution: false }).collect();
    w.ok(me.clone(), Command::ProjectSetRepos(ProjectSetRepos { project: p.clone(), repos }));
    let mut guide = write(&p, "guide", GUIDE);
    guide.expected_version = Some(need(&w, &p, "guide").version);
    guide.watch_paths = Some(owned(&["src"]));
    guide.change_summary = "Watch src".into();
    w.ok(me.clone(), Command::WikiWrite(guide));
    for path in touched {
        w.ok(me.clone(), touch(&p, &owned(&[path])));
    }
    let page = need(&w, &p, "guide");
    assert!(page.needs_review && page.stale_at.is_none() && page.review_paths == touched, "{page:?}");
    (w, p)
}

/// The marks left on two parts and the overview of a split of the guide,
/// each given a watched path of its own.
fn left(w: &mut World, p: &ProjectId, watch: [&str; 3]) -> [Vec<String>; 3] {
    let me = w.member();
    let v = need(w, p, "guide").version;
    let mut given = split(p, "guide", v, vec![watching("Payments", "guide/payments", &[watch[0]]), watching("Shipping", "guide/shipping", &[watch[1]])], Some("guide"));
    given.overview_watch_paths = Some(owned(&[watch[2]]));
    w.ok(me, Command::WikiSplit(given));
    ["guide/payments", "guide/shipping", "guide"].map(|slug| {
        let page = need(w, p, slug);
        assert_eq!((page.needs_review, page.review_commits.is_empty()), (!page.review_paths.is_empty(), page.review_paths.is_empty()), "{slug}: {page:?}");
        page.review_paths
    })
}

/// In a project of one repository a mark that names none is in that one:
/// kept by a part watching its path there, dropped by one watching the same
/// path of a repository that is not the project's.
#[test]
fn a_mark_of_a_projects_only_repository_is_kept_by_the_parts_watching_it_there() {
    let (mut w, p) = marked_in(&["https://github.com/Acme/Web.git"], &["src/pay.rs", "acme/web:src/ship.rs"]);
    let kept = left(&mut w, &p, ["acme/web:src/**", "acme/api:src/**", "src/pay.rs"]);
    assert_eq!(kept, [owned(&["src/pay.rs", "acme/web:src/ship.rs"]), vec![], owned(&["src/pay.rs"])]);
}

/// In a project of several a mark that names none may be in any: kept by
/// each part watching its path in one of them, and dropped where the path is
/// not watched. One that names its repository is dropped by every other's.
#[test]
fn a_mark_naming_no_repository_of_several_is_kept_by_the_parts_it_may_be_in() {
    let repos = ["acme/web", "acme/api"];
    let (mut w, p) = marked_in(&repos, &["src/pay.rs"]);
    let kept = left(&mut w, &p, ["acme/web:src/**", "acme/api:src/pay.rs", "acme/web:lib/**"]);
    assert_eq!(kept, [owned(&["src/pay.rs"]), owned(&["src/pay.rs"]), vec![]]);

    let (mut w, p) = marked_in(&repos, &["acme/api:src/pay.rs"]);
    let kept = left(&mut w, &p, ["acme/web:**", "acme/api:src/**", "src"]);
    assert_eq!(kept, [vec![], owned(&["acme/api:src/pay.rs"]), owned(&["acme/api:src/pay.rs"])]);
}

/// Paths given for a part or the overview are no check of it: a page someone
/// flagged stale passes that flag on, and one still watching some path needs
/// review if it did, whatever marks it drops. One watching nothing does not:
/// its flag alone sends it to the next whole review.
#[test]
fn watched_paths_given_never_clear_a_stale_flag() {
    let cases: [(&[&str], bool); 2] = [(&[], false), (&["web/returns"], true)];
    for (watch, needs) in cases {
        let (mut w, p) = marked(&owned(&["web/payments/card.rs"]), true);
        let me = w.member();
        let before = need(&w, &p, "guide");
        let mut given = split(&p, "guide", before.version, vec![watching("Payments", "guide/payments", watch)], Some("guide"));
        given.overview_watch_paths = Some(owned(watch));
        w.ok(me, Command::WikiSplit(given));
        for slug in ["guide/payments", "guide"] {
            let page = need(&w, &p, slug);
            assert_eq!((page.stale_reason.as_deref(), page.stale_at, page.verified_at), (Some("too big"), before.stale_at, before.verified_at), "{slug}");
            assert_eq!(page.freshness(w.now), if needs { WikiFreshness::NeedsReview } else { WikiFreshness::Stale }, "{slug}");
            assert_eq!((&page.watch_paths, page.review_paths.len(), page.needs_review), (&owned(watch), 0, needs), "{slug}: {page:?}");
            // Needing none, it forgets the commit nobody looked at it for.
            assert_eq!((page.review_commits.is_empty(), page.source_commits.contains(&"abc1234".to_owned())), (!needs, needs), "{slug}: {page:?}");
        }
    }
}
