//! `pill-node uninstall`, as a person runs it: what it could not take away is
//! said, and kept out of the repository it is in.

// Unix only: a copy is told by which file it is, and folders are shut by mode.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

fn mode(at: &Path, mode: u32) {
    std::fs::set_permissions(at, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// A copy of a past session placed in a thread's folder that cannot be taken
/// away: no longer the node's, or in a `.pill` made read-only.
#[test]
fn a_copy_left_behind_is_said_and_its_exclude_line_kept() {
    let dir = std::env::temp_dir().join(format!("pill-uninstall-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    for (case, left, said) in [
        ("taken", false, ""),
        ("replaced", true, "what is there is not the node's copy: left alone"),
        ("read-only", true, "the node's copy could not be taken away: left there"),
    ] {
        let (data, repo) = (dir.join(case).join("data"), dir.join(case).join("repo"));
        let (pill, file) = (repo.join(".pill"), repo.join(".git/info/exclude"));
        let (copy, placed) = (data.join("sessions/thr_open/past.jsonl"), pill.join("past.jsonl"));
        for made in [copy.parent().unwrap(), &pill, &repo.join(".git/objects"), &repo.join(".git/refs"), &repo.join(".git/info")] {
            std::fs::create_dir_all(made).unwrap();
        }
        std::fs::write(repo.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(&file, "*.log\n.pill/\n").unwrap();
        std::fs::write(&copy, "{}\n").unwrap();
        std::fs::hard_link(&copy, &placed).unwrap();
        drop(pill_node::sessions::Sessions::open(&data).unwrap());
        let db = rusqlite::Connection::open(data.join("sessions.sqlite3")).unwrap();
        db.execute(
            "INSERT INTO continued (thread, source, session, harness, resume, folder, copy, placed) VALUES ('thr_open', 'source', 'past', 'codex', '', ?1, ?2, ?3)",
            [&repo, &copy, &placed].map(|path| path.to_str().unwrap()),
        )
        .unwrap();
        db.execute("INSERT INTO excluded (file) VALUES (?1)", [file.to_str().unwrap()]).unwrap();
        drop(db);
        match case {
            "replaced" => {
                std::fs::remove_file(&placed).unwrap();
                std::fs::write(&placed, "{}\n{}\n").unwrap();
            }
            "read-only" => {
                mode(&pill, 0o555);
                if std::fs::write(pill.join("probe"), "").is_ok() {
                    // Run as root, nothing is refused: there is nothing to see here.
                    continue;
                }
            }
            _ => {}
        }
        let ran = Command::new(env!("CARGO_BIN_EXE_pill-node")).arg("uninstall").env("PILL_NODE_DATA", &data).output().unwrap();
        mode(if pill.exists() { &pill } else { &repo }, 0o755);
        let stderr = String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "{case}: {stderr}");
        assert!(!data.exists(), "{case}: the node's folder is removed all the same");
        assert_eq!(placed.exists(), left, "{case}");
        let excluded = std::fs::read_to_string(&file).unwrap();
        if left {
            assert!(stderr.contains(&format!("pill-node uninstall: WARN: {said}")), "{case}: {stderr}");
            assert!(stderr.contains(placed.to_str().unwrap()), "{case}: it is said where: {stderr}");
            assert_eq!(excluded, "*.log\n.pill/\n", "{case}: it stays out of the repository");
        } else {
            assert_eq!(stderr, "", "{case}: nothing to say");
            assert_eq!(excluded, "*.log\n", "{case}: the line goes with the copy");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
