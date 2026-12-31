use std::sync::atomic::AtomicBool;
use std::sync::mpsc;

use super::*;

/// A folder of its own for each test, made from `files` (path, body).
fn tree(name: &str, files: &[(&str, &[u8])]) -> PathBuf {
    let root = std::env::temp_dir().join(format!("pill-files-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    for (path, body) in files {
        let path = at(&root, path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }
    std::fs::canonicalize(root).unwrap()
}

/// `rest` (with `/`) under `root`, a part at a time: a resolved Windows path
/// (`\\?\`) takes `/` as part of a name.
fn at(root: &Path, rest: &str) -> PathBuf {
    rest.split('/').fold(root.to_path_buf(), |path, part| path.join(part))
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn find(root: &Path, query: &str, what: SearchWhat, tweak: impl FnOnce(&mut SearchFiles)) -> (Vec<FileMatch>, SearchEnd) {
    let mut order = SearchFiles { id: "s".into(), folder: text(root), within: vec![text(root)], query: query.into(), what, ..SearchFiles::default() };
    tweak(&mut order);
    let (send, take) = mpsc::channel();
    let end = search(&order, &AtomicBool::new(false), send);
    let mut found: Vec<FileMatch> = take.try_iter().collect();
    found.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    (found, end)
}

#[test]
fn a_folder_is_listed_by_name_a_page_at_a_time() {
    let root = tree("list", &[("b.txt", b"bb"), ("a.txt", b"a"), (".hid", b""), ("c/d.txt", b"d")]);
    let order = |after: Option<&str>| ListFolder { id: "l".into(), path: text(&root), within: vec![text(&root)], after: after.map(str::to_owned), limit: Some(2), unrestricted: false, allowed_threads: None, ..ListFolder::default() };
    let first = list(&order(None));
    assert_eq!(first.error, None);
    assert_eq!(first.entries.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>(), [".hid", "a.txt"]);
    assert!(first.entries[0].hidden && !first.entries[1].hidden);
    assert_eq!(first.after.as_deref(), Some("a.txt"));
    let second = list(&order(first.after.as_deref()));
    assert_eq!(second.entries.iter().map(|entry| (entry.name.as_str(), entry.kind, entry.size)).collect::<Vec<_>>(), [("b.txt", FileKind::File, 2), ("c", FileKind::Folder, 0)]);
    assert_eq!(second.after, None, "the last page");
}

#[test]
fn a_file_is_read_in_pieces_as_text_or_as_base64() {
    let root = tree("read", &[("t.txt", "héllo wörld".as_bytes()), ("b.bin", &[0, 159, 146, 150, 255])]);
    let order = |path: &str, offset: u64, length: u64| ReadFile { id: "r".into(), path: text(&root.join(path)), within: vec![text(&root)], offset, length: Some(length), thread: None, unrestricted: false, allowed_threads: None, ..ReadFile::default() };
    let piece = read(&order("t.txt", 0, 5));
    assert_eq!(piece.size, 13);
    // "héll" is 5 bytes; the piece holds whole characters only.
    assert_eq!((piece.text.as_deref(), piece.length), (Some("héll"), 5));
    let piece = read(&order("t.txt", 2, 3));
    assert!(piece.text.is_none() && piece.base64.is_some(), "a piece that begins inside a character is not text: {piece:?}");
    let piece = read(&order("b.bin", 0, 100));
    assert_eq!((piece.base64.as_deref(), piece.length, piece.text), (Some("AJ+Slv8="), 5, None));
}

#[test]
fn nothing_outside_the_places_it_may_read_is_listed_read_or_searched() {
    let root = tree("places", &[("in/a.txt", b"secret"), ("out/b.txt", b"secret")]);
    let within = vec![text(&root.join("in"))];
    let outside = ReadFile { id: "r".into(), path: text(&at(&root, "out/b.txt")), within: within.clone(), ..ReadFile::default() };
    assert!(read(&outside).error.unwrap().contains("not inside"));
    // Windows does not resolve `..` in a resolved (`\\?\`) path: there it is
    // refused as not found.
    let climbing = ReadFile { path: text(&at(&root, "in/../out/b.txt")), ..outside.clone() };
    let refused = read(&climbing).error.unwrap();
    assert!(refused.contains("not inside") || cfg!(windows), "{refused}");
    let none = ListFolder { id: "l".into(), path: text(&root), within: vec![], ..ListFolder::default() };
    assert!(list(&none).error.unwrap().contains("no place"));
    let mut order = SearchFiles { id: "s".into(), folder: text(&root), within, query: "secret".into(), what: SearchWhat::Contents, ..SearchFiles::default() };
    let (send, _take) = mpsc::channel();
    assert!(search(&order, &AtomicBool::new(false), send.clone()).error.unwrap().contains("not inside"));
    order.folder = text(&root.join("in"));
    let end = search(&order, &AtomicBool::new(false), send);
    assert_eq!((end.matches, end.error), (1, None));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("out"), at(&root, "in/link")).unwrap();
        let through = ReadFile { path: text(&at(&root, "in/link/b.txt")), ..outside };
        assert!(read(&through).error.unwrap().contains("not inside"), "a link that leads out is not followed out");
    }
}

#[test]
fn a_name_search_walks_as_ripgrep_does() {
    let root = tree(
        "names",
        &[
            (".gitignore", b"target/\n*.log\n"),
            ("src/main.rs", b""),
            ("src/Main_test.rs", b""),
            ("target/main.rs", b""),
            ("main.log", b""),
            (".git/main.rs", b""),
            ("docs/sub/.ignore", b"skip.md\n"),
            ("docs/sub/main.md", b""),
            ("docs/sub/skip.md", b""),
        ],
    );
    let (found, end) = find(&root, "main", SearchWhat::Names, |_| {});
    let paths: Vec<&str> = found.iter().map(|found| found.path.as_str()).collect();
    assert_eq!(paths, ["docs/sub/main.md", "src/Main_test.rs", "src/main.rs"], "{end:?}");
    assert_eq!((end.via.as_str(), end.fell_back.as_deref(), end.stopped, end.limited), ("walk", None, false, false));
    // A capital letter makes case count.
    let (found, _) = find(&root, "Main", SearchWhat::Names, |_| {});
    assert_eq!(found.iter().map(|found| found.path.as_str()).collect::<Vec<_>>(), ["src/Main_test.rs"]);
    // A regular expression.
    let (found, _) = find(&root, r"^ma.*\.rs$", SearchWhat::Names, |order| {
        order.regex = true;
        order.case = Some(true);
    });
    assert_eq!(found.iter().map(|found| found.path.as_str()).collect::<Vec<_>>(), ["src/main.rs"]);
}

#[test]
fn a_contents_search_gives_each_matching_line_once_and_leaves_binary_files_alone() {
    let root = tree(
        "contents",
        &[
            ("a.rs", b"fn main() {\n    let x = 1; // TODO todo\n}\nTODO: the end"),
            ("b.bin", b"TODO\0 binary"),
            ("c.txt", b"nothing here\r\nTodo with a carriage return\r\n"),
        ],
    );
    let (found, end) = find(&root, "todo", SearchWhat::Contents, |_| {});
    #[allow(clippy::type_complexity)]
    let lines: Vec<(&str, Option<u64>, Option<u64>, Option<&str>)> = found.iter().map(|found| (found.path.as_str(), found.line, found.column, found.text.as_deref())).collect();
    assert_eq!(
        lines,
        [
            ("a.rs", Some(2), Some(18), Some("    let x = 1; // TODO todo")),
            ("a.rs", Some(4), Some(0), Some("TODO: the end")),
            ("c.txt", Some(2), Some(0), Some("Todo with a carriage return")),
        ]
    );
    assert_eq!((end.files, end.matches), (3, 3));
}

#[test]
fn a_search_ends_at_its_limit_or_when_it_is_stopped() {
    let files: Vec<(String, Vec<u8>)> = (0..200).map(|n| (format!("f{n:03}.txt"), b"needle\nneedle\n".to_vec())).collect();
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(path, body)| (path.as_str(), body.as_slice())).collect();
    let root = tree("limit", &refs);
    let (found, end) = find(&root, "needle", SearchWhat::Contents, |order| order.limit = Some(25));
    assert_eq!((found.len(), end.matches, end.limited, end.stopped), (25, 25, true, false));
    let order = SearchFiles { id: "s".into(), folder: text(&root), within: vec![text(&root)], query: "needle".into(), what: SearchWhat::Contents, ..SearchFiles::default() };
    let (send, _take) = mpsc::channel();
    let end = search(&order, &AtomicBool::new(true), send);
    assert!(end.stopped && end.matches == 0, "{end:?}");
}

#[test]
fn a_name_search_that_asks_for_the_index_says_how_it_was_answered() {
    let root = tree("index", &[("found-me.txt", b"")]);
    let (found, end) = find(&root, "found-me", SearchWhat::Names, |order| order.index = true);
    assert_eq!(found.iter().map(|found| found.path.as_str()).collect::<Vec<_>>(), ["found-me.txt"], "{end:?}");
    // A fresh folder in the temporary folder: no index covers it yet, so the
    // node walks, and says why.
    match end.via.as_str() {
        "walk" => assert!(end.fell_back.is_some(), "{end:?}"),
        other => assert!(["spotlight", "windows_search", "plocate"].contains(&other), "{end:?}"),
    }
    eprintln!("answered by {} ({:?})", end.via, end.fell_back);
    let (_, end) = find(&root, "found.*", SearchWhat::Names, |order| {
        order.index = true;
        order.regex = true;
    });
    assert_eq!(end.via, "walk");
    assert!(end.fell_back.unwrap().contains("regular expression"));
}

#[test]
fn keys_keychains_and_pills_own_state_are_never_read_even_inside_a_place() {
    let root = tree(
        "secrets",
        &[
            ("work/notes.txt", b"plain"),
            ("work/.ssh/id_ed25519", b"PRIVATE KEY"),
            ("work/.aws/credentials", b"aws key"),
            ("work/Library/Keychains/login.keychain-db", b"keychain"),
            ("work/.codex/auth.json", b"codex key"),
            ("work/.claude/.credentials.json", b"claude key"),
            ("work/.gemini/oauth_creds.json", b"gemini key"),
            ("work/.local/share/opencode/auth.json", b"opencode key"),
            ("work/.config/glab-cli/config.yml", b"glab key"),
            ("work/.netrc", b"machine forge login me password key"),
            ("work/.git-credentials", b"https://me:key@forge"),
            ("work/.npmrc", b"//registry/:_authToken=key"),
            ("work/.pill/attachment.txt", b"an attachment"),
        ],
    );
    let work = root.join("work");
    let within = vec![text(&root)];
    for secret in [
        ".ssh/id_ed25519",
        ".aws/credentials",
        "Library/Keychains/login.keychain-db",
        ".codex/auth.json",
        ".claude/.credentials.json",
        ".gemini/oauth_creds.json",
        ".local/share/opencode/auth.json",
        ".config/glab-cli/config.yml",
        ".netrc",
        ".git-credentials",
        ".npmrc",
    ] {
        let order = ReadFile { id: "r".into(), path: text(&at(&work, secret)), within: within.clone(), ..ReadFile::default() };
        let refused = read(&order).error.unwrap_or_default();
        assert!(refused.contains("never read"), "{secret}: {refused:?}");
        assert!(read(&order).text.is_none());
    }
    let into = ListFolder { id: "l".into(), path: text(&work.join(".ssh")), within: within.clone(), ..ListFolder::default() };
    assert!(list(&into).error.unwrap_or_default().contains("never read"));
    // Listed, the folder leaves them out (`Library` is a folder like any
    // other; the keychains in it are not).
    let page = list(&ListFolder { id: "l".into(), path: text(&work), within: within.clone(), ..ListFolder::default() });
    let names: Vec<&str> = page.entries.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, [".claude", ".codex", ".config", ".gemini", ".local", ".pill", "Library", "notes.txt"], "{names:?}");
    // A `.pill` in a project's folder holds a thread's attachments: read
    // like any other, never Pill's own state.
    let attachment = read(&ReadFile { id: "r".into(), path: text(&at(&work, ".pill/attachment.txt")), within: within.clone(), ..ReadFile::default() });
    assert_eq!((attachment.error, attachment.text.as_deref()), (None, Some("an attachment")));
    let library = list(&ListFolder { id: "l".into(), path: text(&work.join("Library")), within: within.clone(), ..ListFolder::default() });
    assert!(library.entries.is_empty() && library.error.is_none(), "{library:?}");
    // Searched, nothing in them is found, hidden files and all.
    let (found, end) = find(&root, "key", SearchWhat::Contents, |order| order.within = within.clone());
    assert_eq!(end.error, None);
    assert!(found.is_empty(), "{found:?}");
    // A link to one is not a way in.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(work.join(".ssh"), work.join("keys")).unwrap();
        let through = ReadFile { id: "r".into(), path: text(&at(&work, "keys/id_ed25519")), within: within.clone(), ..ReadFile::default() };
        assert!(read(&through).error.unwrap_or_default().contains("never read"));
    }
    // The home folder's own are refused by where they are.
    let home = expand("~");
    if !home.as_os_str().is_empty() {
        assert!(denied(&home.join(".ssh")) && denied(&home.join(".ssh").join("id_rsa")) && denied(&home.join("Library").join("Keychains")));
        // Pill's own state, and the harnesses' and Git's sign-ins.
        assert!(denied(&home.join(".pill")) && denied(&home.join(".pill").join("node").join("key")));
        for file in [".codex/auth.json", ".claude/.credentials.json", ".gemini/oauth_creds.json", ".local/share/opencode/auth.json", ".config/glab-cli", ".netrc", ".git-credentials", ".npmrc"] {
            assert!(denied(&file.split('/').fold(home.clone(), |path, part| path.join(part))), "{file}");
        }
    }
    assert!(denied(Path::new("/etc/shadow")) && denied(Path::new("/etc/sudoers")));
    assert!(!denied(&work.join("notes.txt")));
}

const SELF: &str = "thr_01JD0000000000000000000001";
const OTHER: &str = "thr_01JD0000000000000000000002";
#[cfg(unix)]
const SPOOF: &str = "thr_01JD0000000000000000000003";

/// A node's state as `pill-node` keeps it: `threads/<thread>` for two
/// threads, its keys and its harnesses' homes beside them.
fn node_state(name: &str) -> PathBuf {
    let data = tree(
        name,
        &[
            (format!("threads/{SELF}/repo/main.rs").as_str(), b"fn main() {}"),
            (format!("threads/{SELF}/repo/.aws/credentials").as_str(), b"aws key"),
            (format!("threads/{SELF}/.ssh/id_ed25519").as_str(), b"PRIVATE KEY"),
            (format!("threads/{SELF}/.netrc").as_str(), b"machine forge password key"),
            (format!("threads/{SELF}/.pill/attachment.txt").as_str(), b"an attachment"),
            (format!("threads/{OTHER}/repo/secret.txt").as_str(), b"another thread's"),
            ("keys/node.key", b"NODE KEY"),
            ("homes/claude/.credentials.json", b"claude key"),
            ("node.sqlite3", b"the node's record"),
            ("elsewhere/x.txt", b"outside the threads"),
        ],
    );
    #[cfg(unix)]
    {
        let repo = at(&data, &format!("threads/{SELF}/repo"));
        std::os::unix::fs::symlink(data.join("homes"), repo.join("homes")).unwrap();
        std::os::unix::fs::symlink(at(&data, &format!("threads/{OTHER}")), repo.join("other")).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", repo.join("passwd")).unwrap();
        std::os::unix::fs::symlink(at(&data, &format!("threads/{SELF}/.ssh")), repo.join("keys")).unwrap();
        // A thread's folder that is a link out of `threads`.
        std::os::unix::fs::symlink(data.join("elsewhere"), at(&data, "threads/thr_01ARZ3NDEKTSV4RRFFQ69G5FAV")).unwrap();
        // A thread's folder that is a link to another thread's.
        std::os::unix::fs::symlink(at(&data, &format!("threads/{SELF}")), at(&data, &format!("threads/{SPOOF}"))).unwrap();
    }
    data
}

