//! No test file is left out of its binary. A file in `tests/<group>/` is
//! built only when that folder's `main.rs` lists it: one dropped from the
//! list (a merge resolved wrongly, say), commented out or put behind a
//! `#[cfg]` would stop running with nothing said, `cargo test` and clippy
//! still green. And a file put beside the folders is a binary of its own,
//! linking the whole hub: only those named here ([`ALONE`]) are.
//!
//! A binary of its own, not a file of a group: the check never depends on
//! the lists it checks.
//!
//! Run with `cargo test -p pill-hub --test test_inventory`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The one module a group takes from outside its folder, and from where.
const COMMON: (&str, &str) = ("common", "../common/mod.rs");

/// The files that are binaries of their own; `README.md` says why each is.
const ALONE: [&str; 21] = [
    "agent_managed_nodes",
    "approved_hub_settings",
    "fleet_check",
    "gateway",
    "idle_catalog",
    "integration_mcp_triggers",
    "integration_static_headers",
    "integration_subscriptions",
    "integration_triggers",
    "oauth_broker_cli",
    "oauth_capture",
    "oauth_flows",
    "oauth_pkce_cli",
    "release_check_default",
    "retention_e2e",
    "sandbox_node_follows_fleet",
    "sandbox_screens",
    "sidebar_page_smoke",
    "test_inventory",
    "upgrade",
    "upgrade_rollback_live_state",
];

/// What of Rust's source this reads: comments are gone, and a string is
/// itself, never code.
#[derive(Clone, Debug, PartialEq)]
enum Token {
    Word(String),
    Text(String),
    Mark(char),
}

/// `source` without its comments (nested ones too), in tokens.
fn tokens(source: &str) -> Vec<Token> {
    let chars: Vec<char> = source.chars().collect();
    let at = |i: usize| chars.get(i).copied().unwrap_or('\0');
    let word = |c: char| c == '_' || c.is_alphanumeric();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '/' && at(i + 1) == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && at(i + 1) == '*' {
            let mut depth = 0;
            while i < chars.len() {
                match (chars[i], at(i + 1)) {
                    ('/', '*') => (depth, i) = (depth + 1, i + 2),
                    ('*', '/') => (depth, i) = (depth - 1, i + 2),
                    _ => i += 1,
                }
                if depth == 0 {
                    break;
                }
            }
        } else if c == '"' {
            let mut text = String::new();
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                if chars[i] == '\\' {
                    i += 1;
                }
                text.push(at(i));
                i += 1;
            }
            i += 1;
            out.push(Token::Text(text));
        } else if c == '\'' {
            // A character, or a lifetime's mark: only a character is closed.
            if at(i + 1) == '\\' {
                i += 3;
                while i < chars.len() && chars[i] != '\'' {
                    i += 1;
                }
                i += 1;
            } else if at(i + 2) == '\'' {
                i += 3;
            } else {
                i += 1;
            }
        } else if word(c) {
            let from = i;
            while i < chars.len() && word(chars[i]) {
                i += 1;
            }
            let said: String = chars[from..i].iter().collect();
            let hashes = chars[i..].iter().take_while(|c| **c == '#').count();
            if matches!(said.as_str(), "r" | "br" | "cr") && at(i + hashes) == '"' {
                // A raw string: to its quote and as many hashes.
                let from = i + hashes + 1;
                let close: Vec<char> = std::iter::once('"').chain(std::iter::repeat_n('#', hashes)).collect();
                let end = (from..chars.len()).find(|k| chars[*k..].starts_with(&close)).unwrap_or(chars.len());
                out.push(Token::Text(chars[from..end].iter().collect()));
                i = end + close.len();
            } else if said == "r" && hashes == 1 && word(at(i + 1)) {
                // A raw identifier (`r#type`): the word after its mark.
                i += 1;
            } else {
                out.push(Token::Word(said));
            }
        } else {
            if !c.is_whitespace() {
                out.push(Token::Mark(c));
            }
            i += 1;
        }
    }
    out
}

