//! A member's drafts not sent (`composer_draft`, C13) are their own: each of
//! their screens is given every one, put and gone, and no other member's is
//! given any, nor told that one went. So on every way a row reaches a
//! screen: live, a catch-up from nothing (whole or in parts, with a working
//! set or without, whoever dialled first), and one from a revision, answered
//! from the copy or from the record. Nor by what a command of another
//! member's is answered.

mod common;
mod synth;

use std::time::Duration;

use common::*;
use synth::*;
use pill_proto::client::{ClientFrame, CommandFrame, FeedFrame, Have, Hello, WORKING_SET_FEATURE};
use pill_proto::*;
use pill_sync::Config;
use serde_json::json;

/// How a screen takes its catch-up: in parts, and with a working set.
const SHAPES: [(bool, bool); 4] = [(false, false), (true, false), (false, true), (true, true)];

fn hello(token: &str, have: Have, (parts, ws): (bool, bool)) -> Hello {
    let mut features: Vec<String> = Vec::new();
    if parts {
        features.push("catch_up_parts".into());
    }
    if ws {
        features.push(WORKING_SET_FEATURE.into());
    }
    Hello { token: token.into(), have, parts, features, ..Hello::default() }
}

fn draft(member: &MemberId, target: &str, words: &str) -> serde_json::Value {
    json!({ "__kind": RowKind::ComposerDraft, "id": format!("{member}:{target}"), "member": member, "target": target, "words": words, "updated_at": 1, "client_updated_at": 1, "rev": 0, "created_rev": 0 })
}

fn key(member: &MemberId, target: &str) -> RowRef {
    RowRef::new(RowKind::ComposerDraft, format!("{member}:{target}"))
}

/// The drafts a screen was told of, each as `id` and its words, or that it
/// went, in order of id.
fn told(client: &Client) -> Vec<(String, Option<String>)> {
    let mut told: Vec<(String, Option<String>)> = client
        .changes
        .iter()
        .filter_map(|change| match change {
            Change::Put { row: AnyRow::ComposerDraft(draft) } => Some((draft.id.clone(), Some(draft.words.clone()))),
            Change::Gone { row, .. } if row.kind == RowKind::ComposerDraft => Some((row.id.clone(), None)),
            _ => None,
        })
        .collect();
    told.sort();
    told
}

fn put(member: &MemberId, target: &str, words: &str) -> (String, Option<String>) {
    (key(member, target).id, Some(words.into()))
}

