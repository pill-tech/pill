use super::*;

fn mark(state: wire::SourceState, version: u64, at: Millis) -> SourceMark {
    SourceMark::of(&serde_json::from_value(serde_json::json!({ "source": "s", "state": state, "version": version, "at": at })).unwrap())
}

/// A word of a source is old only when nothing of it is newer than the last
/// one taken: a late `indexing` is, the same word again is not, nor is a
/// later one whose version began anew.
#[test]
fn a_word_of_a_source_is_old_only_when_nothing_of_it_is_newer() {
    use wire::SourceState::{Failed, Indexing, Offline, Ready};
    let ready = mark(Ready, 3, 20);
    for old in [mark(Indexing, 1, 10), mark(Indexing, 3, 10), mark(Ready, 3, 19), mark(Indexing, 2, 20)] {
        assert!(old.before(&ready), "{old:?}");
        assert!(!ready.before(&old), "{old:?}");
    }
    assert!(mark(Indexing, 3, 20).before(&ready), "one millisecond: the reading's end is the later");
    for word in [Ready, Failed, Offline] {
        assert!(!mark(word, 3, 20).before(&mark(Indexing, 3, 20)), "{word:?} ends the reading");
        assert!(!mark(word, 3, 20).before(&ready), "{word:?}: said again, or the later of two in one millisecond");
    }
    assert!(!mark(Ready, 1, 21).before(&ready), "a later word, its index made anew");
    assert!(!mark(Indexing, 4, 10).before(&ready), "a newer version, the clock set back");
}

/// A word of version 0 (the index could not be read) is told from the
/// others by its time alone, and hides none of the versions said before it.
#[test]
fn a_word_without_a_version_is_told_by_its_time() {
    use wire::SourceState::{Failed, Indexing, Ready};
    let ready = mark(Ready, 3, 20);
    // Later, or in the same millisecond (a node from before): it is taken.
    for failed in [mark(Failed, 0, 21), mark(Failed, 0, 20)] {
        assert!(!failed.before(&ready), "{failed:?}");
    }
    assert!(mark(Failed, 0, 19).before(&ready), "said before it");
    assert!(mark(Indexing, 0, 20).before(&ready), "one millisecond: the reading's end is the later");
    // What was said before it comes late, and is old, whether or not a
    // version was known before it.
    for failed in [mark(Failed, 0, 21).taken_after(Some(&ready)), mark(Failed, 0, 21).taken_after(None)] {
        assert!(mark(Ready, 3, 20).before(&failed), "{failed:?}");
        assert!(mark(Indexing, 3, 20).before(&failed), "{failed:?}");
        assert!(!mark(Indexing, 3, 22).before(&failed), "{failed:?}: read again");
    }
    assert_eq!(mark(Failed, 0, 21).taken_after(Some(&ready)), mark(Failed, 3, 21), "the version known stays");
    assert_eq!(mark(Ready, 4, 22).taken_after(Some(&ready)), mark(Ready, 4, 22));
    assert_eq!(ready.taken_after(None), ready);
}