/// A file's module, as its `mod <name>;` declares it.
#[derive(Debug, PartialEq)]
struct Declared {
    name: String,
    /// Its `#[path = "..."]`.
    path: Option<String>,
    /// Under an attribute that [`leaves_out`] its tests.
    gated: bool,
}

/// The systems a test may be for alone: what a `#[cfg(...)]` over it may
/// say, and nothing else (`any()` is never built, a feature's or a
/// `target_os` misspelt never in CI).
const SYSTEMS: [&str; 7] = ["unix", "windows", "not(unix)", "not(windows)", "target_os=\"linux\"", "target_os=\"macos\"", "target_os=\"windows\""];

/// Whether the attribute that says `inside` its brackets leaves what it is
/// on out of some build, but for one system's tests ([`SYSTEMS`]). A
/// `cfg_attr` does so only by a `cfg` or another file's `path` in it, never
/// by an `allow`.
fn leaves_out(inside: &[Token]) -> bool {
    let has = |word: &str| inside.contains(&Token::Word(word.to_owned()));
    if has("cfg_attr") {
        return has("cfg") || has("path");
    }
    let said: String = inside
        .iter()
        .map(|token| match token {
            Token::Word(word) => word.clone(),
            Token::Text(text) => format!("\"{text}\""),
            Token::Mark(mark) => mark.to_string(),
        })
        .collect();
    said.strip_prefix("cfg(").and_then(|rest| rest.strip_suffix(')')).is_some_and(|holds| !SYSTEMS.contains(&holds))
}

/// The modules `source` takes from files of their own, at its top level (one
/// inside an inline `mod x { ... }` or a macro is not seen, and its file is
/// told as left out), and whether the whole file is behind a `#![cfg(...)]`
/// that names no system.
fn declared(source: &str) -> (Vec<Declared>, bool) {
    let tokens = tokens(source);
    let mark = |i: usize, c: char| tokens.get(i) == Some(&Token::Mark(c));
    let said = |i: usize| match tokens.get(i) {
        Some(Token::Word(word)) => Some(word.as_str()),
        _ => None,
    };
    let (mut out, mut whole) = (Vec::new(), false);
    let (mut path, mut gated) = (None, false);
    let mut depth = 0_i32;
    let mut i = 0;
    while i < tokens.len() {
        let inner = mark(i + 1, '!');
        let open = i + 1 + usize::from(inner);
        if depth == 0 && mark(i, '#') && mark(open, '[') {
            if let (false, Some("path"), true, Some(Token::Text(to))) = (inner, said(open + 1), mark(open + 2, '='), tokens.get(open + 3)) {
                path = Some(to.clone());
            }
            let mut brackets = 0;
            i = open;
            while i < tokens.len() {
                brackets += i32::from(mark(i, '[')) - i32::from(mark(i, ']'));
                i += 1;
                if brackets == 0 {
                    break;
                }
            }
            let cfg = leaves_out(&tokens[open + 1..i - 1]);
            if inner {
                whole |= cfg;
            } else {
                gated |= cfg;
            }
            continue;
        }
        if let (0, Some("mod"), Some(name), true) = (depth, said(i), said(i + 1), mark(i + 2, ';')) {
            out.push(Declared { name: name.to_owned(), path: path.take(), gated });
            i += 2;
        }
        match tokens[i] {
            Token::Mark('{' | '(' | '[') => depth += 1,
            Token::Mark('}' | ')' | ']') => depth -= 1,
            _ => {}
        }
        // An item's end: what was said of it is not said of the next.
        if depth == 0 && (mark(i, ';') || mark(i, '}')) {
            (path, gated) = (None, false);
        }
        i += 1;
    }
    (out, whole)
}

/// Every `.rs` file under `dir`, its subfolders' too.
fn sources(dir: &Path) -> BTreeSet<PathBuf> {
    let mut out = BTreeSet::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(sources(&path));
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.insert(path);
        }
    }
    out
}

/// What is said of `file`, all of it behind a `#![cfg(...)]`.
fn behind(file: &str) -> String {
    format!("{file} is behind a `#![cfg(...)]` that names no system: its tests may never run")
}