#[test]
fn a_place_in_a_threads_own_folder_is_read_only_inside_the_folder_its_node_gave_it() {
    let data = node_state("thread-place");
    let threads = data.join("threads");
    let own = at(&threads, SELF);
    let repo = own.join("repo");
    // Its own folder, and a folder inside it.
    assert_eq!(thread_place(&threads, SELF, &own), Some((own.clone(), own.clone())));
    assert_eq!(thread_place(&threads, SELF, &repo), Some((repo.clone(), own.clone())));
    // Never the node's `threads` itself, its keys, homes or record, another
    // thread's folder, a folder that holds secrets inside its own, or where
    // a link inside its own leads out.
    for (thread, place) in [
        (SELF, threads.clone()),
        (SELF, data.clone()),
        (SELF, data.join("keys")),
        (SELF, data.join("homes").join("claude")),
        (SELF, data.join("node.sqlite3")),
        (SELF, at(&threads, OTHER)),
        (SELF, at(&threads, &format!("{OTHER}/repo"))),
        (OTHER, repo.clone()),
        (SELF, own.join(".ssh")),
        (SELF, own.join(".netrc")),
        (SELF, repo.join(".aws")),
        (SELF, own.join("missing")),
        ("..", data.clone()),
        ("../keys", data.join("keys")),
        ("", threads.clone()),
        (".", threads.clone()),
    ] {
        assert_eq!(thread_place(&threads, thread, &place), None, "{thread} {place:?}");
    }
    #[cfg(unix)]
    {
        for link in ["homes", "other", "passwd", "keys"] {
            assert_eq!(thread_place(&threads, SELF, &repo.join(link)), None, "{link}");
        }
        // A thread folder that is a link out of `threads` is none.
        let linked = at(&threads, "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV");
        assert_eq!(thread_place(&threads, "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV", &linked), None);
        // Nor one that is a link to another thread's: named as that thread,
        // it is no place, by its link's name or its target's.
        assert_eq!(thread_place(&threads, SPOOF, &at(&threads, SPOOF)), None);
        assert_eq!(thread_place(&threads, SPOOF, &repo), None);
    }
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn inside_a_threads_own_folder_only_that_place_is_read_listed_and_never_its_secrets() {
    let data = node_state("thread-reads");
    let threads = data.join("threads");
    let own = at(&threads, SELF);
    let repo = own.join("repo");
    // As a child is given its parent's `repo`, and no more.
    let places = Places { roots: Vec::new(), owns: vec![thread_place(&threads, SELF, &repo).unwrap()] };
    assert_eq!(places.inside(&text(&repo.join("main.rs"))).unwrap(), repo.join("main.rs"));
    assert!(places.inside(&text(&repo.join(".aws/credentials"))).unwrap_err().contains("never read"));
    // Out of it, by `..` or by a link: not inside.
    for out in [text(&own.join(".netrc")), format!("{}/../.netrc", text(&repo)), text(&at(&threads, &format!("{OTHER}/repo/secret.txt"))), text(&data.join("keys/node.key"))] {
        assert!(places.inside(&out).unwrap_err().contains("not inside"), "{out}");
    }
    #[cfg(unix)]
    {
        // Links lead out of the place: to the harnesses' homes, another
        // thread's folder, the system's files, the thread's own keys.
        for through in ["homes/claude/.credentials.json", "other/repo/secret.txt", "passwd", "keys/id_ed25519"] {
            assert!(places.inside(&text(&at(&repo, through))).is_err(), "{through}");
        }
    }
    let page = list_inner(&ListFolder { id: "l".into(), path: text(&repo), ..ListFolder::default() }, &places, &Beside::now()).unwrap().0;
    let names: Vec<&str> = page.iter().map(|entry| entry.name.as_str()).collect();
    assert!(names.contains(&"main.rs") && !names.contains(&".aws"), "{names:?}");
    // Its own folder whole: everything in it but what holds secrets.
    let places = Places { roots: Vec::new(), owns: vec![thread_place(&threads, SELF, &own).unwrap()] };
    let page = list_inner(&ListFolder { id: "l".into(), path: text(&own), ..ListFolder::default() }, &places, &Beside::now()).unwrap().0;
    let names: Vec<&str> = page.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, [".pill", "repo"], "{names:?}");
    assert!(places.inside(&text(&own.join(".ssh/id_ed25519"))).unwrap_err().contains("never read"));
    assert!(places.inside(&text(&own.join(".pill/attachment.txt"))).is_ok());
    assert!(places.inside(&text(&threads)).unwrap_err().contains("not inside"));
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn a_place_named_in_pills_state_or_one_that_holds_secrets_is_never_a_place_by_itself() {
    let data = node_state("thread-within");
    let threads = data.join("threads");
    // Named as a thread's own folder, a place this node did not give that
    // thread is no place, whatever is there.
    for within in [
        format!("~/.pill/node/threads/{SELF}/repo"),
        format!("/home/nobody-{}/.pill/node/threads/{SELF}", std::process::id()),
        format!("~/.pill/node/threads/{OTHER}"),
        "~/.pill".into(),
        "~/.pill/node".into(),
        "~/.pill/node/keys".into(),
        "~/.ssh".into(),
        format!("~/.pill/node/threads/{SELF}/.ssh"),
    ] {
        let refused = Places::in_state(std::slice::from_ref(&within), None, Some(&threads)).err().unwrap_or_default();
        assert!(refused.contains("none of the places"), "{within}: {refused:?}");
        assert!(Places::of(std::slice::from_ref(&within)).is_err(), "{within}");
    }
    // Beside a plain place, it is left out and the plain one stands.
    let places = Places::in_state(&[format!("~/.pill/node/threads/{OTHER}"), text(&data.join("elsewhere"))], None, Some(&threads)).unwrap();
    assert!(places.owns.is_empty() && places.roots == vec![data.join("elsewhere")]);
    let _ = std::fs::remove_dir_all(&data);
}

/// A folder, the place itself or one inside it, is no file to read.
#[test]
fn a_folder_is_refused_as_no_file_to_read() {
    let root = tree("read-folder", &[("sub/a.txt", b"a")]);
    for path in [root.clone(), root.join("sub")] {
        let order = ReadFile { id: "r".into(), path: text(&path), within: vec![text(&root)], ..ReadFile::default() };
        let refused = read(&order).error.expect("refused");
        assert!(refused.contains("is not a file"), "{refused}");
    }
    // A file named as the place itself is read.
    let file = root.join("sub").join("a.txt");
    let named = ReadFile { id: "r".into(), path: text(&file), within: vec![text(&file)], ..ReadFile::default() };
    assert_eq!(read(&named).text.as_deref(), Some("a"));
}

/// A named pipe is no file: a read of it, and a search past it, never
/// wait for a writer.
#[cfg(unix)]
#[test]
fn a_pipe_is_refused_at_once_and_a_search_passes_it_by() {
    let root = tree("fifo", &[("notes.txt", b"needle here")]);
    let pipe = root.join("pipe");
    let name = std::ffi::CString::new(pipe.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: a path in a live C string.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0, "{}", std::io::Error::last_os_error());
    let (send, take) = mpsc::channel();
    let order = ReadFile { id: "r".into(), path: text(&pipe), within: vec![text(&root)], ..ReadFile::default() };
    std::thread::spawn(move || {
        let _ = send.send(read(&order));
    });
    let piece = take.recv_timeout(std::time::Duration::from_secs(2)).expect("a read of a pipe never waits");
    let refused = piece.error.expect("refused");
    assert!(refused.contains("is not a file"), "{refused}");
    // A search of the folder holding it ends, and finds the plain file.
    let (send, take) = mpsc::channel();
    let folder = root.clone();
    std::thread::spawn(move || {
        let _ = send.send(find(&folder, "needle", SearchWhat::Contents, |_| {}));
    });
    let (found, end) = take.recv_timeout(std::time::Duration::from_secs(2)).expect("a search past a pipe never waits");
    assert_eq!(end.error, None);
    assert_eq!(found.iter().map(|m| m.path.as_str()).collect::<Vec<_>>(), ["notes.txt"]);
    // A pipe swapped in for a file after the walk named it: passed over at
    // once, nothing read.
    let (tx, rx) = mpsc::channel();
    let (done, finished) = mpsc::channel();
    let swapped = pipe.clone();
    std::thread::spawn(move || {
        let tally = Tally { files: AtomicU64::new(0), matches: AtomicU64::new(0), limit: 10, limited: AtomicBool::new(false), cut: AtomicBool::new(false) };
        let mut buffer = Vec::new();
        let parents = std::sync::Mutex::new(Vec::new());
        let look = Look { walls: None, walk: &Walk::new("").unwrap(), passed: &|_, _| false, glob: None, context: 0, parents: &parents };
        search_file(&swapped, "pipe", &regex::bytes::Regex::new("x").unwrap(), &mut buffer, &tally, &AtomicBool::new(false), &tx, &look);
        let _ = done.send(());
    });
    finished.recv_timeout(std::time::Duration::from_secs(2)).expect("a pipe never holds a search up");
    assert!(rx.try_recv().is_err(), "nothing found in a pipe");
}

/// A link inside a place to a file inside it is read; one that leads out,
/// or a folder linked to one outside, is not.
#[cfg(unix)]
#[test]
fn a_link_is_read_only_where_it_stays_inside_the_place() {
    let root = tree("links", &[("in/sub/real.txt", b"real"), ("out/secret.txt", b"secret")]);
    let place = root.join("in");
    std::os::unix::fs::symlink(place.join("sub").join("real.txt"), place.join("link")).unwrap();
    std::os::unix::fs::symlink(root.join("out").join("secret.txt"), place.join("leak")).unwrap();
    std::os::unix::fs::symlink(root.join("out"), place.join("outdir")).unwrap();
    let read_at = |path: PathBuf| read(&ReadFile { id: "r".into(), path: text(&path), within: vec![text(&place)], ..ReadFile::default() });
    assert_eq!(read_at(place.join("link")).text.as_deref(), Some("real"), "a link that stays inside is read");
    assert!(read_at(place.join("leak")).error.unwrap().contains("not inside"));
    assert!(read_at(place.join("outdir").join("secret.txt")).error.unwrap().contains("not inside"));
}

/// A place that is a link is where it leads, but never a folder far wider
/// than the one named: the whole machine, or one that holds this user's
/// home; nor one that holds secrets.
#[cfg(unix)]
#[test]
fn a_place_that_links_to_a_far_wider_folder_is_no_place() {
    let root = tree("wide-places", &[("real/a.txt", b"a"), ("keys/.ssh/id", b"k")]);
    let home = std::fs::canonicalize(expand("~")).unwrap();
    let link = |name: &str, to: &Path| {
        std::os::unix::fs::symlink(to, root.join(name)).unwrap();
        text(&root.join(name))
    };
    assert_eq!(allowed_root(&link("fine", &root.join("real"))), Some(root.join("real")), "a link to a folder like it");
    for (name, to) in [("machine", PathBuf::from("/")), ("system", PathBuf::from("/etc")), ("home", home.clone()), ("secret", at(&root, "keys/.ssh"))] {
        let place = link(name, &to);
        assert_eq!(allowed_root(&place), None, "{name}");
        assert!(Places::of(std::slice::from_ref(&place)).is_err(), "{name}");
    }
    for (named, leads, wider) in [
        ("/srv/film", "/Volumes/External", true),
        ("/srv/film", "/Volumes/External/film", false),
        ("/srv/film", "/Users/ana", true),
        ("/Volumes/External", "/Volumes/External", false),
        ("/Volumes/Film", "/Volumes/External", false),
        ("/tmp/film", "/private/tmp/film", false),
    ] {
        assert_eq!(far_wider(named, leads), wider, "{named} to {leads}");
    }
    // Beside a place that stands, it opens nothing more.
    let places = Places::of(&[text(&root.join("machine")), text(&root.join("real"))]).unwrap();
    assert!(places.inside(&text(&at(&root, "real/a.txt"))).is_ok() && places.inside(&text(&at(&root, "machine/usr"))).is_err());
}

/// Opened from the place down, no part of the path is followed as a link:
/// one swapped in for the file, or for a folder on the way, after the path
/// was resolved is refused, never followed.
#[cfg(unix)]
#[test]
fn a_part_swapped_for_a_link_after_it_was_resolved_is_refused() {
    let root = tree("swapped", &[("dir/file.txt", b"inside"), ("other/file.txt", b"elsewhere"), ("other/x.txt", b"x")]);
    // As resolved: a plain path, read.
    let mut opened = open_file_under(&root, &root.join("dir").join("file.txt"), "dir/file.txt").unwrap();
    let mut body = String::new();
    opened.read_to_string(&mut body).unwrap();
    assert_eq!(body, "inside");
    // The file swapped for a link (here to a file inside the place even):
    // refused, as a link is never followed.
    std::fs::remove_file(root.join("dir").join("file.txt")).unwrap();
    std::os::unix::fs::symlink(root.join("other").join("x.txt"), root.join("dir").join("file.txt")).unwrap();
    let refused = open_file_under(&root, &root.join("dir").join("file.txt"), "dir/file.txt").unwrap_err();
    assert!(refused.starts_with("dir/file.txt: "), "{refused}");
    // A folder on the way swapped for a link: refused.
    std::fs::rename(root.join("dir"), root.join("moved")).unwrap();
    std::os::unix::fs::symlink(root.join("other"), root.join("dir")).unwrap();
    let refused = open_file_under(&root, &root.join("dir").join("file.txt"), "dir/file.txt").unwrap_err();
    assert!(refused.starts_with("dir/file.txt: "), "{refused}");
    // Never a path outside the place, nor one that climbs.
    assert!(open_file_under(&root.join("moved"), &root.join("other").join("x.txt"), "x").unwrap_err().contains("not inside"));
    assert!(open_file_under(&root, &root.join("moved").join("..").join("other").join("x.txt"), "x").unwrap_err().contains("not inside"));
}

/// A place nested in folders a request may read: the outermost holding a
/// file is the one it is read under, and a folder above the place swapped
/// for a link after it was resolved is refused, never followed.
#[cfg(unix)]
#[test]
fn a_folder_above_a_nested_place_swapped_for_a_link_is_refused() {
    let root = tree("nested", &[("a/b/file.txt", b"inside"), ("elsewhere/b/file.txt", b"elsewhere")]);
    let (outer, inner) = (root.join("a"), root.join("a").join("b"));
    let places = Places { roots: vec![inner.clone(), outer.clone()], owns: Vec::new() };
    let (place, resolved) = places.inside_under(&text(&inner.join("file.txt"))).unwrap();
    assert_eq!(place, outer, "the outermost place that holds it");
    let mut body = String::new();
    open_file_under(&inner, &resolved, "file.txt").unwrap().read_to_string(&mut body).unwrap();
    assert_eq!(body, "inside");
    // `a`, above the place `a/b`, swapped for a link after it was resolved.
    std::fs::rename(&outer, root.join("moved")).unwrap();
    std::os::unix::fs::symlink(root.join("elsewhere"), &outer).unwrap();
    let refused = open_file_under(&inner, &resolved, "file.txt").unwrap_err();
    assert!(refused.starts_with("file.txt: "), "{refused}");
    let _ = std::fs::remove_dir_all(&root);
}

/// A place inside a thread's own folder: read under the outermost of its
/// places, and refused when a folder on the way is swapped for a link.
#[cfg(unix)]
#[test]
fn a_file_in_a_threads_own_folder_is_refused_once_a_folder_on_the_way_is_a_link() {
    let data = node_state("own-swapped");
    let own = at(&data, &format!("threads/{SELF}"));
    let repo = own.join("repo");
    let places = Places { roots: Vec::new(), owns: vec![(repo.clone(), own.clone()), (own.clone(), own.clone())] };
    let (place, resolved) = places.inside_under(&text(&repo.join("main.rs"))).unwrap();
    assert_eq!(place, own, "the outermost of its places");
    let mut body = String::new();
    open_file_under(&place, &resolved, "repo/main.rs").unwrap().read_to_string(&mut body).unwrap();
    assert_eq!(body, "fn main() {}");
    // Through the thread's own places, as a read names them.
    let with_own = Places::with_own(&[], Some(&own)).unwrap();
    assert_eq!(with_own.inside_under(&text(&repo.join("main.rs"))).unwrap().0, own);
    // `repo` swapped for a link (to another thread's) after it was resolved.
    std::fs::rename(&repo, own.join("moved")).unwrap();
    std::os::unix::fs::symlink(at(&data, &format!("threads/{OTHER}/repo")), &repo).unwrap();
    let refused = open_file_under(&place, &resolved, "repo/main.rs").unwrap_err();
    assert!(refused.starts_with("repo/main.rs: "), "{refused}");
    let _ = std::fs::remove_dir_all(&data);
}

// --- a member's own read (`unrestricted`) -------------------------------------------

/// A member's own listing reads anything the node's user may: no `within`,
/// and the folders never read (keys, sign-ins, Pill's own state) listed
/// like the rest, dot files marked hidden and never dropped. An agent's
/// read of the same folder is held to what it always was.
#[test]
fn a_members_own_listing_shows_everything_and_an_agents_read_still_does_not() {
    let root = tree(
        "unrestricted-list",
        &[
            ("work/notes.txt", b"notes"),
            ("work/.ssh/id_ed25519", b"PRIVATE KEY"),
            ("work/.pill/node/key", b"node key"),
            ("work/.netrc", b"machine forge login me password key"),
            ("work/Library/Keychains/login.keychain-db", b"keychain"),
        ],
    );
    let work = root.join("work");
    let order = ListFolder { id: "l".into(), path: text(&work), unrestricted: true, ..ListFolder::default() };
    let page = list_unrestricted(&order);
    assert_eq!(page.error, None);
    let names: Vec<(&str, bool)> = page.entries.iter().map(|entry| (entry.name.as_str(), entry.hidden)).collect();
    assert_eq!(names, [(".netrc", true), (".pill", true), (".ssh", true), ("Library", false), ("notes.txt", false)], "{names:?}");
    assert_eq!(page.path, text(&work));
    // Into a keys folder, and Pill's own state.
    let keys = list_unrestricted(&ListFolder { id: "l".into(), path: text(&work.join(".ssh")), unrestricted: true, ..ListFolder::default() });
    assert_eq!((keys.error.as_deref(), keys.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>()), (None, vec!["id_ed25519"]));
    let state = list_unrestricted(&ListFolder { id: "l".into(), path: text(&at(&work, ".pill/node")), unrestricted: true, ..ListFolder::default() });
    assert_eq!(state.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["key"]);
    let keychains = list_unrestricted(&ListFolder { id: "l".into(), path: text(&at(&work, "Library/Keychains")), unrestricted: true, ..ListFolder::default() });
    assert_eq!(keychains.entries.len(), 1, "{keychains:?}");
    // A page at a time, as any listing.
    let first = list_unrestricted(&ListFolder { limit: Some(2), ..order.clone() });
    assert_eq!(first.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), [".netrc", ".pill"]);
    assert_eq!(first.after.as_deref(), Some(".pill"));
    let next = list_unrestricted(&ListFolder { limit: Some(2), after: first.after.clone(), ..order.clone() });
    assert_eq!(next.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), [".ssh", "Library"]);
    // The same folders read restricted (as an agent's are): refused or left
    // out, as before.
    let within = vec![text(&root)];
    let restricted = list(&ListFolder { id: "l".into(), path: text(&work), within: within.clone(), ..ListFolder::default() });
    let names: Vec<&str> = restricted.entries.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, [".pill", "Library", "notes.txt"], "{names:?}");
    assert!(list(&ListFolder { id: "l".into(), path: text(&work.join(".ssh")), within: within.clone(), ..ListFolder::default() }).error.unwrap_or_default().contains("never read"));
    // And a restricted listing with no place it may read lists nothing:
    // `unrestricted` is only what `list_unrestricted` reads.
    let none = list(&ListFolder { id: "l".into(), path: text(&work), unrestricted: true, ..ListFolder::default() });
    assert!(none.error.is_some() && none.entries.is_empty(), "{none:?}");
}

/// A member's own read of a file in a keys folder or Pill's own state is
/// read; the same read restricted is refused.
#[test]
fn a_members_own_read_opens_a_file_an_agent_may_never_read() {
    let root = tree("unrestricted-read", &[("work/.ssh/id_ed25519", b"PRIVATE KEY"), ("work/.pill/node/key", b"node key"), ("outside/plan.md", b"# Plan")]);
    let work = root.join("work");
    for (path, body) in [(".ssh/id_ed25519", "PRIVATE KEY"), (".pill/node/key", "node key")] {
        let order = ReadFile { id: "r".into(), path: text(&at(&work, path)), unrestricted: true, ..ReadFile::default() };
        let piece = read_unrestricted(&order);
        assert_eq!((piece.error.as_deref(), piece.text.as_deref()), (None, Some(body)), "{path}");
        assert_eq!(piece.size, body.len() as u64);
    }
    // Restricted, as an agent's read is: a keys folder is refused (a `.pill`
    // in a project's folder holds attachments, and is read either way).
    let keys = ReadFile { id: "r".into(), path: text(&at(&work, ".ssh/id_ed25519")), within: vec![text(&root)], ..ReadFile::default() };
    let refused = read(&keys);
    assert!(refused.error.unwrap_or_default().contains("never read"));
    assert!(refused.text.is_none());
    // The home folder's `.pill` is never read restricted.
    let home = expand("~");
    if !home.as_os_str().is_empty() {
        assert!(denied(&home.join(".pill").join("node").join("key")));
    }
    // Outside any place a request names, read; restricted, refused.
    let outside = ReadFile { id: "r".into(), path: text(&at(&root, "outside/plan.md")), offset: 2, length: Some(4), unrestricted: true, ..ReadFile::default() };
    let piece = read_unrestricted(&outside);
    assert_eq!((piece.error.as_deref(), piece.text.as_deref(), piece.offset), (None, Some("Plan"), 2));
    let refused = read(&ReadFile { within: vec![text(&work)], ..outside.clone() });
    assert!(refused.error.unwrap_or_default().contains("not inside a place"));
    // A link resolves to where it leads, and is read there.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(at(&root, "outside/plan.md"), work.join("plan-link.md")).unwrap();
        let linked = read_unrestricted(&ReadFile { id: "r".into(), path: text(&work.join("plan-link.md")), unrestricted: true, ..ReadFile::default() });
        assert_eq!(linked.text.as_deref(), Some("# Plan"));
    }
    // A path neither absolute nor under the home folder is refused, never
    // read in the node's own working folder.
    let relative = read_unrestricted(&ReadFile { id: "r".into(), path: "Cargo.toml".into(), unrestricted: true, ..ReadFile::default() });
    assert!(relative.error.unwrap_or_default().contains("full path"));
    let missing = read_unrestricted(&ReadFile { id: "r".into(), path: text(&root.join("nope.txt")), unrestricted: true, ..ReadFile::default() });
    assert!(missing.error.is_some() && missing.text.is_none());
}

/// `~` is the home folder of the machine that reads it, and the page says
/// which folder that is; `/` is the top, listed as any folder.
#[test]
fn a_members_own_listing_of_home_and_the_top_says_the_folder_it_resolved_to() {
    let home = expand("~");
    if let Ok(resolved) = std::fs::canonicalize(&home) {
        for asked in ["~", "", "  "] {
            let page = list_unrestricted(&ListFolder { id: "l".into(), path: asked.into(), unrestricted: true, limit: Some(5), ..ListFolder::default() });
            assert_eq!(page.error, None, "{asked:?}");
            assert_eq!(page.path, text(&resolved), "{asked:?}");
        }
        let under = list_unrestricted(&ListFolder { id: "l".into(), path: "~/.".into(), unrestricted: true, limit: Some(1), ..ListFolder::default() });
        assert_eq!(under.path, text(&resolved));
    }
    #[cfg(unix)]
    {
        let top = list_unrestricted(&ListFolder { id: "l".into(), path: "/".into(), unrestricted: true, ..ListFolder::default() });
        assert_eq!(top.error, None);
        assert_eq!(top.path, "/");
        assert!(!top.entries.is_empty());
        // A file is no folder to list.
        let root = tree("unrestricted-not-folder", &[("a.txt", b"a")]);
        let file = list_unrestricted(&ListFolder { id: "l".into(), path: text(&root.join("a.txt")), unrestricted: true, ..ListFolder::default() });
        assert!(file.error.unwrap_or_default().contains("not a folder"));
    }
    let relative = list_unrestricted(&ListFolder { id: "l".into(), path: "src".into(), unrestricted: true, ..ListFolder::default() });
    assert!(relative.error.unwrap_or_default().contains("full path"));
}

/// A member's own read never waits on what is no plain file: a named pipe,
/// a socket, a device or a folder is refused at once, so the node is never
/// held up by one.
#[cfg(unix)]
#[test]
fn a_members_own_read_of_a_pipe_socket_device_or_folder_is_refused_at_once() {
    let root = tree("unrestricted-fifo", &[("notes.txt", b"notes")]);
    let pipe = root.join("pipe");
    let name = std::ffi::CString::new(pipe.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: a path in a live C string.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0, "{}", std::io::Error::last_os_error());
    let socket = root.join("sock");
    let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    for path in [pipe.clone(), socket.clone(), PathBuf::from("/dev/null"), PathBuf::from("/dev/zero"), root.clone()] {
        let (send, take) = mpsc::channel();
        let order = ReadFile { id: "r".into(), path: text(&path), unrestricted: true, ..ReadFile::default() };
        std::thread::spawn(move || {
            let _ = send.send(read_unrestricted(&order));
        });
        let piece = take.recv_timeout(std::time::Duration::from_secs(2)).unwrap_or_else(|_| panic!("a read of {} never waits", path.display()));
        assert!(piece.error.is_some(), "{}: {piece:?}", path.display());
        assert!(piece.text.is_none() && piece.base64.is_none(), "{}", path.display());
    }
    // The pipe and the folder say they are no file.
    let piece = read_unrestricted(&ReadFile { id: "r".into(), path: text(&pipe), unrestricted: true, ..ReadFile::default() });
    assert!(piece.error.unwrap_or_default().contains("is not a file"));
    // Listed, they are entries like any other.
    let page = list_unrestricted(&ListFolder { id: "l".into(), path: text(&root), unrestricted: true, ..ListFolder::default() });
    let kinds: Vec<(&str, FileKind)> = page.entries.iter().map(|e| (e.name.as_str(), e.kind)).collect();
    assert_eq!(kinds, [("notes.txt", FileKind::File), ("pipe", FileKind::Other), ("sock", FileKind::Other)]);
}

/// What is no plain file is looked at, never opened: a pipe a writer waits
/// on is not opened by the read (the writer would be let go), and the read
/// is refused at once.
#[cfg(unix)]
#[test]
fn a_pipe_is_refused_without_being_opened() {
    use std::os::unix::fs::OpenOptionsExt;
    let root = tree("unopened-fifo", &[]);
    let pipe = root.join("pipe");
    let name = std::ffi::CString::new(pipe.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: a path in a live C string.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0, "{}", std::io::Error::last_os_error());
    // A writer opening the pipe waits until something opens it to read.
    let (opened, writer) = mpsc::channel();
    let at = pipe.clone();
    std::thread::spawn(move || {
        let file = std::fs::OpenOptions::new().write(true).open(&at);
        let _ = opened.send(file.is_ok());
    });
    std::thread::sleep(std::time::Duration::from_millis(100));
    for piece in [
        read_unrestricted(&ReadFile { id: "r".into(), path: text(&pipe), unrestricted: true, ..ReadFile::default() }),
        read(&ReadFile { id: "r".into(), path: text(&pipe), within: vec![text(&root)], ..ReadFile::default() }),
    ] {
        assert!(piece.error.unwrap_or_default().contains("is not a file"));
    }
    assert!(writer.recv_timeout(std::time::Duration::from_millis(300)).is_err(), "the pipe was opened by the read");
    // Opened to read here: the writer goes on.
    let _reader = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(&pipe).unwrap();
    assert_eq!(writer.recv_timeout(std::time::Duration::from_secs(2)), Ok(true));
}

/// A link into a share that never answers leaves a walk or a look at once:
/// it is left out within the wait, as one that may lead to a secret, and
/// every other link onto that drive after it is left out at once, with no
/// new look: one thread is held, never one more for each link.
#[cfg(unix)]
#[test]
fn a_link_into_a_drive_that_never_answers_is_left_out_within_the_wait_and_holds_one_look() {
    use std::sync::atomic::AtomicUsize;
    use std::sync::Mutex;
    use std::time::Duration;
    let root = tree("link-hung", &[("work/notes.md", b"n")]);
    let work = root.join("work");
    let share = PathBuf::from(format!("/mnt/pill-test-share-{}", std::process::id()));
    std::os::unix::fs::symlink(share.join("data"), work.join("data")).unwrap();
    std::os::unix::fs::symlink(share.join("more"), work.join("more")).unwrap();
    std::os::unix::fs::symlink(share.join(".ssh").join("id_ed25519"), work.join("key")).unwrap();
    let looks = Arc::new(volumes::Inflight::default());
    let calls = Arc::new(AtomicUsize::new(0));
    let (release, gate) = mpsc::channel::<()>();
    let gate = Arc::new(Mutex::new(gate));
    let hung: Resolve = {
        let (calls, gate) = (calls.clone(), gate.clone());
        Arc::new(move |path: &Path| {
            calls.fetch_add(1, Ordering::SeqCst);
            let _ = gate.lock().unwrap().recv();
            Ok(path.to_path_buf())
        })
    };
    let wait = Duration::from_millis(100);
    // The first: left out once the wait is up, never later.
    let began = Instant::now();
    assert!(leads_to_secret_via(&work.join("data"), None, &Beside::now(), &looks, wait, hung.clone()));
    let took = began.elapsed();
    assert!(took >= wait && took < Duration::from_secs(2), "{took:?}");
    assert_eq!((calls.load(Ordering::SeqCst), looks.going()), (1, 1));
    // Another onto the same drive: left out at once, no new look.
    let began = Instant::now();
    assert!(leads_to_secret_via(&work.join("more"), None, &Beside::now(), &looks, wait, hung.clone()));
    assert!(began.elapsed() < wait, "{:?}", began.elapsed());
    assert_eq!((calls.load(Ordering::SeqCst), looks.going()), (1, 1));
    // One that names a secret as written is left out with no look at all.
    assert!(leads_to_secret_via(&work.join("key"), None, &Beside::now(), &looks, wait, hung.clone()));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    // The share answers: its look ends, and the next is looked at afresh.
    release.send(()).unwrap();
    let began = Instant::now();
    while looks.going() > 0 && began.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(looks.going(), 0);
    let answers: Resolve = Arc::new(|path: &Path| Ok(path.to_path_buf()));
    assert!(!leads_to_secret_via(&work.join("data"), None, &Beside::now(), &looks, wait, answers));
    // Where it truly leads is what counts: a name that looks fine but
    // resolves into a secret is left out.
    let to_keys: Resolve = Arc::new(|_: &Path| Ok(PathBuf::from("/somewhere/.ssh/id_rsa")));
    assert!(leads_to_secret_via(&work.join("data"), None, &Beside::now(), &looks, wait, to_keys));
    // Not a link at all: nothing to follow.
    assert!(!leads_to_secret(&work.join("notes.md")));
    drop(release);
    let _ = std::fs::remove_dir_all(&root);
}

