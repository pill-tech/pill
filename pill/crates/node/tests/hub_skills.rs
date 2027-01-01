//! The hub's skills on a node, against a stand-in hub that serves their
//! files a piece at a time (`architecture/centralized-skills-and-mcp`,
//! Slice 2): a turn's skills are fetched into the node's cache once and
//! laid out in the thread's own folder where every harness reads them; the
//! next turn's skills replace them, a skill no longer given is gone, a
//! skill the hub will not serve is left out without stopping the turn; and
//! the node lists its own skill folders for the hub, changing nothing.
//!
//! Run with `cargo test -p pill-node --test hub_skills`.

// Its stand-in hub serving skills is used by a Unix-only test alone.
#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

mod common;

#[cfg(unix)]
use std::path::Path;
use std::time::Duration;

use common::*;
use pill_proto::wire::{AskBefore, CreateThread, HubFrame, HUB_SKILLS_FEATURE};
use pill_proto::{skill_bundle_hash, DetectLocalSkills, ResolvedSkill, SkillFileEntry};

const STAND_IN: &str = "mock";
const SOON: Duration = Duration::from_secs(60);

/// A skill the stand-in hub serves: its files kept by their hash.
fn served(hub: &Hub, id: &str, slug: &str, files: &[(&str, &[u8], bool)]) -> ResolvedSkill {
    let files: Vec<SkillFileEntry> = files.iter().map(|(path, bytes, executable)| SkillFileEntry { path: (*path).into(), sha256: hub.keep_skill_blob(bytes), size: bytes.len() as u64, executable: *executable }).collect();
    ResolvedSkill { id: id.parse().unwrap(), slug: slug.into(), bundle_hash: skill_bundle_hash(&files), files }
}

/// A turn given `skills`, as the hub sends one.
async fn turn_with(hub: &Hub, thread: &pill_proto::ThreadId, words: &str, skills: &[ResolvedSkill]) {
    let (id, frame) = hub.turn_frame(thread, words, None);
    let HubFrame::StartTurn(mut turn) = frame else { panic!("a turn") };
    turn.skills = skills.to_vec();
    let applied = hub.order(&id, &HubFrame::StartTurn(turn)).await;
    assert!(applied.ok, "the turn was not taken: {:?}", applied.error);
}

#[cfg(unix)]
fn runnable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|meta| meta.permissions().mode() & 0o111 != 0)
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turns_skills_are_fetched_once_and_laid_out_for_it_alone() {
    let scratch = Scratch::new("hub-skills");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(1, SOON).await;
    assert!(hub.seen(|seen| seen.hellos[0].features.iter().any(|f| f == HUB_SKILLS_FEATURE)), "the node says it takes the hub's skills");
    let thread = hub.create("Write the docs", STAND_IN).await;
    let own = std::fs::canonicalize(node.data.join("threads").join(thread.as_str())).expect("the thread's own folder");

    let big: Vec<u8> = (0..(pill_proto::SKILL_BLOB_PIECE_MOST as usize + 99)).map(|n| (n % 239) as u8).collect();
    let notes = served(&hub, "skl_01ARZ3NDEKTSV4RRFFQ69G5F01", "notes", &[("SKILL.md", b"---\nname: notes\n---\n# Notes v1\n", false), ("scripts/tidy.sh", b"#!/bin/sh\necho tidy\n", true), ("references/data.bin", &big, false)]);
    let kit = served(&hub, "skl_01ARZ3NDEKTSV4RRFFQ69G5F02", "kit", &[("SKILL.md", b"# Kit\n", false)]);
    turn_with(&hub, &thread, "Start", &[kit.clone(), notes.clone()]).await;
    hub.turns_ended(&thread, 1, SOON).await;
    // In the running harness's folder of skills alone (the stand-in names
    // none of its own: `.agents/skills`).
    let at = own.join(".agents/skills");
    assert_eq!(std::fs::read(at.join("notes/references/data.bin")).unwrap(), big);
    assert!(runnable(&at.join("notes/scripts/tidy.sh")));
    assert!(at.join("kit/SKILL.md").is_file());
    for other in [".claude/skills", ".gemini/skills"] {
        assert!(!own.join(other).exists(), "{other}: never every harness's folder");
    }
    let reads = hub.seen(|seen| seen.skill_reads.len());
    assert_eq!(reads, 5, "each file once, the big one in two pieces");
    assert_eq!(hub.seen(|seen| seen.bundle_reads.len()), 0, "a hub that never said it sends skills whole is never asked to");
    let cached = node.data.join("skill_cache").join(pill_proto::skill_cache_name(&notes.bundle_hash).unwrap());
    assert!(cached.join("SKILL.md").is_file(), "kept by its content");

    // The next turn, given the same: nothing fetched again.
    turn_with(&hub, &thread, "Again", &[kit.clone(), notes.clone()]).await;
    hub.turns_ended(&thread, 2, SOON).await;
    assert_eq!(hub.seen(|seen| seen.skill_reads.len()), reads, "a cache hit");

    // A new version of one, the other taken away on the hub: the new laid
    // out, the other gone.
    let notes2 = served(&hub, "skl_01ARZ3NDEKTSV4RRFFQ69G5F01", "notes", &[("SKILL.md", b"---\nname: notes\n---\n# Notes v2\n", false)]);
    turn_with(&hub, &thread, "Updated", std::slice::from_ref(&notes2)).await;
    hub.turns_ended(&thread, 3, SOON).await;
    assert!(std::fs::read_to_string(own.join(".agents/skills/notes/SKILL.md")).unwrap().contains("v2"));
    assert!(!own.join(".agents/skills/notes/scripts").exists(), "the old version's files go with it");
    assert!(!own.join(".agents/skills/kit").exists());

    // One the hub will not serve: left out, and the turn still runs.
    let refused = ResolvedSkill { id: "skl_01ARZ3NDEKTSV4RRFFQ69G5F03".parse().unwrap(), slug: "secret".into(), bundle_hash: String::new(), files: vec![SkillFileEntry { path: "SKILL.md".into(), sha256: "0".repeat(64), size: 3, executable: false }] };
    let refused = ResolvedSkill { bundle_hash: skill_bundle_hash(&refused.files), ..refused };
    turn_with(&hub, &thread, "And this", &[notes2.clone(), refused]).await;
    hub.turns_ended(&thread, 4, SOON).await;
    assert!(!own.join(".agents/skills/secret").exists());
    assert!(own.join(".agents/skills/notes/SKILL.md").is_file());

    // None given: none laid out.
    turn_with(&hub, &thread, "Bare", &[]).await;
    hub.turns_ended(&thread, 5, SOON).await;
    assert!(!own.join(".agents/skills/notes").exists());
    node.stop();
}