/// What is wrong between the files of the group in `dir` and the modules its
/// `main.rs` reaches, a line each; none when they agree.
fn problems(tests: &Path, dir: &Path) -> Vec<String> {
    let shown = |path: &Path| format!("tests/{}", path.strip_prefix(tests).unwrap().to_str().unwrap().replace('\\', "/"));
    let files = sources(dir);
    let main = dir.join("main.rs");
    if !files.contains(&main) {
        return if files.is_empty() { Vec::new() } else { vec![format!("{}/ has no main.rs: none of its tests run", shown(dir))] };
    }
    let mut out = Vec::new();
    let mut reached = BTreeSet::from([main.clone()]);
    // A file, and the folder its own modules are in.
    let mut left = vec![(main.clone(), dir.to_owned())];
    while let Some((file, beside)) = left.pop() {
        let (modules, whole) = declared(&std::fs::read_to_string(&file).unwrap());
        if whole {
            out.push(behind(&shown(&file)));
        }
        let mut times: BTreeMap<&str, usize> = BTreeMap::new();
        for module in &modules {
            let name = module.name.as_str();
            *times.entry(name).or_default() += 1;
            if module.gated {
                out.push(format!("{} has `mod {name};` behind a `#[cfg(...)]` that names no system: its tests may never run", shown(&file)));
            }
            if let Some(path) = &module.path {
                if (name, path.as_str()) != COMMON || file != main {
                    out.push(format!("{} takes `mod {name};` from \"{path}\": only `common` is from another folder", shown(&file)));
                }
                continue;
            }
            let (flat, folder) = (beside.join(format!("{name}.rs")), beside.join(name).join("mod.rs"));
            match [flat, folder].into_iter().find(|path| files.contains(path)) {
                Some(found) => {
                    if reached.insert(found.clone()) {
                        left.push((found, beside.join(name)));
                    }
                }
                None => out.push(format!("{} lists `mod {name};`: there is no such file", shown(&file))),
            }
        }
        out.extend(times.iter().filter(|(_, times)| **times > 1).map(|(name, times)| format!("{} lists `mod {name};` {times} times", shown(&file))));
    }
    out.extend(files.difference(&reached).map(|file| format!("{} is in no list: its tests never run", shown(file))));
    out
}

/// [`problems`] of every group in a `tests` folder, and of the files beside
/// them: one never built, one not `alone`, one `alone` that is gone. Sorted;
/// and how many groups.
fn problems_in(tests: &Path, alone: &[&str]) -> (usize, Vec<String>) {
    let (mut groups, mut out) = (0, Vec::new());
    out.extend(alone.iter().filter(|name| !tests.join(format!("{name}.rs")).is_file()).map(|name| format!("`ALONE` names {name}: there is no tests/{name}.rs")));
    for entry in std::fs::read_dir(tests).unwrap() {
        let dir = entry.unwrap().path();
        let name = dir.file_name().unwrap().to_str().unwrap().to_owned();
        if name.ends_with(".rs") && declared(&std::fs::read_to_string(&dir).unwrap()).1 {
            out.push(behind(&format!("tests/{name}")));
        }
        if name.strip_suffix(".rs").is_some_and(|name| !alone.contains(&name)) {
            out.push(format!("tests/{name} is a binary of its own: move it to a group's folder and list it there (tests/README.md)"));
        }
        if !dir.is_dir() || name == COMMON.0 {
            continue;
        }
        groups += usize::from(!sources(&dir).is_empty());
        out.extend(problems(tests, &dir));
    }
    out.sort();
    (groups, out)
}