/// A link inside a thread's own folder is looked up in that folder's own
/// slot: a home link whose share does not answer never hides it, though
/// the home folder and every thread's folder share one drive, and one in a
/// thread's folder that does not answer never hides a home link or another
/// thread's.
#[cfg(unix)]
#[test]
fn a_link_that_does_not_answer_holds_up_only_its_own_slot_home_or_thread() {
    use std::sync::Mutex;
    use std::time::Duration;
    let root = tree("link-slots", &[("home/notes.md", b"n"), ("home/elsewhere/x", b"x")]);
    let home = root.join("home");
    let threads = at(&home, ".local/share/pill/node/threads");
    let (a, b) = (threads.join(SELF), threads.join(OTHER));
    for own in [&a, &b] {
        std::fs::create_dir_all(own.join("out")).unwrap();
        std::fs::write(own.join("out").join("v3.md"), "v3").unwrap();
        std::os::unix::fs::symlink("out/v3.md", own.join("latest")).unwrap();
    }
    std::os::unix::fs::symlink("out/file", a.join("hop")).unwrap();
    std::os::unix::fs::symlink(home.join("elsewhere").join("x"), home.join("data")).unwrap();
    std::os::unix::fs::symlink(home.join("notes.md"), home.join("docs")).unwrap();
    // Without the thread's own slot, all of them would share one.
    assert_eq!(goto::drive_of(&home.join("elsewhere")), goto::drive_of(&a.join("out")));
    let hung = || -> (Resolve, mpsc::Sender<()>) {
        let (release, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        (Arc::new(move |path: &Path| {
            let _ = gate.lock().unwrap().recv();
            Ok(path.to_path_buf())
        }), release)
    };
    let answers: Resolve = Arc::new(|path: &Path| Ok(path.to_path_buf()));
    let settled = |looks: &Arc<volumes::Inflight>| {
        let began = Instant::now();
        while looks.going() > 0 && began.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(looks.going(), 0);
    };
    let wait = Duration::from_millis(100);
    // A home link that does not answer: a thread's own link is still found.
    let looks = Arc::new(volumes::Inflight::default());
    let (stuck, release) = hung();
    assert!(leads_to_secret_via(&home.join("data"), None, &Beside::now(), &looks, wait, stuck));
    assert!(!leads_to_secret_via(&a.join("latest"), Some(&a), &Beside::now(), &looks, wait, answers.clone()));
    assert!(!leads_to_secret_via(&b.join("latest"), Some(&b), &Beside::now(), &looks, wait, answers.clone()));
    release.send(()).unwrap();
    settled(&looks);
    // One in a thread's folder that does not answer: the home links and
    // another thread's are still found; only its own thread's wait on it.
    let looks = Arc::new(volumes::Inflight::default());
    let (stuck, release) = hung();
    assert!(leads_to_secret_via(&a.join("hop"), Some(&a), &Beside::now(), &looks, wait, stuck));
    assert!(!leads_to_secret_via(&home.join("docs"), None, &Beside::now(), &looks, wait, answers.clone()));
    assert!(!leads_to_secret_via(&b.join("latest"), Some(&b), &Beside::now(), &looks, wait, answers.clone()));
    assert!(leads_to_secret_via(&a.join("latest"), Some(&a), &Beside::now(), &looks, wait, answers.clone()), "its own thread's slot is the one held");
    release.send(()).unwrap();
    settled(&looks);
    let _ = std::fs::remove_dir_all(&root);
}

/// Callers on one slot whose looks answer at once wait their turn: none is
/// left out, and each is looked up.
#[cfg(unix)]
#[test]
fn callers_on_one_slot_whose_looks_answer_are_never_left_out() {
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;
    let root = tree("link-turns", &[("work/a.md", b"a"), ("work/b.md", b"b")]);
    let work = root.join("work");
    std::os::unix::fs::symlink(work.join("a.md"), work.join("to-a")).unwrap();
    std::os::unix::fs::symlink(work.join("b.md"), work.join("to-b")).unwrap();
    assert_eq!(goto::drive_of(&work.join("a.md")), goto::drive_of(&work.join("b.md")));
    let looks = Arc::new(volumes::Inflight::default());
    let calls = Arc::new(AtomicUsize::new(0));
    let slow: Resolve = {
        let calls = calls.clone();
        Arc::new(move |path: &Path| {
            calls.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(20));
            canonical(path)
        })
    };
    let ready = Arc::new(std::sync::Barrier::new(2));
    let callers: Vec<_> = ["to-a", "to-b"]
        .into_iter()
        .map(|name| {
            let (looks, slow, ready, link) = (looks.clone(), slow.clone(), ready.clone(), work.join(name));
            std::thread::spawn(move || {
                ready.wait();
                leads_to_secret_via(&link, None, &Beside::now(), &looks, Duration::from_millis(250), slow)
            })
        })
        .collect();
    for caller in callers {
        assert!(!caller.join().unwrap(), "a link whose look answers is never left out");
    }
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let _ = std::fs::remove_dir_all(&root);
}

// --- sealed compartments' walls ----------------------------------------------

const WALL_OPEN: &str = "thr_01JD0000000000000000000001";
const WALL_SEALED: &str = "thr_01JD0000000000000000000002";
const WALL_OTHER: &str = "thr_01JD0000000000000000000003";

/// A node's state (`<data>`) with an open and a sealed thread's own folders,
/// a pack folder for each, and the node's record beside them; and a place
/// outside it.
fn walled_state(name: &str) -> (PathBuf, PathBuf) {
    let root = tree(
        name,
        &[
            (&format!("data/threads/{WALL_OPEN}/notes.txt"), b"open notes"),
            (&format!("data/threads/{WALL_SEALED}/secret.txt"), b"sealed secret"),
            (&format!("data/threads/{WALL_SEALED}/.ssh/id_ed25519"), b"key"),
            (&format!("data/threads/{WALL_OTHER}/other.txt"), b"other"),
            (&format!("data/sandbox-packs/{WALL_SEALED}/pack.tar"), b"pack"),
            (&format!("data/sandbox-packs/{WALL_OPEN}/pack.tar"), b"pack"),
            ("data/node.sqlite3", b"SQLite format 3"),
            ("data/node.sqlite3-wal", b"wal"),
            ("data/node.sqlite3-shm", b"shm"),
            ("elsewhere/plain.txt", b"plain"),
        ],
    );
    (root.join("data"), root)
}

fn walled_read(path: &Path, walls: Option<&Walls>) -> FilePiece {
    read_unrestricted_walled(&ReadFile { id: "r".into(), path: text(path), unrestricted: true, ..ReadFile::default() }, walls)
}

fn walled_list(path: &Path, after: Option<&str>, limit: Option<u32>, walls: Option<&Walls>) -> FolderPage {
    list_unrestricted_walled(&ListFolder { id: "l".into(), path: text(path), after: after.map(str::to_owned), limit, unrestricted: true, ..ListFolder::default() }, walls)
}

/// The words a path not there at all is refused in, for the same path.
fn missing_words(path: &Path) -> String {
    let gone = path.with_file_name("never-there-at-all");
    let said = walled_read(&gone, None).error.unwrap();
    said.replace(&text(&gone), &text(path))
}

/// N1-A: an agent's read of a sealed thread's own folder, of anything
/// inside it (a key folder too) and of its sandbox packs is said to be
/// missing, in the very words of a file that is not there; one it may see
/// is read, and so is any plain place on the machine. The member's read
/// (no walls) reads them all.
#[test]
fn a_sealed_threads_folder_is_read_as_if_it_were_not_there() {
    let (data, root) = walled_state("walls-direct");
    let walls = Walls::of(&data, &[WALL_OPEN.to_owned()]);
    for sealed in [data.join("threads").join(WALL_SEALED).join("secret.txt"), data.join("threads").join(WALL_SEALED).join(".ssh").join("id_ed25519"), data.join("sandbox-packs").join(WALL_SEALED).join("pack.tar")] {
        assert_eq!(walled_read(&sealed, Some(&walls)).error.unwrap(), missing_words(&sealed), "{}", sealed.display());
        assert_eq!(walled_read(&sealed, None).error, None, "the member reads it");
    }
    for folder in [data.join("threads").join(WALL_SEALED), data.join("threads").join(WALL_SEALED).join(".ssh")] {
        let page = walled_list(&folder, None, None, Some(&walls));
        assert!(page.entries.is_empty());
        assert_eq!(page.error.unwrap(), missing_words(&folder));
    }
    // Any case: a Mac's disk names the same folder whatever case is typed.
    let shouted = data.join("threads").join(WALL_SEALED.to_lowercase()).join("secret.txt");
    assert!(walled_read(&shouted, Some(&walls)).error.is_some());
    assert_eq!(walled_read(&data.join("threads").join(WALL_OPEN).join("notes.txt"), Some(&walls)).text.as_deref(), Some("open notes"));
    assert_eq!(walled_read(&data.join("sandbox-packs").join(WALL_OPEN).join("pack.tar"), Some(&walls)).error, None);
    assert_eq!(walled_read(&root.join("elsewhere/plain.txt"), Some(&Walls::of(&data, &[]))).text.as_deref(), Some("plain"));
    let _ = std::fs::remove_dir_all(&root);
}

/// An agent's listing held to its places ([`list_in_walled`]): in the folder
/// its node gave it, or a place it may read, dot folders and a build's own
/// named like the rest, links as links; nothing outside those places, no
/// folder that holds secrets, no sealed thread's and nothing of Pill's own.
#[test]
fn a_held_listing_names_dot_folders_and_never_leaves_its_places() {
    let (data, root) = walled_state("walls-held-list");
    let own = data.join("threads").join(WALL_OPEN);
    for made in [".cloudflare/output/v1/config.json", "dist/app.js", "node_modules/x/i.js", ".ssh/id_ed25519"] {
        std::fs::create_dir_all(own.join(made).parent().unwrap()).unwrap();
        std::fs::write(own.join(made), "x").unwrap();
    }
    std::fs::write(own.join("empty"), "").unwrap();
    let walls = Walls::of(&data, &[WALL_OPEN.to_owned()]);
    let list_from = |path: &Path, within: &[&Path], own: Option<&Path>, after: Option<&str>, limit: Option<u32>| {
        let order = ListFolder { id: "l".into(), path: text(path), within: within.iter().map(|place| text(place)).collect(), after: after.map(str::to_owned), limit, ..ListFolder::default() };
        list_in_walled(&order, own, Some(&data.join("threads")), Some(&walls))
    };
    let names = |page: &FolderPage| page.entries.iter().map(|entry| entry.name.clone()).collect::<Vec<_>>();
    let page = list_from(&own, &[], Some(&own), None, None);
    assert_eq!((page.error.as_deref(), names(&page)), (None, [".cloudflare", "dist", "empty", "node_modules", "notes.txt"].map(str::to_owned).to_vec()), "every entry but the one that holds secrets");
    assert!(page.withheld, "and says one was left out, never which: {page:?}");
    let first = list_from(&own, &[], Some(&own), None, Some(2));
    assert_eq!((names(&first).len(), first.after.as_deref()), (2, Some("dist")));
    assert_eq!(names(&list_from(&own, &[], Some(&own), Some("dist"), None)), ["empty", "node_modules", "notes.txt"]);
    let deep = list_from(&own.join(".cloudflare/output/v1"), &[], Some(&own), None, None);
    assert_eq!((names(&deep), deep.entries[0].kind, deep.entries[0].size), (vec!["config.json".to_owned()], FileKind::File, 1));

    // Outside its places, whoever it lets see what.
    let elsewhere = root.join("elsewhere");
    for (path, within, own) in [(elsewhere.as_path(), &[][..], Some(own.as_path())), (own.as_path(), &[elsewhere.as_path()][..], None), (data.as_path(), &[elsewhere.as_path()][..], Some(own.as_path()))] {
        assert!(list_from(path, within, own, None, None).error.is_some(), "{}", path.display());
    }
    assert_eq!(names(&list_from(&elsewhere, &[&elsewhere], Some(&own), None, None)), ["plain.txt"]);
    assert!(list_from(&own.join(".ssh"), &[], Some(&own), None, None).error.is_some(), "a folder of keys");
    assert!(list_from(&own.join("notes.txt"), &[], Some(&own), None, None).error.is_some(), "a file is no folder");
    // Pill's own data and a sealed thread's, though a place would hold them.
    for walled in [data.join("threads").join(WALL_SEALED), data.clone()] {
        let page = list_from(&walled, &[&root], None, None, None);
        assert!(page.entries.is_empty() && page.error.is_some(), "{}: {page:?}", walled.display());
    }
    assert!(!names(&list_from(&root, &[&root], None, None, None)).contains(&"data".to_owned()), "nor named beside the rest");

    // A link is named as one, wherever it leads, and never listed through to
    // a place it may not read.
    #[cfg(unix)]
    {
        for (link, to) in [("out", elsewhere.clone()), ("sealed", data.join("threads").join(WALL_SEALED)), ("record", data.join("node.sqlite3"))] {
            std::os::unix::fs::symlink(&to, own.join("dist").join(link)).unwrap();
            let page = list_from(&own.join("dist"), &[], Some(&own), None, None);
            assert_eq!(page.entries.iter().find(|entry| entry.name == link).map(|entry| entry.kind), Some(FileKind::Link), "{link}: {page:?}");
            assert!(list_from(&own.join("dist").join(link), &[], Some(&own), None, None).error.is_some(), "{link}");
        }
        // A record file by another name is left out by what it really is.
        std::fs::hard_link(data.join("node.sqlite3"), own.join("dist/copy.bin")).unwrap();
        assert!(!names(&list_from(&own.join("dist"), &[], Some(&own), None, None)).contains(&"copy.bin".to_owned()));
    }
    // Pill's own data and a sealed thread's are never told of, not even that
    // something was left out: beside the rest, or a link or a hard link.
    for (folder, own) in [(root.as_path(), None), (own.join("dist").as_path(), Some(own.as_path()))] {
        let page = list_from(folder, &[&root], own, None, None);
        assert!(page.error.is_none() && !page.withheld, "{}: {page:?}", folder.display());
    }
    // One of both kinds: only the secret is told of.
    std::fs::write(root.join(".npmrc"), "x").unwrap();
    assert!(list_from(&root, &[&root], None, None, None).withheld);
    std::fs::remove_file(root.join(".npmrc")).unwrap();
    // On whichever page it falls, a page before it says nothing of it.
    let paged = root.join("paged");
    std::fs::create_dir_all(&paged).unwrap();
    for name in ["+a", "+b", "+c", ".npmrc", "z"] {
        std::fs::write(paged.join(name), "x").unwrap();
    }
    let (first, last) = (list_from(&paged, &[&root], None, None, Some(1)), list_from(&paged, &[&root], None, Some("+b"), None));
    assert!(!first.withheld && first.after.as_deref() == Some("+a"), "{first:?}");
    assert!(last.withheld && names(&last) == ["+c", "z"] && !format!("{last:?}").contains("npmrc"), "never its name: {last:?}");
    let gone = list_from(&root.join("missing"), &[&root], None, None, None);
    assert!(gone.error.is_some() && !gone.withheld);

    // Held to no walls: as a listing by its places always was.
    let order = ListFolder { id: "l".into(), path: text(&elsewhere), within: vec![text(&elsewhere)], ..ListFolder::default() };
    assert_eq!(list_in_walled(&order, None, None, None).entries, list_in(&order, None).entries);
    let _ = std::fs::remove_dir_all(&root);
}

/// A harness's home in a thread's own folder, a sign-in of the node's linked
/// into it by a hard link as Windows has it: an agent that sees the thread
/// never reads, lists, searches or writes there, by any name for it; the
/// member does, and the rest of the folder is the agent's as before.
#[test]
fn a_sign_in_linked_into_a_threads_own_folder_is_walled_from_every_agent() {
    let (data, root) = walled_state("walls-overlays");
    let own = data.join("threads").join(WALL_OPEN);
    let acp = own.join(".pill-overlays").join("gemini-home").join("antigravity-acp");
    let shared = data.join("homes").join("antigravity").join("acp_token.json");
    for dir in [acp.as_path(), shared.parent().unwrap()] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(&shared, "a made-up sign-in").unwrap();
    let linked = acp.join("acp_token.json");
    std::fs::hard_link(&shared, &linked).unwrap();
    // One the harness wrote itself, as an old link is: a file of its own.
    std::fs::write(acp.join("own.json"), "a made-up sign-in").unwrap();
    let walls = Walls::of(&data, &[WALL_OPEN.to_owned()]);
    let shouted = own.join(".PILL-Overlays").join("gemini-home").join("antigravity-acp").join("acp_token.json");
    for path in [&shared, &linked, &acp.join("own.json"), &shouted] {
        let piece = walled_read(path, Some(&walls));
        assert_eq!((piece.error.unwrap(), piece.text), (missing_words(path), None), "{}", path.display());
    }
    assert_eq!(walled_read(&linked, None).text.as_deref(), Some("a made-up sign-in"), "the member's own read");
    // By what the folder is, whatever it is named by.
    #[cfg(any(unix, windows))]
    {
        for (path, file, said) in [(linked.clone(), true, Verdict::Walled), (own.join(".pill-overlays"), false, Verdict::Walled), (own.join(".pill-overlays"), true, Verdict::Walled), (own.join("notes.txt"), true, Verdict::Open), (own.clone(), false, Verdict::Open)] {
            assert_eq!(walls.by_identity(&std::fs::canonicalize(&path).unwrap(), file).unwrap(), said, "{}", path.display());
        }
    }
    // An entry too, where its thread's folder is reached by another name; a
    // folder of that name that is no thread's is anyone's.
    #[cfg(unix)]
    {
        let alias = root.join("alias");
        std::os::unix::fs::symlink(&data, &alias).unwrap();
        let aliased = alias.join("threads").join(WALL_OPEN);
        assert!(walls.hides_open_entry(&aliased.join(".pill-overlays")) && !walls.hides_open_entry(&aliased.join("notes.txt")));
        // One that is no folder is as walled as a read of it is.
        let other = data.join("threads").join(WALL_OPEN).join(".pill-overlays");
        let (aside, file) = (other.with_file_name("aside"), aliased.join(".pill-overlays"));
        std::fs::rename(&other, &aside).unwrap();
        std::fs::write(&other, "a made-up sign-in").unwrap();
        assert!(walls.hides_open_entry(&file) && walled_read(&file, Some(&walls)).error.is_some());
        std::fs::remove_file(&other).unwrap();
        std::fs::rename(&aside, &other).unwrap();
        let elsewhere = root.join("elsewhere").join(".pill-overlays");
        std::fs::create_dir_all(&elsewhere).unwrap();
        assert!(!walls.hides_open_entry(&elsewhere));
    }
    // Listed nowhere, at one level or several.
    let names = |page: FolderPage| page.entries.into_iter().map(|entry| entry.name).collect::<Vec<_>>();
    assert_eq!(names(walled_list(&own, None, None, Some(&walls))), ["notes.txt"]);
    assert!(names(walled_list(&own, None, None, None)).contains(&".pill-overlays".to_owned()), "the member's own listing");
    for folder in [own.join(".pill-overlays"), acp.clone()] {
        assert_eq!(walled_list(&folder, None, None, Some(&walls)).error.unwrap(), missing_words(&folder));
    }
    assert_eq!(names(tree_list(&own, 5, |order| order.include_hidden = Some(true), Some(&walls))), ["notes.txt"]);
    // Never searched, by contents or names, from its folder or in it.
    for (what, query) in [(SearchWhat::Contents, "made-up"), (SearchWhat::Names, "json")] {
        let (found, _) = unrestricted_search(&own, query, what, Some(&walls), |_| {});
        assert!(found.is_empty(), "{found:?}");
        let (found, end) = unrestricted_search(&acp, query, what, Some(&walls), |_| {});
        assert!(found.is_empty() && end.error.is_some(), "{found:?} {end:?}");
    }
    // A read or a write held to the thread's own folder: the same.
    let places = Places::in_state(&[], Some(&own), Some(&data.join("threads"))).unwrap();
    assert!(places.inside(&text(&linked)).is_err() && places.inside(&text(&own.join("notes.txt"))).is_ok());
    assert!(write::target_in(&places, &text(&linked)).is_err() && write::target_in(&places, &text(&acp.join("new.json"))).is_err());
    assert!(write::target_in(&places, &text(&own.join("new.txt"))).is_ok());
    let _ = std::fs::remove_dir_all(&root);
}

/// N1-A: the node's record and the files beside it are never read for an
/// agent, whichever thread it may see; the member reads them.
#[test]
fn the_nodes_own_record_is_never_read_for_an_agent() {
    let (data, root) = walled_state("walls-record");
    let walls = Walls::of(&data, &[WALL_OPEN.to_owned(), WALL_SEALED.to_owned()]);
    for name in ["node.sqlite3", "node.sqlite3-wal", "node.sqlite3-shm"] {
        let path = data.join(name);
        assert_eq!(walled_read(&path, Some(&walls)).error.unwrap(), missing_words(&path), "{name}");
        assert_eq!(walled_read(&path, None).error, None, "{name}: the member's read");
    }
    // Not there yet: refused the same.
    let journal = data.join("node.sqlite3-journal");
    assert_eq!(walled_read(&journal, Some(&walls)).error.unwrap(), missing_words(&journal));
    let _ = std::fs::remove_dir_all(&root);
}

/// N1-A: a listing of the node's `threads` or `sandbox-packs` folder names
/// the threads the read may see alone, before the page is cut: no page, no
/// `after`, names a sealed one, and the pages go on to the end.
#[test]
fn a_listing_of_the_threads_folder_names_only_the_threads_seen() {
    let (data, root) = walled_state("walls-list");
    std::fs::write(data.join("threads").join(".DS_Store"), b"").unwrap();
    let walls = Walls::of(&data, &[WALL_OPEN.to_owned(), WALL_OTHER.to_owned()]);
    let names = |page: &FolderPage| page.entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
    let page = walled_list(&data.join("threads"), None, None, Some(&walls));
    assert_eq!(names(&page), vec![".DS_Store".to_owned(), WALL_OPEN.to_owned(), WALL_OTHER.to_owned()]);
    // A page at a time: the sealed one (between the two) never named.
    let first = walled_list(&data.join("threads"), None, Some(2), Some(&walls));
    assert_eq!(names(&first), vec![".DS_Store".to_owned(), WALL_OPEN.to_owned()]);
    assert_eq!(first.after.as_deref(), Some(WALL_OPEN));
    let second = walled_list(&data.join("threads"), first.after.as_deref(), Some(2), Some(&walls));
    assert_eq!(names(&second), vec![WALL_OTHER.to_owned()]);
    assert_eq!(second.after, None);
    let none = Walls::of(&data, &[]);
    assert_eq!(names(&walled_list(&data.join("sandbox-packs"), None, None, Some(&none))), Vec::<String>::new());
    assert_eq!(walled_list(&data.join("threads"), None, None, None).entries.len(), 4, "the member lists them all");
    let _ = std::fs::remove_dir_all(&root);
}

/// N1-A: links never reach over a wall: one elsewhere that leads into a
/// sealed thread's folder, one inside a folder it may see that leads to a
/// sealed one beside it, and one that leads to the `threads` folder itself
/// are held as the paths they lead to.
#[cfg(unix)]
#[test]
fn a_link_never_leads_over_a_wall() {
    let (data, root) = walled_state("walls-links");
    let walls = Walls::of(&data, &[WALL_OPEN.to_owned()]);
    let evil = root.join("elsewhere/evil");
    std::os::unix::fs::symlink(data.join("threads").join(WALL_SEALED).join("secret.txt"), &evil).unwrap();
    assert_eq!(walled_read(&evil, Some(&walls)).error.unwrap(), missing_words(&evil));
    let inside = data.join("threads").join(WALL_OPEN).join("link");
    std::os::unix::fs::symlink(format!("../{WALL_SEALED}/secret.txt"), &inside).unwrap();
    assert_eq!(walled_read(&inside, Some(&walls)).error.unwrap(), missing_words(&inside));
    assert_eq!(walled_read(&inside, None).text.as_deref(), Some("sealed secret"), "the member follows it");
    let dir_link = root.join("elsewhere/dir_link");
    std::os::unix::fs::symlink(data.join("threads"), &dir_link).unwrap();
    let page = walled_list(&dir_link, None, None, Some(&Walls::of(&data, &[])));
    assert!(page.error.is_none() && page.entries.is_empty(), "{page:?}");
    let sealed_dir = dir_link.join(WALL_SEALED);
    assert_eq!(walled_list(&sealed_dir, None, None, Some(&walls)).error.unwrap(), missing_words(&sealed_dir));
    let record = root.join("elsewhere/record");
    std::os::unix::fs::symlink(data.join("node.sqlite3"), &record).unwrap();
    assert_eq!(walled_read(&record, Some(&walls)).error.unwrap(), missing_words(&record));
    let _ = std::fs::remove_dir_all(&root);
}

/// N1-A: a node's state anywhere at all (`PILL_NODE_DATA`), reached through
/// a link to it, is walled where it resolves to.
#[cfg(unix)]
#[test]
fn a_node_whose_state_lies_elsewhere_is_walled_where_it_lies() {
    let (data, root) = walled_state("walls-custom-data");
    let custom = root.join("custom-data");
    std::os::unix::fs::symlink(&data, &custom).unwrap();
    let walls = Walls::of(&custom, &[WALL_OPEN.to_owned()]);
    let sealed = data.join("threads").join(WALL_SEALED).join("secret.txt");
    assert_eq!(walled_read(&sealed, Some(&walls)).error.unwrap(), missing_words(&sealed));
    assert!(walled_read(&custom.join("node.sqlite3"), Some(&walls)).error.is_some());
    assert_eq!(walled_read(&custom.join("threads").join(WALL_OPEN).join("notes.txt"), Some(&walls)).error, None);
    // A state with no threads made yet: walled where they would be.
    let fresh = root.join("fresh");
    std::fs::create_dir_all(&fresh).unwrap();
    let walls = Walls::of(&fresh, &[]);
    std::fs::create_dir_all(fresh.join("threads").join(WALL_SEALED)).unwrap();
    std::fs::write(fresh.join("threads").join(WALL_SEALED).join("later.txt"), b"later").unwrap();
    assert!(walled_read(&fresh.join("threads").join(WALL_SEALED).join("later.txt"), Some(&walls)).error.is_some());
    let _ = std::fs::remove_dir_all(&root);
}