fn went(member: &MemberId, target: &str) -> (String, Option<String>) {
    (key(member, target).id, None)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_drafts_reach_their_own_screens_and_no_other_members() {
    let (ann, ben) = (MemberId::from_ulid(ulid(4_000_001)), MemberId::from_ulid(ulid(4_000_002)));
    // Changes a returning screen missed, told from the copy's markers, and
    // (one marker kept) from the record.
    for markers_kept in [quick().markers_kept, 1] {
        for shape in SHAPES {
            for ann_first in [true, false] {
                let case = format!("markers {markers_kept}, (parts, working set) {shape:?}, ann first {ann_first}");
                let synth = Synth::new();
                synth.put_all(vec![
                    project_row(1, "active"),
                    thread(1, Some(&project_id(1)), "asleep", Opener::Member, false, START, &ann),
                    draft(&ann, "new:home", "ann-home"),
                    draft(&ann, "new:prj_a", "ann-project"),
                    draft(&ben, "new:home", "ben-home"),
                ]);
                let hub = SynthHub::start(synth.clone(), &ann, Config { markers_kept, ..quick() }, None).await;
                hub.tokens.pair("ben", &ben);
                hub.level().await;

                // From nothing, in either order, and a second screen each,
                // sent what was made for the first.
                let mut ann_told = vec![put(&ann, "new:home", "ann-home"), put(&ann, "new:prj_a", "ann-project")];
                let mut ben_told = vec![put(&ben, "new:home", "ben-home")];
                ann_told.sort();
                let order = if ann_first { ["owner", "ben", "owner", "ben"] } else { ["ben", "owner", "ben", "owner"] };
                let mut screens = Vec::new();
                for token in order {
                    let mut client = Client::dial(hub.addr, hello(token, Have::default(), shape)).await;
                    client.catch_up().await;
                    assert_eq!(told(&client), *if token == "ben" { &ben_told } else { &ann_told }, "from nothing, {token}: {case}");
                    screens.push((token, client));
                }

                // Live: one put, one written again, one gone, of each's.
                for (_, client) in &mut screens {
                    client.changes.clear();
                }
                synth.put_all(vec![draft(&ann, "new:prj_b", "ann-live"), draft(&ben, "new:home", "ben-live")]);
                synth.gone(key(&ann, "new:home"));
                let rev = synth.rev();
                ann_told = vec![put(&ann, "new:prj_b", "ann-live"), went(&ann, "new:home")];
                ben_told = vec![put(&ben, "new:home", "ben-live")];
                ann_told.sort();
                let mut held = Vec::new();
                for (token, mut client) in screens {
                    client.reach(rev).await;
                    assert_eq!(told(&client), *if token == "ben" { &ben_told } else { &ann_told }, "live, {token}: {case}");
                    assert!(client.broken.is_empty(), "{:?}", client.broken);
                    held.push((token, client.have, client.rows.clone()));
                }

                // Away: each's go and come, with enough else gone that one
                // marker kept tells none of it.
                synth.put_all(vec![draft(&ann, "new:home", "ann-away"), draft(&ben, "new:prj_c", "ben-away")]);
                synth.gone(key(&ben, "new:home"));
                synth.gone(key(&ann, "new:prj_a"));
                for k in 0..3 {
                    synth.gone(RowRef::new(RowKind::Wake, format!("wak_away_{k}")));
                }
                hub.level().await;
                ann_told = vec![put(&ann, "new:home", "ann-away"), went(&ann, "new:prj_a")];
                ben_told = vec![put(&ben, "new:prj_c", "ben-away"), went(&ben, "new:home")];
                ann_told.sort();
                ben_told.sort();
                let reads = hub.feed.stats().record_reads;
                for (token, have, rows) in held.into_iter().take(2) {
                    let mut back = Client::dial(hub.addr, hello(token, have, shape)).await;
                    back.rows = rows;
                    back.catch_up().await;
                    assert!(back.broken.is_empty() && back.resets.is_empty(), "{:?} {:?}", back.broken, back.resets);
                    assert_eq!(told(&back), *if token == "ben" { &ben_told } else { &ann_told }, "back, {token}: {case}");
                }
                assert_eq!(hub.feed.stats().record_reads > reads, markers_kept == 1, "the premise, which of the two answered: {case}");
                hub.stop();
            }
        }
    }
}

/// Members with no draft are sent the one snapshot of open made for all;
/// one with a draft is sent their own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn members_with_no_draft_share_what_was_made_once() {
    let members: Vec<MemberId> = (0..3).map(|n| MemberId::from_ulid(ulid(4_000_001 + n))).collect();
    let synth = Synth::new();
    synth.put_all(vec![project_row(1, "active"), draft(&members[0], "new:home", "private")]);
    let hub = SynthHub::start(synth, &members[0], quick(), None).await;
    hub.tokens.pair("ben", &members[1]);
    hub.tokens.pair("cat", &members[2]);
    hub.level().await;
    let mut made = Vec::new();
    for token in ["owner", "ben", "cat", "owner"] {
        let before = hub.feed.stats().snapshot_misses;
        let mut client = Client::dial(hub.addr, hello(token, Have::default(), (false, false))).await;
        client.catch_up().await;
        assert_eq!(told(&client).len(), usize::from(token == "owner"), "{token}");
        made.push(hub.feed.stats().snapshot_misses - before);
    }
    assert_eq!(made, [3, 1, 0, 0], "every collection; then open with none of the drafts; then nothing more");
    hub.stop();
}