#[cfg(unix)]
fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git").args(["-c", "user.name=Someone", "-c", "user.email=someone@forge.invalid", "-c", "commit.gpgsign=false"]).args(args).current_dir(dir).output().expect("git");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A thread in a worktree the node made for it has its turn's skills named
/// in the `info/exclude` of the repository it was made from, so `git status`
/// shows none of them: the node finds that repository by its own store.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_worktrees_skills_are_kept_out_of_git_in_the_repository_it_was_made_from() {
    let scratch = Scratch::new("hub-skills-worktree");
    let repo = scratch.dir.join("work/app");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("page.ts"), "export const title = 'old';\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    let exclude = repo.join(".git/info/exclude");
    let named = || std::fs::read_to_string(&exclude).unwrap_or_default().lines().any(|line| line == "/.agents/skills/notes");
    assert!(!named());

    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(1, SOON).await;
    let thread = hub.new_thread_id();
    let create = HubFrame::CreateThread(CreateThread {
        id: "create-worktree".into(),
        thread: thread.clone(),
        title: "Edit the page".into(),
        harness: STAND_IN.into(),
        model: None,
        folder: Some(repo.to_string_lossy().into_owned()),
        ask_before: AskBefore::Nothing,
        worktree: true,
        reads_only: false,
        moved: false,
        base: 0,
        folder_threads: Vec::new(),
    });
    let made = hub.order("create-worktree", &create).await;
    assert!(made.ok, "{:?}", made.error);
    let tree = node.data.join("threads").join(thread.as_str()).join("tree");
    assert!(tree.join("page.ts").is_file(), "a worktree of its own");

    let notes = served(&hub, "skl_01ARZ3NDEKTSV4RRFFQ69G5F01", "notes", &[("SKILL.md", b"# Notes\n", false)]);
    turn_with(&hub, &thread, "Start", std::slice::from_ref(&notes)).await;
    hub.turns_ended(&thread, 1, SOON).await;
    assert!(tree.join(".agents/skills/notes/SKILL.md").is_file(), "laid out in the worktree");
    assert!(named(), "named in the repository's exclude file: {:?}", std::fs::read_to_string(&exclude));
    assert_eq!(git(&tree, &["status", "--porcelain", "--untracked-files=all"]), "", "the worktree stays clean");
    assert_eq!(git(&repo, &["status", "--porcelain", "--untracked-files=all"]), "", "and the checkout");
    node.stop();
}

