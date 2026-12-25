//! `SqliteStore::open_alone`: the record opened only where nobody else has
//! it open, and nobody else let in while it is.

use pill_record::{SqliteStore, CURRENT_SCHEMA_VERSION};

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-open-alone-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_record_is_opened_alone_or_not_at_all() {
    let dir = scratch("alone");
    let path = dir.join("record.db");
    assert!(SqliteStore::open_alone(&path).is_err() && !path.exists(), "none is made");
    let mut hub = SqliteStore::open(&path).unwrap();
    hub.init("A workspace", "Its owner", 1).unwrap();

    // Open in another, though it does nothing now: a writer, then a reader.
    assert!(SqliteStore::open_alone(&path).unwrap().is_none(), "a writer has it open");
    let reader = SqliteStore::open_reader(&path).unwrap();
    drop(hub);
    assert!(SqliteStore::open_alone(&path).unwrap().is_none(), "a reader has it open");
    drop(reader);

    // Held alone: no reader gets in until it is let go, and what was
    // written is all there.
    let alone = SqliteStore::open_alone(&path).unwrap().expect("nobody has it open");
    let members = alone.all::<pill_proto::Member>().unwrap();
    assert_eq!(members.len(), 1);
    assert!(SqliteStore::open_alone(&path).unwrap().is_none(), "one at a time");
    assert!(SqliteStore::holds_workspace(&path).is_err(), "not even a look");
    drop(alone);
    assert_eq!(SqliteStore::open(&path).unwrap().all::<pill_proto::Member>().unwrap(), members);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_record_at_another_schema_is_left_as_it_is() {
    let dir = scratch("schema");
    let path = dir.join("record.db");
    SqliteStore::open(&path).unwrap().init("A workspace", "Its owner", 1).unwrap();
    for other in [CURRENT_SCHEMA_VERSION - 1, CURRENT_SCHEMA_VERSION + 1] {
        let version = |sql: &str| rusqlite::Connection::open(&path).unwrap().query_row(sql, [], |row| row.get::<_, u32>(0));
        rusqlite::Connection::open(&path).unwrap().pragma_update(None, "user_version", other).unwrap();
        assert!(SqliteStore::open_alone(&path).is_err(), "schema {other}");
        assert_eq!(version("PRAGMA user_version").unwrap(), other, "nothing was brought up to date");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