/// A screen that takes nothing for a while is caught up from where it fell
/// behind with its own member's drafts alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn batches_held_behind_a_catch_up_are_each_members_own() {
    let (ann, ben) = (MemberId::from_ulid(ulid(4_000_001)), MemberId::from_ulid(ulid(4_000_002)));
    let synth = Synth::new();
    synth.put_all((1..3_001).map(|n| thread(n, None, "asleep", Opener::Member, false, START + n as i64, &ann)).collect());
    let hub = SynthHub::start(synth.clone(), &ann, quick(), Some(4_096)).await;
    hub.tokens.pair("ben", &ben);
    hub.level().await;
    let mut screens = Vec::new();
    for token in ["owner", "ben"] {
        screens.push((token, Client::dial_with(hub.addr, hello(token, Have::default(), (false, false)), Some(4_096)).await));
    }
    // While neither has read its catch-up.
    for n in 0..20 {
        synth.put_all(vec![draft(&ann, "new:home", &format!("ann-{n}")), draft(&ben, "new:home", &format!("ben-{n}"))]);
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    synth.gone(key(&ann, "new:home"));
    let rev = synth.rev();
    for (token, mut client) in screens {
        client.reach(rev).await;
        let own = if token == "ben" { &ben } else { &ann };
        assert!(told(&client).iter().all(|(id, _)| id.starts_with(own.as_str())), "{token}: {:?}", told(&client));
        let last: Vec<String> = client.rows[1].values().filter_map(|row| if let AnyRow::ComposerDraft(d) = row { Some(d.words.clone()) } else { None }).collect();
        assert_eq!(last, if token == "ben" { vec!["ben-19".to_owned()] } else { Vec::new() }, "{token}");
    }
    hub.stop();
}

/// Sends `command` expecting `row` at `rev`, and gives its answer, with
/// every frame that came up to it as it was sent.
async fn answered(client: &mut Client, id: &str, command: &Command, expect: Option<(&RowRef, Revision)>) -> (FeedFrame, String) {
    let json = serde_json::to_value(command).unwrap();
    let expect = expect.map(|(row, rev)| Expect { row: row.clone(), rev }).into_iter().collect();
    client.send(ClientFrame::Cmd(CommandFrame { id: id.into(), name: json["name"].as_str().unwrap().into(), args: json["args"].clone(), expect, raw: None })).await;
    let (before, mut said) = (client.answers.len(), String::new());
    while client.answers.len() == before {
        let frame = client.next(Duration::from_secs(30)).await.unwrap_or_else(|| panic!("{id}: no answer"));
        said.push_str(&serde_json::to_string(&frame).unwrap());
    }
    (client.answers[before].clone(), said)
}

