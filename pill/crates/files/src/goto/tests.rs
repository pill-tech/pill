use super::*;

const A: &str = "thr_01JD0000000000000000000001";

fn scratch(tag: &str, line: u32) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-goto-{tag}-{}-{line}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    plain(std::fs::canonicalize(&dir).unwrap())
}

/// A resolved path as a member types it: on Windows without the verbatim
/// `\\?\` that resolving puts before `C:\` (no one types it, and a query is
/// taken for a path by its drive), elsewhere as it is.
fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path,
    }
}

fn write(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

/// An index of `home` (and `threads`) alone: no drive of the machine's.
fn index_of(home: &Path, threads: Option<&Path>, cap: usize) -> QuickIndex {
    QuickIndex::with(home.to_path_buf(), threads.map(|t| Arc::new(ThreadCache::new(t.to_path_buf()))), Arc::new(Volumes::new()), Vec::new, cap)
}

fn ask(index: &QuickIndex, query: &str) -> FilesFound {
    index.find(&FindFiles { id: "f".into(), query: query.into(), ..FindFiles::default() })
}

fn names(found: &FilesFound) -> Vec<String> {
    found.hits.iter().map(|hit| hit.name.clone()).collect()
}

/// [`names`] of the hits whose own name holds `query`: the in-order tier
/// also matches across a whole path, and a temporary folder's own letters
/// (`C:\Users\…\AppData\Local\Temp\…`) can spell a query on the way to
/// an unrelated folder (`…\Library`).
fn named_for(found: &FilesFound, query: &str) -> Vec<String> {
    names(found).into_iter().filter(|name| name.to_lowercase().contains(query)).collect()
}

#[test]
fn hits_rank_exact_then_start_then_word_then_inside_then_in_order() {
    let now = 1_900_000_000_000;
    let old = Some(now - 400 * 86_400_000);
    let at = |path: &str| path.rfind('/').unwrap() + 1;
    let s = |path: &str| score("side", path, at(path), HitKind::File, old, now).unwrap_or(0);
    let ladder = ["/p/side", "/p/Sidebar.tsx", "/p/left-side.ts", "/p/inside.rs", "/p/s_i_d_e.txt", "/p/s/i/d/e/x.txt"];
    let scores: Vec<u32> = ladder.iter().map(|&p| s(p)).collect();
    for pair in scores.windows(2) {
        assert!(pair[0] > pair[1], "{scores:?}");
    }
    assert!(scores.iter().all(|s| *s <= SCORE_MOST));
    assert_eq!(score("side", "/p/other.txt", 3, HitKind::File, old, now), None);
    // A pure function: the same inputs, the same score, wherever asked.
    assert_eq!(s("/p/Sidebar.tsx"), s("/p/Sidebar.tsx"));
    // camelCase starts a word.
    assert!(s("/p/LeftSide.ts") >= 7_000 && s("/p/LeftSide.ts") < 8_000, "{}", s("/p/LeftSide.ts"));
    // Newer lifts, but never past a better kind of match.
    let fresh = score("side", "/p/inside.rs", 3, HitKind::File, Some(now), now).unwrap();
    assert!(fresh > s("/p/inside.rs") && fresh < s("/p/left-side.ts"));
}

#[test]
fn match_indices_are_utf16_units_for_emoji_and_accents() {
    let home = scratch("utf16", line!());
    let root = Root { kind: RootKind::Volume, path: PathBuf::from("/synthetic-utf16"), volume_id: Some("vol:syn-1".into()) };
    let index = QuickIndex::with(home.clone(), None, Arc::new(Volumes::new()), { let root = root.clone(); move || vec![root.clone()] }, 1000);
    index.install(root, &[("/synthetic-utf16/clips/🎬 Trailer café.mov".into(), false, None), ("/synthetic-utf16/ünï/naïve.txt".into(), false, None)]);
    let found = ask(&index, "café");
    let hit = found.hits.iter().find(|h| h.name == "🎬 Trailer café.mov").expect("found by a word with an accent");
    // 🎬 is two units, then a space and "Trailer " (8): café starts at 11.
    assert_eq!(hit.name_matches, vec![11, 12, 13, 14]);
    let name_at = utf16_len("/synthetic-utf16/clips/") as u32;
    assert_eq!(hit.path_matches, vec![name_at + 11, name_at + 12, name_at + 13, name_at + 14]);
    let found = ask(&index, "trailer");
    let hit = &found.hits[0];
    assert_eq!(hit.name_matches, (3..10).collect::<Vec<u32>>());
    // A fuzzy match through accented letters, in characters, never mid-letter.
    let found = ask(&index, "nïv");
    let hit = found.hits.iter().find(|h| h.name == "naïve.txt").expect("naïve");
    assert_eq!(hit.name_matches, vec![0, 2, 3]);
    let found = ask(&index, "naive");
    assert!(found.hits.iter().all(|h| h.name != "naïve.txt"), "ï is not i");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn secrets_and_noise_are_never_indexed_and_dot_names_only_when_asked() {
    let home = scratch("walk", line!());
    write(&home.join("src/components/Sidebar.tsx"), "x");
    write(&home.join("src/node_modules/pkg/Sidebar.js"), "x");
    write(&home.join("src/.git/Sidebar"), "x");
    write(&home.join("src/target/debug/Sidebar"), "x");
    write(&home.join("src/dist/Sidebar.js"), "x");
    write(&home.join("src/.env"), "SECRET=1");
    write(&home.join("src/.env.example"), "A=");
    write(&home.join("src/keys/server.pem"), "KEY");
    write(&home.join(".ssh/id_ed25519"), "KEY");
    write(&home.join(".aws/credentials"), "KEY");
    write(&home.join("work/.ssh/config"), "KEY");
    write(&home.join("notes/.drafts/Sidebar-draft.md"), "x");
    write(&home.join("Library/Caches/Sidebar.cache"), "x");
    write(&home.join("Library/Preferences/Sidebar.plist"), "x");
    let index = index_of(&home, None, 10_000);
    let warm = ask(&index, "");
    assert!(warm.hits.is_empty());
    assert!(index.settle(Duration::from_secs(10)), "the walk ends");
    let found = ask(&index, "sidebar");
    // Only hits named for the query ([`named_for`]).
    assert_eq!(named_for(&found, "sidebar"), vec!["Sidebar.tsx"], "{:?}", found.hits);
    assert!(!found.indexing);
    assert!(found.indexed_at.is_some() && found.indexed_files > 0);
    assert_eq!(found.volumes_indexed, vec![HOME_ID.to_owned()]);
    let hit = &found.hits[0];
    assert_eq!((hit.kind, hit.via, hit.volume_id.as_deref(), hit.thread_id.as_deref()), (HitKind::File, HitVia::Index, Some(HOME_ID), None));
    assert_eq!(hit.name_matches, (0..7).collect::<Vec<u32>>());
    assert_eq!(hit.parent, home.join("src").join("components").to_string_lossy());
    // Dot names when asked; secrets and noise never.
    let hidden = index.find(&FindFiles { id: "f".into(), query: "sidebar".into(), include_hidden: true, ..FindFiles::default() });
    assert_eq!(named_for(&hidden, "sidebar"), vec!["Sidebar.tsx", "Sidebar-draft.md"], "{:?}", hidden.hits);
    for secret in ["id_ed25519", "credentials", "server.pem", ".env", "config"] {
        let found = index.find(&FindFiles { id: "f".into(), query: secret.into(), include_hidden: true, ..FindFiles::default() });
        assert!(found.hits.iter().all(|h| h.name != secret && !h.path.contains("/.ssh") && !h.path.contains("/.aws")), "{secret}: {:?}", found.hits);
    }
    let example = index.find(&FindFiles { id: "f".into(), query: ".env.example".into(), include_hidden: true, ..FindFiles::default() });
    assert_eq!(named_for(&example, ".env.example"), vec![".env.example"], "{:?}", example.hits);
    // Kind, root and volume filters.
    let folders = index.find(&FindFiles { id: "f".into(), query: "components".into(), kind: FindKind::Folder, ..FindFiles::default() });
    assert_eq!(named_for(&folders, "components"), vec!["components"], "{:?}", folders.hits);
    assert!(folders.hits.iter().all(|h| h.kind == HitKind::Folder), "{:?}", folders.hits);
    let files_only = index.find(&FindFiles { id: "f".into(), query: "components".into(), kind: FindKind::File, ..FindFiles::default() });
    assert!(files_only.hits.iter().all(|h| h.kind == HitKind::File), "{:?}", files_only.hits);
    let rooted = index.find(&FindFiles { id: "f".into(), query: "sidebar".into(), root: Some(home.join("notes").to_string_lossy().into_owned()), include_hidden: true, ..FindFiles::default() });
    assert_eq!(named_for(&rooted, "sidebar"), vec!["Sidebar-draft.md"], "{:?}", rooted.hits);
    let elsewhere = index.find(&FindFiles { id: "f".into(), query: "sidebar".into(), volume: Some("vol:other-1".into()), ..FindFiles::default() });
    assert!(elsewhere.hits.is_empty());
    // The system's own folders at the top of a home are listed, not entered.
    let library = ask(&index, "Library");
    assert_eq!(names(&library).first().map(String::as_str), Some("Library"));
    assert!(named_for(&ask(&index, "Sidebar.plist"), "sidebar.plist").is_empty());
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_threads_folder_is_found_tagged_with_its_thread_and_fresh_within_seconds() {
    let home = scratch("threads-home", line!());
    let threads = scratch("threads", line!());
    write(&threads.join(A).join("report.md"), "r");
    write(&threads.join(A).join(".env"), "SECRET=1");
    write(&threads.join("not-a-thread/report-x.md"), "r");
    let index = index_of(&home, Some(&threads), 10_000);
    ask(&index, "");
    assert!(index.settle(Duration::from_secs(10)));
    let found = ask(&index, "report");
    assert_eq!(named_for(&found, "report"), vec!["report.md"], "{:?}", found.hits);
    assert_eq!(found.hits[0].thread_id.as_deref(), Some(A));
    // Its matches are counted by thread, for the hub to hold back.
    assert_eq!(found.thread_matches.get(A), Some(&1), "{:?}", found.thread_matches);
    // A path into the thread's folder says whose it is, the hit kept back
    // by `kind` or not.
    let report = threads.join(A).join("report.md").to_string_lossy().into_owned();
    let jumped = ask(&index, &report);
    let jump = jumped.path_jump.unwrap();
    assert_eq!((jump.status, jump.thread_id.as_deref()), (JumpStatus::Found, Some(A)));
    assert_eq!(jumped.thread_matches.get(A), Some(&1), "{:?}", jumped.thread_matches);
    let folders_only = index.find(&FindFiles { id: "f".into(), query: report.clone(), kind: FindKind::Folder, ..FindFiles::default() });
    let jump = folders_only.path_jump.unwrap();
    assert!(folders_only.hits.iter().all(|h| h.path != report));
    assert_eq!(jump.thread_id.as_deref(), Some(A), "said whose it is even when its hit is held back");
    assert!(named_for(&ask(&index, ".env"), ".env").is_empty());
    // Written a moment ago, the watcher says so: found at once after.
    write(&threads.join(A).join("fresh-note.md"), "n");
    index.mark_dirty(&threads.join(A).join("fresh-note.md"));
    assert!(index.settle(Duration::from_secs(10)));
    let found = ask(&index, "fresh-note");
    assert_eq!(named_for(&found, "fresh-note"), vec!["fresh-note.md"], "{:?}", found.hits);
    assert_eq!(found.hits[0].thread_id.as_deref(), Some(A));
    // Within seconds even unsaid: the threads' segment is good for 3 s.
    write(&threads.join(A).join("later.md"), "n");
    std::thread::sleep(RootKind::Threads.ttl(false) + Duration::from_millis(50));
    ask(&index, "");
    assert!(index.settle(Duration::from_secs(10)));
    // Best first: a looser fuzzy match through the path may follow.
    let later = ask(&index, "later");
    assert_eq!(names(&later).first().map(String::as_str), Some("later.md"), "{:?}", later.hits);
    assert_eq!(later.hits[0].thread_id.as_deref(), Some(A));
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&threads);
}

#[test]
fn changes_the_watcher_lost_are_found_with_no_path_named() {
    let home = scratch("lost-home", line!());
    let threads = scratch("lost-threads", line!());
    write(&home.join("notes.md"), "n");
    write(&threads.join(A).join("report.md"), "r");
    let index = index_of(&home, Some(&threads), 10_000);
    // Watched: looked at again on a timer only once a minute, so what is
    // found sooner was found because it was marked.
    index.set_watched(vec![threads.clone()]);
    ask(&index, "");
    assert!(index.settle(Duration::from_secs(10)));
    write(&threads.join(A).join("lost-note.md"), "n");
    let marked = Instant::now();
    index.mark_lost(None);
    let until = marked + Duration::from_secs(10);
    while named_for(&ask(&index, "lost-note"), "lost-note").is_empty() {
        assert!(Instant::now() < until, "the lost change is found");
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&threads);
}

/// The roots marked to be walked again by `mark`, by path, each unmarked
/// after. No planner goes (nothing was asked), so nothing else marks one.
fn marked(index: &QuickIndex, mark: impl FnOnce(&QuickIndex)) -> Vec<String> {
    mark(index);
    let mut state = index.shared.state();
    let mut out: Vec<String> = state.slots.iter_mut().filter_map(|slot| std::mem::take(&mut slot.dirty).then(|| slot.root.path.to_string_lossy().into_owned())).collect();
    out.sort();
    out
}

#[test]
fn a_rescan_marks_only_watched_roots_at_under_or_around_its_folder() {
    let home = scratch("rescan-home", line!());
    let index = index_of(&home, Some(Path::new("/m/data/threads")), 10_000);
    let root = |kind: RootKind, path: &str| Root { kind, path: PathBuf::from(path), volume_id: None };
    for root in [
        root(RootKind::Home, "/m"),
        root(RootKind::Volume, "/drive"),
        root(RootKind::Cloud, "/m/work/app/cloud"),
        root(RootKind::Place, "/m/work/app"),
        root(RootKind::Place, "/m/work/site"),
        // Named, but its watch could not start: on its own timer.
        root(RootKind::Place, "/m/unwatched"),
        root(RootKind::Threads, "/m/data/threads"),
    ] {
        index.install(root, &[]);
    }
    index.set_watched(["/m/work/app", "/m/work/site", "/m/data/threads"].map(PathBuf::from).to_vec());
    let lost = |under: Option<&str>| marked(&index, |index| index.mark_lost(under.map(Path::new)));
    let all = vec!["/m/data/threads", "/m/work/app", "/m/work/site"];
    // Nowhere named: every watched root, never Home, a drive or a cloud folder.
    assert_eq!(lost(None), all);
    // A folder above: the watched roots under it.
    assert_eq!(lost(Some("/")), all);
    assert_eq!(lost(Some("/m")), all);
    assert_eq!(lost(Some("/m/work")), vec!["/m/work/app", "/m/work/site"]);
    // A root, or a folder in one: that one alone.
    assert_eq!(lost(Some("/m/work/app")), vec!["/m/work/app"]);
    assert_eq!(lost(Some("/m/work/app/src")), vec!["/m/work/app"]);
    // Folders never walked into: nothing in them is indexed.
    for pruned in ["/m/work/app/target", "/m/work/app/target/debug/deps", "/m/work/site/node_modules/pkg", "/m/work/app/.git"] {
        assert!(lost(Some(pruned)).is_empty(), "{pruned}");
    }
    // Where nothing is watched, or a name that only starts the same.
    for elsewhere in ["/m/notes", "/drive/x", "/m/unwatched/x", "/m/work/application", "/m/work/app/cloud/x"] {
        assert!(lost(Some(elsewhere)).is_empty(), "{elsewhere}");
    }
    // Nothing marked wakes nothing.
    let nudged = index.shared.state().nudged;
    index.mark_lost(Some(Path::new("/m/work/app/target")));
    assert_eq!(index.shared.state().nudged, nudged);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_rescan_in_one_threads_folder_looks_at_that_thread_alone() {
    const B: &str = "thr_01JD0000000000000000000002";
    let home = scratch("rescan-threads-home", line!());
    let threads = scratch("rescan-threads", line!());
    write(&threads.join(A).join("one.md"), "1");
    write(&threads.join(B).join("one.md"), "1");
    let index = index_of(&home, Some(&threads), 10_000);
    let cache = index.shared.threads.clone().unwrap();
    index.install(Root { kind: RootKind::Threads, path: threads.clone(), volume_id: None }, &[]);
    index.set_watched(vec![threads.clone()]);
    let held = |thread: &str| cache.scan(thread, 100, &crate::Beside::now()).unwrap().entries.len();
    assert_eq!((held(A), held(B)), (1, 1));
    write(&threads.join(A).join("two.md"), "2");
    write(&threads.join(B).join("two.md"), "2");
    // Watched: each look stands until the watcher says otherwise.
    assert_eq!((held(A), held(B)), (1, 1));
    index.mark_lost(Some(&threads.join(A)));
    assert_eq!((held(A), held(B)), (2, 1), "its thread alone");
    index.mark_lost(Some(&threads));
    assert_eq!((held(A), held(B)), (2, 2), "every thread");
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&threads);
}

#[test]
fn a_project_folder_named_is_indexed_on_its_own_and_left_out_of_homes_walk() {
    let home = scratch("place-home", line!());
    let outside = scratch("place", line!());
    write(&outside.join("app/src/Billing.tsx"), "b");
    write(&home.join("inside/Ledger.md"), "l");
    let index = index_of(&home, None, 10_000);
    let order = |query: &str| FindFiles { id: "f".into(), query: query.into(), roots: vec![outside.join("app").to_string_lossy().into_owned(), home.join("inside").to_string_lossy().into_owned(), "~/../nope".into()], ..FindFiles::default() };
    index.find(&order(""));
    assert!(index.settle(Duration::from_secs(10)));
    let kinds: Vec<RootKind> = index.roots().iter().map(|r| r.kind).collect();
    assert_eq!(kinds, vec![RootKind::Home, RootKind::Place, RootKind::Place]);
    let found = index.find(&order("billing"));
    assert_eq!(named_for(&found, "billing"), vec!["Billing.tsx"], "{:?}", found.hits);
    // Inside home, indexed once: by its own root, not again by home's.
    let found = index.find(&order("ledger"));
    assert_eq!(named_for(&found, "ledger"), vec!["Ledger.md"], "{:?}", found.hits);
    assert_eq!(found.hits[0].volume_id.as_deref(), Some(HOME_ID));
    // Counted once too, held to its folder, where nothing else can match.
    let found = index.find(&FindFiles { root: Some(home.join("inside").to_string_lossy().into_owned()), ..order("ledger") });
    assert_eq!((names(&found), found.total_matched), (vec!["Ledger.md".to_owned()], 1), "{:?}", found.hits);
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&outside);
}

#[test]
fn a_query_that_is_a_path_is_looked_up_beside_the_index() {
    let home = scratch("jump", line!());
    write(&home.join("src/components/Sidebar.tsx"), "x");
    write(&home.join("src/compose.yml"), "x");
    write(&home.join(".ssh/id_ed25519"), "KEY");
    let index = index_of(&home, None, 10_000);
    let text = |rest: &str| home.join(rest).to_string_lossy().into_owned();
    // A path that is there.
    let found = ask(&index, &text("src/components/Sidebar.tsx"));
    let jump = found.path_jump.clone().unwrap();
    assert_eq!((jump.status, jump.kind), (JumpStatus::Found, Some(HitKind::File)));
    assert_eq!(found.hits[0].via, HitVia::Path);
    assert_eq!(found.hits[0].score, SCORE_MOST);
    assert_eq!(found.hits[0].name, "Sidebar.tsx");
    // A path being typed: the names that start like its last part.
    let found = ask(&index, &text("src/comp"));
    let jump = found.path_jump.clone().unwrap();
    assert_eq!(jump.status, JumpStatus::NotFound);
    let direct: Vec<&str> = found.hits.iter().filter(|h| h.via == HitVia::Path).map(|h| h.name.as_str()).collect();
    assert_eq!(direct, vec!["components", "compose.yml"], "{:?}", found.hits);
    assert_eq!(found.hits[0].name_matches, vec![0, 1, 2, 3]);
    // A folder with a trailing separator: it and what is in it.
    let found = ask(&index, &format!("{}/", text("src")));
    assert!(found.hits.iter().any(|h| h.name == "compose.yml" && h.via == HitVia::Path), "{:?}", found.hits);
    // A secret, named whole: never said to be there.
    let found = ask(&index, &text(".ssh/id_ed25519"));
    assert!(found.hits.is_empty(), "{:?}", found.hits);
    assert_eq!(found.path_jump.unwrap().status, JumpStatus::NotFound);
    let found = index.find(&FindFiles { id: "f".into(), query: text(".ss"), include_hidden: true, ..FindFiles::default() });
    assert!(found.hits.is_empty(), "{:?}", found.hits);
    // Not a path: no path jump.
    assert!(ask(&index, "sidebar").path_jump.is_none());
    assert!(path_query("~/x") && path_query("/x") && path_query("C:\\x") && path_query("d:/x") && !path_query("x/y") && !path_query("~x"));
    let _ = std::fs::remove_dir_all(&home);
}

/// A link to a folder is a folder (listed with what is in it when asked
/// with a separator at its end), and a link that leads to a secret is
/// never said, typed whole or listed beside others.
#[cfg(unix)]
#[test]
fn a_linked_folder_is_a_folder_and_a_link_to_a_secret_is_never_said() {
    let home = scratch("link", line!());
    write(&home.join("real/inner.txt"), "x");
    write(&home.join(".ssh/id_ed25519"), "KEY");
    std::os::unix::fs::symlink(home.join("real"), home.join("linked")).unwrap();
    std::os::unix::fs::symlink(home.join(".ssh"), home.join("keys")).unwrap();
    let index = index_of(&home, None, 10_000);
    assert!(ask(&index, "").hits.is_empty());
    assert!(index.settle(Duration::from_secs(10)), "the walk ends");
    // Walked: the link to a secret is never indexed, the linked folder is.
    let found = index.find(&FindFiles { id: "f".into(), query: "keys".into(), include_hidden: true, ..FindFiles::default() });
    assert!(!found.hits.iter().any(|h| h.name == "keys"), "{:?}", found.hits);
    assert!(names(&ask(&index, "linked")).contains(&"linked".to_owned()));
    let text = |rest: &str| home.join(rest).to_string_lossy().into_owned();
    let found = ask(&index, &text("linked"));
    let jump = found.path_jump.clone().unwrap();
    assert_eq!((jump.status, jump.kind), (JumpStatus::Found, Some(HitKind::Folder)), "{jump:?}");
    assert_eq!((found.hits[0].name.as_str(), found.hits[0].kind), ("linked", HitKind::Folder));
    let found = ask(&index, &format!("{}/", text("linked")));
    assert!(found.hits.iter().any(|h| h.name == "inner.txt" && h.via == HitVia::Path), "{:?}", found.hits);
    // Listed beside others: the linked folder as a folder, the link to a secret not at all.
    let found = index.find(&FindFiles { id: "f".into(), query: format!("{}/", home.to_string_lossy()), include_hidden: true, ..FindFiles::default() });
    let linked = found.hits.iter().find(|h| h.name == "linked" && h.via == HitVia::Path).expect("the linked folder");
    assert_eq!(linked.kind, HitKind::Folder);
    assert!(!found.hits.iter().any(|h| h.name == "keys" || h.name == ".ssh"), "{:?}", found.hits);
    // Typed whole: never said to be there, nor what is in it.
    for typed in [text("keys"), format!("{}/", text("keys")), text("keys/id_ed25519")] {
        let found = ask(&index, &typed);
        assert!(found.hits.is_empty(), "{typed}: {:?}", found.hits);
        assert_ne!(found.path_jump.unwrap().status, JumpStatus::Found, "{typed}");
    }
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_root_past_its_share_is_partial_and_said_so() {
    let home = scratch("partial", line!());
    for n in 0..50 {
        write(&home.join(format!("d{}/f{n}.txt", n % 5)), "x");
    }
    let index = index_of(&home, None, 20);
    ask(&index, "");
    assert!(index.settle(Duration::from_secs(10)));
    let found = ask(&index, "f");
    assert!(found.truncated);
    assert_eq!(found.indexed_files, 20);
    let (state, count, indexing) = index.volume_state(HOME_ID);
    assert_eq!((state, count, indexing), (VolumeIndexState::Partial, 20, false));
    assert_eq!(index.volume_state("vol:none").0, VolumeIndexState::Off);
    // Breadth first: the folders near the top were indexed before files deep down.
    // By name too: the temporary folder's own path can spell `d4` ([`named_for`]).
    let found = ask(&index, "d4");
    assert!(found.hits.iter().any(|h| h.kind == HitKind::Folder && h.name == "d4"), "{:?}", found.hits);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn the_newest_files_are_said_newest_first_without_dot_names() {
    let home = scratch("recent", line!());
    let at = |path: &Path, age_s: u64| {
        write(path, "x");
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(std::time::SystemTime::now() - Duration::from_secs(age_s)).unwrap();
    };
    at(&home.join("a/old.txt"), 10_000);
    at(&home.join("a/new.txt"), 5);
    at(&home.join("b/mid.txt"), 500);
    at(&home.join("a/.secret-ish"), 1);
    at(&home.join(".config/app.json"), 1);
    let index = index_of(&home, None, 10_000);
    index.warm(&[]);
    assert!(index.settle(Duration::from_secs(10)));
    let recent = index.recent_files(2);
    let names: Vec<&str> = recent.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, vec!["new.txt", "mid.txt"]);
    assert!(recent.iter().all(|f| f.kind == HitKind::File && f.volume_id.as_deref() == Some(HOME_ID)));
    let _ = std::fs::remove_dir_all(&home);
}

/// Over 100,000 entries, a query is answered well within 100 ms, even in
/// a test build with nothing optimised.
#[test]
fn a_query_over_a_hundred_thousand_entries_is_answered_within_100_ms() {
    let home = scratch("perf", line!());
    let root = Root { kind: RootKind::Volume, path: PathBuf::from("/synthetic-perf"), volume_id: Some("vol:perf-1".into()) };
    let index = QuickIndex::with(home.clone(), None, Arc::new(Volumes::new()), { let root = root.clone(); move || vec![root.clone()] }, ENTRIES_MOST);
    let words = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliet", "kilo", "lima", "mike", "november", "oscar", "papa"];
    let exts = ["rs", "ts", "tsx", "md", "json", "png"];
    let mut entries: Vec<(String, bool, Option<i64>)> = Vec::with_capacity(100_100);
    for n in 0..100_000usize {
        let (a, b, c) = (words[n % 16], words[(n / 16) % 16], words[(n / 256) % 16]);
        entries.push((format!("/synthetic-perf/projects/{c}-{}/src/{b}/{a}{n}.{}", n / 4096, exts[n % 6]), false, Some(1_800_000_000_000 + n as i64)));
    }
    for n in 0..20 {
        entries.push((format!("/synthetic-perf/projects/app-{n}/src/components/Sidebar.tsx"), false, None));
    }
    index.install(root, &entries);
    // The first answer warms home's empty walk; measured after.
    ask(&index, "");
    let mut worst = Duration::ZERO;
    for query in ["sidebar", "sidebar.tsx", "srccompside", "kilo123", "zzzzqqq", "alpha/bravo", "e"] {
        let began = Instant::now();
        let found = ask(&index, query);
        let took = began.elapsed();
        worst = worst.max(took);
        eprintln!("query {query:?}: {} matched, {} hits, {took:?} (ms {})", found.total_matched, found.hits.len(), found.ms);
        assert!(found.indexed_files >= 100_000);
        if query.starts_with("sidebar") {
            assert_eq!(found.hits[0].name, "Sidebar.tsx");
            assert!(found.total_matched >= 20);
        }
    }
    eprintln!("worst query over {} entries: {worst:?}", entries.len());
    for query in ["sidebar", "sidebar.tsx", "srccompside", "kilo123", "zzzzqqq", "alpha/bravo"] {
        let began = Instant::now();
        ask(&index, query);
        assert!(began.elapsed() < Duration::from_millis(100), "{query}: {:?}", began.elapsed());
    }
    let _ = std::fs::remove_dir_all(&home);
}

/// A path typed with a separator at its end, ASCII or not: the folder's
/// own hit has its whole name and its parent, never a cut character.
#[test]
fn a_path_ending_in_a_separator_names_its_folder_whole() {
    let home = scratch("trailing", line!());
    for name in ["src", "Документы", "Études", "Ö-Drive"] {
        write(&home.join(name).join("inside.txt"), "x");
    }
    let index = index_of(&home, None, 10_000);
    for name in ["src", "Документы", "Études", "Ö-Drive"] {
        let folder = home.join(name);
        for typed in [format!("{}/", folder.to_string_lossy()), format!("{}//", folder.to_string_lossy()), format!("{}/./", folder.to_string_lossy()), format!("{}/x/../", folder.to_string_lossy())] {
            let found = ask(&index, &typed);
            assert_eq!(found.error, None, "{typed}");
            let jump = found.path_jump.clone().unwrap();
            assert_eq!(jump.status, JumpStatus::Found, "{typed}");
            assert_eq!(jump.path, folder.to_string_lossy(), "{typed}");
            let own = found.hits.iter().find(|h| h.via == HitVia::Path && h.kind == HitKind::Folder).unwrap_or_else(|| panic!("{typed}: {:?}", found.hits));
            assert_eq!(own.name, name, "{typed}");
            assert_eq!(own.parent, home.to_string_lossy(), "{typed}");
            assert_eq!(own.name_matches.len(), name.chars().count(), "{typed}");
            // What is in it, its parent written without a separator at its end.
            let inside = found.hits.iter().find(|h| h.name == "inside.txt").unwrap_or_else(|| panic!("{typed}: {:?}", found.hits));
            assert_eq!(inside.parent, folder.to_string_lossy(), "{typed}");
            assert!(!inside.path.contains("//"), "{}", inside.path);
        }
    }
    // A name typed in part, accented: the first characters lit, by UTF-16 unit.
    let found = ask(&index, &format!("{}/Ét", home.to_string_lossy()));
    let hit = found.hits.iter().find(|h| h.name == "Études").unwrap();
    assert_eq!(hit.name_matches, vec![0, 1]);
    assert!(lexical(Path::new("/a/b/../c/./")).ends_with("a/c"));
    assert_eq!(lexical(Path::new("/")), PathBuf::from("/"));
    let _ = std::fs::remove_dir_all(&home);
}

/// Shares of the cap are worked out from what each root held: the same
/// always, never more than the cap in all, and the roots walked keep to
/// them, walk after walk.
#[test]
fn the_cap_is_shared_the_same_way_every_time_and_never_passed() {
    assert_eq!(shares(100, &[None, None]), vec![50, 50]);
    let given = shares(1000, &[Some(10), None, None]);
    assert_eq!(given[0], 10 + 1 + 256);
    assert!(given.iter().sum::<usize>() <= 1000, "{given:?}");
    assert_eq!(given, shares(1000, &[Some(10), None, None]), "the same demands, the same shares");
    for demands in [vec![Some(5000), Some(5000), Some(5000)], vec![None; 7], vec![Some(0), None, Some(900_000)]] {
        assert!(shares(250_000, &demands).iter().sum::<usize>() <= 250_000, "{demands:?}");
    }

    let home = scratch("cap-home", line!());
    let a = scratch("cap-a", line!());
    let b = scratch("cap-b", line!());
    for n in 0..200 {
        write(&a.join(format!("a{n}.txt")), "x");
        write(&b.join(format!("b{n}.txt")), "x");
    }
    let index = index_of(&home, None, 150);
    let order = |fresh: bool| FindFiles { id: "f".into(), roots: vec![a.to_string_lossy().into_owned(), b.to_string_lossy().into_owned()], fresh, ..FindFiles::default() };
    let mut seen = Vec::new();
    for round in 0..3 {
        index.find(&order(round > 0));
        assert!(index.settle(Duration::from_secs(10)));
        let found = index.find(&order(false));
        assert!(found.indexed_files <= 150, "round {round}: {}", found.indexed_files);
        assert!(found.truncated);
        seen.push(found.indexed_files);
    }
    assert_eq!(seen[1], seen[2], "the shares never swing: {seen:?}");
    for dir in [&home, &a, &b] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// iCloud Drive and the cloud storage folders under `~/Library` are found,
/// while the rest of `~/Library` is not walked into.
#[test]
fn icloud_drive_and_cloud_storage_are_indexed_beside_home() {
    let home = scratch("cloud", line!());
    write(&home.join("Library/Mobile Documents/com~apple~CloudDocs/Plans.pages"), "x");
    write(&home.join("Library/CloudStorage/Dropbox/Budget.xlsx"), "x");
    write(&home.join("Library/Preferences/Hidden.plist"), "x");
    let index = index_of(&home, None, 10_000);
    ask(&index, "");
    assert!(index.settle(Duration::from_secs(10)));
    let kinds: Vec<RootKind> = index.roots().iter().map(|r| r.kind).collect();
    assert_eq!(kinds.iter().filter(|k| **k == RootKind::Cloud).count(), 2, "{kinds:?}");
    for (query, name) in [("plans", "Plans.pages"), ("budget", "Budget.xlsx")] {
        let found = ask(&index, query);
        assert_eq!(named_for(&found, query), vec![name], "{query}: {:?}", found.hits);
        assert_eq!(found.hits[0].volume_id.as_deref(), Some(HOME_ID));
    }
    assert!(named_for(&ask(&index, "Hidden.plist"), "hidden.plist").is_empty());
    let _ = std::fs::remove_dir_all(&home);
}

/// A resolved Windows path is shown without its `\\?\`.
#[test]
fn a_resolved_windows_path_is_shown_without_its_prefix() {
    assert_eq!(crate::shown_path(PathBuf::from(r"\\?\C:\Users\ana")), PathBuf::from(r"C:\Users\ana"));
    assert_eq!(crate::shown_path(PathBuf::from(r"\\?\UNC\server\share\x")), PathBuf::from(r"\\server\share\x"));
    assert_eq!(crate::shown_path(PathBuf::from("/srv/a")), PathBuf::from("/srv/a"));
}

/// A thread's folder inside Pill's own state (as on Linux,
/// `~/.local/share/pill`): a link inside it to elsewhere inside it is
/// found, as `files.list` lists it; one out of it to another thread's
/// folder never is.
#[cfg(unix)]
#[test]
fn a_link_inside_a_threads_own_folder_is_found_but_never_one_to_another_threads() {
    let home = scratch("thread-link-home", line!());
    let state = scratch("thread-link-state", line!());
    let threads = state.join(".local/share/pill/node/threads");
    let own = threads.join(A);
    write(&own.join("out/v3.md"), "v3");
    write(&threads.join("thr_01JD0000000000000000000002/elsewhere-notes.md"), "B's");
    std::os::unix::fs::symlink("out/v3.md", own.join("latest-draft")).unwrap();
    std::os::unix::fs::symlink("../thr_01JD0000000000000000000002/elsewhere-notes.md", own.join("other-draft")).unwrap();
    let index = index_of(&home, Some(&threads), 10_000);
    ask(&index, "");
    assert!(index.settle(Duration::from_secs(10)));
    let found = ask(&index, "latest-draft");
    assert_eq!(named_for(&found, "latest-draft"), vec!["latest-draft"], "{:?}", found.hits);
    assert_eq!(found.hits[0].thread_id.as_deref(), Some(A));
    // A looser match by name may follow; the link out never does.
    let other = ask(&index, "other-draft");
    assert!(!names(&other).contains(&"other-draft".to_owned()), "{:?}", other.hits);
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&state);
}

/// Once the pause after a walk that could not tell what is mounted ends, the
/// planner is told: a walk asked for just before is started again then, not at
/// its own next look, up to a whole tick later.
#[test]
fn a_walk_that_could_not_tell_what_is_mounted_is_started_again_as_its_pause_ends() {
    let home = scratch("blind-wake", line!());
    let index = index_of(&home, None, 1_000);
    let (blind, walks) = (&index.shared.blind.0, &index.shared.blind.1);
    blind.store(true, Ordering::Release);
    let next = |after: usize| {
        let began = Instant::now();
        while walks.load(Ordering::Acquire) <= after {
            assert!(began.elapsed() < Duration::from_secs(30), "walked again");
            std::thread::sleep(Duration::from_millis(2));
        }
        Instant::now()
    };
    // Asked just before the pause ends, the planner has only begun to wait: not
    // told that it ended, it looks again nearly a whole tick after. (The best of
    // a few: a busy machine is late.)
    let soon = (0..5).any(|_| {
        index.note(&[], true);
        let began = next(walks.load(Ordering::Acquire));
        std::thread::sleep(TICK * 9 / 10);
        index.note(&[], true);
        next(walks.load(Ordering::Acquire)).duration_since(began) < TICK * 3 / 2
    });
    assert!(soon, "as the pause ends");
    drop(index);
    let _ = std::fs::remove_dir_all(&home);
}

/// Walks that cannot tell what is mounted, where the planner can (too many files
/// open, on and off), are started again after a pause, never one upon another,
/// however often it is asked meanwhile; and once they can, what was asked for is
/// found. An index let go of meanwhile ends.
#[test]
fn a_walk_that_cannot_tell_what_is_mounted_is_started_again_after_a_pause() {
    let home = scratch("blind", line!());
    write(&home.join("needle.txt"), "x");
    let index = index_of(&home, None, 1_000);
    let (blind, walks) = (&index.shared.blind.0, &index.shared.blind.1);
    blind.store(true, Ordering::Release);
    let began = Instant::now();
    while began.elapsed() < TICK * 5 / 2 {
        // Asked fresh: so each walk that cannot be made asks for another too.
        index.note(&[], true);
        std::thread::sleep(Duration::from_millis(5));
    }
    let (tried, ticks) = (walks.load(Ordering::Acquire), began.elapsed().as_secs() as usize);
    assert!(tried >= 2, "tried again: {tried}");
    assert!(tried <= ticks + 2, "one a tick at most: {tried} in {ticks} s");
    assert!(names(&ask(&index, "needle")).is_empty());
    blind.store(false, Ordering::Release);
    assert!(index.settle(Duration::from_secs(10)), "walked once it can be");
    assert_eq!(names(&ask(&index, "needle")), ["needle.txt"]);
    // Let go in the pause, it ends with its threads.
    blind.store(true, Ordering::Release);
    index.note(&[], true);
    let shared = Arc::downgrade(&index.shared);
    let before = walks.load(Ordering::Acquire);
    while walks.load(Ordering::Acquire) == before {
        assert!(began.elapsed() < Duration::from_secs(30), "walked again");
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(index);
    while shared.strong_count() > 0 {
        assert!(began.elapsed() < Duration::from_secs(30), "let go");
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = std::fs::remove_dir_all(&home);
}