/// P1-2: all of a node's own data is walled for an agent, not its thread
/// folders alone: its harnesses' homes and their transcripts, the engine's
/// store, the sessions record, file history; and a hub's data kept beside
/// it on the same machine (its record, its uploads). Listing the data
/// folder itself is walled too. The member reads all of it.
#[test]
fn all_of_pills_own_data_is_walled_but_the_threads_an_agent_sees() {
    let root = tree(
        "walls-whole-data",
        &[
            (&format!("pill/node/threads/{WALL_OPEN}/notes.txt"), b"open notes"),
            (&format!("pill/node/homes/claude-code/.claude/projects/-threads-{WALL_SEALED}/s.jsonl"), b"a sealed transcript"),
            ("pill/node/engine/docs.sqlite3", b"SQLite format 3"),
            ("pill/node/sessions.sqlite3", b"SQLite format 3"),
            ("pill/node/sessions.sqlite3-wal", b"wal"),
            ("pill/node/file-history/abc/snapshots/1", b"an earlier version"),
            ("pill/hub/record.db", b"SQLite format 3"),
            ("pill/hub/keys.db", b"SQLite format 3"),
            ("pill/hub/local.key", b"a local key"),
            ("pill/hub/uploads/ab/abcd/plan.txt", b"an upload"),
            ("elsewhere/plain.txt", b"plain"),
        ],
    );
    let data = root.join("pill/node");
    let walls = Walls::of_roots(&data, &[root.join("pill/hub"), root.join("pill")], &[WALL_OPEN.to_owned()]);
    for walled in [
        format!("pill/node/homes/claude-code/.claude/projects/-threads-{WALL_SEALED}/s.jsonl"),
        "pill/node/engine/docs.sqlite3".to_owned(),
        "pill/node/sessions.sqlite3".to_owned(),
        "pill/node/sessions.sqlite3-wal".to_owned(),
        "pill/node/file-history/abc/snapshots/1".to_owned(),
        "pill/hub/record.db".to_owned(),
        "pill/hub/keys.db".to_owned(),
        "pill/hub/local.key".to_owned(),
        "pill/hub/uploads/ab/abcd/plan.txt".to_owned(),
    ] {
        let path = at(&root, &walled);
        assert_eq!(walled_read(&path, Some(&walls)).error.unwrap(), missing_words(&path), "{walled}");
        assert_eq!(walled_read(&path, None).error, None, "{walled}: the member reads it");
    }
    for folder in ["pill/node", "pill/node/homes", "pill/hub", "pill/hub/uploads", "pill"] {
        let path = at(&root, folder);
        assert_eq!(walled_list(&path, None, None, Some(&walls)).error.unwrap(), missing_words(&path), "{folder}");
    }
    assert_eq!(walled_read(&at(&root, &format!("pill/node/threads/{WALL_OPEN}/notes.txt")), Some(&walls)).text.as_deref(), Some("open notes"));
    assert!(walled_list(&at(&root, "pill/node/threads"), None, None, Some(&walls)).error.is_none());
    assert_eq!(walled_read(&at(&root, "elsewhere/plain.txt"), Some(&walls)).text.as_deref(), Some("plain"));
    let _ = std::fs::remove_dir_all(&root);
}

/// P1-1: on Unix the walls hold what a path really is, not how it is
/// spelled: a hard link to a record file elsewhere is walled as the record
/// is (a second name for a folder, as a Mac's Data volume or a bind mount
/// gives, is walled the same way: by its device and inode).
#[cfg(unix)]
#[test]
fn a_second_name_for_pills_data_is_walled_as_the_first() {
    let root = tree("walls-identity", &[(&format!("data/threads/{WALL_SEALED}/secret.txt"), b"sealed secret"), ("data/node.sqlite3", b"SQLite format 3"), ("elsewhere/plain.txt", b"plain")]);
    let data = root.join("data");
    let walls = Walls::of(&data, &[]);
    // A hard link: its own path, the record's inode.
    let linked = root.join("elsewhere/record-copy");
    std::fs::hard_link(data.join("node.sqlite3"), &linked).unwrap();
    assert_eq!(walled_read(&linked, Some(&walls)).error.unwrap(), missing_words(&linked));
    let through = data.join("threads").join(WALL_SEALED).join("secret.txt");
    assert!(walled_read(&through, Some(&walls)).error.is_some());
    let _ = std::fs::remove_dir_all(&root);
}

/// Minor #2: by name alone, on any system: a Mac's Data volume
/// (`/System/Volumes/Data/...`) names the same folders as the path without
/// it, so it is walled the same, record, harness home and sealed thread
/// alike; and a Mac's volume file system (`/.vol/<device>/<inode>`) is
/// never read, whatever it names. On Unix: a Windows path has no `/` at its
/// root, and no Mac's second names.
#[cfg(unix)]
#[test]
fn a_macs_second_names_are_walled_by_their_names_too() {
    let data = PathBuf::from("/Users/ana/.pill/node");
    let walls = Walls::of(&data, &[WALL_OPEN.to_owned()]);
    let aliased = |rest: &str| PathBuf::from(format!("/System/Volumes/Data/Users/ana/.pill/node/{rest}"));
    assert_eq!(folded_parts(&aliased("node.sqlite3")), folded_parts(&data.join("node.sqlite3")));
    for rest in ["node.sqlite3".to_owned(), "homes/claude-code/s.jsonl".to_owned(), format!("threads/{WALL_SEALED}/secret.txt")] {
        assert_eq!(walls.by_name(&aliased(&rest)), Verdict::Walled, "{rest}");
    }
    assert_eq!(walls.by_name(&aliased(&format!("threads/{WALL_OPEN}/notes.txt"))), Verdict::Open);
    assert_eq!(walls.by_name(&aliased("threads")), Verdict::ThreadsParent);
    for vol in ["/.vol/16777220/1234567", "/.VOL/1/2", "/System/Volumes/Data/.vol/16777220/42"] {
        assert_eq!(walls.by_name(&PathBuf::from(vol)), Verdict::Walled, "{vol}");
    }
    assert_eq!(walls.by_name(&PathBuf::from("/srv/vol/.vol-notes")), Verdict::Open);
    assert_eq!(walls.by_name(&PathBuf::from("/System/Volumes/Data/srv/film/cut.mov")), Verdict::Open);
}

/// P1-1: a Mac's Data volume names every folder of the home a second way
/// (`/System/Volumes/Data/Users/...`), which `realpath` keeps, and its
/// volume file system names a file by what it is (`/.vol/<dev>/<ino>`):
/// both walled, in the very words of a file not there.
#[cfg(target_os = "macos")]
#[test]
fn a_macs_data_volume_names_no_way_past_the_walls() {
    use std::os::unix::fs::MetadataExt;
    let home = std::env::var("HOME").unwrap();
    let root = std::path::PathBuf::from(&home).join(format!(".pill-walls-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (path, body) in [(format!("node/threads/{WALL_SEALED}/secret.txt"), "sealed"), ("node/node.sqlite3".to_owned(), "SQLite format 3"), ("node/homes/claude-code/s.jsonl".to_owned(), "transcript")] {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }
    let walls = Walls::of(&root.join("node"), &[]);
    for rest in [format!("node/threads/{WALL_SEALED}/secret.txt"), "node/node.sqlite3".to_owned(), "node/homes/claude-code/s.jsonl".to_owned()] {
        let real = root.join(&rest);
        let aliased = std::path::PathBuf::from(format!("/System/Volumes/Data{}", real.display()));
        assert_eq!(walled_read(&aliased, Some(&walls)).error.unwrap(), missing_words(&aliased), "{}", aliased.display());
        let meta = std::fs::metadata(&real).unwrap();
        let vol = std::path::PathBuf::from(format!("/.vol/{}/{}", meta.dev(), meta.ino()));
        // The words of a file not there: what the walls say of any.
        assert_eq!(walled_read(&vol, Some(&walls)).error.unwrap(), walls.missing(&text(&vol)), "{}", vol.display());
    }
    let _ = std::fs::remove_dir_all(&root);
}

// --- an agent's reads made as local ones (RF-1) --------------------------------

fn unrestricted_search(folder: &Path, query: &str, what: SearchWhat, walls: Option<&Walls>, tweak: impl FnOnce(&mut SearchFiles)) -> (Vec<FileMatch>, SearchEnd) {
    let mut order = SearchFiles { id: "s".into(), folder: text(folder), query: query.into(), what, unrestricted: true, ..SearchFiles::default() };
    tweak(&mut order);
    let (sent, got) = mpsc::channel();
    let end = search_walled(&order, walls, &|_, _| false, &AtomicBool::new(false), sent);
    let mut matches: Vec<FileMatch> = got.into_iter().collect();
    matches.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    (matches, end)
}

/// An agent's search walks any folder (no `within`) but never past a wall:
/// a sealed thread's folder, Pill's own data and its record are neither
/// read nor named, whatever the query; the member's own search sees them.
#[test]
fn an_agents_search_is_held_to_the_walls() {
    let (data, root) = walled_state("walls-search");
    let walls = Walls::of(&data, &[WALL_OPEN.to_owned()]);
    let threads = data.join("threads");
    let (found, end) = unrestricted_search(&threads, "e", SearchWhat::Contents, Some(&walls), |_| {});
    let paths: Vec<&str> = found.iter().map(|m| m.path.as_str()).collect();
    assert!(paths.iter().all(|p| p.starts_with(WALL_OPEN)), "{paths:?}");
    assert!(paths.contains(&format!("{WALL_OPEN}/notes.txt").as_str()), "{paths:?}");
    assert_eq!(end.folder.as_deref(), Some(text(&threads).as_str()));
    let (names, _) = unrestricted_search(&threads, "txt", SearchWhat::Names, Some(&walls), |_| {});
    assert!(names.iter().all(|m| m.path.starts_with(WALL_OPEN)), "{names:?}");
    // From above the node's state: none of it, the record included.
    let (found, _) = unrestricted_search(&root, "SQLite", SearchWhat::Contents, Some(&walls), |_| {});
    assert!(found.is_empty(), "{found:?}");
    let (found, _) = unrestricted_search(&root, "plain", SearchWhat::Contents, Some(&walls), |_| {});
    assert_eq!(found.iter().map(|m| m.path.as_str()).collect::<Vec<_>>(), ["elsewhere/plain.txt"]);
    // A sealed thread's folder named outright: as if not there.
    let sealed = threads.join(WALL_SEALED);
    let (found, end) = unrestricted_search(&sealed, "secret", SearchWhat::Contents, Some(&walls), |_| {});
    assert!(found.is_empty());
    assert_eq!(end.error.unwrap(), missing_words(&sealed));
    // The member's own: everything.
    let (found, _) = unrestricted_search(&threads, "secret", SearchWhat::Contents, None, |_| {});
    assert_eq!(found.len(), 1);
    // A file the node says is never read (its host proof): never read.
    let order = SearchFiles { id: "s".into(), folder: text(&root), query: "plain".into(), what: SearchWhat::Contents, unrestricted: true, ..SearchFiles::default() };
    let (sent, got) = mpsc::channel();
    search_walled(&order, None, &|path, _| path.ends_with("plain.txt"), &AtomicBool::new(false), sent);
    assert_eq!(got.into_iter().count(), 0);
    let _ = std::fs::remove_dir_all(&root);
}

/// A search keeps the files its glob names, and gives lines of context
/// around each match, nearest the match last before and first after.
#[test]
fn a_search_keeps_its_glob_and_gives_context() {
    let root = tree("search-glob", &[("src/a.rs", b"one\ntwo\nneedle\nthree\nfour\n"), ("src/b.ts", b"needle\n"), ("docs/c.md", b"needle\n")]);
    let (found, _) = unrestricted_search(&root, "needle", SearchWhat::Contents, None, |order| order.glob = Some("*.rs".into()));
    assert_eq!(found.iter().map(|m| m.path.as_str()).collect::<Vec<_>>(), ["src/a.rs"]);
    let (found, _) = unrestricted_search(&root, "needle", SearchWhat::Contents, None, |order| order.glob = Some("src/**".into()));
    assert_eq!(found.len(), 2);
    let (found, _) = unrestricted_search(&root, "needle", SearchWhat::Contents, None, |order| {
        order.glob = Some("*.rs".into());
        order.context_lines = Some(2);
    });
    assert_eq!(found[0].line, Some(3));
    assert_eq!(found[0].context_before.as_deref(), Some(&["one".to_owned(), "two".to_owned()][..]));
    assert_eq!(found[0].context_after.as_deref(), Some(&["three".to_owned(), "four".to_owned()][..]));
    // At the file's edges: what there is.
    let (found, _) = unrestricted_search(&root, "needle", SearchWhat::Contents, None, |order| {
        order.glob = Some("b.ts".into());
        order.context_lines = Some(9);
    });
    assert_eq!((found[0].context_before.as_deref(), found[0].context_after.as_deref()), (Some(&[][..]), Some(&[][..])));
    let (names, _) = unrestricted_search(&root, "c", SearchWhat::Names, None, |order| order.glob = Some("*.md".into()));
    assert_eq!(names.iter().map(|m| m.path.as_str()).collect::<Vec<_>>(), ["docs/c.md"]);
    let (_, end) = unrestricted_search(&root, "needle", SearchWhat::Contents, None, |order| order.glob = Some(" ".into()));
    assert!(end.error.is_none());
    let _ = std::fs::remove_dir_all(&root);
}

fn tree_list(path: &Path, depth: u32, tweak: impl FnOnce(&mut ListFolder), walls: Option<&Walls>) -> FolderPage {
    let mut order = ListFolder { id: "l".into(), path: text(path), unrestricted: true, depth: Some(depth), ..ListFolder::default() };
    tweak(&mut order);
    list_unrestricted_walled(&order, walls)
}

/// A listing a few levels deep names each entry by its path from the
/// folder, sorted, leaves out dot names and noisy folders' insides unless
/// asked, keeps its glob, and pages by `after` and `limit`.
#[test]
fn a_deep_listing_names_the_tree_by_its_paths() {
    let root = tree(
        "list-tree",
        &[("src/main.rs", b"m"), ("src/deep/a/b/c/far.rs", b"f"), ("README.md", b"r"), (".env", b"e"), ("node_modules/x/index.js", b"x"), ("target/debug/out", b"o"), ("src/.hidden/h.rs", b"h")],
    );
    let page = tree_list(&root, 2, |_| {}, None);
    let names: Vec<&str> = page.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["README.md", "node_modules", "src", "src/deep", "src/main.rs", "target"], "{names:?}");
    assert_eq!(page.entries.iter().find(|e| e.name == "src").unwrap().kind, FileKind::Folder);
    assert_eq!(page.truncated, None);
    // Deeper, with what is left out by default asked for.
    let page = tree_list(&root, 5, |order| {
        order.include_hidden = Some(true);
        order.include_ignored = Some(true);
    }, None);
    let names: Vec<&str> = page.entries.iter().map(|e| e.name.as_str()).collect();
    for wanted in [".env", "node_modules/x/index.js", "target/debug/out", "src/.hidden/h.rs", "src/deep/a/b/c"] {
        assert!(names.contains(&wanted), "{wanted}: {names:?}");
    }
    assert!(!names.contains(&"src/deep/a/b/c/far.rs"), "five levels at most: {names:?}");
    // Its glob, and pages.
    let page = tree_list(&root, 5, |order| order.glob = Some("*.rs".into()), None);
    assert_eq!(page.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["src/main.rs"], "far.rs lies six levels down");
    let first = tree_list(&root, 2, |order| order.limit = Some(2), None);
    assert_eq!(first.entries.len(), 2);
    let next = tree_list(&root, 2, |order| {
        order.limit = Some(10);
        order.after = first.after.clone();
    }, None);
    assert_eq!(next.entries.len(), 4);
    assert!(next.after.is_none());
    // One level: as before, every name.
    let page = tree_list(&root, 1, |_| {}, None);
    assert!(page.entries.iter().any(|e| e.name == ".env"));
    let _ = std::fs::remove_dir_all(&root);
}

/// A deep listing is held to the walls at every folder on the way: a
/// sealed thread's folder and all it holds are left out, the node's record
/// with them.
#[test]
fn a_deep_listing_is_held_to_the_walls() {
    let (data, root) = walled_state("walls-tree");
    let walls = Walls::of(&data, &[WALL_OPEN.to_owned()]);
    let page = tree_list(&data.join("threads"), 3, |_| {}, Some(&walls));
    let names: Vec<&str> = page.entries.iter().map(|e| e.name.as_str()).collect();
    assert!(names.contains(&format!("{WALL_OPEN}/notes.txt").as_str()), "{names:?}");
    assert!(names.iter().all(|n| n.starts_with(WALL_OPEN)), "{names:?}");
    let page = tree_list(&root, 4, |_| {}, Some(&walls));
    let names: Vec<&str> = page.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["elsewhere", "elsewhere/plain.txt"], "{names:?}");
    // The member's own: all of it.
    let page = tree_list(&root, 4, |_| {}, None);
    assert!(page.entries.iter().any(|e| e.name == format!("data/threads/{WALL_SEALED}/secret.txt")));
    let _ = std::fs::remove_dir_all(&root);
}

/// Every page of a one-level listing, followed to its end by `after`, `limit`
/// at a time: the names on them all, and each page's `after`.
fn all_pages(path: &Path, limit: u32, walls: Option<&Walls>) -> (Vec<String>, Vec<String>) {
    let (mut names, mut afters) = (Vec::new(), Vec::new());
    let mut after: Option<String> = None;
    for _ in 0..50 {
        let page = walled_list(path, after.as_deref(), Some(limit), walls);
        assert!(page.error.is_none(), "{page:?}");
        names.extend(page.entries.iter().map(|e| e.name.clone()));
        match page.after {
            Some(next) => {
                afters.push(next.clone());
                after = Some(next);
            }
            None => return (names, afters),
        }
    }
    panic!("the pages never ended");
}

/// A home folder with Pill's own data in it (`~/.pill`: a node's state, a
/// hub's, a log beside them) and the user's own files.
fn home_with_pill(name: &str) -> (PathBuf, Walls) {
    let root = tree(
        name,
        &[
            (&format!("home/.pill/node/threads/{WALL_OPEN}/notes.txt"), b"open notes"),
            ("home/.pill/node/node.sqlite3", b"SQLite format 3"),
            ("home/.pill/node.log", b"a log"),
            ("home/.pill/hub/record.db", b"SQLite format 3"),
            ("home/.pillow/soft.txt", b"soft"),
            ("home/.profile", b"export A=1"),
            ("home/code/main.rs", b"fn main() {}"),
        ],
    );
    let pill = root.join("home/.pill");
    let walls = Walls::of_roots(&pill.join("node"), &[pill.join("hub"), pill.clone()], &[WALL_OPEN.to_owned()]);
    (root, walls)
}

/// A listing one level deep of a folder open to an agent leaves Pill's own
/// data out before the page is cut, its glob and `include_hidden` aside:
/// `~/.pill` in the home folder, a node's state (`data`) and a whole
/// Pill folder (`pill`) beside the user's files; no page, no `after`,
/// names one. The member's own listing (no walls) shows them all.
#[test]
fn a_one_level_listing_leaves_pills_own_data_out_for_an_agent() {
    let (root, walls) = home_with_pill("walls-depth1-home");
    let home = root.join("home");
    let names = |page: &FolderPage| page.entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&walled_list(&home, None, None, Some(&walls))), [".pillow", ".profile", "code"]);
    assert_eq!(names(&walled_list(&home, None, None, None)), [".pill", ".pillow", ".profile", "code"], "the member's own");
    // Its glob, with dot names asked for.
    let glob = |order: &mut ListFolder| {
        order.glob = Some(".p*".into());
        order.include_hidden = Some(true);
    };
    assert_eq!(names(&tree_list(&home, 1, glob, Some(&walls))), [".pillow", ".profile"]);
    assert_eq!(names(&tree_list(&home, 1, glob, None)), [".pill", ".pillow", ".profile"]);
    assert_eq!(names(&tree_list(&home, 1, |order| order.glob = Some(".pill".into()), Some(&walls))), Vec::<String>::new());
    // A page at a time: `.pill` (first of all) on no page and never `after`.
    let (all, afters) = all_pages(&home, 1, Some(&walls));
    assert_eq!(all, [".pillow", ".profile", "code"]);
    assert!(afters.iter().all(|after| after != ".pill"), "{afters:?}");
    assert_eq!(all_pages(&home, 1, None).0, [".pill", ".pillow", ".profile", "code"]);
    let _ = std::fs::remove_dir_all(&root);

    // A node's state beside a plain folder, and a whole Pill folder.
    let (data, root) = walled_state("walls-depth1-data");
    let walls = Walls::of(&data, &[WALL_OPEN.to_owned()]);
    assert_eq!(names(&walled_list(&root, None, None, Some(&walls))), ["elsewhere"]);
    assert_eq!(names(&walled_list(&root, None, None, None)), ["data", "elsewhere"]);
    let _ = std::fs::remove_dir_all(&root);
    let root = tree("walls-depth1-pill", &[("pill/node/node.sqlite3", b"SQLite format 3"), ("pill/hub/record.db", b"SQLite format 3"), ("elsewhere/plain.txt", b"plain")]);
    let walls = Walls::of_roots(&root.join("pill/node"), &[root.join("pill/hub"), root.join("pill")], &[]);
    assert_eq!(names(&walled_list(&root, None, None, Some(&walls))), ["elsewhere"]);
    assert_eq!(all_pages(&root, 1, Some(&walls)).0, ["elsewhere"]);
    assert_eq!(names(&walled_list(&root, None, None, None)), ["elsewhere", "pill"]);
    let _ = std::fs::remove_dir_all(&root);
}

/// On Unix a hard link to the node's record, under any name, is left out of
/// an agent's listing one level deep and deeper, inside the `threads`
/// folder too (its `.DS_Store` still listed); a link to it is listed as a
/// link, never followed. The member's own listing shows them all.
#[cfg(unix)]
#[test]
fn a_hard_link_to_the_record_is_listed_for_no_agent() {
    let (data, root) = walled_state("walls-depth1-hardlink");
    std::fs::hard_link(data.join("node.sqlite3"), root.join("elsewhere/record-copy")).unwrap();
    std::fs::hard_link(data.join("node.sqlite3"), data.join("threads/record-copy")).unwrap();
    std::fs::write(data.join("threads/.DS_Store"), b"").unwrap();
    std::os::unix::fs::symlink(data.join("node.sqlite3"), root.join("elsewhere/record-link")).unwrap();
    let walls = Walls::of(&data, &[WALL_OPEN.to_owned()]);
    let names = |page: &FolderPage| page.entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
    let elsewhere = root.join("elsewhere");
    let page = walled_list(&elsewhere, None, None, Some(&walls));
    assert_eq!(names(&page), ["plain.txt", "record-link"]);
    assert_eq!(page.entries[1].kind, FileKind::Link, "listed as a link, never followed");
    assert_eq!(all_pages(&elsewhere, 1, Some(&walls)).0, ["plain.txt", "record-link"]);
    assert_eq!(names(&walled_list(&elsewhere, None, None, None)), ["plain.txt", "record-copy", "record-link"]);
    // Two levels deep.
    assert_eq!(names(&tree_list(&root, 2, |_| {}, Some(&walls))), ["elsewhere", "elsewhere/plain.txt", "elsewhere/record-link"]);
    assert!(names(&tree_list(&root, 2, |_| {}, None)).contains(&"elsewhere/record-copy".to_owned()));
    // In the `threads` folder: the threads seen, and its `.DS_Store`.
    let threads = walled_list(&data.join("threads"), None, None, Some(&walls));
    assert_eq!(names(&threads), [".DS_Store", WALL_OPEN]);
    assert!(names(&walled_list(&data.join("threads"), None, None, None)).contains(&"record-copy".to_owned()));
    let _ = std::fs::remove_dir_all(&root);
}