/// A member's command that expects another's draft is refused, and tells
/// nothing of it, not even whether there is one; and one that lets
/// another's draft go is done without a word of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_answer_to_a_command_tells_of_another_members_draft() {
    let dir = std::env::temp_dir().join(format!("pill-sync-drafts-{}", ulid::Ulid::new()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let record = Record::new(pill_record::SqliteStore::open(&path).unwrap());
    let ann = record.owner().member().unwrap().clone();
    let ben = MemberId::from_ulid(ulid(4_000_002));
    // No command makes a second member.
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute(
            "INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) \
             SELECT ?1, rev, created_rev, 0, json_set(body, '$.id', ?1, '$.role', 'member', '$.name', 'Ben'), revoked FROM r_member WHERE id = ?2",
            rusqlite::params![ben.as_str(), ann.as_str()],
        )
        .unwrap();
    let thread = record.thread(None, "Print run");
    let keep = |who: &MemberId, words: &str| {
        let command: Command = serde_json::from_value(json!({ "name": "composer_draft.put", "args": { "target": thread, "words": words, "client_updated_at": 1 } })).unwrap();
        record.ok(Actor::Member { member: who.clone() }, command);
    };
    keep(&ann, "quokka-ann");
    keep(&ben, "quokka-ben");
    let (anns, bens) = (key(&ann, thread.as_str()), key(&ben, thread.as_str()));
    let rev = |row: &RowRef| record.find::<ComposerDraftRow>(&row.id).unwrap().rev;
    let (anns_rev, bens_rev) = (rev(&anns), rev(&bens));

    let hub = Hub::over(record.clone(), Store::default(), Tokens::default(), quick(), None).await;
    hub.tokens.pair("ben", &ben);
    hub.level().await;
    let mut client = Client::dial(hub.addr, hello("ben", Have::default(), (false, false))).await;
    client.catch_up().await;
    let rename = |title: &str| Command::ThreadRename(serde_json::from_value(json!({ "thread": thread, "title": title })).unwrap());

    // Ann's, at the revision it is at, at another, and one never kept.
    let at = record.rev();
    let never = key(&ann, "new:home");
    let mut told = Vec::new();
    for (n, (row, guess)) in [(&anns, Revision::ZERO), (&anns, anns_rev), (&never, Revision::ZERO), (&never, anns_rev)].into_iter().enumerate() {
        let (answer, said) = answered(&mut client, &format!("peek-{n}"), &rename("Peek"), Some((row, guess))).await;
        assert!(!said.contains("quokka-ann") && !said.contains(ann.as_str()), "{said}");
        let FeedFrame::Refused(refused) = answer else { panic!("{answer:?}") };
        assert!(matches!(refused.rejected, Rejected::NotAllowed { .. }), "{refused:?}");
        told.push((refused.reason, refused.rejected));
    }
    assert!(told.iter().all(|one| *one == told[0]), "told apart: {told:?}");
    assert_eq!(record.rev(), at, "nothing was done");

    // His own: given back where it moved, and held to where it has not.
    let (answer, _) = answered(&mut client, "own-1", &rename("Behind"), Some((&bens, Revision::ZERO))).await;
    assert!(matches!(&answer, FeedFrame::Refused(refused) if matches!(&refused.rejected, Rejected::Expect { current } if current.len() == 1 && current[0].row == bens && current[0].rev == bens_rev && current[0].now.is_some())), "{answer:?}");
    let (answer, _) = answered(&mut client, "own-2", &rename("In step"), Some((&bens, bens_rev))).await;
    assert!(matches!(answer, FeedFrame::Done(_)), "{answer:?}");

    // The thread removed takes both drafts with it: Ben, who removed it, is
    // told of his own alone.
    let remove: Command = serde_json::from_value(json!({ "name": "thread.remove", "args": { "thread": thread } })).unwrap();
    let (answer, mut said) = answered(&mut client, "remove", &remove, None).await;
    let FeedFrame::Done(done) = &answer else { panic!("{answer:?}") };
    assert!(!serde_json::to_string(&answer).unwrap().contains("composer_draft"), "{answer:?}");
    assert!(record.find::<ComposerDraftRow>(&anns.id).is_none(), "the premise: hers went too");
    let done = done.rev;
    while client.rev < done {
        said.push_str(&serde_json::to_string(&client.next(Duration::from_secs(30)).await.expect("the change")).unwrap());
    }
    assert!(!said.contains(&anns.id) && !said.contains("quokka-ann"), "{said}");
    assert_eq!(told_last(&client), [went(&ben, thread.as_str())]);
    assert!(client.broken.is_empty(), "{:?}", client.broken);
    hub.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a screen was told of each draft last.
fn told_last(client: &Client) -> Vec<(String, Option<String>)> {
    let mut last = std::collections::BTreeMap::new();
    for change in &client.changes {
        if change.row_ref().kind == RowKind::ComposerDraft {
            last.insert(change.row_ref().id, if let Change::Put { row: AnyRow::ComposerDraft(draft) } = change { Some(draft.words.clone()) } else { None });
        }
    }
    last.into_iter().collect()
}