#[test]
fn every_test_file_is_in_its_groups_binary() {
    let (groups, wrong) = problems_in(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests"), &ALONE);
    assert!(groups > 0, "the premise: the groups were found");
    assert!(wrong.is_empty(), "test files and the lists that build them differ:\n{}", wrong.join("\n"));
}

/// A `tests` folder of a test's own, removed as it is dropped.
struct Tests(PathBuf);

impl Tests {
    /// One in order: a group of two files, `common`, a binary of its own and
    /// a folder with no tests.
    fn new(name: &str) -> Tests {
        let tests = Tests(std::env::temp_dir().join(format!("pill-hub-test-inventory-{name}-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&tests.0);
        tests.write("alone.rs", "");
        tests.write("common/mod.rs", "mod unlisted_here_is_fine;\n");
        tests.write("fixtures/record.sql", "");
        tests.write("wiki/links.rs", "");
        tests.write("wiki/pages.rs", "");
        tests.main("mod links;\nmod pages;\n");
        assert_eq!(tests.wrong(), Vec::<String>::new(), "the premise: a folder in order");
        tests
    }

    fn write(&self, path: &str, body: &str) {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    /// The group's `main.rs`: `list` under the head every group has.
    fn main(&self, list: &str) {
        self.write("wiki/main.rs", &format!("//! A group.\n\n#[path = \"../common/mod.rs\"]\nmod common;\n\n{list}"));
    }

    fn wrong(&self) -> Vec<String> {
        problems_in(&self.0, &["alone"]).1
    }
}

impl Drop for Tests {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_file_left_out_listed_twice_or_gone_is_told() {
    let tests = Tests::new("lists");
    tests.main("mod gone;\nmod links;\nmod links;\n");
    tests.write("board/posts.rs", "");
    assert_eq!(
        tests.wrong(),
        [
            "tests/board/ has no main.rs: none of its tests run",
            "tests/wiki/main.rs lists `mod gone;`: there is no such file",
            "tests/wiki/main.rs lists `mod links;` 2 times",
            "tests/wiki/pages.rs is in no list: its tests never run",
        ]
    );
    assert_eq!(problems_in(&tests.0, &["alone"]).0, 2, "both groups are counted, `common` and `fixtures` not");
}

/// A new file beside the folders would be one more binary with nothing said;
/// one named as alone and since moved would hide the next of its name.
#[test]
fn a_file_beside_the_groups_is_told_unless_named() {
    let tests = Tests::new("beside");
    tests.write("history.rs", "");
    assert_eq!(tests.wrong(), ["tests/history.rs is a binary of its own: move it to a group's folder and list it there (tests/README.md)"]);
    std::fs::rename(tests.0.join("history.rs"), tests.0.join("wiki/history.rs")).unwrap();
    tests.main("mod history;\nmod links;\nmod pages;\n");
    assert_eq!(tests.wrong(), Vec::<String>::new());
    std::fs::remove_file(tests.0.join("alone.rs")).unwrap();
    assert_eq!(tests.wrong(), ["`ALONE` names alone: there is no tests/alone.rs"]);
}

/// Commented out in any way, or only said in a string, it is not listed.
#[test]
fn a_module_in_a_comment_or_a_string_lists_nothing() {
    let tests = Tests::new("comments");
    let left_out = ["tests/wiki/pages.rs is in no list: its tests never run"];
    for hidden in [
        "// mod pages;",
        "/// mod pages;\nconst A: u8 = 0;",
        "/* mod pages; */",
        "/*\nmod pages;\n*/",
        "/* one /* two */\nmod pages;\n*/",
        "const A: &str = \"\nmod pages;\n\";",
        "const A: &str = \"\\\"\nmod pages;\n\";",
        "const A: &str = r#\"\"\nmod pages;\n\"#;",
        "macro_rules! never { () => { mod pages; } }",
    ] {
        tests.main(&format!("mod links;\n{hidden}\n"));
        assert_eq!(tests.wrong(), left_out, "{hidden}");
    }
    // Beside one, it is.
    for shown in ["/* a */ mod pages; // b", "/* /* a */ */ mod pages;", "const A: char = '\"'; mod pages; const B: char = '\"';", "const A: char = '\\''; mod pages;", "fn a<'a>(_: &'a str) {}\npub(crate) mod pages;", "mod\n  pages\n  ;", "mod r#pages;"] {
        tests.main(&format!("mod links;\n{shown}\n"));
        assert_eq!(tests.wrong(), Vec::<String>::new(), "{shown}");
    }
}

/// Listed, yet left out of a build: told, wherever the `#[cfg]` is among
/// what is said of the module, unless it names the system its tests are for.
/// Another item's `#[cfg]` is its own.
#[test]
fn a_module_behind_a_cfg_is_told() {
    let tests = Tests::new("cfg");
    let gated = ["tests/wiki/main.rs has `mod pages;` behind a `#[cfg(...)]` that names no system: its tests may never run"];
    for list in ["#[cfg(any())]\nmod pages;", "#[cfg(any())] mod pages;", "#[cfg(any())]\n// Why.\n#[allow(dead_code)]\npub mod pages;", "#[cfg(unix)]\n#[cfg(any())]\nmod pages;", "#[cfg(all(unix, windows))]\nmod pages;", "#[cfg(target_os = \"linus\")]\nmod pages;", "#[allow(dead_code)]\n#[cfg(feature = \"next-schema\")]\nmod pages;", "# [ cfg ( any ( ) ) ] mod pages;", "#[cfg_attr(unix, path = \"other.rs\")]\nmod pages;", "#[cfg_attr(all(), cfg(any()))]\nmod pages;", "#[cfg_attr(all(), allow(unused), cfg_attr(all(), cfg(any())))]\nmod pages;"] {
        tests.main(&format!("mod links;\n{list}\n"));
        assert_eq!(tests.wrong(), gated, "{list}");
    }
    for list in ["#[cfg(unix)]\nmod pages;", "#[cfg(not(windows))]\nmod pages;", "#[cfg_attr(windows, allow(unused))]\nmod pages;", "#[cfg_attr(feature = \"path\", allow(dead_code))]\nmod pages;", "#[cfg(target_os = \"macos\")]\nmod pages;", "#[cfg(any())]\nuse std::fs;\nmod pages;", "#[cfg(any())]\nfn a() {}\nmod pages;", "// #[cfg(any())]\nmod pages;", "#[allow(dead_code)]\nmod pages;"] {
        tests.main(&format!("mod links;\n{list}\n"));
        assert_eq!(tests.wrong(), Vec::<String>::new(), "{list}");
    }
    // A whole file says it of itself: a group's list, a file in it, one beside.
    tests.main("mod links;\nmod pages;\n");
    for never in ["any()", "all(unix, windows)", "feature = \"off\"", "not(any())", "target_os = \"linus\""] {
        for file in ["wiki/pages.rs", "alone.rs"] {
            tests.write(file, &format!("//! Pages.\n#![cfg({never})]\n"));
            assert_eq!(tests.wrong(), [behind(&format!("tests/{file}"))], "{never}");
            tests.write(file, "#![cfg(unix)]\n#![cfg_attr(windows, allow(unused))]\n");
            assert_eq!(tests.wrong(), Vec::<String>::new());
        }
    }
    tests.write("wiki/main.rs", "#![cfg(any())]\nmod links;\nmod pages;\n");
    assert_eq!(tests.wrong(), [behind("tests/wiki/main.rs")]);
}

/// A file in a group's subfolder is reached through the module of that
/// folder, by either of its names.
#[test]
fn a_file_in_a_subfolder_is_held_to_its_own_list() {
    let tests = Tests::new("nested");
    tests.write("wiki/pages/old.rs", "");
    tests.write("wiki/history/first.rs", "");
    assert_eq!(tests.wrong(), ["tests/wiki/history/first.rs is in no list: its tests never run", "tests/wiki/pages/old.rs is in no list: its tests never run"]);

    tests.write("wiki/pages.rs", "mod old;\n");
    tests.write("wiki/history/mod.rs", "mod first;\nmod second;\n");
    tests.main("mod history;\nmod links;\nmod pages;\n");
    assert_eq!(tests.wrong(), ["tests/wiki/history/mod.rs lists `mod second;`: there is no such file"]);

    tests.write("wiki/history/mod.rs", "mod first;\n");
    assert_eq!(tests.wrong(), Vec::<String>::new());
}

/// Only `common` is taken from elsewhere: a file two groups took would run
/// twice, and one taken from outside would be checked by neither.
#[test]
fn a_module_from_another_folder_is_told() {
    let tests = Tests::new("path");
    tests.main("mod links;\nmod pages;\n#[path = \"../alone.rs\"]\nmod alone;\n");
    assert_eq!(tests.wrong(), ["tests/wiki/main.rs takes `mod alone;` from \"../alone.rs\": only `common` is from another folder"]);
}