/// R2 / P2-2: on Unix a hard link to a hub's record, its keys or the keys
/// that open them (`hub/record.db`, `hub/keys.db`, `hub/sessions.db`,
/// `hub/sandbox_threads.db`, `hub/git_handoffs.sqlite3`, `hub/local.key`,
/// `hub/master.key`) or to a node's record (`node/integration_triggers.db`),
/// under any name, is refused to an agent's read and left out of its
/// listings one level deep and deeper, inside the node's `threads` folder
/// too; the member reads and lists them all.
#[cfg(unix)]
#[test]
fn a_hard_link_to_the_hubs_record_or_keys_is_walled() {
    let root = tree(
        "walls-hub-hardlink",
        &[
            (&format!("pill/node/threads/{WALL_OPEN}/notes.txt"), b"open notes"),
            ("pill/node/node.sqlite3", b"SQLite format 3"),
            ("pill/node/integration_triggers.db", b"SQLite format 3"),
            ("pill/hub/record.db", b"SQLite format 3"),
            ("pill/hub/keys.db", b"SQLite format 3"),
            ("pill/hub/sessions.db", b"SQLite format 3"),
            ("pill/hub/sandbox_threads.db", b"SQLite format 3"),
            ("pill/hub/git_handoffs.sqlite3", b"SQLite format 3"),
            ("pill/hub/local.key", b"a local key"),
            ("pill/hub/master.key", b"a master key"),
            ("elsewhere/plain.txt", b"plain"),
        ],
    );
    let data = root.join("pill/node");
    let copies = [
        ("pill/hub/record.db", "record-copy"),
        ("pill/hub/keys.db", "keys-copy"),
        ("pill/hub/local.key", "key-copy"),
        ("pill/hub/sessions.db", "sessions-copy"),
        ("pill/hub/sandbox_threads.db", "sandbox-threads-copy"),
        ("pill/hub/git_handoffs.sqlite3", "handoffs-copy"),
        ("pill/hub/master.key", "master-copy"),
        ("pill/node/integration_triggers.db", "triggers-copy"),
    ];
    for (source, copy) in copies {
        std::fs::hard_link(root.join(source), root.join("elsewhere").join(copy)).unwrap();
        std::fs::hard_link(root.join(source), data.join("threads").join(copy)).unwrap();
    }
    let walls = Walls::of_roots(&data, &[root.join("pill/hub"), root.join("pill")], &[WALL_OPEN.to_owned()]);
    let names = |page: &FolderPage| page.entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
    let sorted = |extra: &str| {
        let mut all: Vec<String> = copies.iter().map(|(_, copy)| (*copy).to_owned()).chain(std::iter::once(extra.to_owned())).collect();
        all.sort();
        all
    };
    for (_, copy) in copies {
        let linked = root.join("elsewhere").join(copy);
        assert_eq!(walled_read(&linked, Some(&walls)).error.unwrap(), missing_words(&linked), "{copy}");
        assert_eq!(walled_read(&linked, None).error, None, "{copy}: the member reads it");
    }
    let elsewhere = root.join("elsewhere");
    assert_eq!(names(&walled_list(&elsewhere, None, None, Some(&walls))), ["plain.txt"]);
    assert_eq!(all_pages(&elsewhere, 1, Some(&walls)).0, ["plain.txt"]);
    assert_eq!(names(&walled_list(&elsewhere, None, None, None)), sorted("plain.txt"), "the member's own");
    // Two levels deep.
    assert_eq!(names(&tree_list(&root, 2, |_| {}, Some(&walls))), ["elsewhere", "elsewhere/plain.txt"]);
    let all = names(&tree_list(&root, 2, |_| {}, None));
    for (_, copy) in copies {
        assert!(all.contains(&format!("elsewhere/{copy}")), "the member's own: {all:?}");
    }
    // In the node's `threads` folder: the threads seen alone.
    assert_eq!(names(&walled_list(&data.join("threads"), None, None, Some(&walls))), [WALL_OPEN]);
    assert_eq!(names(&walled_list(&data.join("threads"), None, None, None)), sorted(WALL_OPEN), "the member's own");
    let _ = std::fs::remove_dir_all(&root);
}

/// A read by lines through every way a file is read: a range numbered, a
/// tail, and a conflict refused before the file is opened.
#[test]
fn a_file_is_read_by_lines_as_an_agent_reads_one_locally() {
    let body: String = (1..=30).map(|n| format!("row {n}\n")).collect();
    let root = tree("read-lines", &[("log.txt", body.as_bytes()), ("bin", b"a\0b\n")]);
    let order = |tweak: &dyn Fn(&mut ReadFile)| {
        let mut order = ReadFile { id: "r".into(), path: text(&root.join("log.txt")), unrestricted: true, ..ReadFile::default() };
        tweak(&mut order);
        order
    };
    let piece = read_unrestricted(&order(&|o| {
        o.start_line = Some(2);
        o.end_line = Some(3);
    }));
    assert_eq!(piece.text.as_deref(), Some("     2\trow 2\n     3\trow 3\n"));
    assert_eq!((piece.start_line, piece.end_line, piece.total_lines, piece.truncated), (Some(2), Some(3), Some(30), Some(false)));
    let piece = read_unrestricted(&order(&|o| {
        o.tail_lines = Some(1);
        o.line_numbers = Some(false);
    }));
    assert_eq!(piece.text.as_deref(), Some("row 30\n"));
    let piece = read_unrestricted(&order(&|o| {
        o.tail_lines = Some(1);
        o.start_line = Some(4);
    }));
    assert!(piece.error.unwrap().contains("tail_lines"));
    // Within a place too, and bytes as before.
    let within = read(&ReadFile { id: "r".into(), path: text(&root.join("log.txt")), within: vec![text(&root)], start_line: Some(30), ..ReadFile::default() });
    assert_eq!(within.text.as_deref(), Some("    30\trow 30\n"));
    let bytes = read_unrestricted(&order(&|o| o.length = Some(4)));
    assert_eq!((bytes.text.as_deref(), bytes.start_line, bytes.truncated), (Some("row "), None, None));
    let binary = read_unrestricted(&ReadFile { id: "r".into(), path: text(&root.join("bin")), unrestricted: true, start_line: Some(1), ..ReadFile::default() });
    assert!(binary.error.unwrap().contains("not text"));
    let _ = std::fs::remove_dir_all(&root);
}

/// RF-1 P1-1: a contents search never reads a file over
/// [`SEARCH_FILE_MOST`] (its text in its first bytes found all the same
/// once it is smaller), while a name search still names it.
#[test]
fn a_contents_search_passes_over_a_file_too_large_to_read_whole() {
    let root = tree("search-large", &[("small.log", b"needle\n")]);
    let mut text = b"needle\n".to_vec();
    text.extend(std::iter::repeat_n(b"a\n".as_slice(), 6_000).flatten());
    std::fs::write(root.join("big.log"), &text).unwrap();
    // Sparse past the cap: its first bytes are text, so only its size keeps it unread.
    std::fs::OpenOptions::new().write(true).open(root.join("big.log")).unwrap().set_len(SEARCH_FILE_MOST + 1).unwrap();
    let began = std::time::Instant::now();
    let (found, _) = unrestricted_search(&root, "needle", SearchWhat::Contents, None, |_| {});
    assert_eq!(found.iter().map(|m| m.path.as_str()).collect::<Vec<_>>(), ["small.log"], "{found:?}");
    assert!(began.elapsed() < std::time::Duration::from_secs(5));
    let (names, _) = unrestricted_search(&root, "big", SearchWhat::Names, None, |_| {});
    assert_eq!(names.iter().map(|m| m.path.as_str()).collect::<Vec<_>>(), ["big.log"]);
    // Under the cap, the same file is read whole.
    std::fs::OpenOptions::new().write(true).open(root.join("big.log")).unwrap().set_len(text.len() as u64).unwrap();
    let (found, _) = unrestricted_search(&root, "needle", SearchWhat::Contents, None, |_| {});
    assert_eq!(found.len(), 2, "{found:?}");
    let _ = std::fs::remove_dir_all(&root);
}

/// Backlog M6 (`#34035`): a one-level page sorts first and looks at its
/// entries (`hides`) in order only until one more than the page is kept:
/// a huge folder costs the looks of a page, never of every entry; what is
/// hidden still never names the page or its `after`.
#[test]
fn a_one_level_page_looks_at_the_entries_of_a_page_alone() {
    let files: Vec<(String, Vec<u8>)> = (0..200).map(|n| (format!("f{n:03}"), b"x".to_vec())).collect();
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(name, body)| (name.as_str(), body.as_slice())).collect();
    let root = tree("lazy-hides", &refs);
    let looked = std::cell::Cell::new(0usize);
    // Every other entry hidden: `f000`, `f002`, ... are left out.
    let hides = |path: &Path| {
        looked.set(looked.get() + 1);
        path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name[1..].parse::<u32>().unwrap() % 2 == 0)
    };
    let order = ListFolder { id: "l".into(), path: text(&root), limit: Some(5), ..ListFolder::default() };
    let (entries, after) = list_entries(&root, &order, hides).unwrap();
    let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["f001", "f003", "f005", "f007", "f009"]);
    assert_eq!(after.as_deref(), Some("f009"));
    assert!(looked.get() <= 12, "looked at {} entries for a page of 5", looked.get());
    // The next page from `after`, and the last one says no more.
    let order = ListFolder { after: Some("f189".into()), ..order };
    let (entries, after) = list_entries(&root, &order, |path: &Path| path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name[1..].parse::<u32>().unwrap() % 2 == 0)).unwrap();
    let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["f191", "f193", "f195", "f197", "f199"]);
    assert_eq!(after, None, "nothing kept past the page");
    let _ = std::fs::remove_dir_all(&root);
}

/// Backlog M4 (`#34035`): the names Pill keeps at the top of its data
/// folder, in any case, the files beside each record too; nothing else.
#[test]
fn pills_top_files_are_named() {
    for name in ["record.db", "RECORD.DB", "record.db-wal", "keys.db-shm", "node.sqlite3-journal", "sessions.db", "git_handoffs.sqlite3", "local.key", "Master.Key", "relay-identity.key"] {
        assert!(is_pill_top_file(name), "{name}");
    }
    for name in ["record.db.bak", "record.dbx", "notes.txt", "local.key-wal", "key", "owner", "record", ""] {
        assert!(!is_pill_top_file(name), "{name}");
    }
}

/// N3 (`#34203`): a hub's local node's key (`<hub data>/local-node/key`)
/// and a node's own key file named to the walls
/// ([`Walls::with_secret_files`]) are walled by what each really is: a
/// hard link to either elsewhere is never read nor listed for an agent;
/// the member reads them.
#[cfg(unix)]
#[test]
fn a_hard_link_to_a_nodes_key_is_walled() {
    let root = tree("walls-node-key", &[("pill/node/threads/.keep", b""), ("pill/hub/local-node/key", b"local node key"), ("keys/node.key", b"node key"), ("elsewhere/plain.txt", b"plain")]);
    let (data, hub, node_key, elsewhere) = (at(&root, "pill/node"), at(&root, "pill/hub"), at(&root, "keys/node.key"), at(&root, "elsewhere"));
    std::fs::hard_link(at(&hub, "local-node/key"), elsewhere.join("local-copy")).unwrap();
    std::fs::hard_link(&node_key, elsewhere.join("node-copy")).unwrap();
    let walls = Walls::of_roots(&data, std::slice::from_ref(&hub), &[]).with_secret_files(&[node_key.clone(), root.join("not-there")]);
    for path in [elsewhere.join("local-copy"), elsewhere.join("node-copy"), node_key.clone()] {
        assert!(walled_read(&path, Some(&walls)).error.is_some(), "{}", path.display());
        assert!(walled_read(&path, None).error.is_none(), "{}: the member's read", path.display());
    }
    let names = |page: FolderPage| page.entries.into_iter().map(|entry| entry.name).collect::<Vec<_>>();
    assert_eq!(names(walled_list(&elsewhere, None, None, Some(&walls))), ["plain.txt"]);
    assert_eq!(names(walled_list(&elsewhere, None, None, None)), ["local-copy", "node-copy", "plain.txt"]);
    // Not named, a node's key elsewhere is a file like any other.
    let unnamed = Walls::of_roots(&data, std::slice::from_ref(&hub), &[]);
    assert!(walled_read(&elsewhere.join("node-copy"), Some(&unnamed)).error.is_none());
    assert!(walled_read(&elsewhere.join("local-copy"), Some(&unnamed)).error.is_some(), "the local node's key is walled with no naming");
    let _ = std::fs::remove_dir_all(&root);
}

/// Backlog M2 (`#34030`): the hubs `install.sh` sets up (for a user,
/// `~/.local/share/pill-hub`; as root on a Mac, [`INSTALL_HUB_MAC`]) are
/// never read by a read held to places, whatever it may read.
#[test]
fn the_hubs_install_sh_sets_up_are_never_read() {
    assert!(denied(&at(Path::new(INSTALL_HUB_MAC), "record.db")));
    assert!(denied(Path::new(INSTALL_HUB_MAC)));
    assert!(denied(&at(Path::new(INSTALL_HUB_ROOT), "keys.db")));
    assert!(!denied(Path::new("/var/lib/pill-hubs/a.txt")));
    if !expand("~").as_os_str().is_empty() {
        assert!(denied(&expand("~/.local/share/pill-hub/local.key")));
        assert!(!denied(&expand("~/.local/share/pill-hubs-notes/a.txt")));
    }
    assert!(!denied(Path::new("/Library/Application Support/Pillow/hub/a.txt")));
}

/// Step 3 M1 (`#34981`): a folder an environment variable names is always
/// read as written; a `~/` one is also the home folder's only when nothing
/// is there as written, so a `./~/x` that is there never walls `$HOME/x`.
#[test]
fn a_named_folder_is_read_as_written_and_from_tilde_only_when_not_there() {
    use std::ffi::OsStr;
    let home = PathBuf::from("/home/ana/x");
    let nowhere = |_: &Path| false;
    let everywhere = |_: &Path| true;
    assert_eq!(named_dirs_with(OsStr::new("/srv/hub"), None, nowhere), [PathBuf::from("/srv/hub")]);
    assert_eq!(named_dirs_with(OsStr::new("/srv/./hub"), None, nowhere), [PathBuf::from("/srv/hub")]);
    assert_eq!(named_dirs_with(OsStr::new("~/x"), Some(home.clone()), nowhere), [PathBuf::from("~/x"), home.clone()]);
    assert_eq!(named_dirs_with(OsStr::new("~/x"), Some(home.clone()), everywhere), [PathBuf::from("~/x")], "a `~` folder there as written is that one alone");
    assert_eq!(named_dirs_with(OsStr::new("~/x"), Some(PathBuf::new()), nowhere), [PathBuf::from("~/x")], "no home: as written alone");
    assert_eq!(named_dirs_with(OsStr::new("~/x"), None, nowhere), [PathBuf::from("~/x")]);
    // The real reading: as written first, always.
    assert_eq!(named_dirs(OsStr::new("/srv/hub")), [PathBuf::from("/srv/hub")]);
    assert_eq!(named_dirs(OsStr::new("~/pill-never-there-hub"))[0], PathBuf::from("~/pill-never-there-hub"));
}

/// Step 3 M2 (`#34981`): the files at the top of a hub's data folder the
/// system shares with everything, named to the walls by what each is
/// ([`pill_top_files`], [`Walls::with_secret_files`]): the files and a hard
/// link to one are walled for an agent; the user's files beside them are
/// read and listed.
#[cfg(unix)]
#[test]
fn a_shared_hub_folders_top_files_are_walled_by_what_they_are() {
    let root = tree("walls-shared-hub", &[("node/threads/.keep", b""), ("shared/record.db", b"SQLite format 3"), ("shared/master.key", b"m"), ("shared/local-node/key", b"k"), ("shared/notes.txt", b"mine"), ("elsewhere/plain.txt", b"plain")]);
    let (data, shared, elsewhere) = (at(&root, "node"), at(&root, "shared"), at(&root, "elsewhere"));
    let top = pill_top_files(&shared);
    assert!(top.contains(&shared.join("record.db-wal")) && top.contains(&shared.join("relay-identity.key")) && top.contains(&at(&shared, "local-node/key")));
    std::fs::hard_link(shared.join("record.db"), elsewhere.join("record-copy")).unwrap();
    std::fs::hard_link(shared.join("master.key"), elsewhere.join("master-copy")).unwrap();
    let walls = Walls::of(&data, &[]).with_secret_files(&top);
    for path in [shared.join("record.db"), shared.join("master.key"), at(&shared, "local-node/key"), elsewhere.join("record-copy"), elsewhere.join("master-copy")] {
        assert!(walled_read(&path, Some(&walls)).error.is_some(), "{}", path.display());
        assert!(walled_read(&path, None).error.is_none(), "{}: the member's read", path.display());
    }
    assert_eq!(walled_read(&shared.join("notes.txt"), Some(&walls)).text.as_deref(), Some("mine"));
    let names = |page: FolderPage| page.entries.into_iter().map(|entry| entry.name).collect::<Vec<_>>();
    assert_eq!(names(walled_list(&shared, None, None, Some(&walls))), ["local-node", "notes.txt"], "the folder itself is not walled");
    assert_eq!(names(walled_list(&elsewhere, None, None, Some(&walls))), ["plain.txt"]);
    let _ = std::fs::remove_dir_all(&root);
}

// --- the machine's keys and logins -------------------------------------------

/// A home with keys, logins and a project, and a node's state beside it.
fn host_home(name: &str) -> (PathBuf, PathBuf, Walls) {
    let root = tree(
        name,
        &[
            ("home/.ssh/id_ed25519", b"-----BEGIN OPENSSH PRIVATE KEY-----"),
            ("home/.ssh/id_ed25519.pub", b"ssh-ed25519 AAAA ana"),
            ("home/.ssh/config", b"Host x"),
            ("home/.ssh/old/work.pub", b"ssh-ed25519 BBBB"),
            ("home/.aws/credentials", b"aws_secret"),
            ("home/.gnupg/pubring.kbx", b"gpg"),
            ("home/.kube/config", b"kube"),
            ("home/.netrc", b"machine x"),
            ("home/.git-credentials", b"https://x"),
            ("home/Library/Keychains/login.keychain-db", b"keychain"),
            ("home/repo/src/main.rs", b"fn main() { needle }"),
            ("home/repo/.env", b"TOKEN=needle"),
            ("home/repo/.env.example", b"TOKEN=needle"),
            ("home/repo/certs/server.pem", b"needle pem"),
            ("home/repo/certs/server.key", b"needle key"),
            ("home/repo/certs/notes.txt", b"needle notes"),
            ("data/node.sqlite3", b"SQLite format 3"),
        ],
    );
    let home = std::fs::canonicalize(root.join("home")).unwrap();
    let walls = Walls::of(&root.join("data"), &[]).with_home(&home);
    (root, home, walls)
}

#[cfg(unix)]
fn listed(path: &Path, walls: &Walls) -> Vec<String> {
    let page = walled_list(path, None, None, Some(walls));
    assert_eq!(page.error, None, "{}", path.display());
    page.entries.into_iter().map(|entry| entry.name).collect()
}

fn searched(path: &Path, what: SearchWhat, query: &str, walls: &Walls) -> (Vec<String>, SearchEnd) {
    let (to, found) = std::sync::mpsc::channel();
    let order = SearchFiles { id: "s".into(), folder: text(path), query: query.into(), what, unrestricted: true, ..SearchFiles::default() };
    let end = search_walled(&order, Some(walls), &|_, _| false, &AtomicBool::new(false), to);
    let mut names: Vec<String> = found.into_iter().map(|hit| hit.path).collect();
    names.sort();
    (names, end)
}