/// The archive of `files`, as the hub packs one.
fn packed(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
    let mut files = files.to_vec();
    files.sort();
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
    for (path, bytes, executable) in files {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_size(bytes.len() as u64);
        header.set_mode(if executable { 0o555 } else { 0o444 });
        tar.append_data(&mut header, path, bytes).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap()
}

/// From a hub that says it sends skills whole, a skill of several files is
/// read in one archive and none of its files by itself; one of a single
/// file, or one the hub will not send whole, a file at a time.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hub_that_sends_skills_whole_is_asked_for_them_so() {
    let scratch = Scratch::new("hub-skills-whole");
    let hub = Hub::start().await;
    let notes_files: [(&str, &[u8], bool); 3] = [("SKILL.md", b"# Notes\n", false), ("scripts/tidy.sh", b"#!/bin/sh\necho tidy\n", true), ("refs/a.md", b"a\n", false)];
    let notes = served(&hub, "skl_01ARZ3NDEKTSV4RRFFQ69G5F01", "notes", &notes_files);
    let kit = served(&hub, "skl_01ARZ3NDEKTSV4RRFFQ69G5F02", "kit", &[("SKILL.md", b"# Kit\n", false)]);
    let odd = served(&hub, "skl_01ARZ3NDEKTSV4RRFFQ69G5F03", "odd", &[("SKILL.md", b"# Odd\n", false), ("refs/b.md", b"b\n", false)]);
    hub.sends_bundles(std::collections::HashMap::from([(notes.bundle_hash.clone(), packed(&notes_files))]));
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5")]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Write the docs", STAND_IN).await;
    let own = std::fs::canonicalize(node.data.join("threads").join(thread.as_str())).expect("the thread's own folder");
    turn_with(&hub, &thread, "Start", &[kit.clone(), notes.clone(), odd.clone()]).await;
    hub.turns_ended(&thread, 1, SOON).await;
    let at = own.join(".agents/skills");
    assert_eq!(std::fs::read_to_string(at.join("notes/refs/a.md")).unwrap(), "a\n");
    assert!(runnable(&at.join("notes/scripts/tidy.sh")) && !runnable(&at.join("notes/SKILL.md")));
    assert!(at.join("kit/SKILL.md").is_file());
    assert_eq!(std::fs::read_to_string(at.join("odd/refs/b.md")).unwrap(), "b\n", "refused whole, fetched file by file");
    let mut whole: Vec<String> = hub.seen(|seen| seen.bundle_reads.iter().map(|read| read.bundle_hash.clone()).collect());
    whole.sort();
    let mut asked = vec![notes.bundle_hash.clone(), odd.bundle_hash.clone()];
    asked.sort();
    assert_eq!(whole, asked, "each skill of several files asked for once, whole");
    let mut alone: Vec<String> = hub.seen(|seen| seen.skill_reads.iter().map(|read| read.sha256.clone()).collect());
    alone.sort();
    let mut files: Vec<String> = kit.files.iter().chain(&odd.files).map(|file| file.sha256.clone()).collect();
    files.sort();
    assert_eq!(alone, files, "no file of the one that came whole");
    node.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_node_lists_its_own_skill_folders_for_the_hub_and_changes_nothing() {
    let scratch = Scratch::new("hub-skills-detect");
    let home = scratch.dir.join("home");
    std::fs::create_dir_all(home.join(".claude/skills/review-kit/scripts")).unwrap();
    std::fs::write(home.join(".claude/skills/review-kit/SKILL.md"), "---\nname: review-kit\n---\n").unwrap();
    std::fs::write(home.join(".claude/skills/review-kit/scripts/run.sh"), "echo\n").unwrap();
    std::fs::create_dir_all(home.join(".agents/skills/loose")).unwrap();
    std::fs::write(home.join(".agents/skills/loose/notes.md"), "x").unwrap();
    let hub = Hub::start().await;
    let real_home = home.to_string_lossy().into_owned();
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("PILL_NODE_REAL_HOME", real_home.as_str())]);
    hub.hellos(1, SOON).await;
    assert!(hub.send(&HubFrame::DetectLocalSkills(DetectLocalSkills { id: "skills:1".into() })));
    let found = hub.wait("the node's skill folders", SOON, |seen| seen.local_skills.first().cloned()).await;
    assert_eq!((found.id.as_str(), found.error.as_deref()), ("skills:1", None));
    let review = found.skills.iter().find(|skill| skill.slug == "review-kit").expect("its own skill folder");
    assert!(review.has_skill_md && review.file_count == 2 && !review.already_on_hub, "{review:?}");
    assert!(review.path.ends_with(".claude/skills/review-kit"), "{}", review.path);
    let loose = found.skills.iter().find(|skill| skill.slug == "loose").expect("a folder with no SKILL.md, listed as such");
    assert!(!loose.has_skill_md);
    assert!(home.join(".claude/skills/review-kit/SKILL.md").is_file(), "left as it was");
    node.stop();
}