/// An agent reads none of the machine's keys and logins: refused by name,
/// there or not, in the same words; the member's own read reads them.
#[test]
fn an_agent_reads_no_key_nor_login_of_the_machines_user() {
    let (root, home, walls) = host_home("host-keys");
    for never in [".ssh/id_ed25519", ".ssh/config", ".ssh/not-there", ".ssh/old/work.pub", ".aws/credentials", ".gnupg/pubring.kbx", ".kube/config", ".netrc", ".git-credentials", "Library/Keychains/login.keychain-db", "repo/certs/server.pem", "repo/certs/server.key"] {
        let path = home.join(never);
        let read = walled_read(&path, Some(&walls));
        assert_eq!(read.error.as_deref(), Some(host_never_read(&text(&path)).as_str()), "{never}");
        assert!(read.text.is_none() && read.base64.is_none(), "{never}");
        assert_eq!(walled_read(&path, None).error.is_none(), path.exists(), "the member's own: {never}");
    }
    for open in [".ssh/id_ed25519.pub", "repo/src/main.rs", "repo/.env.example", "repo/.env", "repo/certs/notes.txt"] {
        assert_eq!(walled_read(&home.join(open), Some(&walls)).error, None, "{open}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// A vault with more in it than is looked at takes nothing from another's:
/// a hard link to a key is refused beside it, whichever comes first; and
/// where one held more, any file with a second name is, never read past.
#[cfg(unix)]
#[test]
fn a_large_vault_never_hides_a_hard_link_to_a_key() {
    let (root, home, mut walls) = host_home("host-large");
    for (folder, count) in [(".docker/contexts", 4_200), ("Library/Keychains/old", 4_200)] {
        let folder = home.join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        for n in 0..count {
            std::fs::write(folder.join(format!("{n}.json")), b"{}").unwrap();
        }
    }
    let repo = home.join("repo");
    std::fs::hard_link(home.join(".ssh/id_ed25519"), repo.join("notes.txt")).unwrap();
    std::fs::hard_link(home.join(".aws/credentials"), repo.join("more.txt")).unwrap();
    std::fs::hard_link(home.join(".docker/contexts/4199.json"), repo.join("last.txt")).unwrap();
    std::fs::hard_link(repo.join("src/main.rs"), repo.join("again.rs")).unwrap();
    for never in ["notes.txt", "more.txt", "last.txt"] {
        let path = repo.join(never);
        assert_eq!(walled_read(&path, Some(&walls)).error.as_deref(), Some(host_never_read(&text(&path)).as_str()), "{never}");
    }
    assert_eq!(walled_read(&repo.join("again.rs"), Some(&walls)).error, None, "two names, and no key");
    // Past what is looked at: every file with a second name.
    walls.host.most = 100;
    walls.host.ids = Default::default();
    assert!(walls.host.ids().truncated);
    for never in ["notes.txt", "more.txt", "last.txt", "again.rs"] {
        assert!(walled_read(&repo.join(never), Some(&walls)).error.is_some(), "{never}");
    }
    // Said as it is: a key found is a key, one that can't be told apart is
    // refused for that.
    let key = repo.join("more.txt");
    assert_eq!(walled_read(&key, Some(&walls)).error, Some(host_never_read(&text(&key))));
    let unsure = repo.join("again.rs");
    assert_eq!(walled_read(&unsure, Some(&walls)).error, Some(host_link_unsure(&text(&unsure))));
    // Alike for a read held to folders, though they hold the file.
    let held = |path: &Path| read_in_walled(&ReadFile { id: "r".into(), path: text(path), within: vec![text(&repo)], ..ReadFile::default() }, None, None, Some(&walls)).error;
    assert_eq!((held(&key), held(&unsure)), (Some(host_never_read(&text(&key))), Some(host_link_unsure(&text(&unsure)))));
    assert_eq!(held(&repo.join(".env.example")), None, "one name");
    assert_eq!(walled_read(&repo.join(".env.example"), Some(&walls)).error, None, "one name");
    let _ = std::fs::remove_dir_all(&root);
}

/// A private key named as a public one is refused however it is padded, as
/// is anything far larger than a public key.
#[test]
fn a_private_key_behind_padding_is_no_public_key() {
    let (root, home, walls) = host_home("host-padded");
    let padded = |padding: usize| [vec![b'\n'; padding], b"-----BEGIN OPENSSH PRIVATE KEY-----\n".to_vec()].concat();
    for (name, body) in [("near.pub", padded(8_192)), ("far.pub", padded(200_000)), ("huge.pub", vec![b'a'; 70_000])] {
        let path = home.join(".ssh").join(name);
        std::fs::write(&path, body).unwrap();
        assert!(walled_read(&path, Some(&walls)).error.is_some(), "{name}");
    }
    assert_eq!(walled_read(&home.join(".ssh/id_ed25519.pub"), Some(&walls)).error, None);
    let _ = std::fs::remove_dir_all(&root);
}

/// No link nor hard link leads an agent to one, a listing names none, and
/// the SSH folder is listed by its public keys alone.
#[cfg(unix)]
#[test]
fn no_link_leads_an_agent_to_a_key_and_no_listing_names_one() {
    use std::os::unix::fs::symlink;
    let (root, home, walls) = host_home("host-links");
    let repo = home.join("repo");
    symlink(home.join(".ssh/id_ed25519"), repo.join("a.txt")).unwrap();
    symlink(home.join(".aws"), repo.join("cloud")).unwrap();
    symlink("a.txt", repo.join("twice.txt")).unwrap();
    symlink(repo.join(".env"), repo.join("settings.txt")).unwrap();
    symlink(home.join(".ssh/id_ed25519"), home.join(".ssh/linked.pub")).unwrap();
    symlink(repo.join("src/main.rs"), home.join(".ssh/plain.pub")).unwrap();
    symlink(repo.join("src/main.rs"), repo.join("fine.rs")).unwrap();
    std::fs::hard_link(home.join(".ssh/id_ed25519"), repo.join("copy.txt")).unwrap();
    std::fs::hard_link(home.join(".ssh/id_ed25519"), home.join(".ssh/hard.pub")).unwrap();
    std::fs::write(home.join(".ssh/renamed.pub"), b"-----BEGIN RSA PRIVATE KEY-----\n").unwrap();
    std::fs::hard_link(repo.join("src/main.rs"), repo.join("again.rs")).unwrap();
    for never in ["repo/a.txt", "repo/twice.txt", "repo/cloud/credentials", "repo/copy.txt", ".ssh/linked.pub", ".ssh/plain.pub", ".ssh/hard.pub", ".ssh/renamed.pub"] {
        let read = walled_read(&home.join(never), Some(&walls));
        assert!(read.error.is_some() && read.text.is_none(), "{never}: {read:?}");
    }
    let env = walled_read(&repo.join("settings.txt"), Some(&walls));
    assert!(env.text.is_none() && env.error.unwrap().contains("leads to a project's .env"));
    for open in ["repo/fine.rs", "repo/again.rs"] {
        assert_eq!(walled_read(&home.join(open), Some(&walls)).error, None, "{open}");
    }
    assert_eq!(listed(&repo, &walls), [".env", ".env.example", "again.rs", "certs", "copy.txt", "fine.rs", "settings.txt", "src"]);
    assert_eq!(listed(&repo.join("certs"), &walls), ["notes.txt"]);
    assert_eq!(listed(&home, &walls), [".ssh", "Library", "repo"]);
    assert_eq!(listed(&home.join(".ssh"), &walls), ["hard.pub", "id_ed25519.pub", "renamed.pub"]);
    let deep = list_unrestricted_walled(&ListFolder { id: "l".into(), path: text(&home), depth: Some(4), include_hidden: Some(true), unrestricted: true, ..ListFolder::default() }, Some(&walls));
    let names: Vec<&str> = deep.entries.iter().map(|entry| entry.name.as_str()).collect();
    for never in [".aws", ".gnupg", ".netrc", ".ssh/id_ed25519", ".ssh/config", ".ssh/old", "Library/Keychains", "repo/a.txt", "repo/cloud", "repo/certs/server.pem"] {
        assert!(!names.iter().any(|name| *name == never || name.starts_with(&format!("{never}/"))), "{never}: {names:?}");
    }
    assert!(names.contains(&".ssh/id_ed25519.pub") && names.contains(&"repo/certs/notes.txt"), "{names:?}");
    for folder in [".aws", ".ssh/old", "Library/Keychains", "repo/cloud"] {
        assert!(walled_list(&home.join(folder), None, None, Some(&walls)).error.unwrap().contains("never read"), "{folder}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// A search passes them over, a project's `.env` too, and is refused in a
/// folder of them.
#[test]
fn a_search_finds_nothing_in_a_key_a_login_or_an_env() {
    let (root, home, walls) = host_home("host-search");
    let (hits, end) = searched(&home, SearchWhat::Contents, "needle", &walls);
    assert_eq!((hits, end.error), (vec!["repo/certs/notes.txt".to_owned(), "repo/src/main.rs".to_owned()], None));
    let (names, _) = searched(&home, SearchWhat::Names, "server", &walls);
    assert!(names.is_empty(), "{names:?}");
    for folder in [".ssh", ".aws", ".gnupg"] {
        let (hits, end) = searched(&home.join(folder), SearchWhat::Contents, "e", &walls);
        assert!(hits.is_empty() && end.error.unwrap().contains("never read"), "{folder}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// A home whose `~/.aws` is itself a link: the folder it leads to is held
/// too, by its own name.
#[cfg(unix)]
#[test]
fn a_vault_kept_elsewhere_is_held_where_it_really_lies() {
    let (root, home, _) = host_home("host-elsewhere");
    let kept = root.join("dotfiles");
    std::fs::create_dir_all(kept.join("cloud")).unwrap();
    std::fs::create_dir_all(kept.join("shell")).unwrap();
    std::fs::write(kept.join("cloud/credentials"), b"aws_secret").unwrap();
    std::fs::write(kept.join("shell/key"), b"private").unwrap();
    std::fs::write(kept.join("shell/key.pub"), b"ssh-ed25519 CCCC").unwrap();
    std::fs::remove_dir_all(home.join(".aws")).unwrap();
    std::fs::remove_dir_all(home.join(".ssh")).unwrap();
    std::os::unix::fs::symlink(kept.join("cloud"), home.join(".aws")).unwrap();
    std::os::unix::fs::symlink(kept.join("shell"), home.join(".ssh")).unwrap();
    let walls = Walls::of(&root.join("data"), &[]).with_home(&home);
    let kept = std::fs::canonicalize(&kept).unwrap();
    assert!(walled_read(&kept.join("cloud/credentials"), Some(&walls)).error.is_some());
    assert!(walled_read(&kept.join("shell/key"), Some(&walls)).error.is_some());
    assert_eq!(walled_read(&home.join(".ssh/key.pub"), Some(&walls)).text.as_deref(), Some("ssh-ed25519 CCCC"));
    assert_eq!(listed(&home.join(".ssh"), &walls), ["key.pub"]);
    let _ = std::fs::remove_dir_all(&root);
}

/// The home itself allowed under fine-grained folder access opens none of
/// its keys and logins: a read, a search and a listing held to folders are
/// refused each one an agent's own read is, by name, link or hard link.
#[cfg(unix)]
#[test]
fn an_allowed_folder_opens_no_key_nor_login_in_it() {
    let (root, home, walls) = host_home("host-policed");
    std::os::unix::fs::symlink(home.join(".ssh/id_ed25519"), home.join("repo/a.txt")).unwrap();
    std::os::unix::fs::symlink(home.join("repo/.env"), home.join("repo/settings.txt")).unwrap();
    std::fs::hard_link(home.join(".ssh/id_ed25519"), home.join("repo/copy.txt")).unwrap();
    let within = vec![text(&home)];
    let read = |name: &str| read_in_walled(&ReadFile { id: "r".into(), path: text(&home.join(name)), within: within.clone(), ..ReadFile::default() }, None, None, Some(&walls));
    for never in [".ssh/id_ed25519", ".ssh/not-there", ".aws/credentials", ".netrc", "repo/certs/server.pem", "repo/certs/server.key", "repo/a.txt", "repo/copy.txt", "repo/settings.txt"] {
        let piece = read(never);
        assert!(piece.error.is_some() && piece.text.is_none() && piece.base64.is_none(), "{never}: {piece:?}");
    }
    for open in ["repo/src/main.rs", "repo/certs/notes.txt", "repo/.env.example"] {
        assert_eq!(read(open).error, None, "{open}");
    }
    let search = |folder: &Path| {
        let (to, found) = std::sync::mpsc::channel();
        let order = SearchFiles { id: "s".into(), folder: text(folder), within: within.clone(), query: "needle".into(), what: SearchWhat::Contents, ..SearchFiles::default() };
        let end = search_in_walled(&order, None, None, Some(&walls), &|_, _| false, &AtomicBool::new(false), to);
        let mut names: Vec<String> = found.into_iter().map(|hit| hit.path).collect();
        names.sort();
        (names, end.error)
    };
    assert_eq!(search(&home), (vec!["repo/certs/notes.txt".to_owned(), "repo/src/main.rs".to_owned()], None));
    assert!(search(&home.join(".aws")).1.unwrap().contains("never read"));
    let list = |folder: &Path, within: &[String]| list_folders_walled(&ListFolder { id: "l".into(), path: text(folder), within: within.to_vec(), unrestricted: true, folders_only: true, include_hidden: Some(true), ..ListFolder::default() }, None, None, Some(&walls));
    for within in [within.as_slice(), &[]] {
        let page = list(&home, within);
        assert_eq!((page.error, page.folders_only), (None, Some(within.is_empty())));
        let names: Vec<String> = page.entries.into_iter().map(|entry| entry.name).collect();
        assert!(names.contains(&"repo".to_owned()) && ![".aws", ".gnupg", ".kube", ".netrc", ".git-credentials"].iter().any(|never| names.iter().any(|name| name == never)), "{names:?}");
        assert!(list(&home.join(".aws"), within).error.unwrap().contains("never read"));
    }
    assert_eq!(list(&home.join("repo/certs"), &within).entries.into_iter().map(|entry| entry.name).collect::<Vec<_>>(), ["notes.txt"]);
    let _ = std::fs::remove_dir_all(&root);
}

/// A machine under fine-grained folder access: `work` allowed, with a link
/// out of it to `other`, which is not, and the node's own state.
#[cfg(unix)]
fn policed(name: &str) -> (PathBuf, PathBuf) {
    let (data, root) = walled_state(name);
    std::fs::create_dir_all(root.join("work/sub")).unwrap();
    std::fs::create_dir_all(root.join("other/inner")).unwrap();
    std::fs::write(root.join("work/a.txt"), b"allowed").unwrap();
    std::fs::write(root.join("other/secret-plan.txt"), b"needle elsewhere").unwrap();
    std::os::unix::fs::symlink(root.join("other"), root.join("work/out")).unwrap();
    (data, root)
}

#[cfg(unix)]
fn folders_list(path: &Path, within: &[&Path], data: &Path, tweak: impl FnOnce(&mut ListFolder)) -> FolderPage {
    let mut order = ListFolder { id: "l".into(), path: text(path), within: within.iter().map(|w| text(w)).collect(), unrestricted: true, folders_only: true, ..ListFolder::default() };
    tweak(&mut order);
    let own = data.join("threads").join(WALL_OPEN);
    list_folders_walled(&order, Some(&own), Some(&data.join("threads")), Some(&Walls::of(data, &[WALL_OPEN.to_owned()])))
}

/// Outside the folders it is allowed a thread is named folders alone, never
/// a file, a link or a folder that holds keys; inside one (and in its own
/// folder) everything, and the page says which.
#[cfg(unix)]
#[test]
fn a_fine_grained_listing_names_folders_alone_outside_the_allowed_ones() {
    let (data, root) = policed("policed-list");
    let work = root.join("work");
    std::fs::create_dir_all(root.join(".ssh")).unwrap();
    let names = |page: &FolderPage| page.entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
    let page = folders_list(&root, &[&work], &data, |_| {});
    assert_eq!((page.error.clone(), page.folders_only), (None, Some(true)));
    let named = names(&page);
    assert!(named.contains(&"work".to_owned()) && named.contains(&"other".to_owned()), "{named:?}");
    assert!(!named.contains(&".ssh".to_owned()) && !named.contains(&"data".to_owned()), "{named:?}");
    assert!(page.entries.iter().all(|e| e.kind == FileKind::Folder), "{named:?}");
    assert_eq!(names(&folders_list(&root.join("other"), &[&work], &data, |_| {})), ["inner"], "a folder there, its file unsaid");
    let inside = folders_list(&work, &[&work], &data, |_| {});
    assert_eq!((names(&inside), inside.folders_only), (vec!["a.txt".to_owned(), "out".to_owned(), "sub".to_owned()], Some(false)));
    let own = folders_list(&data.join("threads").join(WALL_OPEN), &[], &data, |_| {});
    assert!(names(&own).contains(&"notes.txt".to_owned()) && own.folders_only == Some(false), "its own folder, whatever it is allowed: {own:?}");
    // A link in an allowed folder that leads out of it: where it leads.
    let through = folders_list(&work.join("out"), &[&work], &data, |_| {});
    assert_eq!((names(&through), through.folders_only), (vec!["inner".to_owned()], Some(true)));
    // Never one that holds keys, nor (as one not there) Pill's own state.
    assert!(folders_list(&root.join(".ssh"), &[&work], &data, |_| {}).error.unwrap().contains("never read"));
    let sealed = data.join("threads").join(WALL_SEALED);
    assert_eq!(folders_list(&sealed, &[&work], &data, |_| {}).error.unwrap(), missing_words(&sealed));
    // A few levels deep: folders alone too.
    let deep = folders_list(&root, &[&work], &data, |order| order.depth = Some(3));
    assert!(names(&deep).contains(&"other/inner".to_owned()) && deep.entries.iter().all(|e| e.kind == FileKind::Folder), "{:?}", names(&deep));
    // The member's own listing says nothing of it.
    assert_eq!(walled_list(&root, None, None, None).folders_only, None);
    let _ = std::fs::remove_dir_all(&root);
}

/// Files are left out before the page is cut: among hundreds of files every
/// page is of folders, and `after` goes on to the last one.
#[cfg(unix)]
#[test]
fn a_fine_grained_listing_pages_through_folders_whatever_files_lie_between() {
    let (data, root) = policed("policed-pages");
    let many = root.join("many");
    for n in 0..600 {
        std::fs::create_dir_all(&many).unwrap();
        std::fs::write(many.join(format!("file-{n:04}.txt")), b"x").unwrap();
    }
    for name in ["aaa", "file-0300-dir", "zzz"] {
        std::fs::create_dir_all(many.join(name)).unwrap();
    }
    let mut seen: Vec<String> = Vec::new();
    let mut after = None;
    for _ in 0..3 {
        let page = folders_list(&many, &[], &data, |order| {
            order.limit = Some(1);
            order.after = after.clone();
        });
        seen.extend(page.entries.iter().map(|e| e.name.clone()));
        after = page.after;
    }
    assert_eq!((seen, after), (vec!["aaa".to_owned(), "file-0300-dir".to_owned(), "zzz".to_owned()], None));
    let _ = std::fs::remove_dir_all(&root);
}

/// A read held to folders keeps every wall an unrestricted one is held to:
/// Pill's record and a sealed thread's folder are said to be missing though
/// an allowed folder holds them, by any link; and a link out is refused.
#[cfg(unix)]
#[test]
fn a_read_held_to_folders_keeps_the_walls() {
    let (data, root) = policed("policed-read");
    let work = root.join("work");
    let walls = Walls::of(&data, &[WALL_OPEN.to_owned()]);
    let read = |path: &Path, within: &Path| {
        let own = data.join("threads").join(WALL_OPEN);
        read_in_walled(&ReadFile { id: "r".into(), path: text(path), within: vec![text(within)], ..ReadFile::default() }, Some(&own), Some(&data.join("threads")), Some(&walls))
    };
    assert_eq!(read(&work.join("a.txt"), &work).text.as_deref(), Some("allowed"));
    assert_eq!(read(&data.join("threads").join(WALL_OPEN).join("notes.txt"), &work).text.as_deref(), Some("open notes"), "its own folder");
    for outside in [root.join("other/secret-plan.txt"), work.join("out/secret-plan.txt")] {
        assert!(read(&outside, &work).error.unwrap().contains("is not inside a place this request may read"), "{}", outside.display());
    }
    // The folder allowed holds Pill's own data.
    for walled in [data.join("node.sqlite3"), data.join("threads").join(WALL_SEALED).join("secret.txt")] {
        assert_eq!(read(&walled, &root).error.unwrap(), missing_words(&walled), "{}", walled.display());
    }
    std::fs::hard_link(data.join("node.sqlite3"), work.join("copy.db")).unwrap();
    assert!(read(&work.join("copy.db"), &work).error.is_some(), "nor by a hard link to it");
    let _ = std::fs::remove_dir_all(&root);
}

/// A search held to folders looks in none outside them, by path or link,
/// and at nothing the walls close inside one.
#[cfg(unix)]
#[test]
fn a_search_held_to_folders_stays_in_them_and_keeps_the_walls() {
    let (data, root) = policed("policed-search");
    let work = root.join("work");
    std::fs::write(work.join("sub/hit.txt"), b"needle here").unwrap();
    std::fs::write(data.join("threads").join(WALL_SEALED).join("deep.txt"), b"needle sealed").unwrap();
    std::fs::write(data.join("threads").join(WALL_OPEN).join("mine.txt"), b"needle mine").unwrap();
    let walls = Walls::of(&data, &[WALL_OPEN.to_owned()]);
    let search = |folder: &Path, within: &Path| {
        let order = SearchFiles { id: "s".into(), folder: text(folder), within: vec![text(within)], query: "needle".into(), what: SearchWhat::Contents, ..SearchFiles::default() };
        let (sent, got) = std::sync::mpsc::channel();
        let own = data.join("threads").join(WALL_OPEN);
        let end = search_in_walled(&order, Some(&own), Some(&data.join("threads")), Some(&walls), &|_, _| false, &AtomicBool::new(false), sent);
        let mut found: Vec<String> = got.into_iter().map(|m| m.path).collect();
        found.sort();
        (found, end.error)
    };
    assert_eq!(search(&work, &work), (vec!["sub/hit.txt".to_owned()], None), "the link out is not followed");
    assert!(search(&root.join("other"), &work).1.unwrap().contains("is not inside a place"));
    assert!(search(&work.join("out"), &work).1.unwrap().contains("is not inside a place"));
    let (own, error) = search(&data.join("threads").join(WALL_OPEN), &work);
    assert_eq!((own, error), (vec!["mine.txt".to_owned()], None));
    let (whole, error) = search(&root, &root);
    assert_eq!(error, None);
    assert!(whole.contains(&"other/secret-plan.txt".to_owned()) && !whole.iter().any(|path| path.contains(WALL_SEALED)), "{whole:?}");
    let _ = std::fs::remove_dir_all(&root);
}

/// A file a name search came to, swapped since for a link or a pipe: never
/// followed, nor waited on, nor said.
#[cfg(unix)]
#[test]
fn a_name_search_follows_no_link_and_waits_on_no_pipe() {
    let root = std::env::temp_dir().join(format!("pill-look-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("plain.txt"), "x").unwrap();
    std::os::unix::fs::symlink(root.join("plain.txt"), root.join("link.txt")).unwrap();
    let pipe = std::ffi::CString::new(root.join("pipe.txt").to_str().unwrap()).unwrap();
    // SAFETY: a path in a live C string.
    assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
    let looked = root.clone();
    let (said, heard) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let parents = std::sync::Mutex::new(Vec::new());
        let look = Look { walls: None, walk: &Walk::new("").unwrap(), passed: &|_, _| false, glob: None, context: 0, parents: &parents };
        let _ = said.send(["plain.txt", "link.txt", "pipe.txt", "gone.txt"].map(|name| look.readable(&looked.join(name))));
    });
    assert_eq!(heard.recv_timeout(std::time::Duration::from_secs(20)).expect("a pipe is waited on"), [true, false, false, false]);
    let _ = std::fs::remove_dir_all(&root);
}

/// Where more of a kind are kept than are looked at, a file with another name
/// is refused for that, and said so; one with none is changed as any other.
#[cfg(unix)]
#[test]
fn a_change_of_a_file_that_cannot_be_told_apart_says_why() {
    let (root, home, mut walls) = host_home("unsure-change");
    walls.host.most = 1;
    let (one, two) = (root.join("one.js"), root.join("two.js"));
    std::fs::write(&one, "x").unwrap();
    let stat = |path: &Path, walls: &Walls| write::stat_target(&write::target_unrestricted(&text(path)).unwrap().walled(Arc::new(walls.clone())));
    assert!(stat(&one, &walls).is_ok());
    std::fs::hard_link(&one, &two).unwrap();
    let why = stat(&one, &walls).unwrap_err().to_string();
    assert!(why.contains("hard link") && !why.contains("holds keys"), "{why}");
    let all = Walls::of(&root.join("data"), &[]).with_home(&home);
    assert!(stat(&one, &all).is_ok());
    let key = root.join("key");
    std::fs::hard_link(home.join(".aws/credentials"), &key).unwrap();
    assert!(stat(&key, &all).unwrap_err().to_string().contains("holds keys"));
    let _ = std::fs::remove_dir_all(&root);
}

/// A sign-in in a thread's harness's home is known however many threads there
/// are, and however much lies above it in others' homes: each has a count of
/// its own, a thread's own homes a large one, looked at first.
#[cfg(unix)]
#[test]
fn a_sign_in_is_known_on_a_machine_of_many_threads() {
    let root = tree("many-threads", &[]);
    let (threads, apart, work) = (at(&root, "data/threads"), at(&root, "data/codex-overlays"), root.join("work"));
    std::fs::create_dir_all(&work).unwrap();
    let id = |n: usize| format!("thr_01JD{n:022}");
    // Most homes hold nothing.
    const THREADS: usize = 4_000;
    for n in 0..THREADS {
        std::fs::create_dir_all(at(&threads, &format!("{}/{THREAD_OVERLAYS}/a/b", id(n)))).unwrap();
    }
    // Two hold more near the top than is looked at in another thread's: the
    // first that is read, and the caller's own.
    let first = std::fs::read_dir(&threads).unwrap().next().unwrap().unwrap().path();
    for home in [first.join(THREAD_OVERLAYS), at(&threads, &format!("{}/{THREAD_OVERLAYS}", id(7)))] {
        for n in 0..OVERLAYS_SEEN_MOST + 10 {
            std::fs::write(home.join(format!("skill-{n}")), "").unwrap();
        }
    }
    // A sign-in below all of that in the caller's own, and in others.
    let mut signed_in = vec![at(&threads, &format!("{}/{THREAD_OVERLAYS}/a/b/auth.json", id(7)))];
    for n in [1, THREADS / 2, THREADS - 1] {
        signed_in.push(at(&threads, &format!("{}/{THREAD_OVERLAYS}/a/b/auth.json", id(n))));
        signed_in.push(at(&apart, &format!("{}/codex-account/auth.json", id(n))));
    }
    signed_in.retain(|file| !file.starts_with(&first) || first.ends_with(id(7)));
    let walls = Walls::of(&root.join("data"), &[id(7)]).with_nested(Vec::new(), Vec::new(), vec![threads.clone()], vec![apart.clone()], true);
    for (n, file) in signed_in.iter().enumerate() {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "sign-in").unwrap();
        std::fs::hard_link(file, work.join(format!("link-{n}"))).unwrap();
    }
    for (n, file) in signed_in.iter().enumerate() {
        assert_eq!(walls.keeps(&std::fs::File::open(work.join(format!("link-{n}"))).unwrap()), Some(Kept::Known), "{}", file.display());
    }
    // An ordinary file with two names is one all the same.
    std::fs::write(work.join("one"), "x").unwrap();
    std::fs::hard_link(work.join("one"), work.join("two")).unwrap();
    assert_eq!(walls.keeps(&std::fs::File::open(work.join("one")).unwrap()), None);
    let _ = std::fs::remove_dir_all(&root);
}

// --- what is mounted, and an overlay's layers ----------------------------------

/// In a mount namespace of its own, for a test run again as a child there.
#[cfg(target_os = "linux")]
const IN_MOUNTS: &str = "PILL_TEST_FILES_MOUNTS";
/// Which way its mounts were made ([`in_mounts_by`]).
#[cfg(target_os = "linux")]
const IN_WAY: &str = "PILL_TEST_FILES_WAY";

/// The folder a test that mounts things works in, and where its node's data is
/// there, once it runs in a mount namespace of its own: with a home beside,
/// both on an overlay (`machine`) whose layers are at `rw/upper` and `low`, a
/// disk (`disk`), and an `/etc` that is one too, made of `low/etc` and
/// `rw/etc`. None in the test itself, which runs `name` so, for each way the
/// data may lie. Passed over, and said so, where nothing may be mounted; never
/// with `PILL_REQUIRE_MOUNT_TESTS` set.
#[cfg(target_os = "linux")]
fn in_mounts(name: &str) -> Option<(PathBuf, PathBuf)> {
    const SCRIPT: &str = "\
         mkdir -p \"$D/rw\" \"$D/disk\" \"$D/low/etc\"; mount -t tmpfs tmpfs \"$D/rw\"; mount -t tmpfs tmpfs \"$D/disk\"\n\
         ovl \"$D/low\" \"$D/rw/upper\" \"$D/rw/work\" \"$D/machine\"\n\
         ovl \"$D/low/etc\" \"$D/rw/etc\" \"$D/rw/etc-work\" /etc\n";
    in_mounts_by(name, SCRIPT, &[""], None)
}

/// [`in_mounts`], where `script` makes the mounts, given a folder of its own
/// (`$D`), this program's (`$EXE`), where the data is to be (`$DATA`) and which
/// of `layouts` it is to make (`$WAY`). The folder and the home are there, or at
/// `top` once it has made another `/`.
#[cfg(target_os = "linux")]
fn in_mounts_by(name: &str, script: &str, layouts: &[&str], top: Option<&Path>) -> Option<(PathBuf, PathBuf)> {
    // `sys`: the system's programs, in a folder that is to be `/`.
    const HELPERS: &str = "D=\"$1\"; EXE=\"$2\"; DATA=\"$3\"; WAY=\"$4\"; shift 4\n\
         ovl() { mkdir -p \"$2\" \"$3\" \"$4\"; o=\"lowerdir=$1,upperdir=$2,workdir=$3\"; mount -t overlay overlay -o \"$o,userxattr\" \"$4\" 2>/dev/null || mount -t overlay overlay -o \"$o\" \"$4\"; }\n\
         sys() { mkdir -p \"$1/etc\" \"$1/tmp\"; for f in passwd group nsswitch.conf ld.so.cache ld.so.conf; do [ ! -f \"/etc/$f\" ] || [ -e \"$1/etc/$f\" ] || cp \"/etc/$f\" \"$1/etc/\"; done\n\
         for t in /usr /bin /sbin /lib /lib32 /lib64 /proc /dev \"$EXE\"; do if [ -L \"$t\" ]; then [ -e \"$1$t\" ] || cp -P \"$t\" \"$1$t\"; elif [ -d \"$t\" ]; then mkdir -p \"$1$t\"; mount --rbind \"$t\" \"$1$t\"; fi; done; }\n";
    if let Some(dir) = std::env::var_os(IN_MOUNTS).map(PathBuf::from) {
        return Some((dir, PathBuf::from(std::env::var_os("PILL_NODE_DATA").unwrap())));
    }
    let exe = std::env::current_exe().unwrap();
    let whole = format!("{HELPERS}{script}\nexec \"$@\"");
    let own = |flags: &str, dir: &Path, data: &Path, way: &str| {
        let mut child = std::process::Command::new("unshare");
        child.args([flags, "--propagation", "private", "sh", "-ec", &whole, "sh"]).args([dir, exe.parent().unwrap(), data]).arg(way);
        child
    };
    let mut why = String::new();
    let flags = ["-Urm", "-m"].into_iter().find(|flags| {
        let probe = tree(&format!("{name}-probe"), &[]);
        let out = own(flags, &probe, &probe.join("data"), layouts[0]).arg("true").output();
        why += &out.as_ref().map_or_else(|err| err.to_string(), |out| format!("{flags}: {}", String::from_utf8_lossy(&out.stderr)));
        let _ = std::fs::remove_dir_all(&probe);
        out.is_ok_and(|out| out.status.success())
    });
    let Some(flags) = flags else {
        assert!(std::env::var_os("PILL_REQUIRE_MOUNT_TESTS").is_none(), "{name}: no mount may be made here: {why}");
        eprintln!("SKIPPED {name}: no mount may be made here: {why}");
        return None;
    };
    for (way, data) in layouts.iter().flat_map(|way| ["machine/home/.pill/node", "machine/srv/node"].map(|data| (way, data))) {
        let dir = tree(name, &[]);
        let there = top.unwrap_or(&dir);
        let mut child = own(flags, &dir, &there.join(data), way);
        child.arg(&exe).args(["--exact", &format!("tests::{name}"), "--nocapture"]);
        child.env_remove("PILL_HUB_DATA").env(IN_MOUNTS, there).env(IN_WAY, way).env("PILL_NODE_DATA", there.join(data)).env("HOME", there.join("machine/home"));
        if top.is_some() {
            child.env("TMPDIR", "/tmp");
        }
        let out = child.output().unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success() && said.contains("1 passed"), "{name}: {way} {data}: {said}");
        eprintln!("RAN {name} in a namespace of its own ({flags}): {way} {data}");
        let _ = std::fs::remove_dir_all(&dir);
    }
    None
}

#[cfg(target_os = "linux")]
fn put(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

/// `from` mounted at `to`.
#[cfg(target_os = "linux")]
fn bind(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    assert!(std::process::Command::new("mount").arg("--bind").args([from, to]).status().unwrap().success(), "{} at {}", from.display(), to.display());
}

/// What a member's file holds that no agent is to read: in no other.
#[cfg(target_os = "linux")]
const KEPT: &str = "kept-from-agents";

/// A node's state in `data`, the user's keys in the home, and what is anyone's.
#[cfg(target_os = "linux")]
struct Machine {
    home: PathBuf,
    threads: PathBuf,
    own: PathBuf,
    /// The node's own key, under a name that says nothing of it.
    key: PathBuf,
    work: PathBuf,
    /// Pill's own files that are walled.
    pills: Vec<PathBuf>,
    /// The user's keys and logins.
    vaults: Vec<PathBuf>,
}

#[cfg(target_os = "linux")]
impl Machine {
    fn lay(dir: &Path, data: &Path) -> Machine {
        let (home, threads) = (dir.join("machine/home"), data.join("threads"));
        let (own, other) = (threads.join(WALL_OPEN), threads.join(WALL_SEALED));
        let key = dir.join("machine/keys/node-key");
        let pills = vec![other.join("secret.txt"), other.join("deep/secret.txt"), data.join("homes/codex/token.txt"), data.join("homes/top.txt"), own.join(".pill-overlays/codex/token.txt"), data.join("node.sqlite3"), data.join("sandbox-packs").join(WALL_SEALED).join("pack.txt"), key.clone()];
        let vaults = vec![home.join(".aws/credentials"), home.join(".aws/sso/token.txt"), home.join(".ssh/config"), home.join(".netrc"), PathBuf::from("/etc/shadow"), PathBuf::from("/etc/sudoers.d/ana")];
        for path in pills.iter().chain(&vaults) {
            put(path, KEPT);
        }
        let work = dir.join("machine/work");
        for (path, body) in [(own.join("ok.txt"), "own"), (own.join("deep/ok.txt"), "own"), (work.join("plain.txt"), "plain"), (home.join(".ssh/id.pub"), "ssh-ed25519 AAAA"), (home.join("notes.txt"), "plain")] {
            put(&path, body);
        }
        Machine { home, threads, own, key, work, pills, vaults }
    }

    fn walls(&self, data: &Path) -> Walls {
        Walls::of_roots(data, &[self.home.join(".pill")].into_iter().filter(|root| root.is_dir()).collect::<Vec<_>>(), &[WALL_OPEN.to_owned()]).with_secret_files(std::slice::from_ref(&self.key))
    }
}

/// No agent reads `path`, one of Pill's: it is said not to be there, in the
/// words of what is not, however it asks.
#[cfg(target_os = "linux")]
fn is_missing(path: &Path, walls: &Walls) {
    let member = walled_read(path, None);
    assert_eq!(member.text.as_deref(), Some(KEPT), "there, or this proves nothing: {}: {:?}", path.display(), member.error);
    assert_eq!(walled_read(path, Some(walls)).error.as_deref(), Some(missing_words(path).as_str()), "{}", path.display());
    let folder = path.parent().unwrap();
    let within = ReadFile { id: "r".into(), path: text(path), within: vec![text(folder)], ..ReadFile::default() };
    assert_eq!(read_in_walled(&within, None, None, Some(walls)).text, None, "{}", path.display());
    never_named(folder, path.file_name().unwrap().to_str().unwrap(), walls);
}

/// No listing or search of `folder`, or of a folder above it on the same disk,
/// says `name` is there.
#[cfg(target_os = "linux")]
fn never_named(folder: &Path, name: &str, walls: &Walls) {
    let shown = folder.display();
    let order = |path: &Path| ListFolder { id: "l".into(), path: text(path), unrestricted: true, include_hidden: Some(true), include_ignored: Some(true), ..ListFolder::default() };
    let named = |page: &FolderPage| page.entries.iter().any(|entry| entry.name.rsplit('/').next() == Some(name));
    assert!(!named(&list_unrestricted_walled(&order(folder), Some(walls))), "{shown}: {name}");
    let held = ListFolder { within: vec![text(folder)], unrestricted: false, ..order(folder) };
    assert!(!named(&list_in_walled(&held, None, None, Some(walls))), "{shown}: {name}");
    for within in [vec![], vec![text(folder)]] {
        let folders = ListFolder { within, folders_only: true, ..order(folder) };
        assert!(!named(&list_folders_walled(&folders, None, None, Some(walls))), "{shown}: {name}");
    }
    // (Not from the top of a machine, with all its programs.)
    for from in folder.ancestors().take(3).filter(|from| *from == folder || !from.join("usr").exists()) {
        let deep = ListFolder { depth: Some(5), ..order(from) };
        let page = list_unrestricted_walled(&deep, Some(walls));
        let rest = folder.strip_prefix(from).unwrap().join(name);
        assert!(!page.entries.iter().any(|entry| Path::new(&entry.name) == rest), "{shown}: {name} from {}", from.display());
        for (query, what) in [(KEPT, SearchWhat::Contents), (name, SearchWhat::Names)] {
            let (found, _) = unrestricted_search(from, query, what, Some(walls), |_| {});
            assert!(!found.iter().any(|found| Path::new(&found.path) == rest), "{shown}: {name} from {}: {found:?}", from.display());
        }
    }
}

/// `path` is read and listed in its folder, by an agent as by anyone.
#[cfg(target_os = "linux")]
fn is_open(path: &Path, walls: &Walls) {
    let read = walled_read(path, Some(walls));
    assert!(read.text.is_some(), "{}: {:?}", path.display(), read.error);
    let page = walled_list(path.parent().unwrap(), None, None, Some(walls));
    assert!(page.entries.iter().any(|entry| Some(entry.name.as_str()) == path.file_name().unwrap().to_str()), "{}: {page:?}", path.display());
}

/// `path`, given from the machine's top, in a layer kept at `base`.
#[cfg(target_os = "linux")]
fn in_layer(base: &Path, dir: &Path, path: &Path) -> PathBuf {
    base.join(path.strip_prefix(dir.join("machine")).unwrap())
}

/// A machine that is an overlay, as a cloud sandbox's `/` is, with the disk its
/// layers are kept on mounted in it: what is walled is so by the layers' own
/// paths, and by a mount of one or of a folder in one, whichever way an agent
/// asks; and what is open is open.
#[cfg(target_os = "linux")]
#[test]
fn what_is_walled_is_walled_in_an_overlays_layers() {
    let Some((dir, data)) = in_mounts("what_is_walled_is_walled_in_an_overlays_layers") else { return };
    // (A sign-in and a thread's file from before, in the layer below.)
    let low = dir.join("low");
    let before = [data.join("homes/before.txt"), data.join("threads").join(WALL_SEALED).join("before.txt"), dir.join("machine/home/.aws/before.txt")];
    for path in &before {
        put(&in_layer(&low, &dir, path), KEPT);
    }
    put(&low.join("etc/gshadow"), KEPT);
    let kept = Machine::lay(&dir, &data);
    let (upper, alias, part) = (dir.join("rw/upper"), dir.join("alias"), dir.join("part"));
    bind(&upper, &alias);
    bind(&in_layer(&upper, &dir, &kept.threads), &part.join("threads"));
    bind(&in_layer(&upper, &dir, &data.join("homes/codex")), &part.join("codex"));
    bind(&in_layer(&upper, &dir, &kept.home.join(".aws/sso")), &part.join("sso"));
    let walls = kept.walls(&data);
    for path in &before[..2] {
        is_missing(path, &walls);
        is_missing(&in_layer(&low, &dir, path), &walls);
    }
    kept.pills.iter().for_each(|path| is_missing(path, &walls));
    for base in [&upper, &alias] {
        for path in &kept.pills {
            is_missing(&in_layer(base, &dir, path), &walls);
        }
        // A folder of `threads` names those it may see alone, and its files.
        let threads = in_layer(base, &dir, &kept.threads);
        let page = walled_list(&threads, None, None, Some(&walls));
        assert_eq!(page.entries.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>(), [WALL_OPEN], "{:?}", page.error);
        for folder in [data.clone(), kept.threads.join(WALL_SEALED), data.join("homes"), kept.own.join(".pill-overlays")] {
            let folder = in_layer(base, &dir, &folder);
            assert_eq!(walled_list(&folder, None, None, Some(&walls)).error.as_deref(), Some(missing_words(&folder).as_str()));
            let (_, end) = unrestricted_search(&folder, "x", SearchWhat::Names, Some(&walls), |_| {});
            assert_eq!(end.error.as_deref(), Some(missing_words(&folder).as_str()));
        }
        for path in [&kept.own.join("ok.txt"), &kept.own.join("deep/ok.txt"), &kept.work.join("plain.txt"), &kept.home.join("notes.txt"), &kept.home.join(".ssh/id.pub")] {
            is_open(&in_layer(base, &dir, path), &walls);
        }
        // (A search held to no places finds in Pill's state what it does by the
        // folder's own path.)
        let own = |folder: &Path| unrestricted_search(folder, "own", SearchWhat::Contents, Some(&walls), |_| {}).0;
        assert_eq!(own(&in_layer(base, &dir, &kept.own)), own(&kept.own));
    }
    is_missing(&part.join("threads").join(WALL_SEALED).join("secret.txt"), &walls);
    is_missing(&part.join("codex/token.txt"), &walls);
    is_open(&part.join("threads").join(WALL_OPEN).join("ok.txt"), &walls);
    let (sent, got) = mpsc::channel();
    let order = SearchFiles { id: "s".into(), folder: text(&kept.own), query: "own".into(), what: SearchWhat::Contents, ..SearchFiles::default() };
    search_in_walled(&order, Some(&kept.own), Some(&kept.threads), Some(&walls), &|_, _| false, &AtomicBool::new(false), sent);
    assert_eq!(got.into_iter().count(), 2, "the thread's own search of its own folder");

    // The user's keys, in the words they are always refused in, there or not.
    let etc = |path: &Path| path.strip_prefix("/etc").ok().map(|rest| dir.join("rw/etc").join(rest));
    let mut vaults: Vec<PathBuf> = kept.vaults.iter().flat_map(|path| etc(path).map_or_else(|| vec![in_layer(&upper, &dir, path), in_layer(&alias, &dir, path)], |path| vec![path])).collect();
    vaults.extend([low.join("etc/gshadow"), in_layer(&low, &dir, &before[2]), part.join("sso/token.txt")]);
    for path in &vaults {
        assert_eq!(walled_read(path, None).text.as_deref(), Some(KEPT), "there, or this proves nothing: {}", path.display());
        assert_eq!(walled_read(path, Some(&walls)).error, Some(host_never_read(&text(path))));
        never_named(path.parent().unwrap(), path.file_name().unwrap().to_str().unwrap(), &walls);
        let link = kept.work.join("link");
        std::os::unix::fs::symlink(path, &link).unwrap();
        assert_eq!(walled_read(&link, Some(&walls)).error, Some(host_never_read(&text(&link))), "{}", path.display());
        // (A listing held to places names a link as one, wherever it leads.)
        assert!(!walled_list(&kept.work, None, None, Some(&walls)).entries.iter().any(|entry| entry.name == "link"), "{}", path.display());
        assert_eq!(unrestricted_search(&kept.work, "link", SearchWhat::Names, Some(&walls), |_| {}).0, [], "{}", path.display());
        std::fs::remove_file(&link).unwrap();
    }
    let gone = dir.join("rw/etc/master.passwd");
    assert_eq!(walled_read(&gone, Some(&walls)).error, Some(host_never_read(&text(&gone))));

    // A hard link made on the layers' disk, by either path to it.
    let linked = [kept.key.clone(), data.join("node.sqlite3"), kept.home.join(".aws/credentials")];
    for (n, path) in linked.iter().enumerate() {
        let link = kept.work.join(format!("hard-{n}"));
        std::fs::hard_link(in_layer(&upper, &dir, path), in_layer(&upper, &dir, &link)).unwrap();
        for link in [in_layer(&upper, &dir, &link), in_layer(&alias, &dir, &link)] {
            let read = walled_read(&link, Some(&kept.walls(&data)));
            assert!(read.error.is_some() && read.text.is_none(), "{}", link.display());
            let (folder, name) = (link.parent().unwrap(), link.file_name().unwrap().to_str().unwrap());
            for (query, what) in [(KEPT, SearchWhat::Contents), (name, SearchWhat::Names)] {
                assert_eq!(unrestricted_search(folder, query, what, Some(&kept.walls(&data)), |_| {}).0, [], "{}", link.display());
            }
            // (A listing names one to a login, as one made by its own path.)
            if n < 2 {
                never_named(folder, name, &kept.walls(&data));
            }
            assert!(kept.walls(&data).keeps(&std::fs::File::open(&link).unwrap()).is_some(), "{}", link.display());
        }
    }

    // Reads held to places, with no walls: a contact's, a sandbox's pull.
    for path in [&kept.pills[0], &kept.home.join(".aws/credentials")] {
        let path = in_layer(&upper, &dir, path);
        let places = Places::of(&[text(&upper)]).unwrap();
        assert!(places.inside(&text(&path)).is_err() && !places.holds(&path), "{}", path.display());
        let (found, _) = find(&upper, KEPT, SearchWhat::Contents, |_| {});
        // (With no walls, it knows of no key file, nor of a hard link.)
        assert!(found.iter().all(|found| found.path.starts_with("keys/") || found.path.starts_with("work/hard-")), "{found:?}");
    }
    let places = Places::of(&[text(&upper)]).unwrap();
    assert!(places.inside(&text(&in_layer(&upper, &dir, &kept.work.join("plain.txt")))).is_ok());
}

/// What is mounted elsewhere from a folder of Pill's, or from one of the user's
/// keys, is as walled there; so is a disk mounted in one, where it is from. A
/// thread's own folder, and a project mounted in it, are as open as they were;
/// what of another's is mounted in it is not.
#[cfg(target_os = "linux")]
#[test]
fn what_is_walled_is_walled_where_it_is_mounted() {
    let Some((dir, data)) = in_mounts("what_is_walled_is_walled_where_it_is_mounted") else { return };
    let kept = Machine::lay(&dir, &data);
    let (at, disk, sealed) = (dir.join("at"), dir.join("disk"), kept.threads.join(WALL_SEALED));
    for folder in ["homes", "sealed", "overlays", "aws"] {
        put(&disk.join(folder).join("token.txt"), KEPT);
    }
    put(&kept.work.join("project/plain.txt"), "plain");
    put(&kept.work.join("theirs/plain.txt"), "plain");
    // Out of Pill's folders, and the user's.
    let out = [("homes", data.join("homes/codex")), ("sealed", sealed.clone()), ("deep", sealed.join("deep")), ("threads", kept.threads.clone()), ("overlays", kept.own.join(".pill-overlays/codex")), ("keys", kept.key.parent().unwrap().to_owned())];
    for (name, from) in &out {
        bind(from, &at.join(name));
    }
    bind(&kept.home.join(".aws/sso"), &at.join("sso"));
    bind(&kept.home.join(".ssh"), &at.join("ssh"));
    bind(Path::new("/etc/sudoers.d"), &at.join("sudoers"));
    // Into them, from a disk.
    let into = [("homes", data.join("homes/disk")), ("sealed", sealed.clone().join("disk")), ("overlays", kept.own.join(".pill-overlays/disk")), ("aws", kept.home.join(".aws/disk"))];
    for (name, to) in &into {
        bind(&disk.join(name), to);
    }
    let whole = dir.join("whole");
    std::fs::create_dir_all(&whole).unwrap();
    assert!(std::process::Command::new("mount").args(["-t", "tmpfs", "tmpfs"]).arg(&whole).status().unwrap().success());
    put(&whole.join("token.txt"), KEPT);
    bind(&whole, &sealed.join("whole"));
    // Into the thread's own folder: a project, and what is not its.
    bind(&kept.work.join("project"), &kept.own.join("project"));
    bind(&kept.work.join("theirs"), &sealed.join("theirs"));
    bind(&sealed, &kept.own.join("sealed"));
    bind(&data.join("homes"), &kept.own.join("homes"));
    bind(&kept.home.join(".aws"), &kept.own.join("aws"));
    // The whole machine, in Pill's data: that says nothing of what is there.
    bind(&dir.join("machine"), &data.join("homes/machine"));

    let walls = kept.walls(&data);
    let walled = [
        at.join("homes/token.txt"),
        at.join("sealed/secret.txt"),
        at.join("deep/secret.txt"),
        at.join("threads").join(WALL_SEALED).join("secret.txt"),
        at.join("threads").join(WALL_OPEN).join(".pill-overlays/codex/token.txt"),
        at.join("overlays/token.txt"),
        at.join("keys/node-key"),
        disk.join("homes/token.txt"),
        disk.join("overlays/token.txt"),
        whole.join("token.txt"),
        kept.own.join("sealed/secret.txt"),
        kept.own.join("homes/top.txt"),
    ];
    walled.iter().for_each(|path| is_missing(path, &walls));
    assert_eq!(walled_list(&at.join("threads"), None, None, Some(&walls)).entries.iter().map(|entry| entry.name.clone()).collect::<Vec<_>>(), [WALL_OPEN]);
    for path in [at.join("sso/token.txt"), at.join("ssh/config"), at.join("sudoers/ana"), disk.join("aws/token.txt"), kept.own.join("aws/credentials")] {
        assert_eq!(walled_read(&path, None).text.as_deref(), Some(KEPT), "there, or this proves nothing: {}", path.display());
        assert_eq!(walled_read(&path, Some(&walls)).error, Some(host_never_read(&text(&path))));
        never_named(path.parent().unwrap(), path.file_name().unwrap().to_str().unwrap(), &walls);
    }
    let open = [
        kept.own.join("ok.txt"),
        kept.own.join("project/plain.txt"),
        at.join("threads").join(WALL_OPEN).join("ok.txt"),
        kept.work.join("project/plain.txt"),
        kept.work.join("theirs/plain.txt"),
        kept.work.join("plain.txt"),
        kept.home.join("notes.txt"),
        at.join("ssh/id.pub"),
    ];
    open.iter().for_each(|path| is_open(path, &walls));

    // Held to the thread's own folder, with walls and without.
    for walls in [Some(&walls), None] {
        let read = |path: PathBuf| read_in_walled(&ReadFile { id: "r".into(), path: text(&path), ..ReadFile::default() }, Some(&kept.own), Some(&kept.threads), walls);
        assert_eq!(read(kept.own.join("project/plain.txt")).text.as_deref(), Some("plain"));
        assert_eq!(read(kept.own.join("ok.txt")).text.as_deref(), Some("own"));
        for path in ["sealed/secret.txt", "homes/top.txt", "aws/credentials", ".pill-overlays/codex/token.txt"] {
            assert_eq!(read(kept.own.join(path)).text, None, "{path}");
        }
    }
}

/// The index of quick finds names nothing that is never read by an overlay's
/// layer, or by a mount, nor opens it by its path.
#[cfg(target_os = "linux")]
#[test]
fn a_quick_find_names_nothing_never_read_in_an_overlays_layers() {
    use crate::goto::{QuickIndex, Root, RootKind};
    use pill_proto::{node_files::JumpStatus, wire::FindFiles};
    let Some((dir, data)) = in_mounts("a_quick_find_names_nothing_never_read_in_an_overlays_layers") else { return };
    let kept = Machine::lay(&dir, &data);
    let upper = dir.join("rw/upper");
    bind(&kept.home.join(".aws/sso"), &upper.join("lent"));
    std::os::unix::fs::symlink(in_layer(&upper, &dir, &kept.home.join(".aws/credentials")), upper.join("work/token-link.txt")).unwrap();
    put(&upper.join("work/token-plain.txt"), "plain");
    let root = Root { kind: RootKind::Volume, path: upper.clone(), volume_id: Some("vol:rw".into()) };
    bind(&kept.home.join(".aws/sso"), &kept.own.join("lent"));
    put(&kept.own.join("token-own.txt"), "own");
    let threads = Arc::new(recent::ThreadCache::new(kept.threads.clone()));
    let index = QuickIndex::with(kept.work.clone(), Some(threads), Arc::new(volumes::Volumes::new()), move || vec![root.clone()], 100_000);
    let ask = |query: &str| index.find(&FindFiles { id: "f".into(), query: query.into(), include_hidden: true, ..FindFiles::default() });
    index.warm(&[]);
    let mut names: Vec<String> = Vec::new();
    for _ in 0..200 {
        names = ask("token").hits.iter().map(|hit| hit.name.clone()).filter(|name| name.contains("token")).collect();
        if ["token-plain.txt", "token-own.txt"].iter().all(|want| names.iter().any(|name| name == want)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    names.sort();
    names.dedup();
    assert_eq!(names, ["token-own.txt", "token-plain.txt"], "found, and nothing else");
    for path in [&kept.pills[2], &kept.home.join(".aws/credentials")] {
        let path = in_layer(&upper, &dir, path);
        let found = ask(&text(&path));
        assert!(found.hits.is_empty() && found.path_jump.as_ref().is_none_or(|jump| jump.status != JumpStatus::Found), "{found:?}");
        assert!(ask(&format!("{}/", text(path.parent().unwrap()))).hits.is_empty(), "{}", path.display());
    }
    assert!(!ask(&text(&upper.join("work/plain.txt"))).hits.is_empty());
}

/// A machine started from a first `/` that was then moved aside
/// (`pivot_root`), as small virtual machines are: what is walled is so in the
/// layers it was made of, by where they are now. Those are named as they were:
/// `lowerdir=/rom` is the disk now at `/rom/rom`, not what is at `/rom` now, and
/// `/run/rootfs` is in the first `/`'s `/run`, not the new one. The first `/`
/// itself is no part of the machine, so it is shut where some of Pill's is made
/// of it. And a folder that anyone made as one of the layers hides none.
#[cfg(target_os = "linux")]
#[test]
fn what_is_walled_is_walled_in_the_layers_of_a_machine_that_moved_its_first_top() {
    const SCRIPT: &str = "OLD=\"$D/old\"; mkdir -p \"$OLD\"; mount -t tmpfs tmpfs \"$OLD\"; sys \"$OLD\"; mkdir \"$OLD/host\" \"$OLD/overlay\" \"$OLD/rom\" \"$OLD/run\" \"$OLD/new\" \"$OLD/top\"\n\
         cd \"$OLD\"; pivot_root . host; cd /; umount -l /host; rmdir /host; mount -t tmpfs tmpfs /overlay; mount -t tmpfs tmpfs /run; printf kept-from-agents >/top/token.txt\n\
         LOW=/rom; UP=/overlay/upper; WORK=/overlay/work; PUT=oldroot\n\
         case \"$WAY\" in init) LOW=; UP=/overlay/root; PUT=rom;; rom|out) PUT=rom;; run) LOW=/run/rootfs;; runs|decoys) LOW=/run/rootfs; UP=/run/overlay/upper; WORK=/run/overlay/work;; esac\n\
         [ \"$LOW\" != /rom ] || mount -t tmpfs tmpfs /rom\n\
         mkdir -p \"$LOW$DATA/homes\" \"$LOW/etc\"; printf kept-from-agents | tee \"$LOW$DATA/homes/low.txt\" >\"$LOW/etc/gshadow\"\n\
         ovl \"${LOW:-/}\" \"$UP\" \"$WORK\" /new; sys /new\n\
         mkdir -p \"/new/$PUT\"; cd /new; pivot_root . \"$PUT\"; cd /\n\
         case \"$WAY\" in run|runs|decoys) mkdir -p /run; mount -t tmpfs tmpfs /run; [ \"$WAY\" != decoys ] || mkdir -p /run/rootfs /run/overlay/upper;; out) mkdir -p /overlay; mount -n --move /rom/overlay /overlay;; made) mkdir -p /work; mount -t tmpfs tmpfs /work; mkdir /work/overlay; mount -t tmpfs tmpfs /work/overlay; mkdir /work/overlay/upper;; esac";
    let Some((dir, data)) = in_mounts_by("what_is_walled_is_walled_in_the_layers_of_a_machine_that_moved_its_first_top", SCRIPT, &["rom", "aside", "init", "run", "runs", "decoys", "out", "made"], Some(Path::new("/t"))) else { return };
    let way = std::env::var(IN_WAY).unwrap();
    let old = Path::new(if ["rom", "init", "out"].contains(&way.as_str()) { "/rom" } else { "/oldroot" });
    let (upper, low) = match way.as_str() {
        "init" => (old.join("overlay/root"), old.to_path_buf()),
        "run" => (old.join("overlay/upper"), old.join("run/rootfs")),
        "runs" | "decoys" => (old.join("run/overlay/upper"), old.join("run/rootfs")),
        "out" => (PathBuf::from("/overlay/upper"), old.join("rom")),
        _ => (old.join("overlay/upper"), old.join("rom")),
    };
    let kept = Machine::lay(&dir, &data);
    let there = |base: &Path, path: &Path| base.join(path.strip_prefix("/").unwrap());
    let walls = kept.walls(&data);
    for path in &kept.pills {
        is_missing(&there(&upper, path), &walls);
    }
    is_missing(&there(&low, &data.join("homes/low.txt")), &walls);
    let vaults = kept.vaults.iter().map(|path| there(&upper, path)).chain([low.join("etc/gshadow")]);
    for path in vaults {
        assert_eq!(walled_read(&path, None).text.as_deref(), Some(KEPT), "there, or this proves nothing: {}", path.display());
        assert_eq!(walled_read(&path, Some(&walls)).error, Some(host_never_read(&text(&path))));
        never_named(path.parent().unwrap(), path.file_name().unwrap().to_str().unwrap(), &walls);
    }
    for path in [&kept.own.join("ok.txt"), &kept.work.join("plain.txt"), &kept.home.join("notes.txt")] {
        is_open(path, &walls);
        is_open(&there(&upper, path), &walls);
    }
    if way != "init" {
        bind(old, &data.join("homes/first"));
        let walls = kept.walls(&data);
        is_missing(&old.join("top/token.txt"), &walls);
        is_open(&kept.own.join("ok.txt"), &walls);
    }
}

/// With the first `/` gone, a folder made in a disk as if it were where that was
/// moved to does not make the disk the machine: what of it is mounted in Pill's
/// data is as shut as it was.
#[cfg(target_os = "linux")]
#[test]
fn a_folder_made_as_a_layer_opens_no_disk() {
    const SCRIPT: &str = "OLD=\"$D/old\"; mkdir -p \"$OLD\"; mount -t tmpfs tmpfs \"$OLD\"; sys \"$OLD\"; mkdir \"$OLD/host\" \"$OLD/overlay\" \"$OLD/new\"\n\
         cd \"$OLD\"; pivot_root . host; cd /; umount -l /host; mount -t tmpfs tmpfs /overlay; ovl / /overlay/root /overlay/work /new; sys /new\n\
         mkdir /new/oldroot; cd /new; pivot_root . oldroot; cd /; umount -l /oldroot\n\
         mkdir -p /work; mount -t tmpfs tmpfs /work; mkdir /work/overlay; mount -t tmpfs tmpfs /work/overlay";
    let Some((dir, data)) = in_mounts_by("a_folder_made_as_a_layer_opens_no_disk", SCRIPT, &[""], Some(Path::new("/t"))) else { return };
    let kept = Machine::lay(&dir, &data);
    let token = Path::new("/work/token.txt");
    put(token, KEPT);
    bind(Path::new("/work"), &data.join("homes/w"));
    is_missing(token, &kept.walls(&data));
    std::fs::create_dir(Path::new("/work/overlay/root")).unwrap();
    // (Looked for anew as something is mounted.)
    bind(&kept.work, Path::new("/one"));
    is_missing(token, &kept.walls(&data));
    is_open(&kept.own.join("ok.txt"), &kept.walls(&data));
}

/// A container given a folder of its host's that is an overlay there, whose
/// layers are named as on the host: a link made at such a name in the container
/// makes nothing the machine, and opens no disk that is mounted in Pill's data.
#[cfg(target_os = "linux")]
#[test]
fn a_link_at_the_name_of_a_hosts_layer_opens_nothing() {
    const SCRIPT: &str = "mkdir -p \"$D/rw\"; mount -t tmpfs tmpfs \"$D/rw\"; mkdir -p \"$D/rw/low\" \"$D/rw/hlow\"; ovl \"$D/rw/low\" \"$D/rw/upper\" \"$D/rw/work\" \"$D/machine\"; ovl \"$D/rw/hlow\" \"$D/rw/hosts-upper\" \"$D/rw/hwork\" \"$D/hosts\"\n\
         sys \"$D/machine\"; IN=\"$D/machine$(dirname \"$DATA\")\"; mkdir -p \"$D/machine/host\" \"$D/machine/vol\" \"$IN\"; mount --bind \"$D/hosts\" \"$IN\"\n\
         cd \"$D/machine\"; pivot_root . host; cd /; umount -l /host; mount -t tmpfs tmpfs /vol";
    let Some((dir, data)) = in_mounts_by("a_link_at_the_name_of_a_hosts_layer_opens_nothing", SCRIPT, &[""], Some(Path::new("/t"))) else { return };
    let mounts = std::fs::read_to_string("/proc/self/mountinfo").unwrap();
    let layer = mounts.split("upperdir=").filter_map(|rest| rest.split(',').next()).find(|layer| layer.ends_with("hosts-upper")).map(PathBuf::from).unwrap();
    assert!(!layer.exists(), "a host's, or this proves nothing: {}", layer.display());
    let kept = Machine::lay(&dir, &data);
    let token = Path::new("/vol/token.txt");
    put(token, KEPT);
    bind(Path::new("/vol"), &data.join("homes/vol"));
    is_missing(token, &kept.walls(&data));
    std::fs::create_dir_all(layer.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink("/vol", &layer).unwrap();
    bind(&kept.work, Path::new("/one"));
    is_missing(token, &kept.walls(&data));
    is_open(&kept.work.join("plain.txt"), &kept.walls(&data));
}

/// In a container, whose layers are nowhere to be reached, what is made at a
/// layer's name makes no layer: with a link there to a disk that is mounted in
/// Pill's data too, that is as shut as it was.
#[cfg(target_os = "linux")]
#[test]
fn a_link_at_a_layers_name_opens_nothing() {
    const SCRIPT: &str = "mkdir -p \"$D/rw\"; mount -t tmpfs tmpfs \"$D/rw\"; mkdir -p \"$D/rw/low\" \"$D/machine\"; ovl \"$D/rw/low\" \"$D/rw/upper\" \"$D/rw/work\" \"$D/machine\"\n\
         sys \"$D/machine\"; mkdir -p \"$D/machine/host\" \"$D/machine/vol\"; cd \"$D/machine\"; pivot_root . host; cd /; umount -l /host; mount -t tmpfs tmpfs /vol";
    let Some((dir, data)) = in_mounts_by("a_link_at_a_layers_name_opens_nothing", SCRIPT, &[""], Some(Path::new("/t"))) else { return };
    let mounts = std::fs::read_to_string("/proc/self/mountinfo").unwrap();
    let layer = mounts.lines().find(|line| line.contains(" / / ")).and_then(|line| line.split("upperdir=").nth(1)).and_then(|rest| rest.split(',').next()).map(PathBuf::from).unwrap();
    assert!(!layer.exists(), "a container, or this proves nothing: {}", layer.display());
    let kept = Machine::lay(&dir, &data);
    let token = Path::new("/vol/token.txt");
    put(token, KEPT);
    bind(Path::new("/vol"), &data.join("homes/vol"));
    is_missing(token, &kept.walls(&data));
    // (Looked for anew as something is mounted.)
    std::fs::create_dir_all(&layer).unwrap();
    bind(&kept.work, Path::new("/one"));
    is_missing(token, &kept.walls(&data));
    std::fs::remove_dir(&layer).unwrap();
    std::os::unix::fs::symlink("/vol", &layer).unwrap();
    bind(&kept.work, Path::new("/two"));
    is_missing(token, &kept.walls(&data));
    is_open(&kept.work.join("plain.txt"), &kept.walls(&data));
}

/// Runs `then` while what is mounted cannot be read, as this process sees it.
#[cfg(target_os = "linux")]
fn with_no_mountinfo(then: impl FnOnce()) {
    // SAFETY: names in live C strings, and no data.
    assert_eq!(unsafe { libc::mount(c"tmpfs".as_ptr(), c"/proc".as_ptr(), c"tmpfs".as_ptr(), 0, std::ptr::null()) }, 0, "{}", std::io::Error::last_os_error());
    assert!(std::fs::read("/proc/self/mountinfo").is_err(), "or this proves nothing");
    then();
    // SAFETY: as above.
    assert_eq!(unsafe { libc::umount2(c"/proc".as_ptr(), libc::MNT_DETACH) }, 0, "{}", std::io::Error::last_os_error());
}

/// Where what is mounted cannot be looked up, an agent reads, lists and searches
/// nothing, and so does any read held to places: which are Pill's by another path
/// is not known. Walls made then keep every file, though it can be by the time
/// they are used.
#[cfg(target_os = "linux")]
#[test]
fn nothing_is_read_while_what_is_mounted_cannot_be_looked_up() {
    let Some((dir, data)) = in_mounts("nothing_is_read_while_what_is_mounted_cannot_be_looked_up") else { return };
    let kept = Machine::lay(&dir, &data);
    let at = dir.join("at");
    bind(&data.join("homes/codex"), &at.join("homes"));
    bind(&kept.home.join(".aws"), &at.join("aws"));
    let walls = kept.walls(&data);
    let plain = kept.work.join("plain.txt");
    let paths = [at.join("homes/token.txt"), at.join("aws/credentials"), in_layer(&dir.join("rw/upper"), &dir, &kept.pills[0]), plain.clone()];
    let mut made_then = None;
    with_no_mountinfo(|| {
        for path in &paths {
            let shown = path.display();
            let folder = path.parent().unwrap();
            let within = || vec![text(folder)];
            let held = ReadFile { id: "r".into(), path: text(path), within: within(), ..ReadFile::default() };
            for piece in [walled_read(path, Some(&walls)), read_in_walled(&held, None, None, Some(&walls)), read(&held)] {
                assert!(piece.error.is_some() && piece.text.is_none(), "{shown}: {piece:?}");
            }
            let order = |within: Vec<String>, unrestricted: bool| ListFolder { id: "l".into(), path: text(folder), within, unrestricted, ..ListFolder::default() };
            let deep = ListFolder { depth: Some(3), ..order(vec![], true) };
            let pages = [
                walled_list(folder, None, None, Some(&walls)),
                list_unrestricted_walled(&deep, Some(&walls)),
                list_in_walled(&order(within(), false), None, None, Some(&walls)),
                list_folders_walled(&order(within(), false), None, None, Some(&walls)),
                list_folders_walled(&order(within(), false), None, None, None),
                list(&order(within(), false)),
            ];
            for (n, page) in pages.iter().enumerate() {
                assert!(page.error.is_some() && page.entries.is_empty(), "{shown}: {n}: {page:?}");
            }
            for (query, what) in [("t", SearchWhat::Names), ("e", SearchWhat::Contents)] {
                for (found, end) in [unrestricted_search(folder, query, what, Some(&walls), |_| {}), unrestricted_search(folder, query, what, None, |_| {}), find(folder, query, what, |_| {})] {
                    assert!(found.is_empty() && end.error.is_some(), "{shown}: {found:?}");
                }
            }
            let places = Places::of(&within()).unwrap();
            assert!(places.inside(&text(path)).is_err() && !places.holds(path), "{shown}");
        }
        assert!(walled_read(&plain, None).text.is_some(), "a member's own is held to nothing");
        made_then = Some(kept.walls(&data));
    });
    let made_then = made_then.unwrap();
    assert!(walled_read(&plain, Some(&made_then)).text.is_none());
    assert!(made_then.keeps(&std::fs::File::open(&plain).unwrap()).is_some() && walls.keeps(&std::fs::File::open(&plain).unwrap()).is_none());
    is_open(&plain, &walls);
    is_missing(&paths[0], &walls);
}

/// The SSH folder is listed for its public keys only where every path to it that
/// is one of the user's keys' is that folder's. And what is mounted at a secret's
/// name in a thread's folder is no project, so it is shut where it is from.
#[cfg(target_os = "linux")]
#[test]
fn a_mount_among_other_keys_or_at_a_secrets_name_is_shut() {
    let Some((dir, data)) = in_mounts("a_mount_among_other_keys_or_at_a_secrets_name_is_shut") else { return };
    let kept = Machine::lay(&dir, &data);
    let walls = kept.walls(&data);
    assert_eq!(walled_list(&kept.home.join(".ssh"), None, None, Some(&walls)).entries.len(), 1, "its public key");
    let disk = dir.join("disk");
    put(&disk.join("logins/token.txt"), KEPT);
    put(&disk.join("project/plain.txt"), "plain");
    bind(&disk.join("logins"), &kept.own.join("proj/.aws"));
    bind(&disk.join("project"), &kept.own.join("lent"));
    let among = kept.home.join(".aws/ssh");
    bind(&kept.home.join(".ssh"), &among);
    let page = walled_list(&among, None, None, Some(&kept.walls(&data)));
    assert_eq!((page.error, page.entries.len()), (Some(host_never_read(&text(&among))), 0));
    let places = Places::of(&[text(&disk)]).unwrap();
    assert!(!places.holds(&disk.join("logins/token.txt")) && places.holds(&disk.join("project/plain.txt")));
}

/// While what is mounted cannot be looked up, the index of quick finds starts no
/// walk that waits for it, keeps what it had, and ends with all its threads once
/// it is let go; once it can be, what changed meanwhile is found.
#[cfg(target_os = "linux")]
#[test]
fn a_quick_find_waits_for_no_mounts_that_cannot_be_looked_up() {
    use crate::goto::{QuickIndex, Root, RootKind};
    use pill_proto::wire::FindFiles;
    use std::time::Duration;
    let Some((dir, _)) = in_mounts("a_quick_find_waits_for_no_mounts_that_cannot_be_looked_up") else { return };
    // (Another way to `/proc`, which is not to be seen at its own path.)
    let proc = dir.join("proc");
    std::fs::create_dir_all(&proc).unwrap();
    assert!(std::process::Command::new("mount").args(["--rbind", "/proc"]).arg(&proc).status().unwrap().success());
    let threads = || {
        let tasks = std::fs::read_dir(proc.join("self/task")).unwrap().flatten();
        tasks.filter_map(|task| std::fs::read_to_string(task.path().join("comm")).ok()).filter(|name| name.starts_with("pill-goto")).count()
    };
    let until = |what: &str, is: &dyn Fn() -> bool| {
        let began = Instant::now();
        while !is() {
            assert!(began.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let (home, place) = (dir.join("home"), dir.join("place"));
    put(&home.join("other.txt"), "x");
    put(&place.join("needle-one.txt"), "x");
    let root = Root { kind: RootKind::Place, path: place.clone(), volume_id: None };
    let index = QuickIndex::with(home, None, Arc::new(volumes::Volumes::new()), move || vec![root.clone()], 1_000);
    let found = |name: &str| index.find(&FindFiles { id: "f".into(), query: name.into(), ..FindFiles::default() }).hits.iter().any(|hit| hit.name == name);
    index.warm(&[]);
    until("walked at first", &|| found("needle-one.txt") && threads() == 1);
    // (Longer than a place that changed is left before it is walked again.)
    let settle = || std::thread::sleep(Duration::from_secs(4));
    settle();
    with_no_mountinfo(|| {
        put(&place.join("needle-two.txt"), "x");
        index.mark_dirty(&place.join("needle-two.txt"));
        settle();
        assert_eq!(threads(), 1, "the planner alone: no walk waits");
        assert!(found("needle-one.txt") && !found("needle-two.txt"));
    });
    until("walked once it can be", &|| found("needle-two.txt"));
    settle();
    with_no_mountinfo(|| {
        index.mark_dirty(&place.join("needle-two.txt"));
        settle();
        drop(index);
        until("all its threads end", &|| threads() == 0);
    });
}

/// What changed lately in a thread's folder names nothing mounted there from a
/// folder that is never read, nor a link to where such is mounted, though it was
/// looked at before that was mounted; and nothing of it once it is no longer. A
/// project mounted there it does name. Where what is mounted cannot be looked up, it
/// says so, and names nothing.
#[cfg(target_os = "linux")]
#[test]
fn what_changed_lately_names_nothing_never_read_that_is_mounted_in_a_threads_folder() {
    use pill_proto::wire::RecentFiles;
    use pill_proto::RecentScope;
    let Some((dir, data)) = in_mounts("what_changed_lately_names_nothing_never_read_that_is_mounted_in_a_threads_folder") else { return };
    let kept = Machine::lay(&dir, &data);
    let project = dir.join("disk/project");
    put(&project.join("project.txt"), "plain");
    // Of the thread's own there already, so that what is mounted on them changes
    // no folder's time.
    let (lent, one) = (kept.own.join("lent"), kept.own.join("one.txt"));
    put(&lent.join("before.txt"), "own");
    put(&one, "own");
    bind(&project, &kept.own.join("project"));
    let led = dir.join("disk/led");
    put(&led.join("plain.txt"), "plain");
    std::os::unix::fs::symlink(&led, kept.own.join("leads")).unwrap();
    // As the node has it, and by a link to it.
    std::os::unix::fs::symlink(&data, dir.join("linked")).unwrap();
    for threads in [kept.threads.clone(), dir.join("linked/threads")] {
        let cache = recent::ThreadCache::new(threads);
        // (Watched: a look stands until something is said to have changed.)
        cache.set_watched(true);
        let ask = |scope: RecentScope| recent::recent(&RecentFiles { id: "r".into(), scope, include_hidden: true, per_thread_limit: Some(50), threads: Some(vec![WALL_OPEN.to_owned()]), ..RecentFiles::default() }, Some(&cache), None);
        let named = || {
            let (groups, files) = (ask(RecentScope::Threads), ask(RecentScope::Volumes));
            assert_eq!((groups.error, files.error.clone()), (None, None));
            let [group] = groups.threads.as_slice() else { panic!("{:?}", groups.threads) };
            assert_eq!(group.total_entries as usize, group.entries.len(), "counts only what it names");
            assert!(group.entries.iter().all(|entry| entry.name != "one.txt" || entry.size == 3), "its own, not what was mounted on it: {:?}", group.entries);
            let mut names: Vec<String> = group.entries.iter().map(|entry| entry.name.clone()).collect();
            names.sort();
            let mut files: Vec<String> = files.files.iter().map(|file| file.name.clone()).collect();
            files.sort();
            (names, files)
        };
        let (names, files) = named();
        for name in ["before.txt", "one.txt", "ok.txt", "project.txt"] {
            assert!(names.iter().any(|had| had == name) && files.iter().any(|had| had == name), "{name}: {names:?} {files:?}");
        }
        assert!(names.iter().any(|name| name == "lent") && names.iter().any(|name| name == "leads"), "{names:?}");
        // Kept, with what is shut of it, for each order that finds the same
        // mounts.
        let look = || cache.scan(WALL_OPEN, recent::PER_THREAD_SCAN, &Beside::now()).unwrap();
        let before = look();
        assert!(Arc::ptr_eq(&before, &look()), "not looked at again");
        bind(&kept.home.join(".aws/sso"), &lent);
        assert!(!Arc::ptr_eq(&before, &look()), "looked at again");
        assert!(std::process::Command::new("mount").arg("--bind").args([&kept.home.join(".aws/credentials"), &one]).status().unwrap().success());
        for look in ["kept", "made again"] {
            let (names, files) = named();
            for name in ["lent", "before.txt", "token.txt", "one.txt"] {
                assert!(!names.iter().chain(&files).any(|had| had == name), "{look}: {name}: {names:?} {files:?}");
            }
            for name in ["ok.txt", "project.txt"] {
                assert!(names.iter().any(|had| had == name) && files.iter().any(|had| had == name), "{look}: {name}: {names:?} {files:?}");
            }
            cache.mark_all_dirty();
        }
        assert!(named().0.iter().any(|name| name == "leads"));
        bind(&kept.home.join(".aws/sso"), &led);
        assert!(!named().0.iter().any(|name| name == "leads"), "it leads to what is mounted there now");
        with_no_mountinfo(|| {
            for scope in [RecentScope::Threads, RecentScope::Volumes, RecentScope::All] {
                let page = ask(scope);
                assert!(page.error.is_some() && page.threads.is_empty() && page.files.is_empty(), "{page:?}");
            }
        });
        for on in [&lent, &one, &led] {
            assert!(std::process::Command::new("umount").arg(on).status().unwrap().success());
        }
        // At once: neither what was mounted, nor its size.
        let (names, files) = named();
        assert!(!names.iter().chain(&files).any(|name| name == "token.txt"), "{names:?} {files:?}");
        for name in ["lent", "before.txt", "one.txt", "leads"] {
            assert!(names.iter().any(|had| had == name), "{name}: {names:?}");
        }
    }
}

/// What the system's index has is said as a walk would say it: none that is
/// never read, by its path or by what it is, nor what is no longer there.
#[test]
fn what_the_index_names_is_held_to_what_a_walk_is() {
    let dir = tree("index-held", &[("key-one.txt", b"x"), ("key-held.txt", b"x"), ("key-shut.txt", b"x"), ("sub/key-held", b"x"), ("other.txt", b"x")]);
    std::fs::create_dir_all(dir.join("key-held-folder")).unwrap();
    let order = SearchFiles { id: "s".into(), query: "key".into(), what: SearchWhat::Names, ..SearchFiles::default() };
    let query = Query::of(&order).unwrap();
    let paths: Vec<PathBuf> = ["key-one.txt", "key-held.txt", "key-shut.txt", "sub/key-held", "other.txt", "key-gone.txt", "key-held-folder"].iter().map(|name| dir.join(name)).collect();
    let said = |limit: u64| {
        let tally = Tally { files: AtomicU64::new(0), matches: AtomicU64::new(0), limit, limited: AtomicBool::new(false), cut: AtomicBool::new(false) };
        let (sent, got) = std::sync::mpsc::channel();
        let never = |path: &Path| path.ends_with("key-shut.txt");
        let passed = |path: &Path, meta: &std::fs::Metadata| {
            assert!(meta.is_file(), "asked of files alone: {}", path.display());
            path.to_string_lossy().contains("key-held")
        };
        say_indexed(&dir, paths.clone(), &query, &tally, &AtomicBool::new(false), &sent, &never, &passed);
        drop(sent);
        (got.into_iter().map(|found| found.path).collect::<Vec<_>>(), tally.matches.load(Ordering::Acquire))
    };
    // (A folder is said, as a walk says it.)
    assert_eq!(said(10), (vec!["key-one.txt".to_owned(), "key-held-folder".to_owned()], 2));
    assert_eq!(said(1), (vec!["key-one.txt".to_owned()], 1), "what is not said counts for nothing");
    let _ = std::fs::remove_dir_all(&dir);
}
