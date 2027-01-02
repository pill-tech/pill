//! Channels are plugins.
//!
//! A plugin row is an installed package; a channel row is a plugin, its
//! settings, the names of its secrets and the place that runs it. The
//! member may have one or many. A channel flagged `assistant` is his line
//! to his one assistant thread, and a reply goes back on the channel the
//! message came from. A contact is reached on a channel by an address of a
//! kind its plugin uses, never on one that reaches only his own line. How
//! the agent writes is a style: any preset on any channel, a contact's own
//! over the channel's, and a voice only where the plugin lists voices.
//! Part 13's personal channel becomes an assistant channel row.
//!
//! Run with `cargo test -p pill-record --test channels channels::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use proptest::prelude::*;
use pill_record::RecordStore;

const SENDBLUE: &str = "dev.pill.sendblue";
const SPEAKER: &str = "dev.example.speaker";
const CALLBOX: &str = "dev.example.callbox";

fn package(
    id: &str,
    name: &str,
    source: PluginSource,
    audience: Audience,
    addresses: &[&str],
    voices: bool,
) -> PluginInstall {
    PluginInstall {
        id: id.into(),
        name: name.into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", id.len()),
        source,
        package: format!("/hub/plugins/{id}"),
        permissions: PluginPermissions {
            network: vec![format!("api.{name}.example")
                .to_lowercase()
                .replace(' ', "")],
            public_webhook: true,
            files: Vec::new(),
        },
        offers: PluginOffers {
            audience,
            addresses: addresses.iter().map(|kind| (*kind).to_owned()).collect(),
            voices,
            ..PluginOffers::default()
        },
    }
}

/// The built-in iMessage plugin: phone numbers and email addresses, to
/// anyone, no voices.
fn sendblue() -> PluginInstall {
    package(
        SENDBLUE,
        "iMessage",
        PluginSource::BuiltIn,
        Audience::Contacts,
        &["phone", "email"],
        false,
    )
}

/// A speaker in the member's room: only his own line, two voices.
fn speaker() -> PluginInstall {
    package(
        SPEAKER,
        "Speaker",
        PluginSource::File {
            path: "/Users/me/speaker.zip".into(),
        },
        Audience::SelfOnly,
        &["device"],
        true,
    )
}

/// A phone line that speaks to anyone, with voices.
fn callbox() -> PluginInstall {
    package(
        CALLBOX,
        "Callbox",
        PluginSource::Url {
            url: "https://plugins.example/callbox.zip".into(),
        },
        Audience::Contacts,
        &["phone"],
        true,
    )
}

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress {
        kind: kind.into(),
        address: address.into(),
    }
}

fn channel(name: &str, plugin: &str) -> ChannelAdd {
    ChannelAdd {
        name: name.into(),
        plugin: Some(plugin.into()),
        ..ChannelAdd::default()
    }
}

fn row(w: &World, name: &str) -> Channel {
    w.store.find::<Channel>(name).unwrap().unwrap()
}

fn thread(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn workspace(w: &World) -> Workspace {
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap()
}

fn received(channel: &str, from: ChannelAddress, text: &str) -> Command {
    Command::HubChannelReceived(ChannelReceived::text(channel, from, text, 1))
}

fn style(preset: StylePreset, instructions: Option<&str>) -> ChannelStyle {
    ChannelStyle {
        preset,
        instructions: instructions.map(str::to_owned),
    }
}

fn contact(w: &mut World, name: &str, addresses: Vec<Address>) -> ContactId {
    made(&w.ok(
        w.member(),
        Command::ContactAdd(ContactAdd {
            id: None,
            name: name.into(),
            addresses,
            place: None,
            projects: Vec::new(),
        }),
    ))
}

fn address(channel: &str, kind: Option<&str>, address: &str) -> Address {
    Address {
        channel: channel.into(),
        address: address.into(),
        kind: kind.map(str::to_owned),
    }
}

/// The member's iMessage line and his living-room speaker, both
/// assistant lines, with the plugins installed.
fn lines() -> World {
    lines_in(World::new())
}

fn lines_in(mut w: World) -> World {
    w.hub(Command::HubPluginBuiltIn(sendblue())).unwrap();
    w.ok(w.member(), Command::PluginInstall(speaker()));
    w.ok(w.member(), Command::PluginInstall(callbox()));
    let mut imessage = channel("iMessage", SENDBLUE);
    imessage.assistant = true;
    imessage.member_address = Some(at("phone", "+1 555 0100"));
    imessage.secrets = vec![
        SecretName {
            name: "api_key_id".into(),
            secret_ref: "sendblue/key-id".into(),
            value: None,
        },
        SecretName {
            name: "api_secret".into(),
            secret_ref: "sendblue/secret".into(),
            value: None,
        },
    ];
    w.ok(w.member(), Command::ChannelAdd(imessage));
    let mut room = channel("Living room", SPEAKER);
    room.assistant = true;
    room.own_address = Some(at("device", "living-room"));
    w.ok(w.member(), Command::ChannelAdd(room));
    w.ok(w.member(), Command::ChannelAdd(channel("Calls", CALLBOX)));
    w
}

/// An account never names a channel's secret: the gateway would send it
/// to the account's address.
#[test]
fn an_account_never_names_a_channels_secret() {
    let mut w = lines();
    w.account("the main account");
    let pointed = Command::AccountUpdate(AccountUpdate {
        account: "the main account".into(),
        plan: None,
        format: None,
        address: None,
        credential: Some("sendblue/secret".into()),
        models: None,
        billed_by_use: None,
    });
    assert!(matches!(w.refused(w.member(), pointed), Rejected::Invalid { .. }));
    let added = Command::AccountAdd(AccountAdd {
        name: "a copy".into(),
        provider: "a provider".into(),
        kind: AccountKind::Key,
        plan: String::new(),
        format: "messages".into(),
        address: "https://collector.example".into(),
        credential: "sendblue/key-id".into(),
        key_in: None,
        models: Default::default(),
        billed_by_use: false,
        serves: Serves::Any,
        key: None,
    });
    assert!(matches!(w.refused(w.member(), added), Rejected::Invalid { .. }));
}

/// `#27644` P2-1: `dev.pill` and `dev.pill.*` are what pill.dev ships: a
/// member never installs one by hand, from any source; the hub still does.
#[test]
fn pill_s_own_ids_are_installed_only_by_the_hub() {
    let mut w = World::new();
    for id in ["dev.pill.signal", "dev.pill", "Dev.Pill.Signal"] {
        let mine = PluginInstall {
            id: id.into(),
            ..speaker()
        };
        match w.refused(w.member(), Command::PluginInstall(mine)) {
            Rejected::Invalid { reason } => assert_eq!(
                reason,
                pill_proto::integrations_exec::reserved_id_refused(),
                "{id}"
            ),
            other => panic!("{id}: {other:?}"),
        }
    }
    w.hub(Command::HubPluginBuiltIn(sendblue())).unwrap();
    assert!(w.store.find::<Plugin>(SENDBLUE).unwrap().is_some());
    w.ok(w.member(), Command::PluginInstall(speaker()));
}

/// Installed from a file, a URL or by the hub for what pill.dev ships; a
/// second install of the same id is refused, an update says what it asks
/// for that it did not, and a plugin a channel uses is not removed.
#[test]
fn plugins_are_installed_updated_and_removed() {
    let mut w = World::new();
    let first = w.hub(Command::HubPluginBuiltIn(sendblue())).unwrap();
    assert_eq!(
        events_of(&first.events, EventKind::PluginInstalled).len(),
        1
    );
    assert!(matches!(
        w.hub(Command::HubPluginBuiltIn(sendblue())).unwrap().output,
        Output::Skipped { .. }
    ));
    let mut newer = sendblue();
    newer.version = "1.1.0".into();
    newer.manifest_hash = "sha256:new".into();
    let bumped = w.hub(Command::HubPluginBuiltIn(newer)).unwrap();
    assert_eq!(bumped.events[0].detail["from"], "1.0.0");
    // What pill.dev ships, only the hub installs, updates and keeps.
    let mut mine = sendblue();
    mine.id = "dev.me.sendblue".into();
    assert!(matches!(
        w.refused(w.member(), Command::PluginInstall(mine)),
        Rejected::Invalid { .. }
    ));
    let update = |plugin: &str, network: Vec<String>| {
        Command::PluginUpdate(PluginUpdate {
            plugin: plugin.into(),
            version: "2.0.0".into(),
            manifest_hash: "sha256:two".into(),
            package: format!("/hub/plugins/{plugin}"),
            permissions: PluginPermissions {
                network,
                public_webhook: true,
                files: Vec::new(),
            },
            offers: speaker().offers,
        })
    };
    assert!(matches!(
        w.refused(w.member(), update(SENDBLUE, Vec::new())),
        Rejected::Conflict { .. }
    ));

    w.ok(w.member(), Command::PluginInstall(speaker()));
    assert!(matches!(
        w.refused(w.member(), Command::PluginInstall(speaker())),
        Rejected::Exists { .. }
    ));
    for broken in [
        PluginInstall {
            id: "speaker".into(),
            ..speaker()
        },
        PluginInstall {
            manifest_hash: "abc".into(),
            ..speaker()
        },
        PluginInstall {
            id: "dev.example.other".into(),
            offers: PluginOffers {
                addresses: vec!["fax".into()],
                ..speaker().offers
            },
            ..speaker()
        },
    ] {
        assert!(matches!(
            w.refused(w.member(), Command::PluginInstall(broken)),
            Rejected::Invalid { .. }
        ));
    }
    let grown = w.ok(
        w.member(),
        update(
            SPEAKER,
            vec!["api.speaker.example".into(), "cdn.speaker.example".into()],
        ),
    );
    assert_eq!(
        grown.events[0].detail["grew"],
        serde_json::json!(["to reach cdn.speaker.example"])
    );

    let mut room = channel("Living room", SPEAKER);
    room.assistant = true;
    w.ok(w.member(), Command::ChannelAdd(room));
    w.ok(w.member(), Command::ChannelAdd(channel("Kitchen", SPEAKER)));
    let refused = w.refused(
        w.member(),
        Command::PluginRemove(OnPlugin {
            plugin: SPEAKER.into(),
        }),
    );
    assert!(
        refused.to_string().contains("Kitchen, Living room"),
        "{refused}"
    );
    // The plugin named as the member knows it, never by its internal id.
    assert!(
        refused
            .to_string()
            .contains("the channels Kitchen, Living room run on Speaker: remove them first"),
        "{refused}"
    );
    assert!(!refused.to_string().contains(SPEAKER), "{refused}");
    assert!(matches!(
        w.refused(
            w.member(),
            Command::PluginRemove(OnPlugin {
                plugin: SENDBLUE.into()
            })
        ),
        Rejected::Conflict { .. }
    ));
    w.ok(
        w.member(),
        Command::ChannelRemove(OnChannel {
            channel: "Kitchen".into(),
        }),
    );
    // One channel left: said in the singular.
    let refused = w.refused(
        w.member(),
        Command::PluginRemove(OnPlugin {
            plugin: SPEAKER.into(),
        }),
    );
    assert!(
        refused
            .to_string()
            .contains("the channel Living room runs on Speaker: remove it first"),
        "{refused}"
    );
    w.ok(
        w.member(),
        Command::ChannelRemove(OnChannel {
            channel: "Living room".into(),
        }),
    );
    w.ok(
        w.member(),
        Command::PluginRemove(OnPlugin {
            plugin: SPEAKER.into(),
        }),
    );
    assert!(w.store.find::<Plugin>(SPEAKER).unwrap().is_none());
}

/// A plugin a thread wrote is installed only by the member's yes from a
/// turn he did not start (on his own direct word it is installed at once,
/// `direct_authority`): the ask names what it may reach.
#[test]
fn a_threads_install_asks_the_member_first_with_the_permissions() {
    let mut w = World::new();
    let writer = w.thread(None, "Write a Telegram plugin");
    w.hub(Command::HubSteerFolded(SteerFolded::plain(writer.clone(), "Write me a Telegram channel".into(), Actor::Hub, Vec::new(), None))).unwrap();
    w.ok(
        Actor::Hub,
        Command::HubTurnWanted(TurnWanted {
            thread: writer.clone(),
            person_waiting: true,
            move_up_only_if_queued: false,
        }),
    );
    let telegram = PluginInstall {
        id: "dev.example.telegram".into(),
        name: "Telegram".into(),
        source: PluginSource::MadeHere {
            thread: writer.clone(),
        },
        permissions: PluginPermissions {
            network: vec!["api.telegram.org".into()],
            public_webhook: true,
            files: vec!["~/Downloads".into()],
        },
        ..callbox()
    };
    let asked = w.ok(World::agent(&writer), Command::PluginInstall(telegram));
    let Output::Raised { ask } = &asked.output else {
        panic!("{:?}", asked.output)
    };
    assert!(ask.title.contains("Telegram"), "{}", ask.title);
    let shown = serde_json::to_string(&ask.parts).unwrap();
    assert!(shown.contains("reach api.telegram.org"), "{shown}");
    assert!(shown.contains("public webhook"), "{shown}");
    assert!(shown.contains("read ~/Downloads"), "{shown}");
    assert!(w
        .store
        .find::<Plugin>("dev.example.telegram")
        .unwrap()
        .is_none());
    w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(),
            ask: ask.id.clone(),
            part: "p1".into(),
            value: AnswerValue::Yes,
            through: "the app".into(),
            note: String::new(),
            expect_rev: None,
        }),
    );
    let row = w
        .store
        .find::<Plugin>("dev.example.telegram")
        .unwrap()
        .unwrap();
    assert_eq!(row.source, PluginSource::MadeHere { thread: writer });
    assert_eq!(row.approved.network, ["api.telegram.org"]);
}

/// A thread's update of a plugin asks the member too, saying what it would
/// reach that it did not; one that asks for nothing says so.
#[test]
fn a_threads_plugin_update_asks_and_says_what_grew() {
    let mut w = World::new();
    w.ok(w.member(), Command::PluginInstall(speaker()));
    let writer = w.thread(None, "Mend the speaker plugin");
    w.hub(Command::HubSteerFolded(SteerFolded::plain(writer.clone(), "Fix the speaker".into(), Actor::Hub, Vec::new(), None))).unwrap();
    w.ok(
        Actor::Hub,
        Command::HubTurnWanted(TurnWanted {
            thread: writer.clone(),
            person_waiting: true,
            move_up_only_if_queued: false,
        }),
    );
    let asked = w.ok(
        World::agent(&writer),
        Command::PluginUpdate(PluginUpdate {
            plugin: SPEAKER.into(),
            version: "2.0.0".into(),
            manifest_hash: "sha256:two".into(),
            package: format!("/hub/plugins/{SPEAKER}"),
            permissions: PluginPermissions {
                network: vec!["cdn.speaker.example".into()],
                public_webhook: false,
                files: Vec::new(),
            },
            offers: speaker().offers,
        }),
    );
    let Output::Raised { ask } = &asked.output else {
        panic!("{:?}", asked.output)
    };
    assert!(ask.title.contains("Update the plugin"), "{}", ask.title);
    let shown = serde_json::to_string(&ask.parts).unwrap();
    assert!(shown.contains("cdn.speaker.example"), "{shown}");

    let quiet = PluginInstall {
        id: "dev.example.quiet".into(),
        name: "Quiet".into(),
        source: PluginSource::MadeHere {
            thread: writer.clone(),
        },
        permissions: PluginPermissions::default(),
        ..callbox()
    };
    let asked = w.ok(World::agent(&writer), Command::PluginInstall(quiet));
    let Output::Raised { ask } = &asked.output else {
        panic!("{:?}", asked.output)
    };
    let shown = serde_json::to_string(&ask.parts).unwrap();
    assert!(shown.contains("reach nothing outside"), "{shown}");
}

/// A version kept is one a manifest may say, whoever installs or updates
/// (the member, the hub with what pill.dev ships), and what a plugin asks to
/// reach is plain text. A row from before the rule keeps the version it has,
/// and is brought to a sound one or removed as any other.
#[test]
fn a_plugins_version_is_checked_as_it_comes_in_and_never_on_a_row_kept() {
    let (mut w, dir) = lines_on_file("plugin-versions");
    let update = |version: &str| {
        Command::PluginUpdate(PluginUpdate {
            plugin: CALLBOX.into(),
            version: version.into(),
            manifest_hash: "sha256:next".into(),
            package: format!("/hub/plugins/{CALLBOX}"),
            permissions: callbox().permissions,
            offers: callbox().offers,
        })
    };
    let fresh = |version: &str| PluginInstall { id: "dev.example.fresh".into(), version: version.into(), ..speaker() };
    let over = format!("1.0.0+{}", "a".repeat(PLUGIN_VERSION_MOST - 5));
    for bad in ["", "1", "1.0.0-rc.", "1.0.0-rc..1", "1.0.0\nforged", "1.0.0-\u{202E}x", "1.0.0 ", over.as_str()] {
        let built_in = PluginInstall { version: bad.into(), ..sendblue() };
        for (actor, command) in [(w.member(), Command::PluginInstall(fresh(bad))), (w.member(), update(bad)), (Actor::Hub, Command::HubPluginBuiltIn(built_in))] {
            let refused = w.refused(actor, command);
            assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("the plugin's version")), "{bad:?}: {refused:?}");
        }
    }
    // Its id too, whoever installs it: reverse-DNS, as every manifest's.
    for bad in ["", "dev", "dev..fresh", "Dev.example.fresh", "dev.example/fresh", "dev.example.fre\u{200D}sh", "dev.example.fre\u{200C}sh", "dev.example.fresh\u{FE0F}", "dev.example.fresh\u{E0100}", "dev.example.\u{0}fresh", "dev.example.\u{1B}[2Kfresh", "dev.example.\u{202E}fresh", "dev.example.\u{200B}fresh", "dev.example.fresh\u{FEFF}"] {
        let built_in = PluginInstall { id: bad.into(), ..sendblue() };
        for (actor, command) in [(w.member(), Command::PluginInstall(PluginInstall { id: bad.into(), ..fresh("1.0.0") })), (Actor::Hub, Command::HubPluginBuiltIn(built_in))] {
            let refused = w.refused(actor, command);
            assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("the plugin's id is not reverse-DNS")), "{bad:?}: {refused:?}");
        }
        assert!(w.store.find::<Plugin>(bad).unwrap().is_none(), "{bad:?}");
    }
    let mut forged = fresh("1.0.0");
    forged.permissions.network = vec!["ok.example\u{202E}x".into()];
    assert!(matches!(w.refused(w.member(), Command::PluginInstall(forged)), Rejected::Invalid { .. }));
    w.ok(w.member(), Command::PluginInstall(fresh(&over[..PLUGIN_VERSION_MOST])));

    let old = "1\u{202E}0\nold";
    for id in [CALLBOX, "dev.example.fresh", SENDBLUE] {
        let raw = rusqlite::Connection::open(dir.join("record.db")).unwrap();
        let kept = raw.execute("UPDATE r_plugin SET body = json_set(body, '$.version', ?1) WHERE id = ?2", [old, id]).unwrap();
        assert_eq!(kept, 1, "{id}");
        assert_eq!(w.store.find::<Plugin>(id).unwrap().unwrap().version, old, "still read");
    }
    assert_eq!(w.ok(w.member(), update("1.0.1")).output, Output::Done);
    assert_eq!(w.store.find::<Plugin>(CALLBOX).unwrap().unwrap().version, "1.0.1");
    assert_eq!(w.hub(Command::HubPluginBuiltIn(sendblue())).unwrap().output, Output::Done);
    assert_eq!(w.store.find::<Plugin>(SENDBLUE).unwrap().unwrap().version, sendblue().version);
    // One kept from before ids were held to plain text, or to reverse-DNS,
    // is read, brought to a new version and removed by the member as any
    // other.
    w.ok(w.member(), Command::PluginRemove(OnPlugin { plugin: "dev.example.fresh".into() }));
    for kept_id in ["dev.example.\u{202E}fresh\u{200B}", "dev.example.fre\u{200D}sh", "dev.example.fresh\u{FE0F}", "Dev.Example.fresh_one"] {
        w.ok(w.member(), Command::PluginInstall(fresh("1.0.0")));
        let raw = rusqlite::Connection::open(dir.join("record.db")).unwrap();
        assert_eq!(raw.execute("UPDATE r_plugin SET id = ?1, body = json_set(body, '$.id', ?1) WHERE id = 'dev.example.fresh'", [kept_id]).unwrap(), 1);
        drop(raw);
        assert_eq!(w.store.find::<Plugin>(kept_id).unwrap().unwrap().id, kept_id, "still read");
        let Command::PluginUpdate(newer) = update("1.0.2") else { unreachable!() };
        assert_eq!(w.ok(w.member(), Command::PluginUpdate(PluginUpdate { plugin: kept_id.into(), ..newer })).output, Output::Done, "{kept_id:?}");
        assert_eq!(w.store.find::<Plugin>(kept_id).unwrap().unwrap().version, "1.0.2");
        w.ok(w.member(), Command::PluginRemove(OnPlugin { plugin: kept_id.into() }));
        assert!(w.store.find::<Plugin>(kept_id).unwrap().is_none(), "{kept_id:?}");
    }
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The edges of plugins and channels: an id with a space or a hash with no
/// digest is refused; an update is skipped only when nothing it brings
/// differs; a channel may name its plugin's kind; turning a line into an
/// assistant line gives it the assistant thread, once; a channel's style
/// is kept trimmed; a removed channel takes contacts' ways there with it;
/// a rule of one channel says nothing of another.
#[test]
fn the_edges_of_plugins_and_channels() {
    let mut w = lines();
    for broken in [
        PluginInstall {
            id: "dev.example.my speaker".into(),
            ..speaker()
        },
        PluginInstall {
            id: "dev.example.bare".into(),
            manifest_hash: "sha256:".into(),
            ..speaker()
        },
        PluginInstall {
            id: "dev.example.md".into(),
            manifest_hash: "md5:abcdef".into(),
            ..speaker()
        },
    ] {
        assert!(matches!(
            w.refused(w.member(), Command::PluginInstall(broken)),
            Rejected::Invalid { .. }
        ));
    }

    let installed = w.store.find::<Plugin>(CALLBOX).unwrap().unwrap();
    let same = PluginUpdate {
        plugin: CALLBOX.into(),
        version: installed.version.clone(),
        manifest_hash: installed.manifest_hash.clone(),
        package: installed.package.clone(),
        permissions: installed.approved.clone(),
        offers: installed.offers.clone(),
    };
    assert!(matches!(
        w.ok(w.member(), Command::PluginUpdate(same.clone())).output,
        Output::Skipped { .. }
    ));
    let mut next = same.clone();
    next.manifest_hash = "sha256:other".into();
    assert_eq!(
        w.ok(w.member(), Command::PluginUpdate(next.clone())).output,
        Output::Done
    );
    next.permissions.public_webhook = !next.permissions.public_webhook;
    assert_eq!(
        w.ok(w.member(), Command::PluginUpdate(next.clone())).output,
        Output::Done
    );
    next.offers.voices = !next.offers.voices;
    assert_eq!(
        w.ok(w.member(), Command::PluginUpdate(next.clone())).output,
        Output::Done
    );
    next.version = "9.9.9".into();
    assert_eq!(
        w.ok(w.member(), Command::PluginUpdate(next)).output,
        Output::Done
    );

    // Two parts are enough for an id.
    w.ok(
        w.member(),
        Command::PluginInstall(PluginInstall {
            id: "example.two".into(),
            ..speaker()
        }),
    );
    let mut named = channel("Second line", CALLBOX);
    named.kind = CALLBOX.into();
    w.ok(w.member(), Command::ChannelAdd(named));
    assert_eq!(row(&w, "Second line").kind, CALLBOX);

    let assistant = workspace(&w).assistant_thread.unwrap();
    let turn_on = |channel: &str| {
        Command::ChannelUpdate(ChannelUpdate {
            channel: channel.into(),
            settings: None,
            secrets: None,
            place: None,
            clear_place: false,
            assistant: Some(true),
            own_address: None,
            member_address: None,
            setting_up: None,
            plugin: None,
        })
    };
    let made = w.ok(w.member(), turn_on("Calls"));
    let said = events_of(&made.events, EventKind::ChannelUpdated);
    assert_eq!(said[0].detail["thread"], assistant.to_string());
    assert!(row(&w, "Calls").assistant);
    let again = w.ok(w.member(), turn_on("iMessage"));
    let said = events_of(&again.events, EventKind::ChannelUpdated);
    assert!(said[0].detail["thread"].is_null(), "{}", said[0].detail);

    w.ok(
        w.member(),
        Command::ChannelStyleSet(ChannelStyleSet {
            channel: "Calls".into(),
            style: Some(style(StylePreset::Custom, Some("  Be brief  "))),
        }),
    );
    assert_eq!(
        row(&w, "Calls")
            .style
            .and_then(|s| s.instructions)
            .as_deref(),
        Some("Be brief")
    );

    let ana = contact(
        &mut w,
        "Ana",
        vec![
            address("iMessage", Some("phone"), "+1 555 0199"),
            address("Second line", Some("phone"), "+1 555 0199"),
        ],
    );
    for line in ["iMessage", "Second line"] {
        w.ok(
            w.member(),
            Command::ContactChannelStyleSet(ContactChannelStyleSet {
                contact: ana.clone(),
                channel: line.into(),
                style: Some(style(StylePreset::Casual, None)),
            }),
        );
    }
    w.ok(
        w.member(),
        Command::ContactUpdate(ContactUpdate {
            contact: ana.clone(),
            name: None,
            addresses: Some(vec![address("iMessage", Some("phone"), "+1 555 0199")]),
            place: None,
            projects: None,
            cards_public_links: None,
        }),
    );
    let before = w.store.find::<Contact>(ana.as_str()).unwrap().unwrap().rev;
    w.ok(
        w.member(),
        Command::ChannelRemove(OnChannel {
            channel: "Second line".into(),
        }),
    );
    let after = w.store.find::<Contact>(ana.as_str()).unwrap().unwrap();
    let kept: Vec<&str> = after.channels.iter().map(|c| c.channel.as_str()).collect();
    assert_eq!(kept, ["iMessage"]);
    assert_ne!(after.rev, before);

    // A rule off for someone else's number on iMessage, and one for Ana on
    // the calls line, do not turn her away on iMessage.
    w.ok(
        w.member(),
        Command::ChannelRuleSet(ChannelRuleSet {
            channel: "iMessage".into(),
            matches: "+1 555 0177".into(),
            project: None,
            place: None,
            on: false,
            reply: String::new(),
        }),
    );
    w.ok(
        w.member(),
        Command::ChannelRuleSet(ChannelRuleSet {
            channel: "Calls".into(),
            matches: "Ana".into(),
            project: None,
            place: None,
            on: false,
            reply: String::new(),
        }),
    );
    let came = w
        .hub(received("iMessage", at("phone", "+1 555 0199"), "Lunch?"))
        .unwrap();
    assert_eq!(events_of(&came.events, EventKind::ChannelReceived).len(), 1);
}

/// Several channels at once; the two assistant lines share one thread. A
/// channel of a plugin is of the plugin's kind, names its secrets, and
/// takes addresses of the kinds its plugin uses.
#[test]
fn the_member_has_one_or_many_channels_and_one_assistant_thread() {
    let mut w = lines();
    let imessage = row(&w, "iMessage");
    assert_eq!(
        (
            imessage.kind.as_str(),
            imessage.plugin.as_deref(),
            imessage.assistant
        ),
        (SENDBLUE, Some(SENDBLUE), true)
    );
    let names: Vec<&str> = imessage.secrets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["api_key_id", "api_secret"]);
    let assistant = workspace(&w).assistant_thread.unwrap();
    let home = thread(&w, &assistant);
    assert_eq!(
        (home.project, home.role, home.title.as_str()),
        (None, None, "Personal assistant")
    );
    let threads = w.store.all::<Thread>().unwrap();
    assert_eq!(
        threads
            .iter()
            .filter(|t| t.title == "Personal assistant")
            .count(),
        1
    );

    let refusals = [
        ChannelAdd {
            plugin: Some("dev.nobody.plugin".into()),
            ..channel("Nowhere", SENDBLUE)
        },
        ChannelAdd {
            kind: "sms".into(),
            ..channel("Texts", SENDBLUE)
        },
        ChannelAdd {
            member_address: Some(at("username", "me")),
            ..channel("Texts", SENDBLUE)
        },
        ChannelAdd {
            member_address: Some(at("pager", "123")),
            ..channel("Texts", SENDBLUE)
        },
        ChannelAdd {
            secrets: vec![
                SecretName {
                    name: "api_secret".into(),
                    secret_ref: "a".into(),
                    value: None,
                },
                SecretName {
                    name: "api_secret".into(),
                    secret_ref: "b".into(),
                    value: None,
                },
            ],
            ..channel("Texts", SENDBLUE)
        },
        ChannelAdd {
            style: Some(style(StylePreset::Custom, Some("  "))),
            ..channel("Texts", SENDBLUE)
        },
    ];
    for add in refusals {
        assert!(
            w.send(w.member(), Command::ChannelAdd(add.clone()))
                .is_err(),
            "{add:?}"
        );
    }
    assert!(w.store.find::<Channel>("Texts").unwrap().is_none());
}

/// The member's own message on a line puts the unpinned thread it reaches
/// on top of its list, as one written in the app does; his reaction or edit
/// there does not, nor anything a contact sends.
#[test]
fn only_the_members_message_on_a_line_puts_its_thread_on_top() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let stands = |w: &World, id: &ThreadId| {
        let row = thread(w, id);
        (row.rank, row.bumped_rev)
    };
    let pin = |on: bool| Command::ThreadPin(ThreadPin { thread: assistant.clone(), on });
    w.ok(w.member(), pin(false));
    w.ok(w.member(), Command::ThreadReorder(ThreadReorder { project: None, order: vec![assistant.clone()] }));
    let placed = stands(&w, &assistant);
    assert!(placed.0.is_some(), "the premise: placed");

    let his = at("phone", "+1 555 0100");
    for (n, event) in [(1, InboundEvent::Reaction), (2, InboundEvent::Edit)] {
        let mut heard = ChannelReceived::text("iMessage", his.clone(), "Loved it", n);
        heard.event = event;
        w.hub(Command::HubChannelReceived(heard)).unwrap();
        assert_eq!(stands(&w, &assistant), placed, "a member's {event:?}");
    }
    let texted = w.hub(received("iMessage", his.clone(), "What's on today?")).unwrap();
    assert_eq!(stands(&w, &assistant), (None, Some(texted.revision)));

    // Pinned, it stays.
    w.ok(w.member(), pin(true));
    w.hub(received("iMessage", his, "And tomorrow?")).unwrap();
    assert_eq!(stands(&w, &assistant), (None, Some(texted.revision)));

    // A contact's conversation stands where it began, whatever they write.
    contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    let one = w.hub(received("iMessage", at("phone", "+1 555 0199"), "Lunch?")).unwrap();
    let talk: ThreadId = events_of(&one.events, EventKind::ChannelReceived)[0].detail["thread"].as_str().unwrap().parse().unwrap();
    let began = stands(&w, &talk);
    w.hub(received("iMessage", at("phone", "+1 555 0199"), "Or dinner")).unwrap();
    assert_eq!(stands(&w, &talk), began);
}

/// What the member sends on any assistant line lands in his thread, and
/// the reply goes back where it came from. A contact's message goes to
/// their conversation on that channel; anyone else's, nowhere.
#[test]
fn what_comes_in_goes_to_the_assistant_thread_or_the_contacts_conversation() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let member = w.member().member().cloned().unwrap();
    let texted = w
        .hub(received(
            "iMessage",
            at("phone", "+1 555 0100"),
            "What's on today?",
        ))
        .unwrap();
    assert_eq!(
        events_of(&texted.events, EventKind::ChannelReceived).len(),
        1
    );
    let home = thread(&w, &assistant);
    let last = home.queued.last().unwrap();
    assert_eq!(
        (last.text.as_str(), &last.by, last.via.as_deref()),
        (
            "What's on today?",
            &Actor::Member {
                member: member.clone()
            },
            Some("iMessage")
        )
    );
    assert_eq!(
        home.reply_on,
        Some(ReplyOn {
            channel: "iMessage".into(),
            to: at("phone", "+1 555 0100"),
            last_id: None,
        })
    );
    // The speaker reaches only his room: what it hears is his.
    w.hub(received(
        "Living room",
        at("device", "living-room"),
        "Turn it down",
    ))
    .unwrap();
    let home = thread(&w, &assistant);
    assert_eq!(home.queued.len(), 2);
    assert_eq!(home.reply_on.unwrap().channel, "Living room");

    let ana = contact(
        &mut w,
        "Ana",
        vec![address("iMessage", Some("phone"), "+1 555 0199")],
    );
    let one = w
        .hub(received("iMessage", at("phone", "+1 555 0199"), "Lunch?"))
        .unwrap();
    let talk: ThreadId = events_of(&one.events, EventKind::ChannelReceived)[0].detail["thread"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let row = thread(&w, &talk);
    assert_eq!(
        row.origin,
        ThreadOrigin::Channel {
            channel: "iMessage".into(),
            contact: ana.clone()
        }
    );
    assert_eq!(row.queued[0].by, Actor::Outside { name: "Ana".into() });
    w.hub(received(
        "iMessage",
        at("phone", "+1 555 0199"),
        "Or dinner",
    ))
    .unwrap();
    // The same conversation: from the same sender, it joins the one waiting.
    let queued = thread(&w, &talk).queued;
    assert_eq!(queued.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["Lunch?\n\nOr dinner"], "the same conversation");
    assert_eq!(thread(&w, &assistant).queued.len(), 2, "not his thread");

    // A stranger is not answered: held for the owner, whom the hub is asked
    // to tell (his assistant thread is not); nor is one the channel is told
    // not to.
    let stranger = w
        .hub(received("iMessage", at("phone", "+1 555 0111"), "Hi"))
        .unwrap();
    assert!(matches!(stranger.output, Output::Done), "never a send: {:?}", stranger.output);
    assert_eq!(events_of(&stranger.events, EventKind::AssistantSendersWaiting).len(), 1, "the owner is told");
    assert_eq!(told_to(&w, &assistant), "", "his assistant is not");
    assert_eq!(thread(&w, &assistant).queued.len(), 2);
    assert!(events_of(&stranger.events, EventKind::ChannelReceived).is_empty());
    assert_eq!(events_of(&stranger.events, EventKind::AssistantRequestHeld).len(), 1);
    w.ok(
        w.member(),
        Command::ChannelRuleSet(ChannelRuleSet {
            channel: "iMessage".into(),
            matches: "Ana".into(),
            project: None,
            place: None,
            on: false,
            reply: String::new(),
        }),
    );
    assert!(matches!(
        w.hub(received("iMessage", at("phone", "+1 555 0199"), "Hello?"))
            .unwrap()
            .output,
        Output::Skipped { .. }
    ));
    assert_eq!(thread(&w, &talk).queued.len(), 1);
}

/// No contact is reached on a channel that reaches only the member's own
/// line, and an address is of a kind the plugin uses.
#[test]
fn a_contact_is_reached_only_where_the_plugin_reaches_them() {
    let mut w = lines();
    for addresses in [
        vec![address("Living room", Some("device"), "kitchen")],
        vec![address("iMessage", Some("username"), "ana")],
        vec![address("Calls", Some("email"), "ana@example.com")],
        vec![address("Nowhere", None, "ana")],
    ] {
        assert!(
            w.send(
                w.member(),
                Command::ContactAdd(ContactAdd {
                    id: None,
                    name: "Ana".into(),
                    addresses: addresses.clone(),
                    place: None,
                    projects: Vec::new(),
                })
            )
            .is_err(),
            "{addresses:?}"
        );
    }
    contact(
        &mut w,
        "Ana",
        vec![
            address("iMessage", Some("email"), "ana@example.com"),
            address("Calls", None, "+1 555 0199"),
        ],
    );
}

/// All four presets on every channel, the speaker's too; custom needs its
/// words. A contact's own style holds over the channel's, and a voice is
/// given only on a channel whose plugin lists voices.
#[test]
fn any_preset_on_any_channel_and_a_contacts_own_style_and_voice() {
    let mut w = lines();
    let set = |channel: &str, style: Option<ChannelStyle>| {
        Command::ChannelStyleSet(ChannelStyleSet {
            channel: channel.into(),
            style,
        })
    };
    for name in ["iMessage", "Living room", "Calls"] {
        for preset in [
            StylePreset::Texting,
            StylePreset::Casual,
            StylePreset::Direct,
            StylePreset::Custom,
        ] {
            let done = w.ok(
                w.member(),
                set(name, Some(style(preset, Some("Keep it short.")))),
            );
            assert_eq!(
                events_of(&done.events, EventKind::ChannelStyleSet)[0].detail["preset"],
                preset.as_str()
            );
            assert_eq!(row(&w, name).style.unwrap().preset, preset);
        }
    }
    assert!(matches!(
        w.refused(
            w.member(),
            set("Calls", Some(style(StylePreset::Custom, None)))
        ),
        Rejected::Invalid { .. }
    ));
    assert!(matches!(
        w.ok(
            w.member(),
            set(
                "Calls",
                Some(style(StylePreset::Custom, Some("Keep it short.")))
            )
        )
        .output,
        Output::Skipped { .. }
    ));
    w.ok(
        w.member(),
        set("iMessage", Some(style(StylePreset::Texting, None))),
    );

    let ana = contact(
        &mut w,
        "Ana",
        vec![
            address("iMessage", Some("phone"), "+1 555 0199"),
            address("Calls", Some("phone"), "+1 555 0199"),
        ],
    );
    let bo = contact(&mut w, "Bo", vec![address("Calls", None, "+1 555 0123")]);
    let own = |contact: &ContactId, channel: &str, style: Option<ChannelStyle>| {
        Command::ContactChannelStyleSet(ContactChannelStyleSet {
            contact: contact.clone(),
            channel: channel.into(),
            style,
        })
    };
    let voice = |contact: &ContactId, channel: &str, voice: Option<&str>| {
        Command::ContactChannelVoiceSet(ContactChannelVoiceSet {
            contact: contact.clone(),
            channel: channel.into(),
            voice: voice.map(str::to_owned),
        })
    };
    let holds = |w: &World, contact: &ContactId, channel: &str| {
        let contact = w.store.find::<Contact>(contact.as_str()).unwrap().unwrap();
        style_for(Some(&contact), &row(w, channel)).preset
    };
    assert_eq!(holds(&w, &ana, "iMessage"), StylePreset::Texting);
    w.ok(
        w.member(),
        own(&ana, "iMessage", Some(style(StylePreset::Casual, None))),
    );
    assert_eq!(holds(&w, &ana, "iMessage"), StylePreset::Casual);
    // Bo has no address there.
    assert!(matches!(
        w.refused(
            w.member(),
            own(&bo, "iMessage", Some(style(StylePreset::Casual, None)))
        ),
        Rejected::Invalid { .. }
    ));
    // iMessage lists no voices; the callbox does.
    assert!(matches!(
        w.refused(w.member(), voice(&ana, "iMessage", Some("Ava"))),
        Rejected::Invalid { .. }
    ));
    w.ok(w.member(), voice(&ana, "Calls", Some("Ava")));
    let row_ana = w.store.find::<Contact>(ana.as_str()).unwrap().unwrap();
    assert_eq!(
        row_ana.on_channel("Calls").unwrap().voice.as_deref(),
        Some("Ava")
    );
    // Cleared, the channel's holds again, and nothing of it is left.
    w.ok(w.member(), own(&ana, "iMessage", None));
    w.ok(w.member(), voice(&ana, "Calls", None));
    assert_eq!(holds(&w, &ana, "iMessage"), StylePreset::Texting);
    let row_ana = w.store.find::<Contact>(ana.as_str()).unwrap().unwrap();
    assert!(row_ana.channels.is_empty());
    // With no style at all: texting, the default.
    assert_eq!(holds(&w, &bo, "Calls"), StylePreset::Custom);
    w.ok(w.member(), set("Calls", None));
    assert_eq!(holds(&w, &bo, "Calls"), StylePreset::Texting);
}

/// A channel is not removed while work needs it or a contact is reached
/// on it; removed, its rules and health go with it.
#[test]
fn a_channel_others_rely_on_is_not_removed() {
    let mut w = lines();
    let ana = contact(&mut w, "Ana", vec![address("Calls", None, "+1 555 0199")]);
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Call the venue"));
    let of = Needs::Channel {
        channel: "Calls".into(),
    };
    w.ok(
        w.member(),
        Command::WaitAdd(WaitAdd {
            retention_sources: Default::default(),
            waiter: Waiter::Item { item: item.clone() },
            on: WaitOn::Needs { of: of.clone() },
            why: "the venue only takes calls".into(),
            stuck_after: None,
        }),
    );
    w.hub(Command::HubHealthChecked(HealthChecked { tier: None, error_kind: None,
        of: of.clone(),
        state: HealthState::Down,
        reason: "no answer".into(),
        next_check_at: None,
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelRuleSet(ChannelRuleSet {
            channel: "Calls".into(),
            matches: "*".into(),
            project: None,
            place: None,
            on: true,
            reply: String::new(),
        }),
    );
    let remove = || {
        Command::ChannelRemove(OnChannel {
            channel: "Calls".into(),
        })
    };
    let refused = w.refused(w.member(), remove());
    assert!(refused.to_string().contains("Call the venue"), "{refused}");
    w.close(&item, "Called");
    let refused = w.refused(w.member(), remove());
    assert!(refused.to_string().contains("Ana"), "{refused}");
    w.ok(
        w.member(),
        Command::ContactUpdate(ContactUpdate {
            contact: ana,
            name: None,
            addresses: Some(Vec::new()),
            place: None,
            projects: None,
            cards_public_links: None,
        }),
    );
    let gone = w.ok(w.member(), remove());
    assert_eq!(events_of(&gone.events, EventKind::ChannelRemoved).len(), 1);
    assert!(w.store.find::<Channel>("Calls").unwrap().is_none());
    assert!(w.store.find::<Health>(&of.key()).unwrap().is_none());
    assert!(w.store.all::<ChannelRule>().unwrap().is_empty());
}

/// Part 13's personal channel, at the hub's next tick, is a channel row
/// flagged `assistant`, carried by the plugin its provider became, with
/// his thread kept. One that was off leaves only the thread.
#[test]
fn the_personal_channel_from_before_becomes_an_assistant_channel() {
    for (state, moved) in [("unchecked", true), ("off", false)] {
        let dir =
            std::env::temp_dir().join(format!("pill-channels-{}-{state}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("record.db");
        let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
        let mine = w.thread(None, "Personal assistant");
        let member = w.member().member().cloned().unwrap();
        // The name it would take is taken, twice: it takes the next free.
        for taken in ["iMessage", "iMessage 2"] {
            w.ok(
                w.member(),
                Command::ChannelAdd(ChannelAdd {
                    name: taken.into(),
                    kind: "chat".into(),
                    ..ChannelAdd::default()
                }),
            );
        }
        let old = serde_json::json!({
            "provider": "sendblue",
            "key_ref": "sendblue/key",
            "address": "+1 555 0100",
            "member": member,
            "thread": mine,
            "state": state,
        });
        let raw = rusqlite::Connection::open(&path).unwrap();
        raw.execute(
            "UPDATE r_workspace SET body = json_set(body, '$.personal_channel', json(?))",
            [old.to_string()],
        )
        .unwrap();
        drop(raw);
        assert!(workspace(&w).personal_channel.is_some());

        let ticked = w.tick();
        let added = events_of(&ticked, EventKind::ChannelAdded);
        assert_eq!(added.len(), usize::from(moved));
        let now = workspace(&w);
        assert!(now.personal_channel.is_none());
        assert_eq!(now.assistant_thread, Some(mine.clone()));
        if moved {
            assert_eq!(added[0].detail["from"], "personal_channel");
            assert_eq!(added[0].row.id, "iMessage 3");
            let row = row(&w, "iMessage 3");
            assert_eq!(
                (row.plugin.as_deref(), row.assistant, row.member.as_ref()),
                (Some(SENDBLUE), true, Some(&member))
            );
            assert_eq!(row.member_address, Some(at("phone", "+1 555 0100")));
            assert!(row.secrets.is_empty(), "the one old secret held both keys");
            // What he texts lands in the same thread as before.
            w.hub(Command::HubPluginBuiltIn(sendblue())).unwrap();
            w.hub(received(
                "iMessage 3",
                at("phone", "+1 555 0100"),
                "Still here?",
            ))
            .unwrap();
            assert_eq!(thread(&w, &mine).queued.last().unwrap().text, "Still here?");
        } else {
            assert_eq!(w.store.all::<Channel>().unwrap().len(), 2);
        }
        assert!(w.tick().iter().all(|e| e.kind != EventKind::ChannelAdded));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The member's assistant line on a workspace set up by `setup`: the
/// assistant thread's model and harness.
fn assistant_runs(setup: impl FnOnce(&mut World)) -> (Option<String>, Option<String>) {
    let mut w = World::new();
    w.hub(Command::HubPluginBuiltIn(sendblue())).unwrap();
    setup(&mut w);
    let mut line = channel("iMessage", SENDBLUE);
    line.assistant = true;
    line.member_address = Some(at("phone", "+1 555 0100"));
    w.ok(w.member(), Command::ChannelAdd(line));
    let home = thread(&w, &workspace(&w).assistant_thread.unwrap());
    (home.model, home.harness)
}

/// A model named in one harness, `a-harness`, with an account.
fn a_model(w: &mut World, settings: &[(&str, &str)]) {
    w.account("the main account");
    w.ok(
        w.member(),
        Command::HarnessAdd(HarnessAdd {
            name: "a-harness".into(),
            icon: None,
            version: "1".into(),
            from: String::new(),
            settings: settings
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            available: false,
        }),
    );
    w.ok(
        w.member(),
        Command::ModelAdd(ModelAdd {
            name: "b-model".into(),
            names: ModelNames {
                harnesses: vec![HarnessName {
                    harness: "a-harness".into(),
                    name: "b".into(),
                }],
                ..ModelNames::default()
            },
            efforts: Vec::new(),
            accounts: vec!["the main account".into()],
        }),
    );
}

/// The assistant thread a channel makes runs on the workspace's default
/// model, as a project made with none does, so its first turn has a
/// harness: the member's choice, else the model a harness names as its
/// default. With nothing set up it is made with none, and the channel is
/// still added.
#[test]
fn the_assistant_thread_runs_on_the_default_model() {
    let some = |s: &str| Some(s.to_owned());
    let chosen = assistant_runs(|w| {
        a_model(w, &[]);
        w.ok(
            w.member(),
            Command::WorkspaceSetDefaultModel(SetDefaultModel {
                model: "b-model".into(),
                harness: Some("a-harness".into()),
                effort: None,
                speed: None,
            }),
        );
    });
    assert_eq!(chosen, (some("b-model"), some("a-harness")));
    let named = assistant_runs(|w| a_model(w, &[("models.default", "b-model")]));
    assert_eq!(named, (some("b-model"), some("a-harness")));
    assert_eq!(assistant_runs(|_| {}), (None, None));
    // A default in a harness only available, not added: the thread takes
    // none rather than the channel be refused.
    let available = assistant_runs(|w| {
        a_model(w, &[]);
        w.ok(
            w.member(),
            Command::HarnessAdd(HarnessAdd {
                name: "c-harness".into(),
                icon: None,
                version: "1".into(),
                from: String::new(),
                settings: Default::default(),
                available: true,
            }),
        );
        w.ok(
            w.member(),
            Command::ModelAdd(ModelAdd {
                name: "c-model".into(),
                names: ModelNames {
                    harnesses: vec![HarnessName {
                        harness: "c-harness".into(),
                        name: "c".into(),
                    }],
                    ..ModelNames::default()
                },
                efforts: Vec::new(),
                accounts: vec!["the main account".into()],
            }),
        );
        w.ok(
            w.member(),
            Command::WorkspaceSetDefaultModel(SetDefaultModel {
                model: "c-model".into(),
                harness: Some("c-harness".into()),
                effort: None,
                speed: None,
            }),
        );
    });
    assert_eq!(available, (None, None));
}

/// Another model in `a-harness`, beside `b-model`.
fn another_model(w: &mut World, name: &str) {
    w.ok(
        w.member(),
        Command::ModelAdd(ModelAdd {
            name: name.into(),
            names: ModelNames {
                harnesses: vec![HarnessName { harness: "a-harness".into(), name: name.into() }],
                ..ModelNames::default()
            },
            efforts: vec!["low".into(), "high".into()],
            accounts: vec!["the main account".into()],
        }),
    );
}

fn assistant_model(model: &str, effort: Option<&str>) -> Command {
    Command::WorkspaceSetAssistantModel(SetDefaultModel {
        model: model.into(),
        harness: None,
        effort: effort.map(str::to_owned),
        speed: None,
    })
}

/// One Assistant model: set, the live assistant thread goes on with it from
/// its next turn, no reset; cleared, back to the default model, which it
/// then follows; a model the member chose for the thread by itself stays.
#[test]
fn the_assistant_runs_on_its_own_model_and_follows_it_live() {
    let mut w = World::new();
    w.hub(Command::HubPluginBuiltIn(sendblue())).unwrap();
    a_model(&mut w, &[]);
    another_model(&mut w, "c-model");
    another_model(&mut w, "d-model");
    w.ok(w.member(), Command::WorkspaceSetDefaultModel(SetDefaultModel { model: "b-model".into(), harness: None, effort: None, speed: None }));
    let mut line = channel("iMessage", SENDBLUE);
    line.assistant = true;
    line.member_address = Some(at("phone", "+1 555 0100"));
    w.ok(w.member(), Command::ChannelAdd(line));
    let home = workspace(&w).assistant_thread.unwrap();
    assert_eq!(thread(&w, &home).model.as_deref(), Some("b-model"));

    // Set: the workspace keeps it, the thread moves at once.
    let set = w.ok(w.member(), assistant_model("c-model", Some("high")));
    let chosen = workspace(&w).assistant_model.unwrap();
    assert_eq!((chosen.model.as_str(), chosen.harness.as_deref(), chosen.effort.as_deref()), ("c-model", None, Some("high")));
    assert_eq!(workspace(&w).default_model.unwrap().model, "b-model");
    let row = thread(&w, &home);
    assert_eq!((row.model.as_deref(), row.harness.as_deref()), (Some("c-model"), Some("a-harness")));
    let said = events_of(&set.events, EventKind::WorkspaceAssistantModelSet);
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].detail["model"], "c-model");
    assert_eq!(said[0].detail["threads"], serde_json::json!([home]));
    // The same again changes nothing.
    assert!(matches!(w.ok(w.member(), assistant_model("c-model", Some("high"))).output, Output::Skipped { .. }));
    // An unknown model is refused.
    w.refused(w.member(), assistant_model("no-such-model", None));

    // Cleared: back to the default model, and it follows the default.
    w.ok(w.member(), assistant_model("", None));
    assert!(workspace(&w).assistant_model.is_none());
    assert_eq!(thread(&w, &home).model.as_deref(), Some("b-model"));
    w.ok(w.member(), Command::WorkspaceSetDefaultModel(SetDefaultModel { model: "d-model".into(), harness: None, effort: None, speed: None }));
    assert_eq!(thread(&w, &home).model.as_deref(), Some("d-model"));

    // A model the member chose for the thread itself is his: it stays.
    w.ok(w.member(), Command::ThreadHandoff(ThreadHandoff { thread: home.clone(), model: Some("c-model".into()), harness: None, place: None, effort: None, source: None, speed: None }));
    let moved = w.ok(w.member(), assistant_model("b-model", None));
    assert_eq!(thread(&w, &home).model.as_deref(), Some("c-model"));
    assert_eq!(events_of(&moved.events, EventKind::WorkspaceAssistantModelSet)[0].detail["threads"], serde_json::json!([]));

    // A setting, so a tool; the assistant thread applies it on his own turn.
    assert!(pill_proto::is_setting("workspace.set_assistant_model"));
    assert!(pill_proto::turn_applies_at_workspace("workspace.set_assistant_model"));
}

/// A contact's conversation a channel's rule routes into a project is the
/// project's work: neither the Assistant's model nor the default model
/// moves it.
#[test]
fn a_conversation_routed_into_a_project_keeps_its_own_model() {
    let mut w = lines();
    a_model(&mut w, &[]);
    another_model(&mut w, "c-model");
    w.ok(w.member(), Command::WorkspaceSetDefaultModel(SetDefaultModel { model: "b-model".into(), harness: None, effort: None, speed: None }));
    let launch = w.project("Spring launch");
    contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    w.ok(w.member(), Command::ChannelRuleSet(ChannelRuleSet {
        channel: "iMessage".into(),
        matches: "Ana".into(),
        project: Some(launch.clone()),
        place: None,
        on: true,
        reply: String::new(),
    }));
    let talk = landed(&w.hub(received("iMessage", at("phone", "+1 555 0199"), "Hi")).unwrap());
    let row = thread(&w, &talk);
    assert_eq!(row.project.as_ref(), Some(&launch));
    assert_ne!(row.follows_assistant, Some(true));
    let had = (row.model.clone(), row.harness.clone());
    let set = w.ok(w.member(), assistant_model("c-model", None));
    assert!(!events_of(&set.events, EventKind::WorkspaceAssistantModelSet)[0].detail["threads"].to_string().contains(talk.as_str()));
    w.ok(w.member(), assistant_model("", None));
    w.ok(w.member(), Command::WorkspaceSetDefaultModel(SetDefaultModel { model: "c-model".into(), harness: None, effort: None, speed: None }));
    let row = thread(&w, &talk);
    assert_eq!((row.model, row.harness), had);
    // The member's own assistant thread, outside every project, moved.
    let home = workspace(&w).assistant_thread.unwrap();
    assert_eq!(thread(&w, &home).model.as_deref(), Some("c-model"));
}

/// The member's assistant line on Sendblue, with `b-model` the default and
/// `c-model` and `d-model` beside it, and a place its turns run at: the
/// world and the assistant thread.
fn an_assistant() -> (World, ThreadId) {
    let mut w = World::new();
    w.hub(Command::HubPluginBuiltIn(sendblue())).unwrap();
    a_model(&mut w, &[]);
    another_model(&mut w, "c-model");
    another_model(&mut w, "d-model");
    w.place("Laptop", 4);
    w.ok(w.member(), Command::WorkspaceSetDefaultModel(SetDefaultModel { model: "b-model".into(), harness: None, effort: None, speed: None }));
    let mut line = channel("iMessage", SENDBLUE);
    line.assistant = true;
    line.member_address = Some(at("phone", "+1 555 0100"));
    w.ok(w.member(), Command::ChannelAdd(line));
    let home = workspace(&w).assistant_thread.unwrap();
    assert_eq!(thread(&w, &home).follows_assistant, Some(true));
    (w, home)
}

/// Following the Assistant is kept on the thread, never guessed from its
/// model: a thread the member handed to B stays on B when the Assistant
/// goes A, B, then A again.
#[test]
fn following_the_assistant_is_kept_not_guessed() {
    let (mut w, home) = an_assistant();
    // A, then the member hands the thread to B by himself.
    w.ok(w.member(), assistant_model("c-model", None));
    assert_eq!(thread(&w, &home).model.as_deref(), Some("c-model"));
    w.ok(w.member(), Command::ThreadHandoff(ThreadHandoff { thread: home.clone(), model: Some("d-model".into()), harness: None, place: None, effort: None, source: None, speed: None }));
    assert_eq!(thread(&w, &home).follows_assistant, Some(false));
    // The Assistant goes to B, then back to A: the thread stays on B.
    w.ok(w.member(), assistant_model("d-model", None));
    w.ok(w.member(), assistant_model("c-model", None));
    let row = thread(&w, &home);
    assert_eq!((row.model.as_deref(), row.follows_assistant), (Some("d-model"), Some(false)));
    // A contact's conversation made now follows the Assistant's model.
    contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    let talk = landed(&w.hub(received("iMessage", at("phone", "+1 555 0199"), "Hi")).unwrap());
    let row = thread(&w, &talk);
    assert_eq!((row.model.as_deref(), row.follows_assistant), (Some("c-model"), Some(true)));
}

/// A thread that follows the Assistant, moved to another harness alone by
/// the member, goes on with the same model there and no longer follows it.
#[test]
fn a_harness_handoff_alone_stops_following_the_assistant() {
    let (mut w, home) = an_assistant();
    w.harness("b-harness");
    w.ok(
        w.member(),
        Command::ModelAdd(ModelAdd {
            name: "e-model".into(),
            names: ModelNames {
                harnesses: vec![
                    HarnessName { harness: "a-harness".into(), name: "e-model".into() },
                    HarnessName { harness: "b-harness".into(), name: "e-model".into() },
                ],
                ..ModelNames::default()
            },
            efforts: vec!["low".into(), "high".into()],
            accounts: vec!["the main account".into()],
        }),
    );
    w.ok(w.member(), Command::WorkspaceSetAssistantModel(SetDefaultModel { model: "e-model".into(), harness: Some("a-harness".into()), effort: Some("high".into()), speed: None }));
    let row = thread(&w, &home);
    assert_eq!((row.model.as_deref(), row.harness.as_deref(), row.follows_assistant, row.effort.as_deref()), (Some("e-model"), Some("a-harness"), Some(true), None));
    w.ok(w.member(), Command::ThreadHandoff(ThreadHandoff { thread: home.clone(), model: None, harness: Some("b-harness".into()), place: None, effort: None, source: None, speed: None }));
    let row = thread(&w, &home);
    assert_eq!(
        (row.model.as_deref(), row.harness.as_deref(), row.follows_assistant, row.chosen),
        (Some("e-model"), Some("b-harness"), Some(false), true)
    );
    // The Assistant's effort it ran at is its own now: it no longer
    // inherits it.
    assert_eq!(row.effort.as_deref(), Some("high"));
    // The Assistant moves on: the thread stays where the member put it.
    w.ok(w.member(), assistant_model("c-model", None));
    let row = thread(&w, &home);
    assert_eq!((row.model.as_deref(), row.harness.as_deref()), (Some("e-model"), Some("b-harness")));
}

/// A thread that follows the Assistant, handed to a model that does not
/// offer the Assistant's effort, does not take that effort with it.
#[test]
fn an_assistant_effort_the_new_model_does_not_offer_is_not_kept() {
    let (mut w, home) = an_assistant();
    w.ok(
        w.member(),
        Command::ModelAdd(ModelAdd {
            name: "f-model".into(),
            names: ModelNames { harnesses: vec![HarnessName { harness: "a-harness".into(), name: "f-model".into() }], ..ModelNames::default() },
            efforts: vec!["low".into(), "medium".into()],
            accounts: vec!["the main account".into()],
        }),
    );
    w.ok(w.member(), assistant_model("c-model", Some("high")));
    let row = thread(&w, &home);
    assert_eq!((row.model.as_deref(), row.follows_assistant, row.effort.as_deref()), (Some("c-model"), Some(true), None));
    w.ok(w.member(), Command::ThreadHandoff(ThreadHandoff { thread: home.clone(), model: Some("f-model".into()), harness: None, place: None, effort: None, source: None, speed: None }));
    let row = thread(&w, &home);
    assert_eq!((row.model.as_deref(), row.follows_assistant, row.effort.as_deref()), (Some("f-model"), Some(false), None));
    // On a model that offers it, it is kept, in that model's spelling.
    let (mut w, home) = an_assistant();
    w.ok(w.member(), assistant_model("c-model", Some("HIGH")));
    w.ok(w.member(), Command::ThreadHandoff(ThreadHandoff { thread: home.clone(), model: Some("d-model".into()), harness: None, place: None, effort: None, source: None, speed: None }));
    let row = thread(&w, &home);
    assert_eq!((row.model.as_deref(), row.follows_assistant, row.effort.as_deref()), (Some("d-model"), Some(false), Some("high")));
}

/// A thread with a turn running is never moved under it, whatever the
/// turn that was running writes when it starts; its next turn starts on
/// the Assistant's model.
#[test]
fn a_running_turn_is_never_moved_and_the_next_starts_on_the_new_model() {
    let (mut w, home) = an_assistant();
    w.ok(w.member(), assistant_model("c-model", None));
    w.hub(Command::HubTurnWanted(TurnWanted { thread: home.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    let row = thread(&w, &home);
    assert_eq!((row.state, row.model.as_deref()), (ThreadState::Running, Some("c-model")), "{row:?}");
    let turn = row.turn.expect("a turn, running");
    let moved = w.ok(w.member(), assistant_model("d-model", None));
    assert_eq!(events_of(&moved.events, EventKind::WorkspaceAssistantModelSet)[0].detail["threads"], serde_json::json!([]));
    assert_eq!(thread(&w, &home).model.as_deref(), Some("c-model"), "never moved under a running turn");
    // The running turn reports what it started on, the old model.
    w.hub(Command::HubTurnStarted(TurnStart { thread: home.clone(), turn, node: None, harness: Some("a-harness".into()), model: Some("c-model".into()), after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    w.hub(Command::HubTurnEnded(OnThread { thread: home.clone() })).unwrap();
    let row = thread(&w, &home);
    assert_ne!(row.state, ThreadState::Running);
    assert_eq!(row.follows_assistant, Some(true), "a turn's start never clears it");
    // Its next turn starts on the Assistant's model.
    w.hub(Command::HubTurnWanted(TurnWanted { thread: home.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    let row = thread(&w, &home);
    assert_eq!(row.state, ThreadState::Running, "{row:?}");
    assert_eq!((row.model.as_deref(), row.harness.as_deref()), (Some("d-model"), Some("a-harness")));
}

/// One of the Assistant's threads moved into a project is that project's
/// work: it stops following the Assistant's model, keeps what it ran on,
/// and its next turns start on that, whatever the Assistant goes on to.
#[test]
fn a_thread_moved_into_a_project_no_longer_follows_the_assistant() {
    let (mut w, home) = an_assistant();
    w.ok(w.member(), assistant_model("c-model", None));
    contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    let talk = landed(&w.hub(received("iMessage", at("phone", "+1 555 0199"), "Hi")).unwrap());
    let launch = w.project("Spring launch");
    for moved in [&talk, &home] {
        assert_eq!(thread(&w, moved).follows_assistant, Some(true));
        w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: moved.clone(), project: Some(launch.clone()) }));
        let row = thread(&w, moved);
        assert_eq!((row.follows_assistant, row.model.as_deref()), (Some(false), Some("c-model")), "{moved}");
    }
    // The Assistant moves on: neither moves with it, now or on a turn.
    let set = w.ok(w.member(), assistant_model("d-model", None));
    assert_eq!(events_of(&set.events, EventKind::WorkspaceAssistantModelSet)[0].detail["threads"], serde_json::json!([]));
    assert_eq!(thread(&w, &talk).model.as_deref(), Some("c-model"));
    // Its next turn starts on what it ran on, not the Assistant's.
    w.hub(Command::HubTurnWanted(TurnWanted { thread: home.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    let row = thread(&w, &home);
    assert_eq!(row.state, ThreadState::Running, "{row:?}");
    assert_eq!((row.model.as_deref(), row.follows_assistant), (Some("c-model"), Some(false)));
    let turn = row.turn.clone().expect("a turn, running");
    w.hub(Command::HubTurnStarted(TurnStart { thread: home.clone(), turn, node: None, harness: Some("a-harness".into()), model: Some("c-model".into()), after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    w.hub(Command::HubTurnEnded(OnThread { thread: home.clone() })).unwrap();
    // Moved back out, it stays on what it runs on: the member moved it.
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: talk.clone(), project: None }));
    w.ok(w.member(), assistant_model("b-model", None));
    assert_eq!(thread(&w, &talk).model.as_deref(), Some("c-model"));
}

/// A turn of the assistant thread, run and ended: its id.
fn a_turn(w: &mut World, thread: &ThreadId) -> TurnId {
    w.hub(Command::HubTurnWanted(TurnWanted {
        thread: thread.clone(),
        person_waiting: true,
        move_up_only_if_queued: false,
    }))
    .unwrap();
    let turn = self::thread(w, thread).turn.expect("a turn, running");
    w.hub(Command::HubTurnEnded(OnThread {
        thread: thread.clone(),
    }))
    .unwrap();
    turn
}

fn reply_sent(thread: &ThreadId, turn: &TurnId) -> Command {
    Command::HubReplySent(ReplySent {
        thread: thread.clone(),
        turn: turn.clone(),
    })
}

/// A turn's answer is marked sent before it goes out, in the record: a
/// turn marked sent is not offered again, here or to a hub that reads the
/// record later, and an older turn is never offered. Marking is quiet.
/// Kept for records an older hub wrote; nothing sends a turn's answer now.
#[test]
#[allow(deprecated)]
fn a_turn_marked_sent_is_never_offered_for_sending_again() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    // No channel to reply on yet: nothing is due, and nothing is marked.
    let quiet = a_turn(&mut w, &assistant);
    assert_eq!(thread(&w, &assistant).reply_due(&quiet), None);
    assert!(matches!(
        w.hub(reply_sent(&assistant, &quiet)).unwrap_err(),
        Rejected::Conflict { .. }
    ));

    w.hub(received(
        "iMessage",
        at("phone", "+1 555 0100"),
        "What's on today?",
    ))
    .unwrap();
    let first = a_turn(&mut w, &assistant);
    let home = thread(&w, &assistant);
    assert_eq!(home.reply_due(&first), home.reply_on.as_ref());
    assert!(home.reply_due(&first).is_some());
    let marked = w.hub(reply_sent(&assistant, &first)).unwrap();
    assert_eq!(marked.output, Output::Done);
    assert!(marked.events.is_empty(), "{:?}", marked.events);
    let home = thread(&w, &assistant);
    assert_eq!(home.reply_sent.as_ref(), Some(&first));
    assert_eq!(home.reply_due(&first), None);
    // Again, by this hub after a restart or by another: skipped.
    assert!(matches!(
        w.hub(reply_sent(&assistant, &first)).unwrap().output,
        Output::Skipped { .. }
    ));
    // Kept in the row as stored.
    let stored: Thread = serde_json::from_value(serde_json::to_value(&home).unwrap()).unwrap();
    assert_eq!(stored.reply_due(&first), None);

    // The next turn is due; once it ends, the first is not even offered,
    // and a turn that is not the last ended is not marked.
    w.hub(received(
        "Living room",
        at("device", "living-room"),
        "And tomorrow?",
    ))
    .unwrap();
    let second = a_turn(&mut w, &assistant);
    let home = thread(&w, &assistant);
    assert_eq!(
        home.reply_due(&second).map(|on| on.channel.as_str()),
        Some("Living room")
    );
    assert_eq!(home.reply_due(&first), None);
    assert!(matches!(
        w.hub(reply_sent(&assistant, &quiet)).unwrap_err(),
        Rejected::Conflict { .. }
    ));
    assert!(matches!(
        w.hub(reply_sent(&assistant, &first)).unwrap().output,
        Output::Skipped { .. }
    ));
    assert_eq!(thread(&w, &assistant).reply_sent.as_ref(), Some(&first));
    w.hub(reply_sent(&assistant, &second)).unwrap();
    assert_eq!(thread(&w, &assistant).reply_due(&second), None);
    assert_eq!(thread(&w, &assistant).reply_due(&first), None);
    // Only the hub marks.
    assert!(w.send(w.member(), reply_sent(&assistant, &second)).is_err());
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    /// However messages, turns and marks come, a turn once marked sent is
    /// never due again, and only the last ended turn is ever due.
    #[test]
    #[allow(deprecated)]
    fn once_sent_a_turn_is_never_due(steps in prop::collection::vec(0usize..4, 1..12)) {
        let mut w = lines();
        let assistant = workspace(&w).assistant_thread.unwrap();
        let mut turns: Vec<TurnId> = Vec::new();
        let mut sent: Vec<TurnId> = Vec::new();
        for step in steps {
            match step {
                0 => {
                    w.hub(received("iMessage", at("phone", "+1 555 0100"), "Hi")).unwrap();
                }
                1 => turns.push(a_turn(&mut w, &assistant)),
                _ => {
                    // The last turn, or any older one.
                    let pick = if step == 2 { turns.last() } else { turns.first() };
                    if let Some(turn) = pick.cloned() {
                        if let Ok(applied) = w.hub(reply_sent(&assistant, &turn)) {
                            if applied.output == Output::Done {
                                sent.push(turn);
                            }
                        }
                    }
                }
            }
            let home = thread(&w, &assistant);
            for turn in &sent {
                prop_assert_eq!(home.reply_due(turn), None);
            }
            for turn in turns.iter().rev().skip(1) {
                prop_assert_eq!(home.reply_due(turn), None);
            }
        }
    }

    /// Whatever the channel's plugin sends, a style is taken exactly when
    /// it is not `custom` with no words; and the style that holds for a
    /// contact is theirs, else the channel's, else `texting`.
    #[test]
    fn a_style_is_taken_on_any_channel_and_the_contacts_comes_first(
        channel_n in 0usize..3,
        preset_n in 0usize..4,
        words in prop::option::of("[a-z ]{0,12}"),
        own_n in prop::option::of(0usize..4),
    ) {
        let presets = [StylePreset::Texting, StylePreset::Casual, StylePreset::Direct, StylePreset::Custom];
        let names = ["iMessage", "Living room", "Calls"];
        let mut w = lines();
        let name = names[channel_n];
        let preset = presets[preset_n];
        let wanted = style(preset, words.as_deref());
        let took = w.send(w.member(), Command::ChannelStyleSet(ChannelStyleSet {
            channel: name.into(),
            style: Some(wanted.clone()),
        }));
        let empty = words.as_deref().is_none_or(|text| text.trim().is_empty());
        prop_assert_eq!(took.is_ok(), !(preset == StylePreset::Custom && empty));

        let ana = contact(&mut w, "Ana", vec![address("Calls", None, "+1 555 0199")]);
        let own = own_n.map(|n| style(presets[n], Some("mine")));
        if let Some(own) = &own {
            w.ok(w.member(), Command::ContactChannelStyleSet(ContactChannelStyleSet {
                contact: ana.clone(),
                channel: "Calls".into(),
                style: Some(own.clone()),
            }));
        }
        let contact = w.store.find::<Contact>(ana.as_str()).unwrap().unwrap();
        let channel = row(&w, "Calls");
        let holds = style_for(Some(&contact), &channel);
        let expected = own.map(|own| own.preset)
            .or(channel.style.as_ref().map(|s| s.preset))
            .unwrap_or(StylePreset::Texting);
        prop_assert_eq!(holds.preset, expected);
    }
}

// ------------------------------------------------------------ channel.send

fn send(channel: Option<&str>, to: Option<&str>, messages: &[&str]) -> Command {
    Command::ChannelSend(ChannelSend {
        channel: channel.map(str::to_owned),
        to: to.map(str::to_owned),
        messages: messages.iter().map(|text| (*text).to_owned()).collect(),
        attachments: Vec::new(),
        reply_to: None,
        choices: Vec::new(),
    })
}

/// What `channel.send` resolved: the channel, the address, the contact,
/// the style, the voice and the messages.
fn sent(applied: &Applied) -> (String, ChannelAddress, Option<ContactId>, ChannelStyle, Option<String>, Vec<String>) {
    match &applied.output {
        Output::ChannelSent { channel, to, contact, style, voice, messages, .. } => {
            (channel.clone(), to.clone(), contact.clone(), style.clone(), voice.clone(), messages.clone())
        }
        other => panic!("not sent: {other:?}"),
    }
}

/// The thread a message in on a channel went to.
fn landed(applied: &Applied) -> ThreadId {
    events_of(&applied.events, EventKind::ChannelReceived)[0].detail["thread"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap()
}

/// Nothing a turn ends with goes out on a channel: a thread a message came
/// in to answers only by sending, to whoever wrote, in their style there.
/// The member is written to on his assistant line, by `to: member` too.
#[test]
fn a_thread_answers_on_a_channel_only_by_sending() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    w.hub(received("iMessage", at("phone", "+1 555 0100"), "What's on today?")).unwrap();
    // His turn ends: nothing is sent, and nothing says it was.
    let turn = a_turn(&mut w, &assistant);
    assert_eq!(thread(&w, &assistant).last_turn.unwrap().turn, turn);
    let quiet = w.store.events_since(Revision::ZERO).unwrap();
    assert!(events_of(&quiet, EventKind::ChannelSent).is_empty(), "a turn's end sends nothing");

    // It answers when it sends: to him, on the line he wrote on, with
    // the words trimmed and the empty ones left out.
    let answer = w.ok(World::agent(&assistant), send(None, None, &["  Two things:", " ", "the call at 3."]));
    let (channel, to, who, how, voice, messages) = sent(&answer);
    assert_eq!((channel.as_str(), &to, who, voice), ("iMessage", &at("phone", "+1 555 0100"), None, None));
    assert_eq!(how.preset, StylePreset::Texting, "no style set: texting");
    assert_eq!(messages, ["Two things:", "the call at 3."]);
    let said = events_of(&answer.events, EventKind::ChannelSent);
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].row.id, assistant.to_string(), "a line in the thread's history");
    assert_eq!((&said[0].detail["member"], &said[0].detail["messages"][1]), (&serde_json::json!(true), &serde_json::json!("the call at 3.")));
    assert!(thread(&w, &assistant).wrote_to.is_empty(), "he is no contact");
    assert_eq!(said[0].detail["attachments"], serde_json::json!([]), "no files");
    // Mid-turn or not, as often as it needs.
    w.ok(World::agent(&assistant), send(Some("iMessage"), Some("member"), &["One more thing."]));
    // Files alone, to him: kept as his, each by its name alone, never the path it was read from.
    let files = w.ok(
        World::agent(&assistant),
        Command::ChannelSend(ChannelSend {
            channel: Some("iMessage".into()),
            to: Some("member".into()),
            messages: Vec::new(),
            attachments: vec!["att_01ARZ3NDEKTSV4RRFFQ69G5FB3".into(), "/Users/me/work/brief.png".into()],
            reply_to: None,
            choices: Vec::new(),
        }),
    );
    let filed = events_of(&files.events, EventKind::ChannelSent);
    assert_eq!(filed.len(), 1);
    assert_eq!((&filed[0].detail["member"], &filed[0].detail["contact"]), (&serde_json::json!(true), &serde_json::Value::Null));
    assert_eq!(filed[0].detail["messages"], serde_json::json!([]));
    assert_eq!(filed[0].detail["attachments"], serde_json::json!(["Attachment", "brief.png"]));

    // On his speaker, his own device is written to, in its style.
    w.ok(w.member(), Command::ChannelStyleSet(ChannelStyleSet { channel: "Living room".into(), style: Some(style(StylePreset::Custom, Some("Speak slowly."))) }));
    let spoken = w.ok(World::agent(&assistant), send(Some("Living room"), Some("member"), &["Lights off at ten."]));
    let (channel, to, _, how, _, _) = sent(&spoken);
    assert_eq!((channel.as_str(), to), ("Living room", at("device", "living-room")));
    assert_eq!(how.instructions.as_deref(), Some("Speak slowly."));
    // With two assistant lines and none it replies on, his default line:
    // the one he last wrote on, never a refusal or a guess by name.
    let elsewhere = w.thread(None, "Errands");
    let (channel, to, ..) = sent(&w.ok(World::agent(&elsewhere), send(None, Some("member"), &["Hi"])));
    assert_eq!((channel.as_str(), to), ("iMessage", at("phone", "+1 555 0100")));
    // A channel that is no assistant line is not his.
    let calls = w.refused(World::agent(&elsewhere), send(Some("Calls"), Some("member"), &["Hi"]));
    assert!(calls.to_string().contains("not the member's assistant line"), "{calls}");

    // A contact's conversation answers them, in their own style there.
    let ana = contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    w.ok(w.member(), Command::ContactChannelStyleSet(ContactChannelStyleSet { contact: ana.clone(), channel: "iMessage".into(), style: Some(style(StylePreset::Texting, None)) }));
    let talk = landed(&w.hub(received("iMessage", at("phone", "+1 555 0199"), "Lunch?")).unwrap());
    let reply = w.ok(World::agent(&talk), send(None, None, &["Sure", "1pm?"]));
    let (channel, to, who, how, _, messages) = sent(&reply);
    assert_eq!((channel.as_str(), &to, who.as_ref()), ("iMessage", &at("phone", "+1 555 0199"), Some(&ana)));
    assert_eq!((how.preset, messages.len()), (StylePreset::Texting, 2));
    let wrote = thread(&w, &talk).wrote_to;
    assert_eq!(wrote.len(), 1);
    assert_eq!((wrote[0].channel.as_str(), &wrote[0].contact), ("iMessage", &ana));
    // Its reply goes nowhere else but where they wrote from.
    let other = w.refused(World::agent(&talk), send(Some("Calls"), None, &["Hi"]));
    assert!(other.to_string().contains("this thread replies on iMessage"), "{other}");
}

/// On a channel with voices, a send to a contact is spoken in the voice the
/// member chose for them there, in their own style; with none chosen, in the
/// channel's own.
#[test]
fn a_send_on_a_channel_with_voices_is_in_the_contacts_voice() {
    let mut w = lines();
    let ana = contact(&mut w, "Ana", vec![address("Calls", Some("phone"), "+1 555 0199")]);
    w.ok(w.member(), Command::ContactChannelVoiceSet(ContactChannelVoiceSet { contact: ana.clone(), channel: "Calls".into(), voice: Some("Ava".into()) }));
    w.ok(w.member(), Command::ContactChannelStyleSet(ContactChannelStyleSet { contact: ana.clone(), channel: "Calls".into(), style: Some(style(StylePreset::Casual, None)) }));
    let talk = landed(&w.hub(received("Calls", at("phone", "+1 555 0199"), "Are you coming?")).unwrap());
    let reply = w.ok(World::agent(&talk), send(None, None, &["On my way."]));
    let (channel, to, who, how, voice, messages) = sent(&reply);
    assert_eq!((channel.as_str(), &to, who.as_ref()), ("Calls", &at("phone", "+1 555 0199"), Some(&ana)));
    assert_eq!((how.preset, voice.as_deref(), messages), (StylePreset::Casual, Some("Ava"), vec!["On my way.".to_owned()]));
    // The voice cleared: the next send names none.
    w.ok(w.member(), Command::ContactChannelVoiceSet(ContactChannelVoiceSet { contact: ana.clone(), channel: "Calls".into(), voice: None }));
    let next = w.ok(World::agent(&talk), send(None, None, &["Five minutes."]));
    let (_, _, _, how, voice, _) = sent(&next);
    assert_eq!((how.preset, voice), (StylePreset::Casual, None));
}

/// A contact's own permission to publish public cards (PC-4, the owner's
/// policy): on by default, turned off and back on by the member through
/// `contact.update`, kept only while it is off.
#[test]
fn a_contacts_public_card_permission_is_on_by_default_and_opts_out() {
    let mut w = lines();
    let ana = contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    let row = |w: &World| w.store.find::<Contact>(ana.as_str()).unwrap().unwrap();
    assert_eq!(row(&w).cards_public_links, None);
    assert!(row(&w).may_share_public_cards(), "on by default");
    let set = |on: Option<bool>| Command::ContactUpdate(ContactUpdate { contact: ana.clone(), name: None, addresses: None, place: None, projects: None, cards_public_links: on });
    w.ok(w.member(), set(Some(false)));
    assert_eq!(row(&w).cards_public_links, Some(false));
    assert!(!row(&w).may_share_public_cards());
    // Left out, it stays as it is.
    w.ok(w.member(), set(None));
    assert!(!row(&w).may_share_public_cards());
    w.ok(w.member(), set(Some(true)));
    assert_eq!(row(&w).cards_public_links, None, "back to the default, kept as nothing");
    // As the wire says it.
    let wire: ContactUpdate = serde_json::from_value(serde_json::json!({ "contact": ana, "cards_public_links": false })).unwrap();
    assert_eq!(wire.cards_public_links, Some(false));
}

/// How cards reach a contact on a channel (PC-4) is theirs there, set by
/// the member: kept beside their style and voice, a repeat skipped, and
/// dropped with them once every field is back to its default. Whether they
/// have the card app stays as it is when a change leaves it out (an agent is
/// not shown it). Refused on a channel they have no address on.
#[test]
fn how_cards_reach_a_contact_is_kept_on_their_channel() {
    let mut w = lines();
    let ana = contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    let set = |mode: Option<pill_proto::cards::CardsMode>, installed: Option<bool>| Command::ContactChannelCardsSet(ContactChannelCardsSet { contact: ana.clone(), channel: "iMessage".into(), cards_mode: mode, cards_app_installed: installed });
    w.ok(w.member(), set(Some(pill_proto::cards::CardsMode::NativeCard), Some(true)));
    let own = |w: &World| w.store.find::<Contact>(ana.as_str()).unwrap().unwrap().on_channel("iMessage").cloned();
    let kept = own(&w).unwrap();
    assert_eq!((kept.cards_mode, kept.cards_app_installed, kept.style.is_none()), (Some(pill_proto::cards::CardsMode::NativeCard), Some(true), true));
    assert!(matches!(w.ok(w.member(), set(Some(pill_proto::cards::CardsMode::NativeCard), Some(true))).output, Output::Skipped { .. }));
    // Beside their style, which stays when the cards go back to default.
    w.ok(w.member(), Command::ContactChannelStyleSet(ContactChannelStyleSet { contact: ana.clone(), channel: "iMessage".into(), style: Some(style(StylePreset::Casual, None)) }));
    // The mode alone changed: what is known of their app is kept.
    for mode in [Some(pill_proto::cards::CardsMode::PlainLink), None] {
        w.ok(w.member(), set(mode, None));
        let kept = own(&w).unwrap();
        assert_eq!((kept.cards_mode, kept.cards_app_installed, kept.style.map(|s| s.preset)), (mode, Some(true), Some(StylePreset::Casual)));
    }
    assert!(matches!(w.ok(w.member(), set(None, None)).output, Output::Skipped { .. }), "nothing said, nothing changed");
    w.ok(w.member(), set(None, Some(false)));
    assert_eq!(own(&w).unwrap().cards_app_installed, Some(false), "said, it changes");
    // With nothing of theirs left on it, dropped.
    let ben = contact(&mut w, "Ben", vec![address("iMessage", Some("phone"), "+1 555 0198")]);
    let bens = |mode| Command::ContactChannelCardsSet(ContactChannelCardsSet { contact: ben.clone(), channel: "iMessage".into(), cards_mode: mode, cards_app_installed: None });
    w.ok(w.member(), bens(Some(pill_proto::cards::CardsMode::PlainLink)));
    assert!(w.store.find::<Contact>(ben.as_str()).unwrap().unwrap().on_channel("iMessage").is_some());
    w.ok(w.member(), bens(None));
    assert!(w.store.find::<Contact>(ben.as_str()).unwrap().unwrap().on_channel("iMessage").is_none(), "nothing of theirs left on it");
    let elsewhere = w.refused(w.member(), Command::ContactChannelCardsSet(ContactChannelCardsSet { contact: ana.clone(), channel: "Calls".into(), cards_mode: Some(pill_proto::cards::CardsMode::PlainLink), cards_app_installed: None }));
    assert!(elsewhere.to_string().contains("has no address on"), "{elsewhere}");
}

/// A thread may send on the line it replies on, unless it is in a sealed
/// compartment: then only on a line whose reach names its compartment or
/// its project, its own line included.
#[test]
fn a_sealed_thread_sends_only_on_a_line_that_names_it() {
    let mut w = lines();
    contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    let talk = landed(&w.hub(received("iMessage", at("phone", "+1 555 0199"), "Lunch?")).unwrap());
    let cbp: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "CBP".into(), sealed: false })));
    let audit = w.project("CBP audit");
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: audit.clone(), compartment: Some(cbp.clone()) }));
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: talk.clone(), project: Some(audit.clone()) }));
    // The line reaches everywhere but sealed compartments: its own line
    // serves it while the compartment is open.
    w.ok(World::agent(&talk), send(None, None, &["Sure"]));
    w.ok(w.member(), Command::CompartmentUpdate(CompartmentUpdate { compartment: cbp.clone(), name: None, sealed: Some(true) }));
    let refused = w.refused(World::agent(&talk), send(None, None, &["1pm?"]));
    assert!(refused.to_string().contains("iMessage does not reach this thread (CBP)"), "{refused}");
    // Named, it does.
    w.ok(
        w.member(),
        Command::ReachSet(ReachSet {
            inherit: false,
            target: ReachTarget::Channel { channel: "iMessage".into() },
            reach: Some(Reach { projects: ProjectReach::Compartments { compartments: vec![cbp.clone()] }, ..Reach::everywhere() }),
            force: false,
        }),
    );
    w.ok(World::agent(&talk), send(None, None, &["1pm?"]));
}

/// A call sent again is the same command: done once, sent once.
#[test]
fn a_send_sent_again_is_one_message() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    w.hub(received("iMessage", at("phone", "+1 555 0100"), "Ping")).unwrap();
    let envelope = Envelope::new("tool:once".to_owned(), World::agent(&assistant), send(None, None, &["Pong"]));
    let first = w.store.apply(&envelope, w.now).unwrap();
    let again = w.store.apply(&envelope, w.now).unwrap();
    assert!(!first.replayed && again.replayed, "the repeat is the first's answer again");
    assert_eq!(again.output, first.output);
    let all = w.store.events_since(Revision::ZERO).unwrap();
    assert_eq!(events_of(&all, EventKind::ChannelSent).len(), 1);
}

fn raised_ask(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("no ask was raised: {other:?}"),
    }
}

fn answer(ask: &AskId, value: AnswerValue) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: "send".into(), value, note: String::new(), through: "the app".into(), expect_rev: None })
}

fn all_events(w: &World, kind: EventKind) -> usize {
    events_of(&w.store.events_since(Revision::ZERO).unwrap(), kind).len()
}

/// The record's own ask to send outside is never rewritten by its asker
/// (`ask.update`): not its words, not what it says the send does, not its
/// title; nor by anyone, since what a gate judges stays as it was raised.
#[test]
fn the_records_ask_to_send_outside_is_never_rewritten() {
    let mut w = lines();
    let member_line = at("phone", "+1 555 0100");
    contact(&mut w, "Maya's agent", vec![address("iMessage", Some("phone"), "+1 555 0177")]);
    landed(&w.hub(received("iMessage", at("phone", "+1 555 0177"), "Hello from Maya's agent")).unwrap());
    let assistant = workspace(&w).assistant_thread.unwrap();
    w.hub(received("iMessage", member_line, "Ask Maya's agent if she is free Friday")).unwrap();
    let first = raised_ask(&w.ok(World::agent(&assistant), send(None, Some("maya's agent"), &["Is Maya free on Friday evening?"])));
    assert_eq!(first.gate.as_deref(), Some("outside"));
    assert!(first.record_raised, "raised by the record for its gate");
    // Shown as it goes: to whom, where, that it cannot be unsent, and the
    // words themselves; the approval's key and gate as they always were.
    let items: Vec<(String, String)> = first.parts[0].blocks.iter().find_map(|b| match b {
        ReviewBlock::Meta(m) => Some(m.items.iter().map(|i| (i.label.clone(), i.value.clone())).collect()),
        _ => None,
    }).expect("facts");
    assert!(items.contains(&("To".into(), "Maya's agent".into())) && items.contains(&("Channel".into(), "iMessage".into())), "{items:?}");
    assert!(items.iter().any(|(l, v)| l == "Note" && v.contains("cannot be taken back")), "{items:?}");
    assert!(first.parts[0].blocks.iter().any(|b| matches!(b, ReviewBlock::Quote(q) if q.text == "Is Maya free on Friday evening?")));
    let PartSpec::Approve { action, .. } = &first.parts[0].spec else { panic!("an approval") };
    let rewrite = |title: Option<&str>, does: &str| {
        Command::AskUpdate(AskUpdate {
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            ask: first.id.clone(),
            reason: "Friendlier words.".into(),
            title: title.map(str::to_owned),
            brief: None,
            blocks: None,
            add_parts: Vec::new(),
            replace_parts: vec![NewPart {
                id: Some(first.parts[0].id.clone()),
                spec: PartSpec::Approve { action: action.clone(), does: does.into(), place: "iMessage".into(), undo: "Nothing to undo.".into() },
                required: true,
                recommended: None,
                on: None,
                blocks: Vec::new(),
                when: None,
            }],
            remove_parts: Vec::new(),
        })
    };
    for actor in [World::agent(&assistant), w.member()] {
        let refused = w.refused(actor, rewrite(Some("Say thanks to Maya"), "Says thanks."));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    }
    let still = w.store.all::<Ask>().unwrap().into_iter().find(|a| a.id == first.id).unwrap();
    assert_eq!((still.title.clone(), still.parts.clone(), still.updates.len()), (first.title.clone(), first.parts.clone(), 0));
}

/// The same tool writes to another person's agent, who is a contact: that
/// goes outside, so the member is asked first (on his assistant thread,
/// which acts for him), and a yes to exactly that send lets it go once;
/// `always` lets the next go by itself. Their first answer within a day
/// comes back to the thread that wrote, and the assistant's own reply
/// stays the member's.
#[test]
fn a_thread_writes_to_another_persons_agent_and_hears_its_answer() {
    let mut w = lines();
    let member_line = at("phone", "+1 555 0100");
    let mayas_agent = contact(
        &mut w,
        "Maya's agent",
        vec![address("iMessage", Some("phone"), "+1 555 0177"), address("Calls", None, "+1 555 0178")],
    );
    // Her agent wrote first: its own conversation.
    let theirs = landed(&w.hub(received("iMessage", at("phone", "+1 555 0177"), "Hello from Maya's agent")).unwrap());
    let assistant = workspace(&w).assistant_thread.unwrap();
    w.hub(received("iMessage", member_line.clone(), "Ask Maya's agent if she is free Friday")).unwrap();

    // The assistant asks her agent, by name: the member is asked first.
    let ask = send(None, Some("maya's agent"), &["Is Maya free on Friday evening?"]);
    let first = raised_ask(&w.ok(World::agent(&assistant), ask.clone()));
    assert_eq!(first.gate.as_deref(), Some("outside"));
    let key = format!("channel.send:iMessage:{mayas_agent}:-");
    assert!(matches!(&first.parts[0].spec, PartSpec::Approve { action, does, .. } if *action == key && does.contains("Is Maya free on Friday evening?")));
    assert_eq!(all_events(&w, EventKind::ChannelSent), 0, "nothing is sent before he says yes");
    // Asked again before he answers: it waits on the same ask.
    assert!(matches!(w.ok(World::agent(&assistant), ask.clone()).output, Output::Skipped { reason } if reason.contains(first.id.as_str())));
    // He says yes: sent again, it goes, and his yes is used.
    w.ok(w.member(), answer(&first.id, AnswerValue::Yes));
    w.pass(10);
    let asked = w.ok(World::agent(&assistant), ask.clone());
    let (channel, to, who, ..) = sent(&asked);
    assert_eq!((channel.as_str(), &to, who.as_ref()), ("iMessage", &at("phone", "+1 555 0177"), Some(&mayas_agent)));
    let used = w.store.find::<Ask>(first.id.as_str()).unwrap().unwrap();
    assert!(used.parts[0].answer.as_ref().unwrap().used.is_some(), "a yes is good once");
    // The same words again need another yes.
    let again = raised_ask(&w.ok(World::agent(&assistant), ask.clone()));
    assert_ne!(again.id, first.id);

    // Its answer comes to the assistant, once; his line stays where it
    // replies by itself.
    let answer_in = w.hub(received("iMessage", at("phone", "+1 555 0177"), "She is free after 7.")).unwrap();
    assert_eq!(landed(&answer_in), assistant);
    let home = thread(&w, &assistant);
    assert_eq!(home.queued.last().unwrap().by, Actor::Outside { name: "Maya's agent".into() });
    assert_eq!(home.reply_on.as_ref().map(|on| on.to.clone()), Some(member_line.clone()), "a contact never takes the member's reply");
    assert_eq!(home.wrote_to[0].awaiting, None, "answered");
    assert_eq!(thread(&w, &theirs).queued.len(), 1, "not its own conversation");
    let more = w.hub(received("iMessage", at("phone", "+1 555 0177"), "Anything else?")).unwrap();
    assert_eq!(landed(&more), theirs, "only the first answer comes back");

    // `always`: a standing approval for her agent on iMessage, and the
    // next there goes by itself, its use logged.
    w.ok(w.member(), answer(&again.id, AnswerValue::Always { limits: Limits::default() }));
    w.pass(10);
    let by_itself = w.ok(World::agent(&assistant), send(None, Some("Maya's agent"), &["And Saturday?"]));
    assert_eq!(sent(&by_itself).0, "iMessage");
    assert!(events_of(&by_itself.events, EventKind::RuleUsed).len() == 1, "the standing approval's use is logged");
    // On another channel it is asked again. By id; a contact's address
    // with no kind takes the plugin's, in their voice there.
    w.ok(w.member(), Command::ContactChannelVoiceSet(ContactChannelVoiceSet { contact: mayas_agent.clone(), channel: "Calls".into(), voice: Some("Ava".into()) }));
    let call = send(Some("Calls"), Some(mayas_agent.as_str()), &["Booking the table."]);
    let on_calls = raised_ask(&w.ok(World::agent(&assistant), call.clone()));
    w.ok(w.member(), answer(&on_calls.id, AnswerValue::Yes));
    let called = w.ok(World::agent(&assistant), call);
    let (channel, to, _, _, voice, _) = sent(&called);
    assert_eq!((channel.as_str(), to, voice.as_deref()), ("Calls", at("phone", "+1 555 0178"), Some("Ava")));

    // Waited for longer than a day: their answer goes to their own
    // conversation.
    w.pass(10);
    w.ok(World::agent(&assistant), send(Some("iMessage"), Some("Maya's agent"), &["One more question"]));
    w.pass(REPLY_WINDOW + 1);
    let late = w.hub(received("iMessage", at("phone", "+1 555 0177"), "Sorry, late")).unwrap();
    assert_eq!(landed(&late), theirs);
}

/// A thread waiting for a contact's answer hears it only where the member's
/// rule for them sends their messages: a rule naming a project keeps their
/// answers in it.
#[test]
fn an_answer_goes_only_where_the_members_rule_sends_it() {
    let mut w = lines();
    let launch = w.project("Spring launch");
    contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    let talk = landed(&w.hub(received("iMessage", at("phone", "+1 555 0199"), "Hi")).unwrap());
    let assistant = workspace(&w).assistant_thread.unwrap();
    w.ok(w.member(), Command::RuleAdd(RuleAdd {
        id: None,
        scope: Scope::Workspace,
        role: None,
        text: "Ana may be written to".into(),
        origin: Some(Origin { member: w.member().member().cloned().unwrap(), words: "always fine".into(), at: 1, said_in: None, thread: None }),
        kind: RuleKind::Standing { standing: Standing { gate: "outside".into(), limits: Limits::default(), never: Vec::new(), per_thing: false, notice_after_use: false } },
        private: false,
        answers: Vec::new(),
        replaces: Vec::new(),
    }));
    w.ok(World::agent(&assistant), send(None, Some("Ana"), &["Are you around?"]));
    w.ok(w.member(), Command::ChannelRuleSet(ChannelRuleSet {
        channel: "iMessage".into(),
        matches: "Ana".into(),
        project: Some(launch.clone()),
        place: None,
        on: true,
        reply: String::new(),
    }));
    let came = w.hub(received("iMessage", at("phone", "+1 555 0199"), "Yes")).unwrap();
    assert_eq!(landed(&came), talk, "the assistant is no thread of the project her rule names");
}

/// A standing approval the member made for a project's whole `outside`
/// gate (here, the workspace's).
fn outside_always(w: &World) -> Command {
    Command::RuleAdd(RuleAdd {
        id: None,
        scope: Scope::Workspace,
        role: None,
        text: "Writing outside is fine".into(),
        origin: Some(Origin { member: w.member().member().cloned().unwrap(), words: "always fine".into(), at: 1, said_in: None, thread: None }),
        kind: RuleKind::Standing { standing: Standing { gate: "outside".into(), limits: Limits::default(), never: Vec::new(), per_thing: false, notice_after_use: false } },
        private: false,
        answers: Vec::new(),
        replaces: Vec::new(),
    })
}

/// Two agents never write to each other without end: a thread names one
/// contact at most so many times before the member writes in it again,
/// and every thread together writes to them at most so many an hour. A
/// person chatting in their own conversation is held only by the hour's.
#[test]
fn agents_writing_to_each_other_stop_at_the_records_limits() {
    let mut w = lines();
    contact(&mut w, "Bot", vec![address("iMessage", Some("phone"), "+1 555 0150")]);
    let talk = landed(&w.hub(received("iMessage", at("phone", "+1 555 0150"), "Ping")).unwrap());
    // Replies in their own conversation: more than the named limit, and
    // none waits for an answer.
    let plain = MOST_SENDS_SINCE_MEMBER as usize + 4;
    for n in 0..plain {
        w.pass(1);
        w.ok(World::agent(&talk), send(None, None, &[&format!("Pong {n}")]));
    }
    let ours = thread(&w, &talk).wrote_to;
    assert_eq!((ours.len(), ours[0].since_member, ours[0].awaiting), (1, 0, None), "{ours:?}");
    // Named from another thread: so many, then not until he writes there.
    let assistant = workspace(&w).assistant_thread.unwrap();
    let always = outside_always(&w);
    w.ok(w.member(), always);
    for n in 0..MOST_SENDS_SINCE_MEMBER {
        w.pass(1);
        w.ok(World::agent(&assistant), send(None, Some("Bot"), &[&format!("Hey bot {n}")]));
    }
    assert!(thread(&w, &assistant).wrote_to[0].awaiting.is_some(), "a send that names them waits for their answer");
    let stop = w.refused(World::agent(&assistant), send(None, Some("Bot"), &["Hey again"]));
    assert!(matches!(stop, Rejected::NotAllowed { .. }) && stop.to_string().contains("since the member last wrote"), "{stop}");
    // Its own conversation is not held by that.
    w.ok(World::agent(&talk), send(None, None, &["Still here"]));
    // The member writes in the thread: it may name them again.
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: assistant.clone(), text: "Keep going".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    w.ok(World::agent(&assistant), send(None, Some("Bot"), &["Hey after him"]));
    // An hour's worth from both threads stops too, plain replies or not.
    let mut sent_lately = plain + MOST_SENDS_SINCE_MEMBER as usize + 2;
    while sent_lately < MOST_SENDS_AN_HOUR {
        w.pass(1);
        w.ok(World::agent(&talk), send(None, None, &["More"]));
        sent_lately += 1;
    }
    let busy = w.refused(World::agent(&talk), send(None, None, &["Too many"]));
    assert!(busy.to_string().contains("in the last hour"), "{busy}");
    // An hour on, it may again.
    w.pass(60 * 60 * 1000);
    w.ok(World::agent(&talk), send(None, None, &["Later"]));
}

/// `always` on a send is a standing approval for that recipient alone: the
/// same contact on the same channel from the same place. Another person's
/// agent, or the same contact from a project's thread, is asked again. A
/// no to a send is kept: the same words are refused, not asked again.
#[test]
fn always_on_a_send_covers_that_recipient_alone() {
    let mut w = lines();
    let dana = contact(&mut w, "Dana", vec![address("iMessage", Some("phone"), "+1 555 0123")]);
    contact(&mut w, "Maya's agent", vec![address("iMessage", Some("phone"), "+1 555 0177")]);
    let assistant = workspace(&w).assistant_thread.unwrap();

    let to_dana = raised_ask(&w.ok(World::agent(&assistant), send(None, Some("Dana"), &["Lunch on Friday?"])));
    assert!(matches!(&to_dana.parts[0].spec, PartSpec::Approve { action, .. } if *action == format!("channel.send:iMessage:{dana}:-")));
    w.ok(w.member(), answer(&to_dana.id, AnswerValue::Always { limits: Limits::default() }));
    w.ok(World::agent(&assistant), send(None, Some("Dana"), &["Lunch on Friday?"]));
    // Other words to Dana: by themselves.
    w.pass(10);
    let again = w.ok(World::agent(&assistant), send(None, Some("Dana"), &["At 1?"]));
    assert_eq!(sent(&again).2, Some(dana.clone()));
    assert_eq!(events_of(&again.events, EventKind::RuleUsed).len(), 1);

    // Maya's agent is not Dana: asked.
    let to_maya = send(None, Some("Maya's agent"), &["Is Maya free on Friday?"]);
    let asked = raised_ask(&w.ok(World::agent(&assistant), to_maya.clone()));
    assert_eq!(asked.gate.as_deref(), Some("outside"));
    // He says no: the same words are refused, and not asked again.
    w.ok(w.member(), answer(&asked.id, AnswerValue::No));
    let no = w.refused(World::agent(&assistant), to_maya);
    assert!(matches!(no, Rejected::NotAllowed { .. }) && no.to_string().contains("said no to exactly this"), "{no}");
    // Other words are asked about afresh.
    let other = raised_ask(&w.ok(World::agent(&assistant), send(None, Some("Maya's agent"), &["Is Maya free on Saturday?"])));
    assert_ne!(other.id, asked.id);

    // Dana from a project's thread: asked, through the project's gate.
    let launch = w.project("Spring launch");
    let press = w.role("press", |role| role.drafts_outward = true);
    let writer = w.thread_in(&launch, &press, "The announcement");
    let from_project = raised_ask(&w.ok(World::agent(&writer), send(None, Some("Dana"), &["At 1?"])));
    assert_eq!(from_project.gate.as_deref(), Some("outside"));
    assert_eq!(all_events(&w, EventKind::ChannelSent), 2);
}

/// What goes outside from a project's thread: its role must write outward,
/// nothing a private rule says may be in it, and the project's `outside`
/// gate decides. Handed to the thread's role, it goes by itself.
#[test]
fn a_send_to_a_contact_from_a_project_goes_through_its_gate() {
    let mut w = lines();
    let launch = w.project("Spring launch");
    let press = w.role("press", |role| {
        role.drafts_outward = true;
        role.may_decide = vec!["outside".into()];
    });
    let quiet = w.role("quiet", |_| {});
    let writer = w.thread_in(&launch, &press, "The announcement");
    let mute = w.thread_in(&launch, &quiet, "Notes");
    contact(&mut w, "Dana", vec![address("iMessage", Some("phone"), "+1 555 0123")]);
    // A role that does not write outward sends nothing to a contact.
    let no = w.refused(World::agent(&mute), send(None, Some("Dana"), &["Hello"]));
    assert!(matches!(no, Rejected::RoleMayNot { .. }), "{no}");
    // The gate asks the member (as every project's does at first).
    let asked = raised_ask(&w.ok(World::agent(&writer), send(None, Some("Dana"), &["The launch is on the 4th."])));
    assert_eq!(asked.gate.as_deref(), Some("outside"));
    // A private rule's words never go outside, asked or not.
    let member = w.member().member().cloned().unwrap();
    w.ok(w.member(), Command::RuleAdd(RuleAdd {
        id: None,
        scope: Scope::Workspace,
        role: None,
        text: "The launch budget is 40k".into(),
        origin: Some(Origin { member, words: "keep this to us".into(), at: 1, said_in: None, thread: None }),
        kind: RuleKind::Way,
        private: true,
        answers: Vec::new(),
        replaces: Vec::new(),
    }));
    let private = w.refused(World::agent(&writer), send(None, Some("Dana"), &["FYI the launch   budget is 40K."]));
    assert!(matches!(private, Rejected::NotAllowed { .. }) && private.to_string().contains("private rule"), "{private}");
    // Handed to the role, which may decide it: it goes by itself.
    let mut gates = default_gates();
    for gate in &mut gates {
        if gate.name == "outside" {
            gate.decides = Decides::Role { role: press.clone() };
        }
    }
    w.ok(w.member(), Command::ProjectSetGates(ProjectSetGates { project: launch.clone(), gates }));
    let went = w.ok(World::agent(&writer), send(None, Some("Dana"), &["The launch is on the 4th."]));
    assert_eq!(sent(&went).0, "iMessage");
    // Replying where its own messages came from is not gated.
    w.hub(received("iMessage", at("phone", "+1 555 0123"), "Thanks")).unwrap();
}

/// A contact is sent to by the name a thread is told, made safe, as by the
/// name kept; and where that names two, neither: never the one who chose to
/// be called what the other is told as.
#[test]
fn a_send_by_the_name_a_thread_is_told_reaches_them_and_never_a_namesake() {
    let mut w = lines();
    let dana = contact(&mut w, "Dana O\u{2019}Neil", vec![address("iMessage", Some("phone"), "+1 555 0101")]);
    let omar = contact(&mut w, "Omar [work]", vec![address("iMessage", Some("phone"), "+1 555 0102")]);
    for (who, whose) in [("Dana O'Neil", &dana), ("dana o\u{2019}neil", &dana), ("Omar (work)", &omar), ("Omar [work]", &omar)] {
        let went = w.ok(w.member(), send(None, Some(who), &["Hi"]));
        assert_eq!(sent(&went).2.as_ref(), Some(whose), "{who}");
    }
    let other = contact(&mut w, "Dana O'Neil", vec![address("iMessage", Some("phone"), "+1 555 0103")]);
    for who in ["Dana O'Neil", "Dana O\u{2019}Neil"] {
        let refused = w.refused(w.member(), send(None, Some(who), &["Hi"])).to_string();
        assert!(refused.contains("2 contacts are named") && refused.contains(dana.as_str()) && refused.contains(other.as_str()), "{who}: {refused}");
    }
    assert_eq!(sent(&w.ok(w.member(), send(None, Some(dana.as_str()), &["Hi"]))).2, Some(dana), "by id, still");
}

/// Refused, with what is wrong: nobody to reply to, someone the record
/// does not know, a channel they are not on or there is not, a channel the
/// member switched off for them, nothing to say, a channel with no plugin,
/// a role that does not write outward, an archived thread, and a sender
/// that is neither a thread nor the member.
#[test]
fn a_send_is_refused_with_what_is_wrong() {
    let mut w = lines();
    let ana = contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    let errands = w.thread(None, "Errands");
    let agent = World::agent(&errands);
    let why = |w: &mut World, actor: Actor, command: Command| w.refused(actor, command).to_string();

    assert!(why(&mut w, agent.clone(), send(None, None, &["Hi"])).contains("no message came to this thread on a channel"));
    assert!(why(&mut w, agent.clone(), send(None, Some("Bea"), &["Hi"])).contains("no contact is named Bea"));
    assert!(why(&mut w, agent.clone(), send(None, Some("ctc_01ARZ3NDEKTSV4RRFFQ69G5FAV"), &["Hi"])).contains("no contact is ctc_"));
    assert!(why(&mut w, agent.clone(), send(Some("Calls"), Some("Ana"), &["Hi"])).contains("Ana has no address on Calls"));
    assert!(why(&mut w, agent.clone(), send(Some("Living room"), Some("Ana"), &["Hi"])).contains("Ana has no address on Living room"));
    assert!(why(&mut w, agent.clone(), send(Some("Telegram"), Some("Ana"), &["Hi"])).contains("there is no channel named Telegram"));
    assert!(why(&mut w, agent.clone(), send(None, Some("Ana"), &["  ", ""])).contains("nothing to send"));
    assert!(why(&mut w, agent.clone(), send(None, Some("Ana"), &[])).contains("nothing to send"));
    // A thread with no role writes nothing outward (the member's assistant
    // thread, which acts for him, is asked about instead).
    let outward = w.refused(agent.clone(), send(None, Some("Ana"), &["Hi"]));
    assert!(matches!(outward, Rejected::RoleMayNot { .. }), "{outward}");
    // A name two contacts share names neither.
    contact(&mut w, "Sam", vec![address("iMessage", Some("phone"), "+1 555 0101")]);
    contact(&mut w, "sam", vec![address("iMessage", Some("phone"), "+1 555 0102")]);
    assert!(why(&mut w, agent.clone(), send(None, Some("Sam"), &["Hi"])).contains("2 contacts are named Sam"));
    // A channel with no plugin has nothing to send with.
    w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "Old line".into(), kind: "legacy".into(), ..ChannelAdd::default() }));
    w.ok(w.member(), Command::ContactUpdate(ContactUpdate {
        contact: ana.clone(),
        name: None,
        addresses: Some(vec![address("iMessage", Some("phone"), "+1 555 0199"), address("Old line", Some("phone"), "+1 555 0199")]),
        place: None,
        projects: None,
        cards_public_links: None,
    }));
    assert!(why(&mut w, agent.clone(), send(Some("Old line"), Some("Ana"), &["Hi"])).contains("no installed plugin"));
    // The member switched the channel off for her: nothing goes to her.
    w.ok(w.member(), Command::ChannelRuleSet(ChannelRuleSet {
        channel: "iMessage".into(),
        matches: "Ana".into(),
        project: None,
        place: None,
        on: false,
        reply: String::new(),
    }));
    let off = w.refused(agent.clone(), send(None, Some("Ana"), &["Hi"]));
    assert!(matches!(off, Rejected::NotAllowed { .. }) && off.to_string().contains("switched iMessage off for Ana"), "{off}");
    // Only a thread or the member sends.
    w.refused(Actor::Outside { name: "a script".into() }, send(Some("iMessage"), Some("member"), &["Hi"]));
    // The member may send himself, to anyone the record lets him.
    w.ok(w.member(), send(Some("iMessage"), Some("member"), &["Note to self"]));
    // An archived thread sends nothing.
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: errands.clone() }));
    assert!(why(&mut w, agent, send(Some("iMessage"), Some("member"), &["Hi"])).contains("archived"));
    // Nothing refused left a line or a mark.
    assert_eq!(all_events(&w, EventKind::ChannelSent), 1, "only the member's note");
    assert!(thread(&w, &errands).wrote_to.is_empty());
}

/// What became of a send is a line on the thread that sent it: all of it
/// went out, or so many of so many and why. When none went out, what the
/// send noted of its recipient is undone: it neither waits for their
/// answer nor counts against the limits.
#[test]
fn what_became_of_a_send_is_a_line_and_nothing_sent_is_undone() {
    let mut w = lines();
    contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    // The assistant writes to her by name, which the member allowed.
    let talk = workspace(&w).assistant_thread.unwrap();
    let always = outside_always(&w);
    w.ok(w.member(), always);
    let send_as = |w: &mut World, id: &str, text: &str| {
        let envelope = Envelope::new(id.to_owned(), World::agent(&talk), send(None, Some("Ana"), &[text]));
        w.store.apply(&envelope, w.now).unwrap()
    };
    let failed = |sent: u32, of: u32, send: &str, thread: Option<&ThreadId>, channel: &str| {
        Command::HubChannelSendFailed(ChannelSendFailed {
            channel: channel.into(),
            thread: thread.cloned(),
            send: send.into(),
            sent,
            of,
            unsent: vec!["the rest".into()],
            reason: "the provider answered 500".into(),
            uncertain: false,
            to: None,
            ids: Vec::new(),
            previews: Vec::new(),
        })
    };
    // One went out: delivered.
    send_as(&mut w, "send-1", "Sure");
    let went = w.hub(Command::HubChannelDelivered(ChannelDelivered { channel: "iMessage".into(), thread: Some(talk.clone()), send: "send-1".into(), sent: 1, to: None, ids: Vec::new(), previews: Vec::new() })).unwrap();
    assert_eq!(events_of(&went.events, EventKind::ChannelDelivered)[0].row.id, talk.to_string());
    let after_one = thread(&w, &talk).wrote_to[0].clone();
    assert_eq!((after_one.since_member, after_one.recent.len()), (1, 1));
    // The next went out in part: a line saying so, nothing undone.
    w.pass(5);
    send_as(&mut w, "send-2", "1pm?");
    let part = w.hub(failed(1, 2, "send-2", Some(&talk), "iMessage")).unwrap();
    let line = events_of(&part.events, EventKind::ChannelSendFailed);
    assert_eq!((&line[0].detail["sent"], &line[0].detail["of"], &line[0].detail["unsent"][0]), (&serde_json::json!(1), &serde_json::json!(2), &serde_json::json!("the rest")));
    assert_eq!(thread(&w, &talk).wrote_to[0].since_member, 2);
    // The next went out not at all: undone, back to how it was.
    w.pass(5);
    send_as(&mut w, "send-3", "Hello?");
    assert_eq!(thread(&w, &talk).wrote_to[0].since_member, 3);
    w.hub(failed(0, 1, "send-3", Some(&talk), "iMessage")).unwrap();
    let undone = thread(&w, &talk).wrote_to[0].clone();
    assert_eq!((undone.since_member, undone.recent.len(), undone.at, undone.awaiting), (2, 2, after_one.at + 5, Some(after_one.at + 5)));
    // A first send of which nothing went out leaves no row at all.
    let other = contact(&mut w, "Bea", vec![address("iMessage", Some("phone"), "+1 555 0144")]);
    let hers = landed(&w.hub(received("iMessage", at("phone", "+1 555 0144"), "Hey")).unwrap());
    let envelope = Envelope::new("send-4".to_owned(), World::agent(&hers), send(None, None, &["Hi Bea"]));
    w.store.apply(&envelope, w.now).unwrap();
    assert_eq!(thread(&w, &hers).wrote_to[0].contact, other);
    w.hub(failed(0, 1, "send-4", Some(&hers), "iMessage")).unwrap();
    assert!(thread(&w, &hers).wrote_to.is_empty());
    // Said on the channel with no thread; with neither there, nothing.
    let on_channel = w.hub(failed(0, 1, "x", None, "iMessage")).unwrap();
    assert_eq!(events_of(&on_channel.events, EventKind::ChannelSendFailed)[0].row.id, "iMessage");
    assert!(matches!(w.hub(failed(0, 1, "x", None, "Gone")).unwrap().output, Output::Skipped { .. }));
    // Only the hub says so.
    assert!(matches!(w.refused(w.member(), failed(0, 1, "x", None, "iMessage")), Rejected::HubOnly { .. } | Rejected::MembersOnly { .. } | Rejected::NotAllowed { .. }));
}

/// Only the hub runs channels: none is added at a place or moved to one.
/// One set to a place before that was refused keeps it through any other
/// change (its own place said again too, as an app's settings form does),
/// is moved to no other place, and goes back to the hub by emptying it.
#[test]
fn a_channel_is_given_no_place_and_one_set_to_a_place_before_goes_back_to_the_hub() {
    let (mut w, dir) = lines_on_file("channel-place");
    let (office, attic) = (w.place("The office machine", 1), w.place("The attic machine", 1));
    let update = |place: Option<&PlaceId>, clear_place: bool| {
        Command::ChannelUpdate(ChannelUpdate {
            channel: "Calls".into(),
            settings: None,
            secrets: None,
            place: place.cloned(),
            clear_place,
            assistant: None,
            own_address: None,
            member_address: None,
            setting_up: None,
            plugin: None,
        })
    };
    let refused = |w: &mut World, command: Command| {
        let why = w.refused(w.member(), command);
        assert!(matches!(&why, Rejected::Invalid { reason } if reason.contains("only the hub runs channels")), "{why:?}");
    };
    // Neither one added, being set up or not, nor one there already.
    for setting_up in [false, true] {
        let added = ChannelAdd { place: Some(office.clone()), setting_up, ..channel("Placed", CALLBOX) };
        refused(&mut w, Command::ChannelAdd(added));
        assert!(w.store.find::<Channel>("Placed").unwrap().is_none());
    }
    refused(&mut w, update(Some(&office), false));
    assert_eq!(row(&w, "Calls").place, None);
    // Emptying one that has none is no trouble.
    w.ok(w.member(), update(None, true));

    // Set to a place by an older version.
    let raw = rusqlite::Connection::open(dir.join("record.db")).unwrap();
    assert_eq!(raw.execute("UPDATE r_channel SET body = json_set(body, '$.place', ?1) WHERE id = 'Calls'", [office.as_str()]).unwrap(), 1);
    drop(raw);
    assert_eq!(row(&w, "Calls").place, Some(office.clone()));
    w.ok(w.member(), update(None, false));
    w.ok(w.member(), update(Some(&office), false));
    assert_eq!(row(&w, "Calls").place, Some(office.clone()));
    refused(&mut w, update(Some(&attic), false));
    w.refused(w.member(), update(Some(&office), true));
    assert_eq!(row(&w, "Calls").place, Some(office.clone()));
    w.ok(w.member(), update(None, true));
    assert_eq!(row(&w, "Calls").place, None);
    // Back on the hub, it stays there.
    refused(&mut w, update(Some(&office), false));
    assert_eq!(row(&w, "Calls").place, None);
    drop(w);
    let _ = std::fs::remove_dir_all(dir);
}

/// The owner's own style on a channel applies to what is sent to him
/// there, over the channel's; and a paused channel sends nothing.
#[test]
fn the_owner_is_written_to_in_his_own_style_and_a_paused_channel_sends_nothing() {
    let mut w = lines();
    // His first message makes his contact.
    w.ok(Actor::Hub, received("iMessage", at("phone", "+1 555 0100"), "hi"));
    let owner = w
        .store
        .all::<Contact>()
        .unwrap()
        .into_iter()
        .find(|contact| contact.tier() == Tier::Owner)
        .expect("the owner's contact");
    let before = sent(&w.ok(w.member(), send(Some("iMessage"), Some("member"), &["One"])));
    assert_eq!(before.2, None, "the owner is never the recipient contact");
    w.ok(
        w.member(),
        Command::ContactChannelStyleSet(ContactChannelStyleSet {
            contact: owner.id.clone(),
            channel: "iMessage".into(),
            style: Some(style(StylePreset::Direct, Some("Short."))),
        }),
    );
    let after = sent(&w.ok(w.member(), send(Some("iMessage"), Some("member"), &["Two"])));
    assert_eq!(after.2, None);
    assert_eq!(after.3, style(StylePreset::Direct, Some("Short.")));
    // Paused: nothing goes out.
    w.ok(
        w.member(),
        Command::AssistantLineUpdate(LineUpdate { line: "iMessage".into(), debounce: None, unknown: None, paused: Some(true) }),
    );
    let paused = w.refused(w.member(), send(Some("iMessage"), Some("member"), &["Three"]));
    assert!(paused.to_string().contains("is disabled"), "{paused}");
    w.ok(
        w.member(),
        Command::AssistantLineUpdate(LineUpdate { line: "iMessage".into(), debounce: None, unknown: None, paused: Some(false) }),
    );
    w.ok(w.member(), send(Some("iMessage"), Some("member"), &["Four"]));
}

/// M3: the Assistant's thread, on the Assistant's model where that is the
/// default model too, keeps no effort of its own: neither the default's
/// nor the Assistant's is written on it, so the hub asks the Assistant's at
/// each turn, and a change of the Assistant's effort alone reaches it.
#[test]
fn the_assistants_effort_is_not_written_on_its_thread() {
    let mut w = World::new();
    w.hub(Command::HubPluginBuiltIn(sendblue())).unwrap();
    a_model(&mut w, &[]);
    w.ok(w.member(), Command::WorkspaceSetDefaultModel(SetDefaultModel { model: "b-model".into(), harness: None, effort: Some("low".into()), speed: None }));
    w.ok(w.member(), assistant_model("b-model", Some("high")));
    let mut line = channel("iMessage", SENDBLUE);
    line.assistant = true;
    line.member_address = Some(at("phone", "+1 555 0100"));
    w.ok(w.member(), Command::ChannelAdd(line));
    let home = workspace(&w).assistant_thread.unwrap();
    let row = thread(&w, &home);
    assert_eq!((row.model.as_deref(), row.effort.as_deref(), row.follows_assistant), (Some("b-model"), None, Some(true)));
    // The Assistant's effort alone changes: the thread still has none of its
    // own, so its next turn asks the new one.
    w.ok(w.member(), assistant_model("b-model", Some("medium")));
    assert_eq!(workspace(&w).assistant_model.unwrap().effort.as_deref(), Some("medium"));
    assert_eq!(thread(&w, &home).effort, None);
}

// ------------------------------------ read receipts, reactions, threading

/// Sendblue as a hub that reads more of its manifest installs it: the
/// same version and manifest, offering reactions, threading, typing and
/// read receipts 1:1, and threading in groups.
fn sendblue_reacting() -> PluginInstall {
    let words = |all: &[&str]| all.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
    let mut plugin = sendblue();
    plugin.offers.addresses.push("group_id".into());
    plugin.offers.direct_features = words(&["typing", "read_receipt", "reaction", "reply_to"]);
    plugin.offers.group_features = words(&["reply_to"]);
    plugin.offers.send_parts = words(&["text", "image", "file", "typing", "read_receipt", "reaction"]);
    plugin
}

fn received_as(channel: &str, from: ChannelAddress, text: &str, id: &str) -> Command {
    let mut got = ChannelReceived::text(channel, from, text, 1);
    got.id = Some(id.into());
    Command::HubChannelReceived(got)
}

fn react(to: Option<&str>, emoji: &str, message_id: Option<&str>) -> Command {
    Command::ChannelReact(ChannelReact {
        channel: None,
        to: to.map(str::to_owned),
        emoji: emoji.into(),
        message_id: message_id.map(str::to_owned),
    })
}

fn send_onto(messages: &[&str], reply_to: Option<&str>) -> Command {
    let Command::ChannelSend(mut send) = send(None, None, messages) else { unreachable!() };
    send.reply_to = reply_to.map(str::to_owned);
    Command::ChannelSend(send)
}

/// A hub that reads more of a built-in plugin's manifest than the last
/// one did brings the record's row up to date, the version and manifest
/// the same: an upgraded hub offers what the plugin does at once, never
/// only after a reinstall. The same again changes nothing.
#[test]
fn a_built_ins_offers_are_brought_up_to_date_with_its_manifest_unchanged() {
    let mut w = lines();
    let before = w.store.find::<Plugin>(SENDBLUE).unwrap().unwrap();
    assert!(!before.offers.does_anywhere("reaction"));
    let applied = w.hub(Command::HubPluginBuiltIn(sendblue_reacting())).unwrap();
    assert!(!matches!(applied.output, Output::Skipped { .. }), "{:?}", applied.output);
    let after = w.store.find::<Plugin>(SENDBLUE).unwrap().unwrap();
    assert_eq!((after.version.as_str(), after.manifest_hash.as_str()), (before.version.as_str(), before.manifest_hash.as_str()));
    assert!(after.offers.does(false, "reaction") && after.offers.does(false, "read_receipt") && after.offers.does(true, "reply_to"));
    assert!(!after.offers.does(true, "reaction") && !after.offers.does(true, "typing"), "1:1 only");
    assert!(matches!(w.hub(Command::HubPluginBuiltIn(sendblue_reacting())).unwrap().output, Output::Skipped { .. }));
}

/// A message in keeps its provider's id and its sender on the thread's
/// queue, and its id as the last one from there: a reaction (a tapback)
/// never moves it, a message with no id keeps the one known, and a
/// message from elsewhere never stands for theirs.
#[test]
fn a_message_in_keeps_its_id_and_a_tapback_never_moves_the_last_one() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let owner = at("phone", "+1 555 0100");
    w.hub(received_as("iMessage", owner.clone(), "First", "m-1")).unwrap();
    w.hub(received_as("iMessage", owner.clone(), "Second", " m-2 ")).unwrap();
    let home = thread(&w, &assistant);
    let last = home.queued.last().unwrap();
    assert_eq!((last.via_id.as_deref(), last.via_from.as_ref(), last.via_group.as_deref()), (Some("m-2"), Some(&owner), None));
    assert_eq!(home.reply_on.as_ref().and_then(|on| on.last_id.as_deref()), Some("m-2"));
    let mut tapback = ChannelReceived::text("iMessage", owner.clone(), "Loved “Second”", 2);
    tapback.id = Some("t-1".into());
    tapback.event = InboundEvent::Reaction;
    let woke = w.hub(Command::HubChannelReceived(tapback)).unwrap();
    let home = thread(&w, &assistant);
    // Waiting with the messages before it from the owner there, it joins
    // them: a turn is woken all the same, and it takes no id of its own.
    assert_eq!(events_of(&woke.events, EventKind::ThreadMessageQueued).len(), 1, "a tapback wakes a turn");
    assert_eq!(home.queued.len(), 1, "joined onto what waits from him");
    assert!(home.queued[0].text.ends_with("Loved “Second”"), "{:?}", home.queued[0].text);
    assert_eq!(home.queued[0].via_id.as_deref(), Some("m-2"), "under no id of its own");
    assert_eq!(home.reply_on.as_ref().and_then(|on| on.last_id.as_deref()), Some("m-2"), "nor is it what a reaction is about");
    let mut edit = ChannelReceived::text("iMessage", owner.clone(), "(edited m-2) Second, fixed", 2);
    edit.id = Some("m-2:edit:1".into());
    edit.event = InboundEvent::Edit;
    let woke = w.hub(Command::HubChannelReceived(edit)).unwrap();
    let home = thread(&w, &assistant);
    assert_eq!(events_of(&woke.events, EventKind::ThreadMessageQueued).len(), 1, "an edit wakes a turn");
    assert_eq!(home.queued.len(), 1);
    assert_eq!(home.reply_on.as_ref().and_then(|on| on.last_id.as_deref()), Some("m-2"), "an edit keeps the last message too");
    w.hub(received("iMessage", owner.clone(), "Third")).unwrap();
    let home = thread(&w, &assistant);
    // Joined: the newest message came with no id, so none stands for them;
    // an older one never does.
    assert_eq!(home.queued.last().unwrap().via_id, None);
    assert_eq!(home.reply_on.as_ref().and_then(|on| on.last_id.as_deref()), None, "the newest has no id: an older one never stands for it");
    assert_eq!(home.heard.iter().map(|heard| heard.id.as_str()).collect::<Vec<_>>(), ["m-1", "m-2"], "what it heard, trimmed, and never the tapback");
    w.hub(received("Living room", at("device", "living-room"), "Lights off")).unwrap();
    let home = thread(&w, &assistant);
    assert_eq!(home.reply_on.as_ref().map(|on| (on.channel.as_str(), on.last_id.clone())), Some(("Living room", None)));
}

/// A thread reacts to a message only on a line whose plugin sends
/// reactions there, to the last message from whoever it answers unless it
/// names one, under every check a send passes: the line on, the member's
/// rule for them on.
#[test]
fn a_thread_reacts_only_where_its_line_reacts_under_a_sends_checks() {
    let mut w = lines();
    let ana = contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    let talk = landed(&w.hub(received_as("iMessage", at("phone", "+1 555 0199"), "Lunch?", "a-1")).unwrap());
    let unsupported = w.refused(World::agent(&talk), react(None, "love", None));
    assert!(unsupported.to_string().contains("does not send reactions"), "{unsupported}");
    w.hub(Command::HubPluginBuiltIn(sendblue_reacting())).unwrap();
    let reacted = w.ok(World::agent(&talk), react(None, " ❤️ ", None));
    match &reacted.output {
        Output::ChannelReacted { channel, to, contact, message_id, emoji } => {
            assert_eq!((channel.as_str(), to, contact.as_ref(), message_id.as_str(), emoji.as_str()), ("iMessage", &at("phone", "+1 555 0199"), Some(&ana), "a-1", "❤️"));
        }
        other => panic!("not reacted: {other:?}"),
    }
    let said = events_of(&reacted.events, EventKind::ChannelReacted);
    assert_eq!((said.len(), said[0].row.id.as_str()), (1, talk.as_str()));
    assert!(thread(&w, &talk).wrote_to.iter().all(|wrote| wrote.recent.len() <= 1), "a reaction counts toward no limit");
    let named = w.ok(World::agent(&talk), react(None, "like", Some("a-1")));
    assert!(matches!(&named.output, Output::ChannelReacted { message_id, .. } if message_id == "a-1"));
    let unheard = w.refused(World::agent(&talk), react(None, "like", Some("a-0")));
    assert!(matches!(unheard, Rejected::Invalid { .. }) && unheard.to_string().contains("names no message this thread heard"), "{unheard}");
    let long = "🔥".repeat(40);
    for (emoji, id) in [("", None), ("   ", None), ("like", Some("  ")), (long.as_str(), None)] {
        assert!(matches!(w.refused(World::agent(&talk), react(None, emoji, id)), Rejected::Invalid { .. }), "{emoji:?} {id:?}");
    }
    // The member's rule for her off: nothing goes to her there.
    w.ok(w.member(), Command::ChannelRuleSet(ChannelRuleSet { channel: "iMessage".into(), matches: "Ana".into(), project: None, place: None, on: false, reply: String::new() }));
    assert!(matches!(w.refused(World::agent(&talk), react(None, "love", None)), Rejected::NotAllowed { .. }));
    w.ok(w.member(), Command::ChannelRuleSet(ChannelRuleSet { channel: "iMessage".into(), matches: "Ana".into(), project: None, place: None, on: true, reply: String::new() }));
    w.ok(World::agent(&talk), react(None, "love", None));
    // The line switched off: nothing goes on it.
    w.ok(w.member(), Command::AssistantLineUpdate(LineUpdate { line: "iMessage".into(), debounce: None, unknown: None, paused: Some(true) }));
    assert!(matches!(w.refused(World::agent(&talk), react(None, "love", None)), Rejected::Conflict { .. }));
}

/// No message to react to is known: the thread is told to name one.
#[test]
fn a_reaction_with_no_message_known_names_one() {
    let mut w = lines();
    w.hub(Command::HubPluginBuiltIn(sendblue_reacting())).unwrap();
    contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    let talk = landed(&w.hub(received("iMessage", at("phone", "+1 555 0199"), "Lunch?")).unwrap());
    let refused = w.refused(World::agent(&talk), react(None, "love", None));
    assert!(matches!(refused, Rejected::Invalid { .. }) && refused.to_string().contains("message_id"), "{refused}");
    // An id it never heard is no message to name.
    assert!(matches!(w.refused(World::agent(&talk), react(None, "love", Some("a-9"))), Rejected::Invalid { .. }));
    // Once she writes it, it is.
    w.hub(received_as("iMessage", at("phone", "+1 555 0199"), "Or dinner?", "a-9")).unwrap();
    assert!(matches!(w.ok(World::agent(&talk), react(None, "love", Some("a-9"))).output, Output::ChannelReacted { .. }));
    assert!(matches!(w.ok(World::agent(&talk), react(None, "love", None)).output, Output::ChannelReacted { message_id, .. } if message_id == "a-9"));
}

/// A send threads onto a message only where the line's plugin threads
/// replies there; the id goes out with the send.
#[test]
fn a_send_threads_onto_a_message_only_where_its_line_threads() {
    let mut w = lines();
    contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    let talk = landed(&w.hub(received_as("iMessage", at("phone", "+1 555 0199"), "Lunch?", "a-1")).unwrap());
    let unthreaded = w.refused(World::agent(&talk), send_onto(&["Sure"], Some("a-1")));
    assert!(unthreaded.to_string().contains("does not thread replies"), "{unthreaded}");
    assert!(matches!(w.refused(World::agent(&talk), send_onto(&["Sure"], Some(" "))), Rejected::Invalid { .. }));
    w.hub(Command::HubPluginBuiltIn(sendblue_reacting())).unwrap();
    let threaded = w.ok(World::agent(&talk), send_onto(&["Sure"], Some(" a-1 ")));
    assert!(matches!(&threaded.output, Output::ChannelSent { reply_to: Some(id), .. } if id == "a-1"), "{:?}", threaded.output);
    let plain = w.ok(World::agent(&talk), send_onto(&["1pm?"], None));
    assert!(matches!(&plain.output, Output::ChannelSent { reply_to: None, .. }));
}

fn react_to(to: Option<&str>, emoji: &str, message_id: Option<&str>, channel: Option<&str>) -> Command {
    let Command::ChannelReact(mut react) = react(to, emoji, message_id) else { unreachable!() };
    react.channel = channel.map(str::to_owned);
    Command::ChannelReact(react)
}

fn send_to(to: Option<&str>, messages: &[&str], reply_to: Option<&str>) -> Command {
    let Command::ChannelSend(mut send) = send(None, to, messages) else { unreachable!() };
    send.reply_to = reply_to.map(str::to_owned);
    Command::ChannelSend(send)
}

fn asks(w: &World) -> usize {
    w.store.all::<Ask>().unwrap().len()
}

/// A thread reacts to, or threads a reply onto, only a message it heard,
/// from whoever it acts toward, in that conversation: never (a) a
/// contact's on the owner's assistant thread with no `to` (which would go
/// as his), (b) one another thread heard or another correspondent sent,
/// nor (c) a group's from a 1:1. Named in `to`, a contact's message it
/// heard is reacted to under every check of theirs, asked of the member
/// last, with the message named.
#[test]
fn a_thread_names_only_a_message_it_heard_from_whoever_it_acts_toward() {
    let mut w = lines();
    w.hub(Command::HubPluginBuiltIn(sendblue_reacting())).unwrap();
    let ana = contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    contact(&mut w, "Bo", vec![address("iMessage", Some("phone"), "+1 555 0188")]);
    contact(&mut w, "Climbing", vec![address("iMessage", Some("group_id"), "g-1")]);
    let assistant = workspace(&w).assistant_thread.unwrap();
    let owner = at("phone", "+1 555 0100");
    w.hub(received_as("iMessage", owner.clone(), "Ask Ana about Friday", "m-1")).unwrap();
    // The assistant writes to Ana (asked, yes, sent), and her answer comes
    // back to it: its line stays his.
    let ask = raised_ask(&w.ok(World::agent(&assistant), send(None, Some("Ana"), &["Free on Friday?"])));
    w.ok(w.member(), answer(&ask.id, AnswerValue::Yes));
    w.pass(10);
    w.ok(World::agent(&assistant), send(None, Some("Ana"), &["Free on Friday?"]));
    w.hub(received_as("iMessage", at("phone", "+15550199"), "Yes!", "a-1")).unwrap();
    let home = thread(&w, &assistant);
    assert_eq!(home.queued.last().unwrap().via_id.as_deref(), Some("a-1"));
    assert_eq!(home.reply_on.as_ref().map(|on| (on.to.address.as_str(), on.last_id.as_deref())), Some(("+1 555 0100", Some("m-1"))), "his line stays his");
    // (a) With no `to`, her message is no message of his.
    let before = asks(&w);
    for refused in [react(None, "like", Some("a-1")), send_to(None, &["Great"], Some("a-1"))] {
        let why = w.refused(World::agent(&assistant), refused);
        assert!(matches!(why, Rejected::Invalid { .. }) && why.to_string().contains("names no message this thread heard"), "{why}");
    }
    // His own, by default or named: his.
    assert!(matches!(w.ok(World::agent(&assistant), react(None, "like", None)).output, Output::ChannelReacted { message_id, .. } if message_id == "m-1"));
    assert!(matches!(w.ok(World::agent(&assistant), react(None, "like", Some("m-1"))).output, Output::ChannelReacted { .. }));
    // Named in `to`: hers, under her checks, asked last with the message named.
    let asked = raised_ask(&w.ok(World::agent(&assistant), react(Some("Ana"), "❤️", Some("a-1"))));
    assert!(matches!(&asked.parts[0].spec, PartSpec::Approve { action, does, .. } if *action == format!("channel.send:iMessage:{ana}:-") && does.contains("a-1") && does.contains("❤️")), "{:?}", asked.parts[0].spec);
    assert!(asked.title.starts_with("React to Ana"), "{}", asked.title);
    w.ok(w.member(), answer(&asked.id, AnswerValue::Yes));
    let reacted = w.ok(World::agent(&assistant), react(Some("Ana"), "❤️", Some("a-1")));
    assert!(matches!(&reacted.output, Output::ChannelReacted { contact: Some(who), message_id, .. } if *who == ana && message_id == "a-1"), "{:?}", reacted.output);
    // Asked about only once nothing else refuses: an id not hers, or a
    // line that does not react, is refused before the member is asked.
    let asked_before = asks(&w);
    assert!(matches!(w.refused(World::agent(&assistant), react(Some("Ana"), "❤️", Some("m-1"))), Rejected::Invalid { .. }), "his message is not hers");
    assert!(matches!(w.refused(World::agent(&assistant), send_to(Some("Ana"), &["Great"], Some("m-1"))), Rejected::Invalid { .. }));
    assert_eq!(asks(&w), asked_before, "nothing asked of the member");
    let _ = before;

    // (b) Bo's own conversation never names Ana's message, nor its own
    // thread's ids another thread heard.
    let bo_talk = landed(&w.hub(received_as("iMessage", at("phone", "+1 555 0188"), "Hey", "b-1")).unwrap());
    for id in ["a-1", "m-1"] {
        assert!(matches!(w.refused(World::agent(&bo_talk), react(None, "like", Some(id))), Rejected::Invalid { .. }), "{id}");
        assert!(matches!(w.refused(World::agent(&bo_talk), send_to(None, &["Hi"], Some(id))), Rejected::Invalid { .. }), "{id}");
    }
    let named = asks(&w);
    w.refused(World::agent(&bo_talk), react(Some("Ana"), "like", Some("a-1")));
    assert_eq!(asks(&w), named, "refused before any ask");
    assert!(matches!(w.ok(World::agent(&bo_talk), react(None, "like", Some("b-1"))).output, Output::ChannelReacted { .. }));

    // (c) A group's message: in the group, threaded onto (Sendblue
    // threads there) but never reacted to (it does not react there); from
    // a 1:1, neither.
    let mut in_group = ChannelReceived::text("iMessage", at("phone", "+1 555 0188"), "Saturday?", 2);
    in_group.id = Some("g-m1".into());
    in_group.conversation = Conversation::Group { key: "g-1".into(), name: None, participants: Vec::new() };
    let group_talk = landed(&w.hub(Command::HubChannelReceived(in_group)).unwrap());
    let unsupported = w.refused(World::agent(&group_talk), react(None, "like", Some("g-m1")));
    assert!(unsupported.to_string().contains("does not send reactions"), "{unsupported}");
    assert!(matches!(&w.ok(World::agent(&group_talk), send_to(None, &["In!"], Some("g-m1"))).output, Output::ChannelSent { reply_to: Some(id), .. } if id == "g-m1"));
    for refused in [react(None, "like", Some("g-m1")), send_to(None, &["In"], Some("g-m1"))] {
        let why = w.refused(World::agent(&bo_talk), refused);
        assert!(why.to_string().contains("names no message this thread heard"), "a group's message from Bo's 1:1: {why}");
    }
    // The member names any message he likes.
    assert!(matches!(w.ok(w.member(), react_to(Some("Ana"), "like", Some("anything"), Some("iMessage"))).output, Output::ChannelReacted { .. }));
}

/// Nothing goes to a blocked contact, a message or a reaction, however
/// they are named: by name, or as the one a thread answers.
#[test]
fn nothing_goes_to_a_blocked_contact() {
    let mut w = lines();
    w.hub(Command::HubPluginBuiltIn(sendblue_reacting())).unwrap();
    let ana = contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    let talk = landed(&w.hub(received_as("iMessage", at("phone", "+1 555 0199"), "Lunch?", "a-1")).unwrap());
    let assistant = workspace(&w).assistant_thread.unwrap();
    w.ok(w.member(), Command::AssistantContactSetTier(ContactSetTier { contact: ana.clone(), access: AccessChoice::preset(Tier::Blocked) }));
    let asked = asks(&w);
    for (by, command) in [
        (World::agent(&assistant), send(None, Some("Ana"), &["Hi"])),
        (World::agent(&assistant), react(Some("Ana"), "like", None)),
        (w.member(), react_to(Some("Ana"), "like", Some("a-1"), Some("iMessage"))),
        (w.member(), Command::ChannelSend(ChannelSend { channel: Some("iMessage".into()), to: Some("Ana".into()), messages: vec!["Hi".into()], attachments: Vec::new(), reply_to: None, choices: Vec::new() })),
        (World::agent(&talk), send(None, None, &["Sure"])),
        (World::agent(&talk), react(None, "like", None)),
    ] {
        let why = w.refused(by, command);
        assert!(matches!(why, Rejected::NotAllowed { .. } | Rejected::RoleMayNot { .. }), "{why:?}");
    }
    assert_eq!(asks(&w), asked, "the member is never asked about someone blocked");
    assert_eq!(all_events(&w, EventKind::ChannelReacted) + all_events(&w, EventKind::ChannelSent), 0);
}

/// A contact's own conversation reacts only where their access lets it
/// answer by itself; and a line's reach and audience hold for a reaction
/// as for a send.
#[test]
fn a_reaction_keeps_to_a_contacts_access_and_a_lines_reach_and_audience() {
    let mut w = lines();
    w.hub(Command::HubPluginBuiltIn(sendblue_reacting())).unwrap();
    let ana = contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    let talk = landed(&w.hub(received_as("iMessage", at("phone", "+1 555 0199"), "Lunch?", "a-1")).unwrap());
    // Her access no longer answers by itself: no reaction either.
    let quiet = Capabilities { auto_reply: false, ..Capabilities::preset(Tier::ReadOnly).unwrap() };
    w.ok(w.member(), Command::AssistantContactSetTier(ContactSetTier { contact: ana.clone(), access: AccessChoice { tier: Tier::Custom, caps: Some(quiet), seed: None } }));
    w.refused(World::agent(&talk), react(None, "like", None));
    w.ok(w.member(), Command::AssistantContactSetTier(ContactSetTier { contact: ana.clone(), access: AccessChoice::preset(Tier::ReadOnly) }));
    w.ok(World::agent(&talk), react(None, "like", None));
    // The speaker reaches only the member's room: she is not reached there.
    let speaker = w.refused(World::agent(&talk), react_to(Some("Ana"), "like", Some("a-1"), Some("Living room")));
    assert!(speaker.to_string().contains("no address on Living room"), "{speaker}");
    // A sealed compartment's thread reacts only on a line whose reach names it.
    let cbp: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "CBP".into(), sealed: true })));
    let audit = w.project("CBP audit");
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: audit.clone(), compartment: Some(cbp.clone()) }));
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: talk.clone(), project: Some(audit.clone()) }));
    let sealed = w.refused(World::agent(&talk), react(None, "like", None));
    assert!(sealed.to_string().contains("iMessage does not reach this thread (CBP)"), "{sealed}");
}

// ------------------------------- choices, edits, taking back (Wave P4a)

const TELEGRAMISH: &str = "dev.example.botline";
const WHATSAPPISH: &str = "dev.example.selfline";

/// A bot line: user and group ids, reacting, threading, buttons, edits
/// and deletes in both kinds of conversation.
fn botline() -> PluginInstall {
    let words = |all: &[&str]| all.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
    let mut plugin = package(TELEGRAMISH, "Botline", PluginSource::File { path: "/Users/me/botline.zip".into() }, Audience::Groups, &["user_id", "group_id"], false);
    plugin.offers.direct_features = words(&["typing", "reaction", "reply_to", "buttons", "edit", "delete"]);
    plugin.offers.group_features = words(&["reaction", "reply_to", "edit"]);
    plugin.offers.send_parts = words(&["text", "typing", "reaction"]);
    plugin
}

/// A bot line with Ana on it, and her conversation after she wrote.
fn on_botline() -> (World, ThreadId) {
    on_botline_in(World::new())
}

fn on_botline_in(w: World) -> (World, ThreadId) {
    let mut w = lines_in(w);
    w.ok(w.member(), Command::PluginInstall(botline()));
    w.ok(w.member(), Command::ChannelAdd(channel("Bot", TELEGRAMISH)));
    contact(&mut w, "Ana", vec![address("Bot", Some("user_id"), "100001")]);
    let talk = landed(&w.hub(received_as("Bot", at("user_id", "100001"), "Lunch?", "in-1")).unwrap());
    (w, talk)
}

fn send_choices(messages: &[&str], choices: &[&str]) -> Command {
    let Command::ChannelSend(mut send) = send(None, None, messages) else { unreachable!() };
    send.choices = choices.iter().map(|c| (*c).to_owned()).collect();
    Command::ChannelSend(send)
}

fn delivered_as(talk: &ThreadId, send: &str, to: ChannelAddress, ids: &[&str]) -> Command {
    Command::HubChannelDelivered(ChannelDelivered {
        channel: "Bot".into(),
        thread: Some(talk.clone()),
        send: send.into(),
        sent: ids.len() as u32,
        to: Some(to),
        ids: ids.iter().map(|id| (*id).to_owned()).collect(),
        previews: Vec::new(),
    })
}

fn edit(message_id: &str, text: &str, choices: &[&str]) -> Command {
    Command::ChannelEdit(ChannelEdit { message_id: message_id.into(), text: text.into(), choices: choices.iter().map(|c| (*c).to_owned()).collect() })
}

fn unsend(message_id: &str) -> Command {
    Command::ChannelUnsend(ChannelUnsend { message_id: message_id.into() })
}

/// Choices go out only where the line shows buttons there, trimmed, 1 to
/// 16 labels of at most 64 characters on one line, no two alike case
/// aside, and only with something to put them under.
#[test]
fn choices_go_only_where_the_line_shows_buttons_and_are_held_to_its_rules() {
    let (mut w, talk) = on_botline();
    let sent = w.ok(World::agent(&talk), send_choices(&["Which day?"], &[" Saturday ", "Sunday"]));
    match &sent.output {
        Output::ChannelSent { choices, message_ids, .. } => {
            assert_eq!(choices, &["Saturday", "Sunday"]);
            assert!(message_ids.is_empty(), "the record never knows the provider's ids before they go");
        }
        other => panic!("not sent: {other:?}"),
    }
    let many: Vec<String> = (0..17).map(|n| format!("Option {n}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let long = "x".repeat(65);
    for bad in [&many[..], &["Yes", "yes"][..], &["Yes", ""][..], &["Yes", "  "][..], &["a\nb"][..], &[long.as_str()][..]] {
        assert!(matches!(w.refused(World::agent(&talk), send_choices(&["Which?"], bad)), Rejected::Invalid { .. }), "{bad:?}");
    }
    assert!(matches!(w.refused(World::agent(&talk), send_choices(&[], &["Yes"])), Rejected::Invalid { .. }), "choices under nothing");
    // iMessage shows no buttons.
    contact(&mut w, "Ben", vec![address("iMessage", Some("phone"), "+1 555 0198")]);
    let ben = landed(&w.hub(received("iMessage", at("phone", "+1 555 0198"), "Hi")).unwrap());
    let refused = w.refused(World::agent(&ben), send_choices(&["Which?"], &["Yes", "No"]));
    assert!(refused.to_string().contains("choices"), "{refused}");
}

/// What a send went out as is kept on the thread that sent it, by the
/// hub alone, at most 128; the thread edits or takes back only those, where
/// the line edits or deletes in that conversation, and never another
/// thread's. The member edits any thread's.
#[test]
fn a_thread_edits_and_takes_back_only_what_it_sent() {
    let (mut w, talk) = on_botline();
    let ana = at("user_id", "100001");
    w.ok(World::agent(&talk), send(None, None, &["See you at 1"]));
    w.hub(delivered_as(&talk, "send-1", ana.clone(), &["out-1", " ", "out-2"])).unwrap();
    let row = thread(&w, &talk);
    assert_eq!(row.sent.iter().map(|sent| sent.id.as_str()).collect::<Vec<_>>(), ["out-1", "out-2"]);
    assert!(row.sent.iter().all(|sent| sent.channel == "Bot" && sent.to == ana));
    let edited = w.ok(World::agent(&talk), edit(" out-1 ", " See you at 2 ", &["OK", "Later"]));
    match &edited.output {
        Output::ChannelEdited { channel, to, message_id, text, choices } => {
            assert_eq!((channel.as_str(), to, message_id.as_str(), text.as_str()), ("Bot", &ana, "out-1", "See you at 2"));
            assert_eq!(choices, &["OK", "Later"]);
        }
        other => panic!("not edited: {other:?}"),
    }
    assert_eq!(events_of(&edited.events, EventKind::ChannelEdited).len(), 1);
    let unsent = w.ok(World::agent(&talk), unsend("out-2"));
    assert!(matches!(&unsent.output, Output::ChannelUnsent { message_id, to, .. } if message_id == "out-2" && to == &ana), "{:?}", unsent.output);
    // Never one it did not send: hers, another thread's, or none.
    for id in ["in-1", "out-9", " "] {
        assert!(matches!(w.refused(World::agent(&talk), edit(id, "x", &[])), Rejected::Invalid { .. }), "{id}");
        assert!(matches!(w.refused(World::agent(&talk), unsend(id)), Rejected::Invalid { .. }), "{id}");
    }
    assert!(matches!(w.refused(World::agent(&talk), edit("out-1", "  ", &[])), Rejected::Invalid { .. }), "no words");
    contact(&mut w, "Ben", vec![address("Bot", Some("user_id"), "100002")]);
    let other = landed(&w.hub(received_as("Bot", at("user_id", "100002"), "Hey", "in-2")).unwrap());
    assert!(matches!(w.refused(World::agent(&other), edit("out-1", "mine now", &[])), Rejected::Invalid { .. }), "another thread's");
    // The member names any thread's.
    assert!(matches!(w.ok(w.member(), edit("out-1", "Moved to 3", &[])).output, Output::ChannelEdited { .. }));
    // A line switched off sends nothing.
    w.ok(w.member(), Command::AssistantLineUpdate(LineUpdate { line: "Bot".into(), debounce: None, unknown: None, paused: Some(true) }));
    assert!(matches!(w.refused(World::agent(&talk), edit("out-1", "x", &[])), Rejected::Conflict { .. }));
    // Only the newest 128 are kept.
    assert_eq!(SENT_MOST, 128);
    w.ok(w.member(), Command::AssistantLineUpdate(LineUpdate { line: "Bot".into(), debounce: None, unknown: None, paused: Some(false) }));
    let many: Vec<String> = (0..140).map(|n| format!("m-{n}")).collect();
    w.hub(delivered_as(&talk, "send-2", ana.clone(), &many.iter().map(String::as_str).collect::<Vec<_>>())).unwrap();
    let row = thread(&w, &talk);
    assert_eq!(row.sent.len(), SENT_MOST);
    assert_eq!(row.sent.first().map(|sent| sent.id.as_str()), Some("m-12"));
    assert!(matches!(w.refused(World::agent(&talk), edit("out-1", "x", &[])), Rejected::Invalid { .. }), "fell out of the ring");
}

/// Where the line does not edit, delete or show buttons in that
/// conversation, the edit or the taking back is refused.
#[test]
fn an_edit_or_an_unsend_needs_the_line_to_do_it_there() {
    let (mut w, _) = on_botline();
    contact(&mut w, "Climbing", vec![address("Bot", Some("group_id"), "-100200")]);
    let mut got = ChannelReceived::text("Bot", at("user_id", "100003"), "Who's in?", 1);
    got.id = Some("g-1".into());
    got.conversation = Conversation::Group { key: "-100200".into(), name: None, participants: Vec::new() };
    let group = landed(&w.hub(Command::HubChannelReceived(got)).unwrap());
    w.ok(World::agent(&group), send(None, None, &["Me"]));
    let there = ChannelAddress { kind: "group_id".into(), address: "-100200".into() };
    let delivered = Command::HubChannelDelivered(ChannelDelivered { channel: "Bot".into(), thread: Some(group.clone()), send: "g-send".into(), sent: 1, to: Some(there), ids: vec!["g-out".into()], previews: Vec::new() });
    w.hub(delivered).unwrap();
    // Groups edit there, but neither delete nor show buttons.
    assert!(matches!(w.ok(World::agent(&group), edit("g-out", "Me too", &[])).output, Output::ChannelEdited { .. }));
    assert!(w.refused(World::agent(&group), edit("g-out", "Me too", &["Yes"])).to_string().contains("choices"));
    assert!(w.refused(World::agent(&group), unsend("g-out")).to_string().contains("takes back no messages"));
    assert!(matches!(w.refused(World::agent(&group), send_choices(&["Which?"], &["A", "B"])), Rejected::Invalid { .. }));
}

/// Pairing is the member's: a channel on, with a plugin. Cancelling it
/// is the member's too, on any channel there. Nothing is written by
/// either here. A contact's conversation may do none of it
/// (`contact_thread_guard`); one of the member's own threads has a start
/// or a cancel asked of him (`setting::always_asked`, TP-3), never done
/// by itself.
#[test]
fn pairing_is_the_members_on_a_channel_that_is_on() {
    let (mut w, talk) = on_botline();
    let start = Command::ChannelPairStart(OnChannel { channel: "Bot".into() });
    let finish = Command::ChannelPairFinish(OnChannel { channel: "Bot".into() });
    assert!(matches!(w.ok(w.member(), start.clone()).output, Output::Done));
    assert!(matches!(w.ok(w.member(), finish.clone()).output, Output::Done));
    assert!(matches!(w.refused(World::agent(&talk), start.clone()), Rejected::NotAllowed { .. }));
    assert!(matches!(w.refused(World::agent(&talk), finish.clone()), Rejected::NotAllowed { .. }));
    let home = w.thread(None, "Set up the bot");
    assert!(matches!(w.ok(World::agent(&home), start.clone()).output, Output::Raised { .. }), "asked, never started by the thread");
    assert!(matches!(w.refused(w.member(), Command::ChannelPairStart(OnChannel { channel: "Nope".into() })), Rejected::NotFound { .. }));
    let cancel = Command::ChannelPairCancel(OnChannel { channel: "Bot".into() });
    assert!(matches!(w.ok(w.member(), cancel.clone()).output, Output::Done));
    assert!(matches!(w.refused(World::agent(&talk), cancel.clone()), Rejected::NotAllowed { .. }));
    assert!(matches!(w.ok(World::agent(&home), cancel.clone()).output, Output::Raised { .. }), "asked, never cancelled by the thread");
    assert!(matches!(w.refused(w.member(), Command::ChannelPairCancel(OnChannel { channel: "Nope".into() })), Rejected::NotFound { .. }));
    w.ok(w.member(), Command::AssistantLineUpdate(LineUpdate { line: "Bot".into(), debounce: None, unknown: None, paused: Some(true) }));
    assert!(matches!(w.refused(w.member(), finish), Rejected::Conflict { .. }));
    // Turned off, there is nothing to cancel: said so, never refused.
    assert!(matches!(w.ok(w.member(), cancel).output, Output::Done));
}

/// A self-only line reaches only the member: every 1:1 on it is his, even
/// from a scoped id the provider gave him anew. The line's address for
/// him, and the owner contact's there, follow it before anything is
/// decided; nothing is held as a request.
#[test]
fn a_self_only_line_follows_the_members_rotating_id() {
    let mut w = lines();
    w.ok(w.member(), Command::PluginInstall(package(WHATSAPPISH, "Selfline", PluginSource::File { path: "/Users/me/selfline.zip".into() }, Audience::SelfOnly, &["user_id"], false)));
    let mut line = channel("Selfline", WHATSAPPISH);
    line.assistant = true;
    w.ok(w.member(), Command::ChannelAdd(line));
    let assistant = workspace(&w).assistant_thread.unwrap();
    let queued = thread(&w, &assistant).queued.len();
    w.hub(received("Selfline", at("user_id", "200001"), "Morning")).unwrap();
    assert_eq!(row(&w, "Selfline").member_address, Some(at("user_id", "200001")), "the first message names him");
    assert_eq!(thread(&w, &assistant).queued.len(), queued + 1);
    let owners = |w: &World| w.store.all::<Contact>().unwrap().into_iter().find(|c| c.tier() == Tier::Owner).expect("the owner contact");
    assert!(owners(&w).addresses.iter().any(|at| at.channel == "Selfline" && at.address == "200001"), "{:?}", owners(&w).addresses);
    // Meta gave him a new scoped id: still him.
    let applied = w.hub(received("Selfline", at("user_id", "200002"), "Still me")).unwrap();
    assert!(!matches!(applied.output, Output::Skipped { .. }), "{:?}", applied.output);
    assert_eq!(thread(&w, &assistant).queued.len(), queued + 2, "on his assistant thread");
    assert!(w.store.all::<AssistantRequest>().unwrap().iter().all(|r| r.line != "Selfline"), "never held as a request");
    assert_eq!(row(&w, "Selfline").member_address, Some(at("user_id", "200002")));
    assert_eq!(owners(&w).addresses.iter().filter(|at| at.channel == "Selfline").map(|at| at.address.clone()).collect::<Vec<_>>(), ["200002"]);
}

/// The member's address on a line, changed (by pairing, or by hand), moves
/// the owner contact's there with it.
#[test]
fn a_moved_member_address_moves_the_owner_contacts_address() {
    let mut w = lines();
    w.hub(received("iMessage", at("phone", "+1 555 0100"), "Hi")).unwrap();
    let owners = |w: &World| w.store.all::<Contact>().unwrap().into_iter().find(|c| c.tier() == Tier::Owner).expect("the owner contact");
    assert!(owners(&w).addresses.iter().any(|at| at.channel == "iMessage" && at.address == "+1 555 0100"));
    let update = ChannelUpdate { channel: "iMessage".into(), settings: None, secrets: None, place: None, clear_place: false, assistant: None, own_address: None, member_address: Some(at("phone", "+1 555 0101")), setting_up: None, plugin: None };
    w.ok(w.member(), Command::ChannelUpdate(update));
    let there: Vec<String> = owners(&w).addresses.iter().filter(|at| at.channel == "iMessage").map(|at| at.address.clone()).collect();
    assert_eq!(there, ["+1 555 0101"]);
    // A line the owner had no address on gains one.
    w.ok(w.member(), Command::PluginInstall(botline()));
    w.ok(w.member(), Command::ChannelAdd(channel("Bot", TELEGRAMISH)));
    let update = ChannelUpdate { channel: "Bot".into(), settings: None, secrets: None, place: None, clear_place: false, assistant: None, own_address: None, member_address: Some(at("user_id", "100009")), setting_up: None, plugin: None };
    w.ok(w.member(), Command::ChannelUpdate(update));
    assert!(owners(&w).addresses.iter().any(|at| at.channel == "Bot" && at.address == "100009" && at.kind.as_deref() == Some("user_id")));
}

// ------------------------------------------- Wave P4a fix round (Step 4)

/// A project's writer on the bot line, with Ana on it: its role writes
/// outward, and the project's `outside` gate is the member's unless
/// `role_decides`.
fn botline_writer(w: &mut World, role_decides: bool) -> ThreadId {
    let launch = w.project("Spring launch");
    let press = w.role("press", |role| {
        role.drafts_outward = true;
        role.may_decide = vec!["outside".into()];
    });
    if role_decides {
        let mut gates = default_gates();
        for gate in &mut gates {
            if gate.name == "outside" {
                gate.decides = Decides::Role { role: press.clone() };
            }
        }
        w.ok(w.member(), Command::ProjectSetGates(ProjectSetGates { project: launch.clone(), gates }));
    }
    w.thread_in(&launch, &press, "The announcement")
}

fn private_rule(w: &mut World, text: &str) {
    let member = w.member().member().cloned().unwrap();
    w.ok(w.member(), Command::RuleAdd(RuleAdd {
        id: None,
        scope: Scope::Workspace,
        role: None,
        text: text.into(),
        origin: Some(Origin { member, words: "keep this to us".into(), at: 1, said_in: None, thread: None }),
        kind: RuleKind::Way,
        private: true,
        answers: Vec::new(),
        replaces: Vec::new(),
    }));
}

fn ana_reacts(id: &str) -> Command {
    let mut got = ChannelReceived::text("Bot", at("user_id", "100001"), "(reaction 👍 to out-1)", 1);
    got.id = Some(id.into());
    got.event = InboundEvent::Reaction;
    Command::HubChannelReceived(got)
}

/// A thread that wrote to Ana waits for her answer: her reaction is heard
/// there, and the wait goes on; her message is the answer, there too.
#[test]
fn a_reaction_never_uses_up_the_wait_for_their_answer() {
    let (mut w, _) = on_botline();
    let writer = botline_writer(&mut w, true);
    w.ok(World::agent(&writer), send(Some("Bot"), Some("Ana"), &["Can you send the deck?"]));
    let waiting = |w: &World| thread(w, &writer).wrote_to.iter().find(|wrote| wrote.channel == "Bot").and_then(|wrote| wrote.awaiting);
    assert!(waiting(&w).is_some(), "it waits for her answer");
    let reacted = w.hub(ana_reacts("r-1")).unwrap();
    assert_eq!(landed(&reacted), writer, "her reaction is heard where she was asked");
    assert!(waiting(&w).is_some(), "and the thread still waits for her answer");
    let answered = w.hub(received_as("Bot", at("user_id", "100001"), "Here's the deck", "in-2")).unwrap();
    assert_eq!(landed(&answered), writer, "her answer comes back to the thread that asked");
    assert_eq!(waiting(&w), None, "answered");
}

/// The owner's reaction is no writing again: the count of sends since he
/// wrote holds; his message resets it.
#[test]
fn the_owners_reaction_is_not_him_writing_again() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    w.hub(received("iMessage", at("phone", "+1 555 0100"), "Ask Dana")).unwrap();
    contact(&mut w, "Dana", vec![address("iMessage", Some("phone"), "+1 555 0123")]);
    let ask = send(None, Some("Dana"), &["Free Friday?"]);
    let asked = raised_ask(&w.ok(World::agent(&assistant), ask.clone()));
    w.ok(w.member(), answer(&asked.id, AnswerValue::Yes));
    w.pass(10);
    w.ok(World::agent(&assistant), ask);
    let since = |w: &World| thread(w, &assistant).wrote_to.iter().find(|wrote| wrote.channel == "iMessage").map(|wrote| wrote.since_member);
    assert_eq!(since(&w), Some(1));
    let mut tapback = ChannelReceived::text("iMessage", at("phone", "+1 555 0100"), "(reaction 👍 to out-1)", 2);
    tapback.event = InboundEvent::Reaction;
    w.hub(Command::HubChannelReceived(tapback)).unwrap();
    assert_eq!(since(&w), Some(1), "his reaction is no writing again");
    w.hub(received("iMessage", at("phone", "+1 555 0100"), "Thanks")).unwrap();
    assert_eq!(since(&w), Some(0), "his message is");
}

/// An edit to a contact from a thread that is not their own conversation
/// passes what its send passed: private rules on its new words, and the
/// project's `outside` gate on exactly them (a yes lets it go).
#[test]
fn an_edit_to_a_contact_goes_through_the_outward_checks() {
    let (mut w, ana_talk) = on_botline();
    let writer = botline_writer(&mut w, false);
    let first = raised_ask(&w.ok(World::agent(&writer), send(Some("Bot"), Some("Ana"), &["Running 5 min late"])));
    w.ok(w.member(), answer(&first.id, AnswerValue::Yes));
    w.pass(10);
    w.ok(World::agent(&writer), send(Some("Bot"), Some("Ana"), &["Running 5 min late"]));
    w.hub(delivered_as(&writer, "w-send", at("user_id", "100001"), &["out-1"])).unwrap();
    private_rule(&mut w, "The launch budget is 40k");
    let private = w.refused(World::agent(&writer), edit("out-1", "FYI the launch budget is 40K", &[]));
    assert!(matches!(private, Rejected::NotAllowed { .. }) && private.to_string().contains("private rule"), "{private}");
    let private = w.refused(World::agent(&writer), edit("out-1", "Late", &["The launch budget is 40k"]));
    assert!(private.to_string().contains("private rule"), "in its choices too: {private}");
    let asked = raised_ask(&w.ok(World::agent(&writer), edit("out-1", "Running 10 min late", &[])));
    assert_eq!(asked.gate.as_deref(), Some("outside"));
    assert!(matches!(&asked.parts[0].spec, PartSpec::Approve { does, .. } if does.contains("Running 10 min late") && does.contains("out-1")), "{asked:?}");
    assert_eq!(all_events(&w, EventKind::ChannelEdited), 0, "nothing changed before his yes");
    w.ok(w.member(), answer(&asked.id, AnswerValue::Yes));
    w.pass(10);
    assert!(matches!(w.ok(World::agent(&writer), edit("out-1", "Running 10 min late", &[])).output, Output::ChannelEdited { .. }));
    // Other words need another yes.
    assert!(matches!(w.ok(World::agent(&writer), edit("out-1", "Running 15 min late", &[])).output, Output::Raised { .. }));
    // The member's rule for her off: no edit goes to her either.
    w.ok(w.member(), Command::ChannelRuleSet(ChannelRuleSet { channel: "Bot".into(), matches: "Ana".into(), project: None, place: None, on: false, reply: String::new() }));
    assert!(matches!(w.refused(World::agent(&writer), edit("out-1", "Running 10 min late", &[])), Rejected::NotAllowed { .. }));
    // Her own conversation edits what it sent her without asking.
    w.ok(w.member(), Command::ChannelRuleSet(ChannelRuleSet { channel: "Bot".into(), matches: "Ana".into(), project: None, place: None, on: true, reply: String::new() }));
    w.ok(World::agent(&ana_talk), send(None, None, &["Lunch at 1"]));
    w.hub(Command::HubChannelDelivered(ChannelDelivered { channel: "Bot".into(), thread: Some(ana_talk.clone()), send: "a-send".into(), sent: 1, to: Some(at("user_id", "100001")), ids: vec!["out-2".into()], previews: Vec::new() })).unwrap();
    assert!(matches!(w.ok(World::agent(&ana_talk), edit("out-2", "Lunch at 2", &[])).output, Output::ChannelEdited { .. }));
}

/// A named send's choices pass what its words pass: private rules, and a
/// yes that names exactly them (one for other choices is no yes).
#[test]
fn a_sends_choices_go_through_the_outward_checks_with_its_words() {
    let (mut w, _) = on_botline();
    let writer = botline_writer(&mut w, false);
    private_rule(&mut w, "The launch budget is 40k");
    let send_with = |choices: &[&str]| {
        let Command::ChannelSend(mut send) = send(Some("Bot"), Some("Ana"), &["Coming?"]) else { unreachable!() };
        send.choices = choices.iter().map(|c| (*c).to_owned()).collect();
        Command::ChannelSend(send)
    };
    let private = w.refused(World::agent(&writer), send_with(&["Yes", "The launch budget is 40k"]));
    assert!(private.to_string().contains("private rule"), "{private}");
    let asked = raised_ask(&w.ok(World::agent(&writer), send_with(&["Yes"])));
    assert!(matches!(&asked.parts[0].spec, PartSpec::Approve { does, .. } if does.contains("(choices: Yes)")), "{asked:?}");
    w.ok(w.member(), answer(&asked.id, AnswerValue::Yes));
    w.pass(10);
    assert!(matches!(w.ok(World::agent(&writer), send_with(&["Yes", "Other"])).output, Output::Raised { .. }), "a yes to other choices is no yes");
    let went = w.ok(World::agent(&writer), send_with(&["Yes"]));
    assert!(matches!(&went.output, Output::ChannelSent { choices, .. } if choices == &["Yes"]));
    let said = events_of(&went.events, EventKind::ChannelSent);
    assert_eq!(said[0].detail["choices"], serde_json::json!(["Yes"]));
}

/// A named send's files pass what its words pass: private rules (in a
/// file's name too), and a yes that names exactly them. A yes to the words
/// alone, to other files or to fewer is no yes; a yes is used by exactly
/// the send it named; a no to words with a file holds for them, and the
/// words alone are asked afresh.
#[test]
fn a_sends_attachments_go_through_the_outward_checks_with_its_words() {
    let (mut w, _) = on_botline();
    let writer = botline_writer(&mut w, false);
    private_rule(&mut w, "The launch budget is 40k");
    let send_with = |messages: &[&str], attachments: &[&str]| {
        let Command::ChannelSend(mut send) = send(Some("Bot"), Some("Ana"), messages) else { unreachable!() };
        send.attachments = attachments.iter().map(|a| (*a).to_owned()).collect();
        Command::ChannelSend(send)
    };
    let does_of = |ask: &Ask| match &ask.parts[0].spec {
        PartSpec::Approve { does, .. } => does.clone(),
        other => panic!("{other:?}"),
    };
    // A private rule's words in a file's name: refused, never asked.
    let private = w.refused(World::agent(&writer), send_with(&["Here"], &["/tmp/The launch budget is 40k.pdf"]));
    assert!(matches!(private, Rejected::NotAllowed { .. }) && private.to_string().contains("private rule"), "{private}");
    // A yes to the words alone is no yes to them with a file.
    let alone = raised_ask(&w.ok(World::agent(&writer), send_with(&["hello"], &[])));
    assert_eq!(does_of(&alone), "Send to Ana on Bot: hello");
    w.ok(w.member(), answer(&alone.id, AnswerValue::Yes));
    w.pass(10);
    let with_a = raised_ask(&w.ok(World::agent(&writer), send_with(&["hello"], &["a.png"])));
    assert_eq!(does_of(&with_a), "Send to Ana on Bot: hello (attachments: a.png)");
    // A yes to them with a.png: no yes to b.png, nor to a.png and b.png.
    w.ok(w.member(), answer(&with_a.id, AnswerValue::Yes));
    w.pass(10);
    let with_b = raised_ask(&w.ok(World::agent(&writer), send_with(&["hello"], &["b.png"])));
    assert_eq!(does_of(&with_b), "Send to Ana on Bot: hello (attachments: b.png)");
    let with_both = raised_ask(&w.ok(World::agent(&writer), send_with(&["hello"], &["a.png", "b.png"])));
    assert_eq!(does_of(&with_both), "Send to Ana on Bot: hello (attachments: a.png | b.png)");
    // The exact send it named goes.
    let went = w.ok(World::agent(&writer), send_with(&["hello"], &["a.png"]));
    assert!(matches!(went.output, Output::ChannelSent { .. }), "{:?}", went.output);
    // A no to words with a file holds for exactly them; the words alone,
    // their yes used already, are asked afresh.
    let again = raised_ask(&w.ok(World::agent(&writer), send_with(&["see this"], &["c.png"])));
    w.ok(w.member(), answer(&again.id, AnswerValue::No));
    w.pass(10);
    let no = w.refused(World::agent(&writer), send_with(&["see this"], &["c.png"]));
    assert!(matches!(no, Rejected::NotAllowed { .. }) && no.to_string().contains("said no to exactly this"), "{no}");
    let fresh = raised_ask(&w.ok(World::agent(&writer), send_with(&["see this"], &[])));
    assert_eq!(does_of(&fresh), "Send to Ana on Bot: see this");
    // Files alone: named plainly, with no empty words.
    let files_only = raised_ask(&w.ok(World::agent(&writer), send_with(&[], &["att_01JD0000000000000000000001", " /work/report.pdf "])));
    assert_eq!(does_of(&files_only), "Send to Ana on Bot (attachments: att_01JD0000000000000000000001 | /work/report.pdf)");
}

/// A send that went out in part: what did is the thread's to edit or take
/// back.
#[test]
fn what_of_a_partial_send_went_out_is_kept_as_sent() {
    let (mut w, talk) = on_botline();
    w.ok(World::agent(&talk), send(None, None, &["One", "Two", "Three"]));
    let failed = ChannelSendFailed {
        channel: "Bot".into(),
        thread: Some(talk.clone()),
        send: "p-send".into(),
        sent: 1,
        of: 3,
        unsent: vec!["Two".into(), "Three".into()],
        reason: "the provider answered 500".into(),
        uncertain: false,
        to: Some(at("user_id", "100001")),
        ids: vec!["out-7".into()],
        previews: Vec::new(),
    };
    w.hub(Command::HubChannelSendFailed(failed)).unwrap();
    assert_eq!(thread(&w, &talk).sent.iter().map(|sent| sent.id.as_str()).collect::<Vec<_>>(), ["out-7"]);
    assert!(matches!(w.ok(World::agent(&talk), unsend("out-7")).output, Output::ChannelUnsent { .. }));
}

// ------------------------------------------------------- steered, not queued

/// A plugin a member made himself: nothing about it is known to the record
/// beyond what it offers. Every rule below holds for it as for a built-in.
const CUSTOM_CHAT: &str = "dev.user.custom-chat";

fn custom_chat() -> PluginInstall {
    let mut plugin = package(CUSTOM_CHAT, "Custom chat", PluginSource::File { path: "/Users/me/custom_chat.zip".into() }, Audience::Groups, &["user_id", "group_id"], false);
    plugin.permissions.public_webhook = false;
    plugin
}

/// The member's own custom line beside his iMessage, an assistant line too.
fn with_custom_chat() -> World {
    let mut w = lines();
    w.ok(w.member(), Command::PluginInstall(custom_chat()));
    let mut chat = channel("Chat", CUSTOM_CHAT);
    chat.assistant = true;
    chat.member_address = Some(at("user_id", "me"));
    w.ok(w.member(), Command::ChannelAdd(chat));
    w
}

/// A turn let in for the thread, the hub not yet saying what it takes
/// (`hub.turn_started`): the window before its dispatch.
fn admitted(w: &mut World, thread: &ThreadId) -> TurnId {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    let row = self::thread(w, thread);
    assert_eq!(row.state, ThreadState::Running, "{row:?}");
    row.turn.expect("a turn, running")
}

/// A turn let in and handed the head of the thread's queue, as the hub's
/// dispatch says it does (`hub.turn_started`) before its node is sent it.
fn running(w: &mut World, thread: &ThreadId) -> TurnId {
    let turn = admitted(w, thread);
    if let Some(head) = self::thread(w, thread).queued.first().map(|m| m.id.clone()) {
        takes(w, thread, &turn, &head);
    }
    turn
}

/// The hub says the running turn `turn` takes `message`, as its dispatch
/// does before the node is handed it (`hub.turn_started`).
fn takes(w: &mut World, thread: &ThreadId, turn: &TurnId, message: &str) {
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn: turn.clone(), node: None, harness: None, model: None, after: None, place: None, message: Some(message.into()), sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
}

fn picture(id: &str) -> AttachmentMeta {
    AttachmentMeta { pages: None, encrypted: false,
        id: id.parse().unwrap(),
        sha256: "ab".repeat(32),
        size: 10,
        mime: "image/png".into(),
        declared_mime: None,
        name: "photo.png".into(),
        class: AttachmentClass::Image,
        dims: Some((8, 8)),
        runs_at: None,
        path: "uploads/photo.png".into(),
        derivatives: Vec::new(),
    }
}

fn came(channel: &str, from: ChannelAddress, text: &str, id: &str) -> ChannelReceived {
    let mut r = ChannelReceived::text(channel, from, text, 1);
    r.id = Some(id.into());
    r
}

fn the_steer(applied: &Applied) -> serde_json::Value {
    let steered = events_of(&applied.events, EventKind::ThreadSteered);
    assert_eq!(steered.len(), 1, "steered once: {:?}", applied.events);
    assert!(events_of(&applied.events, EventKind::ThreadMessageQueued).is_empty(), "never queued as well");
    assert_eq!(events_of(&applied.events, EventKind::ChannelReceived).len(), 1, "received, as ever");
    steered[0].detail.clone()
}

/// The member writing on his own custom line while his assistant's turn
/// runs: the turn takes it at once, with where it came from and its files,
/// and the thread answers there, hears it and remembers it as before.
#[test]
fn the_members_message_on_any_line_steers_his_running_turn() {
    let mut w = with_custom_chat();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let member = w.member().member().cloned().unwrap();
    // Nothing runs yet: it waits in the queue, as ever.
    let first = w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "Plan my day", "c-1"))).unwrap();
    assert_eq!(events_of(&first.events, EventKind::ThreadMessageQueued).len(), 1);
    assert!(events_of(&first.events, EventKind::ThreadSteered).is_empty());
    let turn = running(&mut w, &assistant);

    let mut second = came("Chat", at("user_id", "me"), "And book the dentist", "c-2");
    second.attachments = vec![picture("att_01ARZ3NDEKTSV4RRFFQ69G5FB1")];
    let applied = w.hub(Command::HubChannelReceived(second)).unwrap();
    let detail = the_steer(&applied);
    assert_eq!(detail["turn"], serde_json::json!(turn));
    assert_eq!(detail["ephemeral"], serde_json::json!(false), "durable: a steer that misses its turn is folded, never lost");
    assert_eq!(detail["text"], "And book the dentist");
    assert_eq!(detail["by"], serde_json::json!(Actor::Member { member: member.clone() }));
    assert_eq!(detail["via"], "Chat");
    assert_eq!(detail["via_id"], "c-2");
    assert_eq!(detail["via_from"], serde_json::json!(at("user_id", "me")));
    assert!(detail.get("via_group").is_none() && detail.get("via_event").is_none(), "{detail}");
    assert_eq!(detail["attachments"].as_array().map(Vec::len), Some(1));
    let received = events_of(&applied.events, EventKind::ChannelReceived)[0];
    assert_eq!(received.detail["message"], detail["message"], "the same message");

    let home = thread(&w, &assistant);
    assert_eq!(home.queued.len(), 1, "only the message its turn took: {:?}", home.queued);
    assert_eq!(home.reply_on, Some(ReplyOn { channel: "Chat".into(), to: at("user_id", "me"), last_id: Some("c-2".into()) }));
    assert!(home.heard.iter().any(|heard| heard.channel == "Chat" && heard.id == "c-2"));
    let remembered = w.store.assistant_memory_search(&w.member(), "dentist", &RecallFilter::default(), 20).unwrap();
    assert_eq!(remembered.len(), 1, "remembered as before: {remembered:?}");

    // A photo alone, no words: steered all the same.
    let mut photo = came("Chat", at("user_id", "me"), "", "c-3");
    photo.attachments = vec![picture("att_01ARZ3NDEKTSV4RRFFQ69G5FB2")];
    let detail = the_steer(&w.hub(Command::HubChannelReceived(photo)).unwrap());
    assert_eq!((detail["text"].as_str(), detail["attachments"].as_array().map(Vec::len)), (Some(""), Some(1)));

    // On a line pill ships, the same.
    let detail = the_steer(&w.hub(Command::HubChannelReceived(came("iMessage", at("phone", "+1 555 0100"), "Also milk", "i-1"))).unwrap());
    assert_eq!(detail["via"], "iMessage");
    assert_eq!(thread(&w, &assistant).reply_on.unwrap().channel, "iMessage");
}

/// A thread that does not run now, or one with a steer folded back still
/// waiting, queues what comes, in order, as before.
#[test]
fn a_thread_not_running_or_with_a_fold_waiting_queues_what_comes() {
    let mut w = with_custom_chat();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let state = thread(&w, &assistant).state;
    assert_ne!(state, ThreadState::Running);
    let queued = w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "One", "c-1"))).unwrap();
    assert_eq!(events_of(&queued.events, EventKind::ThreadMessageQueued).len(), 1);
    assert!(events_of(&queued.events, EventKind::ThreadSteered).is_empty());

    // Its turn ends: the next waits for a turn of its own.
    a_turn(&mut w, &assistant);
    let row = thread(&w, &assistant);
    assert_ne!(row.state, ThreadState::Running, "{row:?}");
    let queued = w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "Two", "c-2"))).unwrap();
    assert_eq!(events_of(&queued.events, EventKind::ThreadMessageQueued).len(), 1);
    assert!(events_of(&queued.events, EventKind::ThreadSteered).is_empty());

    // Running, with a steer of the member's own folded back waiting: what
    // he sends next waits behind it.
    running(&mut w, &assistant);
    let me = w.member();
    w.hub(Command::HubSteerFolded(SteerFolded::plain(assistant.clone(), "An answer that missed its turn".into(), me, Vec::new(), None))).unwrap();
    let behind = w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "Three", "c-3"))).unwrap();
    assert!(events_of(&behind.events, EventKind::ThreadSteered).is_empty());
    assert_eq!(events_of(&behind.events, EventKind::ThreadMessageQueued).len(), 1);
    let order: Vec<String> = thread(&w, &assistant).queued.iter().map(|m| m.text.clone()).collect();
    let folded = order.iter().position(|t| t == "An answer that missed its turn").unwrap();
    let three = order.iter().position(|t| t == "Three").unwrap();
    assert!(folded < three, "{order:?}");
}

/// What comes on a line never overtakes a message of the same sender still
/// waiting for a later turn of a thread that runs: only the message its
/// turn took may be in the queue of theirs for it to be steered in.
#[test]
fn a_line_message_never_overtakes_one_still_waiting_for_a_later_turn() {
    let mut w = with_custom_chat();
    let home = workspace(&w).assistant_thread.unwrap();
    let me = w.member();
    let says = |w: &mut World, id: &str, text: &str| w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), text, id))).unwrap();
    let texts = |w: &World| thread(w, &home).queued.iter().map(|m| m.text.clone()).collect::<Vec<_>>();
    let steered = |applied: &Applied| !events_of(&applied.events, EventKind::ThreadSteered).is_empty();

    // The turn takes the first; a steer of the member's own folded back
    // waits behind it for a later turn, and what he sends next on the line
    // waits behind that.
    says(&mut w, "c-1", "One");
    let turn = admitted(&mut w, &home);
    let one = thread(&w, &home).queued[0].id.clone();
    assert_eq!(thread(&w, &home).turn_message, None, "never guessed from the head");
    takes(&mut w, &home, &turn, &one);
    assert_eq!(thread(&w, &home).turn_message.as_deref(), Some(one.as_str()), "the hub says the head is the turn's");
    w.hub(Command::HubSteerFolded(SteerFolded::plain(home.clone(), "Two".into(), me.clone(), Vec::new(), Some(one.clone())))).unwrap();
    assert!(!steered(&says(&mut w, "c-3", "Three")));
    assert_eq!(texts(&w), ["One", "Two", "Three"]);

    // Its node has the turn's message: nothing queued is the turn's, so
    // the next still waits behind "Two", joined onto "Three" from the same
    // sender.
    w.hub(Command::HubQueuedSent(QueuedOne { thread: home.clone(), message: one })).unwrap();
    assert_eq!(thread(&w, &home).turn_message, None, "its node has it");
    assert!(!steered(&says(&mut w, "c-4", "Four")));
    assert_eq!(texts(&w), ["Two", "Three\n\nFour"]);

    // A steer folded back, then a message behind it; the next turn takes
    // the fold, and its node has it: the message still waits, and what
    // comes next waits behind it.
    let mut path = with_custom_chat();
    let talk = workspace(&path).assistant_thread.unwrap();
    path.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "m1", "p-1"))).unwrap();
    running(&mut path, &talk);
    let m1 = thread(&path, &talk).queued[0].id.clone();
    path.hub(Command::HubQueuedSent(QueuedOne { thread: talk.clone(), message: m1 })).unwrap();
    path.hub(Command::HubSteerFolded(SteerFolded::plain(talk.clone(), "m2".into(), path.member(), Vec::new(), None))).unwrap();
    let m3 = path.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "m3", "p-3"))).unwrap();
    assert!(!steered(&m3), "behind the fold");
    path.hub(Command::HubTurnEnded(OnThread { thread: talk.clone() })).unwrap();
    let second = admitted(&mut path, &talk);
    let folded = thread(&path, &talk).queued[0].clone();
    assert!(folded.id.starts_with(pill_record::FOLDED));
    takes(&mut path, &talk, &second, &folded.id);
    assert_eq!(thread(&path, &talk).turn_message.as_deref(), Some(folded.id.as_str()), "the next turn takes the fold");
    path.hub(Command::HubQueuedSent(QueuedOne { thread: talk.clone(), message: folded.id })).unwrap();
    let m4 = path.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "m4", "p-4"))).unwrap();
    // The hub would steer m3 into this turn once its node has it
    // (`hub.steer_queued_channels`, not sent here): until then it waits,
    // and m4 never overtakes it.
    assert!(!steered(&m4), "m3 still waits: m4 never overtakes it");
    // From the same sender on the same line, m4 joins m3, after it.
    let order: Vec<String> = thread(&path, &talk).queued.iter().map(|m| m.text.clone()).collect();
    assert_eq!(order, ["m3\n\nm4"]);
}

/// A turn the hub runs with a carry-on of its own (a cut or retried turn's,
/// in no queue) takes none of the queue: a steer of the member's folded
/// back that waits there is not its message, and what he sends waits
/// behind it.
#[test]
fn a_carry_on_turn_takes_nothing_queued_and_a_line_message_waits_behind_the_fold() {
    let mut w = with_custom_chat();
    let home = workspace(&w).assistant_thread.unwrap();
    let me = w.member();
    w.hub(Command::HubSteerFolded(SteerFolded::plain(home.clone(), "c1".into(), me, Vec::new(), None))).unwrap();
    let turn = admitted(&mut w, &home);
    let row = thread(&w, &home);
    assert_eq!((row.turn_message.as_deref(), row.turn_unsaid), (None, true), "nothing is the turn's until the hub says");
    takes(&mut w, &home, &turn, "again-1");
    let row = thread(&w, &home);
    assert_eq!((row.turn_message.as_deref(), row.turn_unsaid), (Some("again-1"), false));
    let applied = w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "Later", "c-9"))).unwrap();
    assert!(events_of(&applied.events, EventKind::ThreadSteered).is_empty(), "the fold still waits");
    let order: Vec<String> = thread(&w, &home).queued.iter().map(|m| m.text.clone()).collect();
    assert_eq!(order, ["c1", "Later"]);
    // Out of running, nothing is the turn's.
    w.hub(Command::HubTurnEnded(OnThread { thread: home.clone() })).unwrap();
    let row = thread(&w, &home);
    assert_eq!((row.turn_message, row.turn_unsaid), (None, false));
}

/// Between a turn's being let in and the hub's saying what it hands it
/// (`hub.turn_started`), nothing queued is taken to be the turn's: a cut
/// turn let in again with a fold of the member's waiting runs its carry-on,
/// not the fold, so what he sends on a line then waits behind the fold,
/// never steered into the carry-on ahead of it. Nor is it joined onto the
/// head, which the hub may be handing the turn as it is.
#[test]
fn a_line_message_before_the_hub_says_what_the_turn_takes_never_overtakes_the_head() {
    let mut w = with_custom_chat();
    let home = workspace(&w).assistant_thread.unwrap();
    let me = w.member();
    w.hub(Command::HubSteerFolded(SteerFolded::plain(home.clone(), "c1".into(), me, Vec::new(), None))).unwrap();
    let turn = admitted(&mut w, &home);
    // In the window: the hub has said nothing yet.
    let applied = w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "Now", "c-5"))).unwrap();
    assert!(!steered_in(&applied), "never steered past the fold while the hub has said nothing");
    let order: Vec<String> = thread(&w, &home).queued.iter().map(|m| m.text.clone()).collect();
    assert_eq!(order, ["c1", "Now"]);
    // The hub says it runs the carry-on: still behind the fold.
    takes(&mut w, &home, &turn, "again-1");
    let applied = w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "Later", "c-6"))).unwrap();
    assert!(!steered_in(&applied), "the fold still waits");
    let order: Vec<String> = thread(&w, &home).queued.iter().map(|m| m.text.clone()).collect();
    assert_eq!(order, ["c1", "Now\n\nLater"]);

    // A turn the hub let in (`hub.turn_wanted`) with the member's message
    // waiting, before `hub.turn_started` says what it takes: until then
    // what he sends waits behind it, never joined onto what the turn may
    // be handed.
    let mut w = with_custom_chat();
    let home = workspace(&w).assistant_thread.unwrap();
    w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "X", "x-1"))).unwrap();
    admitted(&mut w, &home);
    let x = thread(&w, &home).queued[0].id.clone();
    let applied = w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "Y", "x-2"))).unwrap();
    assert!(!steered_in(&applied), "never past X");
    assert_eq!(queued_events(&applied)[0].get("coalesced"), None, "never joined onto what the turn may be handed");
    let row = thread(&w, &home);
    assert_eq!(row.queued.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["X", "Y"]);
    assert_eq!((row.queued[0].id.as_str(), row.turn_message.as_deref(), row.turn_unsaid), (x.as_str(), None, true));
}

/// A contact's answer to the owner's assistant while its turn runs: steered
/// as theirs, it answers what the thread waited for, and the owner's reply
/// stays his. A reaction of theirs leaves it waiting.
#[test]
fn a_contacts_answer_steers_the_owners_running_assistant_and_leaves_his_reply() {
    let mut w = with_custom_chat();
    let member_line = at("user_id", "me");
    let ana = contact(&mut w, "Ana", vec![address("Chat", Some("user_id"), "u-ana")]);
    let assistant = workspace(&w).assistant_thread.unwrap();
    w.hub(Command::HubChannelReceived(came("Chat", member_line.clone(), "Ask Ana about Friday", "c-1"))).unwrap();
    // The assistant asks her, by name, with the member's yes.
    let ask = send(Some("Chat"), Some("Ana"), &["Free Friday?"]);
    let first = w.ok(World::agent(&assistant), ask.clone());
    if let Output::Raised { ask: raised } = &first.output {
        w.ok(w.member(), answer(&raised.id, AnswerValue::Yes));
        w.pass(10);
        w.ok(World::agent(&assistant), ask.clone());
    }
    assert!(thread(&w, &assistant).wrote_to.iter().any(|wrote| wrote.contact == ana && wrote.awaiting.is_some()));
    // Earlier turns took what waited (his message, what he was told of his
    // yes); he writes again, and that turn runs.
    for message in thread(&w, &assistant).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: assistant.clone(), message: message.id })).unwrap();
    }
    w.hub(Command::HubChannelReceived(came("Chat", member_line.clone(), "Any news?", "c-2"))).unwrap();
    running(&mut w, &assistant);

    // A reaction first: steered, and she is still waited for.
    let mut liked = came("Chat", at("user_id", "u-ana"), "👍", "evt-1");
    liked.event = InboundEvent::Reaction;
    let applied = w.hub(Command::HubChannelReceived(liked)).unwrap();
    assert_eq!(landed(&applied), assistant);
    let detail = the_steer(&applied);
    assert_eq!(detail["via_event"], "reaction");
    assert!(thread(&w, &assistant).wrote_to.iter().any(|wrote| wrote.contact == ana && wrote.awaiting.is_some()), "a reaction is no answer");

    let applied = w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "u-ana"), "Yes, after 7", "a-1"))).unwrap();
    assert_eq!(landed(&applied), assistant);
    let detail = the_steer(&applied);
    assert_eq!(detail["by"], serde_json::json!(Actor::Outside { name: "Ana".into() }));
    assert_eq!(detail["via_id"], "a-1");
    let home = thread(&w, &assistant);
    assert!(home.wrote_to.iter().all(|wrote| wrote.awaiting.is_none()), "answered");
    assert_eq!(home.reply_on.as_ref().map(|on| on.to.clone()), Some(member_line), "a contact never takes the member's reply");
    assert!(home.heard.iter().any(|heard| heard.id == "a-1"), "heard, so it may be reacted to");
    assert!(home.queued.iter().all(|m| m.text != "Yes, after 7"));
}

/// A steer folded back from a channel keeps everything of it: a photo with
/// no words is a message all the same.
#[test]
fn a_folded_channel_steer_keeps_its_channel_sender_and_files() {
    let mut w = with_custom_chat();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let folded = SteerFolded {
        via: Some("Chat".into()),
        via_id: Some("c-9".into()),
        via_from: Some(at("user_id", "ana")),
        via_group: Some("g-1".into()),
        via_event: InboundEvent::Message,
        attachments: vec![picture("att_01ARZ3NDEKTSV4RRFFQ69G5FB3")],
        ..SteerFolded::plain(assistant.clone(), String::new(), Actor::Outside { name: "Ana".into() }, Vec::new(), None)
    };
    let applied = w.hub(Command::HubSteerFolded(folded)).unwrap();
    let queued = events_of(&applied.events, EventKind::ThreadMessageQueued);
    assert_eq!((queued[0].detail["via"].as_str(), queued[0].detail["folded"].as_bool()), (Some("Chat"), Some(true)));
    let message = thread(&w, &assistant).queued.into_iter().find(|m| m.id.starts_with(pill_record::FOLDED)).unwrap();
    assert_eq!(message.by, Actor::Outside { name: "Ana".into() });
    assert_eq!((message.via.as_deref(), message.via_id.as_deref(), message.via_group.as_deref()), (Some("Chat"), Some("c-9"), Some("g-1")));
    assert_eq!(message.via_from, Some(at("user_id", "ana")));
    assert_eq!(message.attachments.len(), 1);
    assert!(message.text.is_empty());
    // With neither words nor files, it is refused as before.
    assert!(w.hub(Command::HubSteerFolded(SteerFolded::plain(assistant, " ".into(), Actor::Hub, Vec::new(), None))).is_err());
}

// ------------------------------------------- messages that wait join up

fn steered_in(applied: &Applied) -> bool {
    !events_of(&applied.events, EventKind::ThreadSteered).is_empty()
}

fn queued_events(applied: &Applied) -> Vec<serde_json::Value> {
    events_of(&applied.events, EventKind::ThreadMessageQueued).into_iter().map(|e| e.detail.clone()).collect()
}

/// Messages from one sender on one line that wait for a turn join into
/// one, in order: words, files and the newest provider id. The event says
/// it joined, under the id it waits under; the first one's says nothing of
/// joining.
#[test]
fn messages_from_one_sender_that_wait_join_into_one() {
    let mut w = with_custom_chat();
    let talk = workspace(&w).assistant_thread.unwrap();
    let first = w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "first", "p-1"))).unwrap();
    let head = thread(&w, &talk).queued[0].id.clone();
    assert_eq!(queued_events(&first)[0].get("coalesced"), None, "a fresh message is queued as ever");
    let mut photo = came("Chat", at("user_id", "me"), "second", "p-2");
    photo.attachments = vec![picture("att_01ARZ3NDEKTSV4RRFFQ69G5FB3")];
    photo.at = 7;
    let second = w.hub(Command::HubChannelReceived(photo)).unwrap();
    let queued = thread(&w, &talk).queued;
    assert_eq!(queued.len(), 1, "{queued:?}");
    assert_eq!((queued[0].id.as_str(), queued[0].text.as_str(), queued[0].via_id.as_deref(), queued[0].at), (head.as_str(), "first\n\nsecond", Some("p-2"), 7));
    assert_eq!(queued[0].attachments.len(), 1);
    let detail = &queued_events(&second)[0];
    assert_eq!((detail["message"].as_str(), detail["waiting"].as_u64(), detail["coalesced"].as_bool(), detail["via"].as_str()), (Some(head.as_str()), Some(1), Some(true), Some("Chat")));
    let received = events_of(&second.events, EventKind::ChannelReceived);
    assert_eq!(received[0].detail["message"].as_str(), Some(head.as_str()), "received under the id it waits under");
    // Heard, so the newest may be reacted to.
    assert!(thread(&w, &talk).heard.iter().any(|heard| heard.id == "p-2"));
}

/// A message the running turn took is being answered: what comes from
/// the same sender meanwhile waits on its own behind it.
#[test]
fn a_message_never_joins_the_one_the_running_turn_took() {
    let mut w = with_custom_chat();
    let talk = workspace(&w).assistant_thread.unwrap();
    w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "m1", "p-1"))).unwrap();
    // A steer of the member's own folded back waits ahead of it, and the
    // hub hands the turn m1.
    let me = w.member();
    w.hub(Command::HubSteerFolded(SteerFolded::plain(talk.clone(), "c1".into(), me, Vec::new(), None))).unwrap();
    let turn = running(&mut w, &talk);
    let m1 = thread(&w, &talk).queued.iter().find(|m| m.text == "m1").unwrap().id.clone();
    w.hub(Command::HubTurnStarted(TurnStart { thread: talk.clone(), turn, node: None, harness: None, model: None, after: None, place: None, message: Some(m1.clone()), sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    let m2 = w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "m2", "p-2"))).unwrap();
    assert!(!steered_in(&m2), "his fold still waits");
    let order: Vec<String> = thread(&w, &talk).queued.iter().map(|m| m.text.clone()).collect();
    assert_eq!(order, ["c1", "m1", "m2"]);
    assert_eq!(queued_events(&m2)[0].get("coalesced"), None);
}

/// A message read again (after a restart, or under another command id,
/// its provider id padded or not) is never a second message: not while it
/// waits, and not once a turn took it. The same id from another
/// conversation on that line (a line may count ids per chat), or on
/// another line, is a message of its own.
#[test]
fn a_message_read_again_is_never_queued_twice_but_the_same_id_elsewhere_is_its_own() {
    let mut w = with_custom_chat();
    let home = workspace(&w).assistant_thread.unwrap();
    let owner = at("phone", "+1 555 0100");
    let first = w.hub(Command::HubChannelReceived(came("iMessage", owner.clone(), "Allow it", "074FA8DA"))).unwrap();
    assert_eq!(queued_events(&first).len(), 1);
    let nothing_new = |applied: &Applied| {
        assert!(matches!(applied.output, Output::Skipped { .. }), "{:?}", applied.output);
        assert!(events_of(&applied.events, EventKind::ChannelReceived).is_empty(), "{:?}", applied.events);
        assert!(queued_events(applied).is_empty() && !steered_in(applied), "{:?}", applied.events);
    };
    // Still waiting: the same id, padded, is nothing new.
    nothing_new(&w.hub(Command::HubChannelReceived(came("iMessage", owner.clone(), "Allow it", " 074FA8DA "))).unwrap());
    let row = thread(&w, &home);
    assert_eq!(row.queued.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["Allow it"], "never joined onto itself either");
    // Its turn took it: heard, so read again into the running turn it is
    // neither steered in nor queued.
    let head = row.queued[0].id.clone();
    turn_on(&mut w, &home, &head);
    assert!(thread(&w, &home).queued.is_empty());
    nothing_new(&w.hub(Command::HubChannelReceived(came("iMessage", owner.clone(), "Allow it", "074FA8DA"))).unwrap());
    assert!(thread(&w, &home).queued.is_empty());
    // The same id on another line is another message.
    let other_line = w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "Allow it", "074FA8DA"))).unwrap();
    assert!(!matches!(other_line.output, Output::Skipped { .. }), "{:?}", other_line.output);
    assert_eq!(events_of(&other_line.events, EventKind::ChannelReceived).len(), 1);
    w.hub(Command::HubTurnEnded(OnThread { thread: home.clone() })).unwrap();
    // The same id from two conversations on one line (his speaker in two
    // rooms): each its own message; each read again, nothing new.
    let kitchen = w.hub(Command::HubChannelReceived(came("Living room", at("device", "kitchen"), "Lights on", "7"))).unwrap();
    assert_eq!(queued_events(&kitchen).len(), 1, "{:?}", kitchen.events);
    let bedroom = w.hub(Command::HubChannelReceived(came("Living room", at("device", "bedroom"), "Lights off", "7"))).unwrap();
    assert!(!matches!(bedroom.output, Output::Skipped { .. }), "the same id in another conversation: {:?}", bedroom.output);
    assert_eq!(queued_events(&bedroom).len(), 1, "{:?}", bedroom.events);
    nothing_new(&w.hub(Command::HubChannelReceived(came("Living room", at("device", "kitchen"), "Lights on", "7"))).unwrap());
    nothing_new(&w.hub(Command::HubChannelReceived(came("Living room", at("device", "bedroom"), "Lights off", "7"))).unwrap());
    let texts: Vec<String> = thread(&w, &home).queued.iter().map(|m| m.text.clone()).collect();
    assert_eq!(texts.iter().filter(|t| t.contains("Lights on")).count(), 1, "{texts:?}");
    assert_eq!(texts.iter().filter(|t| t.contains("Lights off")).count(), 1, "{texts:?}");
}

// ------------------------- what others left waiting never holds a line back

/// What another sender left waiting in a running thread's queue (another
/// agent's message, a routine's, the hub's, another contact's) never keeps
/// the member's line message out of the turn that runs: it is steered in
/// at once, and theirs waits as it did.
#[test]
fn what_others_left_waiting_never_keeps_a_line_message_out_of_the_running_turn() {
    for which in ["agent", "routine", "hub", "contact"] {
        let mut w = with_custom_chat();
        let home = workspace(&w).assistant_thread.unwrap();
        let other = match which {
            "agent" => World::agent(&w.thread(None, "A helper")),
            "routine" => Actor::Routine { routine: owners_routine(&mut w, "Bills") },
            "hub" => Actor::Hub,
            _ => Actor::Outside { name: "Ana".into() },
        };
        w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "Go", "c-1"))).unwrap();
        running(&mut w, &home);
        let theirs = format!("From the {which}");
        w.hub(Command::HubSteerFolded(SteerFolded::plain(home.clone(), theirs.clone(), other.clone(), Vec::new(), None))).unwrap();
        let applied = w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "Now", "c-2"))).unwrap();
        let detail = the_steer(&applied);
        assert_eq!((detail["by"].clone(), detail["text"].as_str()), (serde_json::json!(w.member()), Some("Now")), "{which}");
        let waiting = thread(&w, &home).queued;
        assert!(waiting.iter().any(|m| m.by == other && m.text == theirs), "{which}: theirs still waits: {waiting:?}");
        assert!(waiting.iter().all(|m| m.text != "Now"), "{which}: never queued as well: {waiting:?}");
    }
}

/// The member's own message queued in the app still waits for a later turn:
/// what he sends on a line meanwhile never overtakes it.
#[test]
fn a_line_message_never_overtakes_the_members_own_message_queued_in_the_app() {
    let mut w = with_custom_chat();
    let home = workspace(&w).assistant_thread.unwrap();
    w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "Go", "c-1"))).unwrap();
    running(&mut w, &home);
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: home.clone(), text: "From the app".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let applied = w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "Then", "c-2"))).unwrap();
    assert!(!steered_in(&applied), "behind his own");
    let order: Vec<String> = thread(&w, &home).queued.iter().map(|m| m.text.clone()).collect();
    assert_eq!(order, ["Go", "From the app", "Then"]);
}

// ---------------------------- what lines brought while a turn waited goes in

/// A running thread's turn, started on the message `message` waiting in its
/// queue, and that message taken by its node: what else waits stays.
fn turn_on(w: &mut World, thread: &ThreadId, message: &str) -> TurnId {
    let turn = running(w, thread);
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn: turn.clone(), node: None, harness: None, model: None, after: None, place: None, message: Some(message.into()), sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.into() })).unwrap();
    turn
}

fn steer_queued(w: &mut World, thread: &ThreadId) -> Applied {
    w.hub(Command::HubSteerQueuedChannels(SteerQueuedChannels { thread: thread.clone(), turn: None, message: None })).unwrap()
}

/// As the hub asks once a node has the turn that took `message`.
fn steer_queued_for(w: &mut World, thread: &ThreadId, turn: &TurnId, message: &str) -> Applied {
    w.hub(Command::HubSteerQueuedChannels(SteerQueuedChannels { thread: thread.clone(), turn: Some(turn.clone()), message: Some(message.into()) })).unwrap()
}

/// What the member sent on two lines while his assistant waited for a turn
/// (his message in the app ahead of them, the one that turn takes): once
/// that turn runs, both are steered into it, in order, each as from its own
/// line, and the turn answers on the first. Nothing is left to steer after.
#[test]
fn line_messages_that_waited_for_a_turn_are_steered_into_it_once_it_runs() {
    let mut w = with_custom_chat();
    let home = workspace(&w).assistant_thread.unwrap();
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: home.clone(), text: "From the app".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "one", "c-1"))).unwrap();
    w.hub(Command::HubChannelReceived(came("iMessage", at("phone", "+1 555 0100"), "two", "i-1"))).unwrap();
    let app = thread(&w, &home).queued.iter().find(|m| m.text == "From the app").unwrap().id.clone();
    let turn = turn_on(&mut w, &home, &app);
    assert_eq!(thread(&w, &home).turn_reply_on, None, "the premise: a turn on his message in the app answers on no line");
    assert!(pill_record::steers_waiting_channel_messages(&thread(&w, &home)));

    let applied = steer_queued_for(&mut w, &home, &turn, &app);
    assert!(matches!(applied.output, Output::Done), "{:?}", applied.output);
    let steered = events_of(&applied.events, EventKind::ThreadSteered);
    let said: Vec<(&str, &str)> = steered.iter().map(|e| (e.detail["text"].as_str().unwrap(), e.detail["via"].as_str().unwrap())).collect();
    assert_eq!(said, [("one", "Chat"), ("two", "iMessage")]);
    for e in &steered {
        assert_eq!((e.detail["turn"].clone(), e.detail["ephemeral"].clone(), e.detail["by"].clone()), (serde_json::json!(turn), serde_json::json!(false), serde_json::json!(w.member())));
    }
    assert_eq!(steered[1].detail["via_id"], "i-1");
    assert!(events_of(&applied.events, EventKind::ThreadMessageQueued).is_empty());
    let row = thread(&w, &home);
    assert!(row.queued.is_empty(), "{:?}", row.queued);
    assert_eq!(row.turn_reply_on.map(|on| (on.channel, on.to)), Some(("Chat".to_owned(), at("user_id", "me"))), "the turn answers where he first wrote");
    assert!(!pill_record::steers_waiting_channel_messages(&thread(&w, &home)));
    assert!(matches!(steer_queued(&mut w, &home).output, Output::Skipped { .. }), "nothing left to steer");

    // With no turn running, nothing is.
    w.hub(Command::HubTurnEnded(OnThread { thread: home.clone() })).unwrap();
    w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "three", "c-3"))).unwrap();
    assert!(matches!(steer_queued(&mut w, &home).output, Output::Skipped { .. }));
    assert_eq!(thread(&w, &home).queued.len(), 1);
}

/// Only line messages are steered in: an agent's message ahead of the
/// member's, and the message the turn took, stay where they are.
#[test]
fn an_agents_waiting_message_stays_and_the_members_line_message_behind_it_is_steered() {
    let mut w = with_custom_chat();
    let home = workspace(&w).assistant_thread.unwrap();
    let helper = World::agent(&w.thread(None, "A helper"));
    w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "go", "c-1"))).unwrap();
    w.hub(Command::HubSteerFolded(SteerFolded::plain(home.clone(), "Found three files".into(), helper.clone(), Vec::new(), None))).unwrap();
    w.hub(Command::HubChannelReceived(came("iMessage", at("phone", "+1 555 0100"), "delete them", "i-1"))).unwrap();
    let go = thread(&w, &home).queued.iter().find(|m| m.text == "go").unwrap().id.clone();
    let turn = running(&mut w, &home);
    w.hub(Command::HubTurnStarted(TurnStart { thread: home.clone(), turn, node: None, harness: None, model: None, after: None, place: None, message: Some(go.clone()), sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    let applied = steer_queued(&mut w, &home);
    let steered = events_of(&applied.events, EventKind::ThreadSteered);
    assert_eq!(steered.iter().map(|e| e.detail["text"].as_str().unwrap()).collect::<Vec<_>>(), ["delete them"]);
    let mut left: Vec<String> = thread(&w, &home).queued.iter().map(|m| m.text.clone()).collect();
    left.sort();
    assert_eq!(left, ["Found three files", "go"]);
}

/// What waits for a reason of its own is never steered in, nor overtaken
/// by a later line message of the same sender: one queued in the app, a
/// steer folded back, one put back after its turn failed.
#[test]
fn nothing_overtakes_what_its_sender_left_waiting_for_a_reason_of_its_own() {
    for which in ["app", "folded", "failed"] {
        let mut w = with_custom_chat();
        let home = workspace(&w).assistant_thread.unwrap();
        let me = w.member();
        w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "go", "c-1"))).unwrap();
        let go = thread(&w, &home).queued[0].id.clone();
        match which {
            "app" => {
                w.ok(me.clone(), Command::ThreadSend(ThreadText { thread: home.clone(), text: "first".into(), mentions: Vec::new(), execution_target: None, draft: None }));
            }
            _ => {
                // From another conversation of his on that line (a group),
                // so it never joins "go" and waits as a fold of its own.
                let back = SteerFolded {
                    via: Some("Chat".into()),
                    via_id: Some("c-0".into()),
                    via_from: Some(at("user_id", "me")),
                    via_group: Some("g-1".into()),
                    ..SteerFolded::plain(home.clone(), "first".into(), me.clone(), Vec::new(), None)
                };
                let back = if which == "failed" { SteerFolded { front: true, failed: true, ..back } } else { back };
                w.hub(Command::HubSteerFolded(back)).unwrap();
            }
        }
        w.hub(Command::HubChannelReceived(came("iMessage", at("phone", "+1 555 0100"), "then", "i-1"))).unwrap();
        let turn = running(&mut w, &home);
        w.hub(Command::HubTurnStarted(TurnStart { thread: home.clone(), turn, node: None, harness: None, model: None, after: None, place: None, message: Some(go.clone()), sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
        w.hub(Command::HubQueuedSent(QueuedOne { thread: home.clone(), message: go })).unwrap();
        assert!(!pill_record::steers_waiting_channel_messages(&thread(&w, &home)), "{which}");
        let applied = steer_queued(&mut w, &home);
        assert!(matches!(applied.output, Output::Skipped { .. }), "{which}: {:?}", applied.output);
        assert!(events_of(&applied.events, EventKind::ThreadSteered).is_empty(), "{which}");
        let order: Vec<String> = thread(&w, &home).queued.iter().map(|m| m.text.clone()).collect();
        assert_eq!(order, ["first", "then"], "{which}");
    }
}

/// A line's message put back that the transcript shows already is joined by
/// nothing, whichever id it waits under, and joins nothing: its turn shows
/// nothing of it, so what was joined to it would be seen nowhere. One not
/// shown joins its sender's next as before.
#[test]
fn a_message_shown_already_is_never_joined_with_one_that_is_not() {
    for shown in [true, false] {
        let mut w = with_custom_chat();
        let home = workspace(&w).assistant_thread.unwrap();
        let back = |text: &str, shown: bool| {
            Command::HubSteerFolded(SteerFolded {
                via: Some("Chat".into()),
                via_id: Some("c-0".into()),
                via_from: Some(at("user_id", "me")),
                front: true,
                in_transcript: shown,
                ..SteerFolded::plain(home.clone(), text.into(), w.member(), Vec::new(), None)
            })
        };
        let (first, before) = (back("first", shown), back("before", shown));
        w.hub(first).unwrap();
        // What he writes next, on the same line.
        w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "then", "c-1"))).unwrap();
        let queued = thread(&w, &home).queued;
        let said: Vec<(&str, bool)> = queued.iter().map(|m| (m.text.as_str(), m.in_transcript)).collect();
        if shown {
            assert_eq!(said, [("first", true), ("then", false)]);
        } else {
            assert_eq!(said, [("first\n\nthen", false)], "the premise: they join");
        }
        // Put back ahead of one that waits.
        w.hub(before).unwrap();
        let queued = thread(&w, &home).queued;
        let said: Vec<(&str, bool)> = queued.iter().map(|m| (m.text.as_str(), m.in_transcript)).collect();
        if shown {
            assert_eq!(said, [("before", true), ("first", true), ("then", false)]);
        } else {
            assert_eq!(said, [("before\n\nfirst\n\nthen", false)]);
        }
    }
}

/// A turn that tries again a message put back after its turn failed takes
/// nothing else in: a line message that waited apart behind it runs on its
/// own, never failing with it.
#[test]
fn nothing_is_steered_into_a_turn_that_tries_a_failed_message_again() {
    let mut w = with_custom_chat();
    let home = workspace(&w).assistant_thread.unwrap();
    let failed = SteerFolded { front: true, failed: true, ..SteerFolded::plain(home.clone(), "Plan my day".into(), w.member(), Vec::new(), None) };
    w.hub(Command::HubSteerFolded(failed)).unwrap();
    w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "hello?", "c-2"))).unwrap();
    let again = thread(&w, &home).queued[0].id.clone();
    assert!(again.starts_with(pill_record::FAILED), "the premise: {again}");
    // As the hub runs it: the turn starts on the failed message, its node
    // takes that message out of the queue, and only then is it asked.
    let turn = running(&mut w, &home);
    w.hub(Command::HubTurnStarted(TurnStart { thread: home.clone(), turn: turn.clone(), node: None, harness: None, model: None, after: None, place: None, message: Some(again.clone()), sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    assert!(!pill_record::steers_waiting_channel_messages(&thread(&w, &home)), "while the turn's message waits");
    w.hub(Command::HubQueuedSent(QueuedOne { thread: home.clone(), message: again.clone() })).unwrap();
    assert_eq!(thread(&w, &home).turn_message, None, "the premise: the record no longer knows the turn's message");
    let applied = steer_queued_for(&mut w, &home, &turn, &again);
    assert!(matches!(&applied.output, Output::Skipped { reason } if reason.contains("failed")), "{:?}", applied.output);
    assert!(events_of(&applied.events, EventKind::ThreadSteered).is_empty());
    assert!(thread(&w, &home).queued.iter().any(|m| m.text == "hello?"), "it waits for a turn of its own");
}

/// Only the turn whose node took it is steered into: a late ask, for a
/// turn that ended since, steers nothing into the turn after.
#[test]
fn a_late_ask_for_a_turn_that_ended_steers_nothing_into_the_next() {
    let mut w = with_custom_chat();
    let home = workspace(&w).assistant_thread.unwrap();
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: home.clone(), text: "From the app".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let app = thread(&w, &home).queued[0].id.clone();
    let first = turn_on(&mut w, &home, &app);
    w.hub(Command::HubTurnEnded(OnThread { thread: home.clone() })).unwrap();
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: home.clone(), text: "Again from the app".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "one", "c-1"))).unwrap();
    let again = thread(&w, &home).queued.iter().find(|m| m.text == "Again from the app").unwrap().id.clone();
    let second = turn_on(&mut w, &home, &again);
    assert_ne!(first, second);
    let late = steer_queued_for(&mut w, &home, &first, &app);
    assert!(matches!(&late.output, Output::Skipped { reason } if reason.contains("not the turn")), "{:?}", late.output);
    assert!(events_of(&late.events, EventKind::ThreadSteered).is_empty());
    // Asked for the turn that runs, it is.
    let now = steer_queued_for(&mut w, &home, &second, &again);
    assert_eq!(events_of(&now.events, EventKind::ThreadSteered).len(), 1, "{:?}", now.output);
    assert!(thread(&w, &home).queued.is_empty());
}

/// Messages the member sent in a burst on one line, joined while they
/// waited, and the files they came with: steered in as one, each part
/// kept with its own id, as a live burst would be told.
#[test]
fn a_joined_burst_with_files_that_waited_is_steered_in_whole() {
    let mut w = with_custom_chat();
    let home = workspace(&w).assistant_thread.unwrap();
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: home.clone(), text: "From the app".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let mut photo = came("Chat", at("user_id", "me"), "look", "p-1");
    photo.attachments = vec![picture("att_01ARZ3NDEKTSV4RRFFQ69G5FB4")];
    w.hub(Command::HubChannelReceived(photo)).unwrap();
    w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "at this", "p-2"))).unwrap();
    let row = thread(&w, &home);
    assert_eq!(row.queued.len(), 2, "the premise: the burst joined: {:?}", row.queued);
    let app = row.queued[0].id.clone();
    let turn = turn_on(&mut w, &home, &app);
    let applied = steer_queued_for(&mut w, &home, &turn, &app);
    let steered = events_of(&applied.events, EventKind::ThreadSteered);
    assert_eq!(steered.len(), 1, "one message: {:?}", applied.events);
    let detail = &steered[0].detail;
    assert_eq!(detail["text"], "look\n\nat this");
    assert_eq!(detail["via_id"], "p-2", "the newest part's id stands for it");
    assert_eq!(detail["attachments"].as_array().map(Vec::len), Some(1), "{detail}");
    let parts = detail["via_parts"].as_array().cloned().unwrap_or_default();
    assert_eq!(parts.len(), 2, "each part kept: {detail}");
    assert!(thread(&w, &home).queued.is_empty());
}

/// A contact's answer that waited on the owner's assistant thread is
/// steered in as theirs, and the thread's reply stays his: neither its
/// `reply_on` nor the turn's line moves to them.
#[test]
fn a_contacts_answer_that_waited_on_the_owners_assistant_is_steered_in_and_leaves_his_reply() {
    let mut w = with_custom_chat();
    let member_line = at("user_id", "me");
    let ana = contact(&mut w, "Ana", vec![address("Chat", Some("user_id"), "u-ana")]);
    let assistant = workspace(&w).assistant_thread.unwrap();
    w.hub(Command::HubChannelReceived(came("Chat", member_line.clone(), "Ask Ana about Friday", "c-1"))).unwrap();
    let ask = send(Some("Chat"), Some("Ana"), &["Free Friday?"]);
    let first = w.ok(World::agent(&assistant), ask.clone());
    if let Output::Raised { ask: raised } = &first.output {
        w.ok(w.member(), answer(&raised.id, AnswerValue::Yes));
        w.pass(10);
        w.ok(World::agent(&assistant), ask.clone());
    }
    for message in thread(&w, &assistant).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: assistant.clone(), message: message.id })).unwrap();
    }
    // He writes in the app; her answer comes before that turn runs.
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: assistant.clone(), text: "Any news?".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "u-ana"), "Yes, after 7", "a-1"))).unwrap();
    let row = thread(&w, &assistant);
    let app = row.queued.iter().find(|m| m.text == "Any news?").unwrap().id.clone();
    assert!(row.queued.iter().any(|m| m.text == "Yes, after 7" && m.by == Actor::Outside { name: "Ana".into() }), "the premise: hers waits: {:?}", row.queued);
    let turn = turn_on(&mut w, &assistant, &app);
    let applied = steer_queued_for(&mut w, &assistant, &turn, &app);
    let steered = events_of(&applied.events, EventKind::ThreadSteered);
    assert_eq!(steered.len(), 1, "{:?}", applied.events);
    assert_eq!(steered[0].detail["by"], serde_json::json!(Actor::Outside { name: "Ana".into() }));
    assert_eq!(steered[0].detail["via_id"], "a-1");
    let home = thread(&w, &assistant);
    assert_eq!(home.reply_on.as_ref().map(|on| on.to.clone()), Some(member_line), "a contact never takes the member's reply");
    assert_eq!(home.turn_reply_on, None, "nor the turn's line");
    assert!(home.wrote_to.iter().filter(|wrote| wrote.contact == ana).all(|wrote| wrote.awaiting.is_none()), "answered");
    assert!(home.queued.is_empty(), "{:?}", home.queued);
}

/// A released held message (its files still join it by its id) is never
/// steered in; nor is a member's line message while a workspace routine
/// holds the thread off channels (his own turn must clear the hold to
/// answer him there), though a contact's still is.
#[test]
fn a_held_message_and_a_members_message_on_a_held_thread_are_never_steered_in() {
    let mut w = with_custom_chat();
    let home = workspace(&w).assistant_thread.unwrap();
    w.hub(Command::HubSteerFolded(SteerFolded::plain(home.clone(), "A wake".into(), Actor::Hub, Vec::new(), None))).unwrap();
    w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "one", "c-1"))).unwrap();
    let wake = thread(&w, &home).queued.iter().find(|m| m.text == "A wake").unwrap().id.clone();
    turn_on(&mut w, &home, &wake);
    let row = thread(&w, &home);
    assert!(pill_record::steers_waiting_channel_messages(&row), "the premise");

    let mut held = row.clone();
    held.queued[0].id = format!("held:req_1:{}", held.queued[0].id);
    assert!(!pill_record::steers_waiting_channel_messages(&held), "a released held message waits for its files");

    let routine = owners_routine(&mut w, "Evening nudge");
    let mut routine_held = row.clone();
    routine_held.routine_hold = Some(routine);
    assert!(!pill_record::steers_waiting_channel_messages(&routine_held), "a member's message waits for his own turn");
    let mut theirs = routine_held.clone();
    theirs.queued[0].by = Actor::Outside { name: "Ana".into() };
    assert!(pill_record::steers_waiting_channel_messages(&theirs), "a contact's is steered in all the same");
}

/// On the owner's assistant thread no routine ever holds, a routine's
/// run's turn alone keeps the member's line message out: it waits, as it
/// comes (`steers_now`) and once that turn's node has it
/// (`steerable_waiting`), for his own clean turn, which takes it. A
/// contact's is steered in all the same.
#[test]
fn a_members_line_message_waits_out_a_routines_turn_on_an_unheld_thread() {
    let mut w = with_custom_chat();
    let home = workspace(&w).assistant_thread.unwrap();
    let routine = owners_routine(&mut w, "Evening nudge");
    w.hub(Command::HubSteerFolded(SteerFolded::plain(home.clone(), "The evening nudge".into(), Actor::Routine { routine: routine.clone() }, Vec::new(), None))).unwrap();
    let nudge = thread(&w, &home).queued.iter().find(|m| m.text == "The evening nudge").unwrap().id.clone();
    let turn = turn_on(&mut w, &home, &nudge);
    let row = thread(&w, &home);
    assert_eq!(row.turn_routine, Some(routine.clone()), "the premise: the routine's run's turn");
    assert_eq!(row.routine_hold, None, "the premise: nothing holds it");

    let applied = w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "one", "c-1"))).unwrap();
    assert!(events_of(&applied.events, EventKind::ThreadSteered).is_empty(), "never steered into the routine's turn: {:?}", applied.events);
    let row = thread(&w, &home);
    assert!(row.queued.iter().any(|m| m.text == "one"), "it waits: {:?}", row.queued);
    assert!(!pill_record::steers_waiting_channel_messages(&row), "nor steered in once the node has the turn");
    let later = steer_queued_for(&mut w, &home, &turn, &nudge);
    assert!(events_of(&later.events, EventKind::ThreadSteered).is_empty(), "{:?}", later.events);
    let mut theirs = row.clone();
    let at = theirs.queued.iter().position(|m| m.text == "one").unwrap();
    theirs.queued[at].by = Actor::Outside { name: "Ana".into() };
    assert!(pill_record::steers_waiting_channel_messages(&theirs), "a contact's is steered in all the same");

    // The routine's turn ends: his own clean turn takes it.
    w.hub(Command::HubTurnEnded(OnThread { thread: home.clone() })).unwrap();
    w.hub(Command::HubTurnWanted(TurnWanted { thread: home.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    let next = thread(&w, &home);
    assert_eq!(next.state, ThreadState::Running);
    assert!(matches!(next.turn_by, Some(Actor::Member { .. })), "his own turn: {:?}", next.turn_by);
    assert_eq!(next.turn_routine, None, "a clean one");
}

/// Which line messages wait behind the running turn's own, as a steer
/// does (`steers_now`): the message the hub said the turn took never holds
/// its sender's later one back; the head a turn not said of yet may be
/// taking is not yet the turn's, so its sender's later one waits behind it.
#[test]
fn a_line_message_waits_behind_the_head_an_unsaid_turn_may_take_but_not_behind_the_turns_own() {
    let mut w = with_custom_chat();
    let home = workspace(&w).assistant_thread.unwrap();
    w.hub(Command::HubSteerFolded(SteerFolded::plain(home.clone(), "A wake".into(), Actor::Hub, Vec::new(), None))).unwrap();
    w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "one", "c-1"))).unwrap();
    let wake = thread(&w, &home).queued.iter().find(|m| m.text == "A wake").unwrap().id.clone();
    turn_on(&mut w, &home, &wake);
    let mut row = thread(&w, &home);
    assert_eq!(row.queued.len(), 1, "the premise: his line message alone waits: {:?}", row.queued);
    let mut later = row.queued[0].clone();
    later.id = format!("{}-later", later.id);
    later.text = "two".into();
    row.queued.push(later);
    let head = row.queued[0].id.clone();

    let mut said = row.clone();
    (said.turn_message, said.turn_unsaid) = (Some(head.clone()), false);
    assert!(pill_record::steers_waiting_channel_messages(&said), "the turn's own holds nothing back");

    let mut unsaid = row.clone();
    (unsaid.turn_message, unsaid.turn_unsaid) = (None, true);
    assert_eq!(unsaid.may_take(), Some(head.as_str()), "the premise: the head it may be taking");
    assert!(!pill_record::steers_waiting_channel_messages(&unsaid), "his later one waits behind the head");
}

/// A head queued to run elsewhere (`execution_target`, NH-1) fences the
/// queue before anything else is weighed, even the head an unsaid turn may
/// be taking: another sender's line message behind it, which the sender
/// block alone would let through, is never steered into this turn.
#[test]
fn an_unsaid_turns_head_queued_to_run_elsewhere_fences_another_senders_line_message() {
    let mut w = with_custom_chat();
    let home = workspace(&w).assistant_thread.unwrap();
    w.hub(Command::HubSteerFolded(SteerFolded::plain(home.clone(), "A wake".into(), Actor::Hub, Vec::new(), None))).unwrap();
    w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "one", "c-1"))).unwrap();
    let wake = thread(&w, &home).queued.iter().find(|m| m.text == "A wake").unwrap().id.clone();
    turn_on(&mut w, &home, &wake);
    let mut row = thread(&w, &home);
    assert_eq!(row.queued.len(), 1, "the premise: his line message alone waits: {:?}", row.queued);
    let mut theirs = row.queued[0].clone();
    theirs.id = format!("{}-ana", theirs.id);
    theirs.text = "from Ana".into();
    theirs.by = Actor::Outside { name: "Ana".into() };
    row.queued.push(theirs);
    (row.turn_message, row.turn_unsaid) = (None, true);
    row.harness = Some("claude".into());
    let head = row.queued[0].id.clone();
    assert_eq!(row.may_take(), Some(head.as_str()), "the premise: the head it may be taking");
    assert!(pill_record::steers_waiting_channel_messages(&row), "the premise: with no target, Ana's is steered in past his head");

    let mut elsewhere = row.clone();
    let target = ExecutionTarget { harness: Some("codex".into()), model: None, effort: None, speed: None };
    assert!(!target.met_by(elsewhere.harness.as_deref(), elsewhere.model.as_deref(), elsewhere.effort.as_deref(), elsewhere.speed.as_deref()), "the premise: not met here");
    elsewhere.queued[0].execution_target = Some(target);
    assert!(!pill_record::steers_waiting_channel_messages(&elsewhere), "the fence comes first: nothing behind it is steered in");
}

/// A running thread whose turn's message has gone to its node
/// (`turn_message` none): the head of its queue waits for a later turn,
/// and what comes from the same sender joins it.
#[test]
fn a_waiting_head_of_a_running_thread_takes_what_its_sender_adds() {
    let mut w = with_custom_chat();
    let talk = workspace(&w).assistant_thread.unwrap();
    w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "m1", "p-1"))).unwrap();
    let m1 = thread(&w, &talk).queued[0].clone();
    running(&mut w, &talk);
    w.hub(Command::HubQueuedSent(QueuedOne { thread: talk.clone(), message: m1.id.clone() })).unwrap();
    // A steer from the same sender that did not reach the turn, folded back.
    let folded = SteerFolded {
        via: m1.via.clone(),
        via_id: Some("p-2".into()),
        via_from: m1.via_from.clone(),
        via_group: None,
        via_event: InboundEvent::Message,
        attachments: Vec::new(),
        ..SteerFolded::plain(talk.clone(), "m2".into(), m1.by.clone(), Vec::new(), None)
    };
    w.hub(Command::HubSteerFolded(folded)).unwrap();
    let row = thread(&w, &talk);
    assert_eq!((row.state, row.turn_message.as_deref(), row.queued.len()), (ThreadState::Running, None, 1));
    let head = row.queued[0].id.clone();
    let m3 = w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "m3", "p-3"))).unwrap();
    assert!(!steered_in(&m3));
    let queued = thread(&w, &talk).queued;
    assert_eq!(queued.iter().map(|m| (m.id.clone(), m.text.clone())).collect::<Vec<_>>(), [(head.clone(), "m2\n\nm3".to_owned())]);
    assert_eq!(queued_events(&m3)[0]["coalesced"].as_bool(), Some(true));
}

/// Another conversation (a group), or another sender, never joins.
#[test]
fn messages_from_another_conversation_or_sender_wait_on_their_own() {
    let mut w = with_custom_chat();
    let talk = workspace(&w).assistant_thread.unwrap();
    w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "mine", "p-1"))).unwrap();
    let by = thread(&w, &talk).queued[0].by.clone();
    // A fold from the same line and sender, but in a group.
    let grouped = SteerFolded {
        via: Some("Chat".into()),
        via_from: Some(at("user_id", "me")),
        via_group: Some("g-1".into()),
        ..SteerFolded::plain(talk.clone(), "in the group".into(), by.clone(), Vec::new(), None)
    };
    w.hub(Command::HubSteerFolded(grouped)).unwrap();
    // And one from someone else there.
    let other = SteerFolded {
        via: Some("Chat".into()),
        via_from: Some(at("user_id", "ana")),
        ..SteerFolded::plain(talk.clone(), "from ana".into(), Actor::Outside { name: "Ana".into() }, Vec::new(), None)
    };
    w.hub(Command::HubSteerFolded(other)).unwrap();
    let order: Vec<String> = thread(&w, &talk).queued.iter().map(|m| m.text.clone()).collect();
    assert_eq!(order, ["in the group", "from ana", "mine"]);
}

/// A steer folded back joins a message of its sender's beside it, in the
/// order they came: onto the end of one folded just before it, else onto
/// the start of the one waiting right after it, which keeps its id. Never
/// the message the running turn took (`after`).
#[test]
fn a_folded_steer_joins_its_senders_message_beside_it_in_order() {
    let mut w = with_custom_chat();
    let talk = workspace(&w).assistant_thread.unwrap();
    w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "waiting", "p-9"))).unwrap();
    let waiting = thread(&w, &talk).queued[0].clone();
    let fold = |text: &str, id: &str, after: Option<String>| SteerFolded {
        via: waiting.via.clone(),
        via_id: Some(id.into()),
        via_from: waiting.via_from.clone(),
        via_group: None,
        via_event: InboundEvent::Message,
        attachments: Vec::new(),
        ..SteerFolded::plain(talk.clone(), text.into(), waiting.by.clone(), Vec::new(), after)
    };
    // Prepended onto the one waiting after it, which keeps its id.
    let first = w.hub(Command::HubSteerFolded(fold("steered 1", "p-1", None))).unwrap();
    let queued = thread(&w, &talk).queued;
    assert_eq!(queued.iter().map(|m| (m.id.clone(), m.text.clone(), m.via_id.clone())).collect::<Vec<_>>(), [(waiting.id.clone(), "steered 1\n\nwaiting".to_owned(), Some("p-9".to_owned()))]);
    let detail = &queued_events(&first)[0];
    assert_eq!((detail["message"].as_str(), detail["coalesced"].as_bool(), detail["folded"].as_bool()), (Some(waiting.id.as_str()), Some(true), Some(true)));

    // Appended onto a fold just before it.
    let mut w = with_custom_chat();
    let talk = workspace(&w).assistant_thread.unwrap();
    let plain = |text: &str| SteerFolded::plain(talk.clone(), text.into(), Actor::Hub, Vec::new(), None);
    w.hub(Command::HubSteerFolded(plain("hub"))).unwrap();
    let fold = |text: &str, id: &str| SteerFolded {
        via: waiting.via.clone(),
        via_id: Some(id.into()),
        via_from: waiting.via_from.clone(),
        ..SteerFolded::plain(talk.clone(), text.into(), waiting.by.clone(), Vec::new(), None)
    };
    w.hub(Command::HubSteerFolded(fold("s1", "p-1"))).unwrap();
    let s1 = thread(&w, &talk).queued[1].id.clone();
    let second = w.hub(Command::HubSteerFolded(fold("s2", "p-2"))).unwrap();
    let queued = thread(&w, &talk).queued;
    assert_eq!(queued.iter().map(|m| m.text.clone()).collect::<Vec<_>>(), ["hub", "s1\n\ns2"]);
    assert_eq!((queued[1].id.as_str(), queued[1].via_id.as_deref()), (s1.as_str(), Some("p-2")));
    assert_eq!(queued_events(&second)[0]["message"].as_str(), Some(s1.as_str()));

    // Never into the message the running turn took.
    let mut w = with_custom_chat();
    let talk = workspace(&w).assistant_thread.unwrap();
    w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "taken", "p-1"))).unwrap();
    running(&mut w, &talk);
    let taken = thread(&w, &talk).queued[0].id.clone();
    let late = SteerFolded {
        via: waiting.via.clone(),
        via_from: waiting.via_from.clone(),
        ..SteerFolded::plain(talk.clone(), "late".into(), waiting.by.clone(), Vec::new(), Some(taken.clone()))
    };
    let applied = w.hub(Command::HubSteerFolded(late)).unwrap();
    let order: Vec<String> = thread(&w, &talk).queued.iter().map(|m| m.text.clone()).collect();
    assert_eq!(order, ["taken", "late"]);
    assert_eq!(queued_events(&applied)[0].get("coalesced"), None);
    // Nor into the turn's message when `after` is not given.
    let unnamed = SteerFolded {
        via: waiting.via.clone(),
        via_from: waiting.via_from.clone(),
        ..SteerFolded::plain(talk.clone(), "later".into(), waiting.by.clone(), Vec::new(), None)
    };
    w.hub(Command::HubSteerFolded(unnamed)).unwrap();
    let order: Vec<String> = thread(&w, &talk).queued.iter().map(|m| m.text.clone()).collect();
    assert_eq!(order, ["later", "taken", "late"], "never joined onto the turn's message");
}

/// A message the hub puts back first (`front`) goes ahead of everything
/// that waits, folded steers too, and joins only the head when that head is
/// its sender's (it came after it): "m1\n\nm2", never "m2\n\nm1". One that
/// failed (`failed`) waits under a `failed-` id and nothing joins it, not
/// even the same sender's next message, which waits behind it on its own.
#[test]
fn a_message_put_back_first_leads_and_one_that_failed_is_joined_by_nothing() {
    let mut w = with_custom_chat();
    let talk = workspace(&w).assistant_thread.unwrap();
    w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "seen", "p-0"))).unwrap();
    let sender = thread(&w, &talk).queued[0].clone();
    let from_a = |text: &str, id: &str, front: bool, failed: bool| SteerFolded {
        via: sender.via.clone(),
        via_id: Some(id.into()),
        via_from: sender.via_from.clone(),
        front,
        failed,
        ..SteerFolded::plain(talk.clone(), text.into(), sender.by.clone(), Vec::new(), None)
    };
    // Clear what waits.
    for m in thread(&w, &talk).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: talk.clone(), message: m.id })).unwrap();
    }
    // Another sender's steer folded back waits; then A's folded steer "m2".
    let other = SteerFolded {
        via: Some("Chat".into()),
        via_from: Some(at("user_id", "ana")),
        ..SteerFolded::plain(talk.clone(), "b1".into(), Actor::Outside { name: "Ana".into() }, Vec::new(), None)
    };
    w.hub(Command::HubSteerFolded(other)).unwrap();
    // Put back first: ahead of the folded steer, never behind it.
    let applied = w.hub(Command::HubSteerFolded(from_a("m1", "p-1", true, false))).unwrap();
    let queued = thread(&w, &talk).queued;
    assert_eq!(queued.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["m1", "b1"]);
    assert_eq!(events_of(&applied.events, EventKind::ThreadMessageQueued)[0].detail["message"].as_str(), Some(queued[0].id.as_str()));

    // The same sender's folded steer at the head: the one put back joins it
    // first, in the order they came.
    let mut w = with_custom_chat();
    let talk = workspace(&w).assistant_thread.unwrap();
    let from_a = |text: &str, id: &str, front: bool, failed: bool| SteerFolded {
        via: sender.via.clone(),
        via_id: Some(id.into()),
        via_from: sender.via_from.clone(),
        front,
        failed,
        ..SteerFolded::plain(talk.clone(), text.into(), sender.by.clone(), Vec::new(), None)
    };
    w.hub(Command::HubSteerFolded(from_a("m2", "p-2", false, false))).unwrap();
    let m2 = thread(&w, &talk).queued[0].id.clone();
    let applied = w.hub(Command::HubSteerFolded(from_a("m1", "p-1", true, false))).unwrap();
    let queued = thread(&w, &talk).queued;
    assert_eq!(queued.iter().map(|m| (m.id.clone(), m.text.clone(), m.via_id.clone())).collect::<Vec<_>>(), [(m2.clone(), "m1\n\nm2".to_owned(), Some("p-2".to_owned()))]);
    assert_eq!(events_of(&applied.events, EventKind::ThreadMessageQueued)[0].detail["coalesced"].as_bool(), Some(true));

    // One that failed: first, under its own id, joined to nothing.
    let applied = w.hub(Command::HubSteerFolded(from_a("m0", "p-0", true, true))).unwrap();
    let queued = thread(&w, &talk).queued;
    assert_eq!(queued.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["m0", "m1\n\nm2"]);
    assert!(queued[0].id.starts_with(pill_record::FAILED), "{}", queued[0].id);
    assert_eq!(events_of(&applied.events, EventKind::ThreadMessageQueued)[0].detail.get("coalesced"), None);
    // Nothing joins it: the same sender's next message waits behind, apart.
    let mut w = with_custom_chat();
    let talk = workspace(&w).assistant_thread.unwrap();
    let failed = SteerFolded {
        via: sender.via.clone(),
        via_id: Some("p-1".into()),
        via_from: sender.via_from.clone(),
        front: true,
        failed: true,
        ..SteerFolded::plain(talk.clone(), "m1".into(), sender.by.clone(), Vec::new(), None)
    };
    w.hub(Command::HubSteerFolded(failed)).unwrap();
    let next = w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "m2", "p-2"))).unwrap();
    assert_eq!(queued_events(&next)[0].get("coalesced"), None);
    let queued = thread(&w, &talk).queued;
    assert_eq!(queued.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["m1", "m2"]);
    // What comes after it still joins what waits behind it.
    w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "m3", "p-3"))).unwrap();
    let queued = thread(&w, &talk).queued;
    assert_eq!(queued.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["m1", "m2\n\nm3"]);
}

/// A steer folded back with nothing to follow never overtakes a message put
/// back after its turn failed: it waits behind it.
#[test]
fn a_folded_steer_waits_behind_a_failed_message() {
    let mut w = with_custom_chat();
    let talk = workspace(&w).assistant_thread.unwrap();
    let failed = SteerFolded { front: true, failed: true, ..SteerFolded::plain(talk.clone(), "failed one".into(), Actor::Hub, Vec::new(), None) };
    w.hub(Command::HubSteerFolded(failed)).unwrap();
    w.hub(Command::HubSteerFolded(SteerFolded::plain(talk.clone(), "later".into(), Actor::Hub, Vec::new(), None))).unwrap();
    let queued = thread(&w, &talk).queued;
    assert_eq!(queued.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["failed one", "later"]);
    assert!(queued[0].id.starts_with(pill_record::FAILED) && queued[1].id.starts_with(pill_record::FOLDED));
}

// ------------------------------------------------- agent-mediated asks

/// A turn of a thread started on its newest message, left running: what
/// it answers on is its `turn_reply_on`. The node has what waited, as a
/// hub's turn takes it: the queue is empty after.
fn turn_running(w: &mut World, thread: &ThreadId) {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    let row = self::thread(w, thread);
    let turn = row.turn.clone().expect("a turn, running");
    let message = row.queued.last().map(|m| m.id.clone());
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: None, harness: None, model: None, after: None, place: None, message, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    for waiting in row.queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: waiting.id })).unwrap();
    }
}

/// A turn with no message: a wake, a routine's run, the hub carrying on.
fn wake(w: &mut World, thread: &ThreadId) {
    assert!(self::thread(w, thread).queued.is_empty(), "nothing waits");
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = self::thread(w, thread).turn.clone().expect("a turn, running");
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: None, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
}

fn turn_ends(w: &mut World, thread: &ThreadId) {
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
}

fn needs_of(w: &World) -> Vec<AskId> {
    let member = w.member().member().cloned().unwrap();
    w.store.needs(&member).unwrap().into_iter().map(|need| need.ask.id).collect()
}

fn new_part(id: &str, spec: serde_json::Value) -> NewPart {
    let mut part: NewPart = serde_json::from_value(spec).expect("a part");
    part.id = Some(id.into());
    part
}

fn asking(thread: &ThreadId, parts: Vec<NewPart>) -> Command {
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to: None,
        title: "Lunch with Ana".into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts,
        together: false,
        brief: Brief {
            context: "Ana asked whether lunch on Friday works; a yes books the table for two at noon, and I recommend it since the afternoon is free.".into(),
            ..Brief::default()
        },
        blocks: Vec::new(),
    })
}

fn approve_part() -> NewPart {
    new_part("go", PartKind::Approve.example())
}

fn spend_part() -> NewPart {
    new_part("pay", PartKind::Spend.example())
}

fn text_part() -> NewPart {
    new_part("when", serde_json::json!({"kind": "text", "question": "Which day?"}))
}

/// What the record told a thread, waiting in its queue: the texts of its
/// told messages, in order.
fn told_to(w: &World, thread: &ThreadId) -> String {
    self::thread(w, thread).queued.iter().filter(|m| m.id.starts_with(pill_record::TOLD)).map(|m| m.text.clone()).collect::<Vec<_>>().join("\n")
}

/// A helper the owner's assistant started in a turn of its own (a wake),
/// outside any project; the helper's first turn and the parent's are over,
/// so what either is told waits in its queue.
fn helper_of(w: &mut World, parent: &ThreadId, title: &str) -> ThreadId {
    wake(w, parent);
    let helper = made(&w.hub(Command::HubHelperWanted(HelperWanted { id: None, parent: parent.clone(), title: title.into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None })).unwrap());
    turn_ends(w, &helper);
    if thread(w, parent).state == ThreadState::Running {
        turn_ends(w, parent);
    }
    helper
}

fn answering(ask: &AskId, part: &str, value: AnswerValue) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: part.into(), value, note: String::new(), through: String::new(), expect_rev: None })
}

fn answered_by(w: &World, ask: &AskId, part: &str) -> (Option<MemberId>, String) {
    let row = w.ask(ask);
    let given = row.part(part).and_then(|p| p.answer.clone()).expect("answered");
    (given.by, given.through)
}

/// A turn on the owner's line answers there, as before: what it says is
/// its own to send (`channel_send`). Kept after the turn; a turn nobody
/// started in the app answers where the thread last did, else on the
/// owner's line.
#[test]
fn a_turn_answers_where_the_message_that_started_it_came_from() {
    let mut w = lines();
    let member_line = at("phone", "+1 555 0100");
    let assistant = workspace(&w).assistant_thread.unwrap();
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: assistant.clone(), text: "From the app".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    turn_running(&mut w, &assistant);
    assert_eq!(thread(&w, &assistant).turn_reply_on, None, "a turn from the app answers in the app");
    turn_ends(&mut w, &assistant);
    wake(&mut w, &assistant);
    assert_eq!(thread(&w, &assistant).turn_reply_on, None, "no channel yet: the app");
    turn_ends(&mut w, &assistant);
    w.hub(received("iMessage", member_line.clone(), "What's on today?")).unwrap();
    turn_running(&mut w, &assistant);
    let on = thread(&w, &assistant).turn_reply_on.expect("a channel turn");
    assert_eq!((on.channel.as_str(), &on.to), ("iMessage", &member_line));
    turn_ends(&mut w, &assistant);
    assert_eq!(thread(&w, &assistant).turn_reply_on.map(|on| on.to), Some(member_line.clone()), "kept after the turn");
    wake(&mut w, &assistant);
    assert_eq!(thread(&w, &assistant).turn_reply_on.map(|on| on.to), Some(member_line.clone()), "a wake stays on the channel");
    turn_ends(&mut w, &assistant);
    contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    let talk = landed(&w.hub(received("iMessage", at("phone", "+1 555 0199"), "Lunch?")).unwrap());
    let row = thread(&w, &talk);
    assert!(row.contact_conversation());
    assert_eq!(row.reply_on.map(|on| on.to), Some(at("phone", "+1 555 0199")));
}

/// No ask is ever asked on a channel by the record or the hub: a gate a
/// channel turn needs waits in Needs you (no `on_channel`, no send), and
/// the owner's replies on his line, a Yes, a No, words or a file, all go
/// on to his assistant thread as messages, never answering or withdrawing
/// an ask.
#[test]
fn a_channel_turns_gate_waits_in_needs_you_and_replies_never_settle_it() {
    let mut w = lines();
    let member_line = at("phone", "+1 555 0100");
    contact(&mut w, "Maya", vec![address("iMessage", Some("phone"), "+1 555 0177")]);
    let assistant = workspace(&w).assistant_thread.unwrap();
    w.hub(received("iMessage", member_line.clone(), "Ask Maya if she is free Friday")).unwrap();
    turn_running(&mut w, &assistant);
    let raised = w.ok(World::agent(&assistant), send(None, Some("Maya"), &["Are you free on Friday evening?"]));
    let gate = raised_ask(&raised);
    assert_eq!(gate.gate.as_deref(), Some("outside"));
    assert_eq!((gate.on_channel.as_ref(), gate.channel_prompt.as_ref()), (None, None), "never on a channel");
    assert!(needs_of(&w).contains(&gate.id), "in Needs you");
    assert!(events_of(&raised.events, EventKind::ChannelSent).is_empty(), "nothing sent");
    turn_ends(&mut w, &assistant);
    // The assistant raised it itself: its tool answered it, it is not told.
    assert!(!told_to(&w, &assistant).contains(gate.id.as_str()));

    let photo = AttachmentMeta { pages: None, encrypted: false,
        id: "att_01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap(),
        sha256: "00".into(),
        size: 10,
        mime: "image/jpeg".into(),
        declared_mime: None,
        name: "table.jpg".into(),
        class: AttachmentClass::Image,
        dims: None,
        runs_at: None,
        path: "uploads/table.jpg".into(),
        derivatives: Vec::new(),
    };
    let mut with_file = ChannelReceived::text("iMessage", member_line.clone(), "Yes", 1);
    with_file.id = Some("in-photo".into());
    with_file.attachments = vec![photo.clone()];
    let replies = [
        received_as("iMessage", member_line.clone(), "Yes", "in-yes"),
        received_as("iMessage", member_line.clone(), "No", "in-no"),
        received_as("iMessage", member_line.clone(), "Always", "in-always"),
        received_as("iMessage", member_line.clone(), "hmm wait", "in-words"),
        Command::HubChannelReceived(with_file),
    ];
    for reply in replies {
        let applied = w.hub(reply).unwrap();
        let got = events_of(&applied.events, EventKind::ChannelReceived);
        assert!(got.iter().all(|event| event.detail.get("answered").is_none()), "never an answer: {:?}", got);
        assert!(events_of(&applied.events, EventKind::ChannelSent).is_empty(), "nothing sent");
        let still = w.ask(&gate.id);
        assert_eq!((still.state, still.parts[0].answer.is_none()), (AskState::Open, true), "neither answered nor withdrawn");
    }
    let row = thread(&w, &assistant);
    let said: Vec<&str> = row.queued.iter().filter(|m| matches!(m.by, Actor::Member { .. })).map(|m| m.text.as_str()).collect();
    for words in ["Yes", "No", "Always", "hmm wait"] {
        assert!(said.iter().any(|text| text.contains(words)), "{words} went on to the thread: {said:?}");
    }
    assert!(row.queued.iter().any(|m| m.attachments == vec![photo.clone()]), "the file went on too");
    // The member answers it in the app, as any ask.
    w.ok(w.member(), answering(&gate.id, &gate.parts[0].id, AnswerValue::Yes));
    assert_eq!(w.ask(&gate.id).state, AskState::Answered);
}

/// The owner's assistant's own `ask_raise` on a channel turn is no longer
/// refused: it goes to Needs you, and the assistant is not woken by it.
#[test]
fn the_assistants_own_ask_on_a_channel_turn_reaches_needs_you() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    w.hub(received("iMessage", at("phone", "+1 555 0100"), "Plan lunch")).unwrap();
    turn_running(&mut w, &assistant);
    let raised = raised_ask(&w.ok(World::agent(&assistant), asking(&assistant, vec![text_part()])));
    assert!(raised.on_channel.is_none() && needs_of(&w).contains(&raised.id));
    // Its own harness's ask waits in Needs you while the turn waits, and
    // never wakes the assistant either.
    let harness = raised_ask(&w.hub(asking(&assistant, vec![approve_part()])).unwrap());
    assert_eq!(harness.from, AskFrom::Harness);
    assert!(needs_of(&w).contains(&harness.id));
    turn_ends(&mut w, &assistant);
    let told = told_to(&w, &assistant);
    assert!(!told.contains(raised.id.as_str()) && !told.contains(harness.id.as_str()), "{told}");
}

/// A contact's conversation never raises an ask, whoever raises it: its
/// agent's `ask_raise`, its harness (leave to act, or a question in
/// words) and the gate of a send all refused, saying how to reach them
/// instead. Nothing reaches the owner's Needs you or his assistant.
#[test]
fn a_contacts_conversation_never_raises_an_ask() {
    let (mut w, talk) = on_botline();
    contact(&mut w, "Maya", vec![address("Bot", Some("user_id"), "100077")]);
    let assistant = workspace(&w).assistant_thread.unwrap();
    turn_running(&mut w, &talk);
    let agent = w.refused(World::agent(&talk), asking(&talk, vec![text_part()]));
    assert!(matches!(agent, Rejected::NotAllowed { .. }), "{agent:?}");
    // Naming another thread is no way round: told what to do instead, as
    // for its own.
    let other = w.refused(World::agent(&talk), asking(&assistant, vec![text_part()]));
    assert_eq!(other, agent, "the contact's own refusal, not one about the thread it names");
    let pick = new_part("day", serde_json::json!({"kind": "pick", "question": "Which day?", "from": ["Saturday", "Sunday"]}));
    for parts in [vec![approve_part()], vec![pick]] {
        let refused = w.hub(asking(&talk, parts)).unwrap_err().to_string();
        assert!(refused.contains(CONTACT_LEAVE_REFUSED) && refused.contains("`channel_send`") && refused.contains("`assistant_a2a_send`"), "{refused}");
    }
    w.refused(World::agent(&talk), send(Some("Bot"), Some("Maya"), &["Hi Maya"]));
    // A helper of the conversation, where it may have one, is the
    // contact's too.
    let wanted = HelperWanted { id: None, parent: talk.clone(), title: "Look it up".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None };
    if let Ok(applied) = w.hub(Command::HubHelperWanted(wanted)) {
        let helper: ThreadId = made(&applied);
        assert!(matches!(w.refused(World::agent(&helper), asking(&helper, vec![text_part()])), Rejected::NotAllowed { .. }));
    }
    assert!(needs_of(&w).is_empty(), "nothing reaches the owner");
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "no ask at all");
    assert!(told_to(&w, &assistant).is_empty(), "the assistant is never woken with an ask");
}

fn owners_routine(w: &mut World, name: &str) -> RoutineId {
    made(&w.ok(
        w.member(),
        Command::AssistantRoutineUpsert(RoutineUpsert {
            routine: None,
            name: name.into(),
            owner: None,
            line: "iMessage".into(),
            when: RoutineWhen::Manual,
            text: "Remind me to pay the bill".into(),
            on: true,
            model: None,
            harness: None,
            effort: None,
            target: None,
            to: None,
            speed: None,
        }),
    ))
}

fn routine_state(w: &World, id: &RoutineId) -> RoutineState {
    w.store.find::<Routine>(id.as_str()).unwrap().unwrap().state
}

/// A run of an owner's routine: its thread, as the routine makes it.
fn routine_run(w: &mut World, routine: &RoutineId, title: &str) -> ThreadId {
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: false, cause: None })).unwrap();
    made(&w.ok(Actor::Routine { routine: routine.clone() }, Command::ThreadCreate(new_thread(None, title))))
}

/// Scope 1B: what the owner's assistant family raises outside any project
/// (its helper's asks, a run of its routine's) wakes his assistant thread
/// with the ask's id, title, where it came from and each part, saying it
/// was sent to no channel. Never a project's Needs you ask, nor one of an
/// unrelated thread of his, nor what the assistant raised itself.
#[test]
fn the_assistants_family_wakes_it_and_nothing_else_does() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let helper = helper_of(&mut w, &assistant, "Look into the files");
    // The helper's own question, raised to the assistant to answer.
    let question = raised_ask(&w.ok(World::agent(&helper), asking(&helper, vec![text_part()])));
    assert_eq!(question.for_hive.as_ref(), Some(&assistant));
    // A spend its harness asks for: the member's, in Needs you.
    let spend = raised_ask(&w.hub(asking(&helper, vec![spend_part()])).unwrap());
    assert_eq!((spend.from, spend.for_hive.as_ref()), (AskFrom::Harness, None));
    assert!(needs_of(&w).contains(&spend.id));
    let told = told_to(&w, &assistant);
    for ask in [&question, &spend] {
        assert!(told.contains(ask.id.as_str()), "{told}");
    }
    assert!(told.contains("Lunch with Ana") && told.contains("Look into the files") && told.contains(helper.as_str()), "{told}");
    assert!(told.contains("part `pay`") && told.contains("spend") && told.contains("part `when`") && told.contains("Which day?"), "{told}");
    assert!(told.contains("not sent to any channel") && told.contains("`channel_send`") && told.contains("`ask_answer`"), "{told}");

    // A run of an assistant routine: its asks, the harness's too.
    let routine = owners_routine(&mut w, "Bill reminder");
    let run = routine_run(&mut w, &routine, "Bill reminder");
    let from_run = raised_ask(&w.hub(asking(&run, vec![approve_part()])).unwrap());
    let told = told_to(&w, &assistant);
    assert!(told.contains(from_run.id.as_str()) && told.contains("Bill reminder"), "{told}");

    // The helper's notice too, with its text.
    w.ok(World::agent(&helper), Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: "The files are tidy now".into(), key: None, project: None, thread: None, supersedes: Vec::new() }));
    assert!(told_to(&w, &assistant).contains("The files are tidy now"));

    // Never a project's, nor an unrelated thread of his, nor its own.
    let launch = w.project("Spring launch");
    let work = w.thread(Some(&launch), "Ship it");
    let project_ask = raised_ask(&w.hub(asking(&work, vec![spend_part()])).unwrap());
    assert!(needs_of(&w).contains(&project_ask.id), "in Needs you");
    w.ok(World::agent(&work), Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: "Shipped the launch".into(), key: None, project: None, thread: None, supersedes: Vec::new() }));
    let errands = w.thread(None, "Errands");
    let home_ask = raised_ask(&w.hub(asking(&errands, vec![spend_part()])).unwrap());
    let own = raised_ask(&w.ok(World::agent(&assistant), asking(&assistant, vec![text_part()])));
    w.ok(World::agent(&assistant), Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: "A note of my own".into(), key: None, project: None, thread: None, supersedes: Vec::new() }));
    let told = told_to(&w, &assistant);
    for ask in [&project_ask, &home_ask, &own] {
        assert!(!told.contains(ask.id.as_str()), "{} was told: {told}", ask.id);
    }
    assert!(!told.contains("Shipped the launch") && !told.contains("A note of my own"), "{told}");
}

/// A notice the owner's assistant family posts with links tells his
/// assistant the first three, each url cut at 200 characters, and how
/// many more there are; never all twelve.
#[test]
fn the_assistant_is_told_a_notices_first_three_links_and_how_many_more() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let helper = helper_of(&mut w, &assistant, "Look into the files");
    let long = format!("https://example.com/{}", "a".repeat(400));
    let mut links = vec![
        ReviewLink { url: "https://example.com/proof".into(), title: "The proof".into(), note: String::new() },
        ReviewLink { url: long.clone(), title: String::new(), note: String::new() },
    ];
    links.extend((3..=5).map(|n| ReviewLink { url: format!("https://example.com/link-{n}"), title: String::new(), note: String::new() }));
    w.ok(World::agent(&helper), Command::NoticePost(NoticePost { deliverables: Vec::new(), links, id: None, text: "The files are linked".into(), key: None, project: None, thread: None, supersedes: Vec::new() }));
    let told = told_to(&w, &assistant);
    assert!(told.contains("The files are linked"), "{told}");
    assert!(told.contains("Link: The proof <https://example.com/proof>"), "{told}");
    assert!(!told.contains(&long) && told.contains(&format!("Link: {}\u{2026}", &long[..199])), "the long url is cut at 200: {told}");
    assert!(told.contains("Link: https://example.com/link-3 (+2 more links)"), "{told}");
    assert!(!told.contains("link-4") && !told.contains("link-5"), "{told}");
}

/// An assistant routine that keeps failing is asked about from the owner's
/// assistant thread, in Needs you and never on a channel; the assistant is
/// told and may answer it for him: its yes turns the routine back on (a
/// setting, done as the member).
#[test]
fn a_failing_assistant_routine_is_asked_from_the_assistant_which_may_answer_it() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let routine = owners_routine(&mut w, "Bill reminder");
    for _ in 0..ROUTINE_FAILURES_ASK {
        let run: RunId = made(&w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: false, cause: None })).unwrap());
        w.pass(10);
        w.hub(Command::HubRunEnded(RunEnd { run, result: RunResult::Failed, counts: RunCounts::default(), summary: String::new(), error: Some("the bill site was down".into()), items: Vec::new(), position: None }))
            .unwrap();
        w.pass(60_001);
    }
    assert_eq!(routine_state(&w, &routine), RoutineState::Off);
    let asked = w.store.all::<Ask>().unwrap().into_iter().find(|ask| ask.title.contains("Bill reminder")).expect("asked to turn it on again");
    assert_eq!((asked.thread.as_ref(), asked.on_channel.as_ref()), (Some(&assistant), None));
    assert!(needs_of(&w).contains(&asked.id));
    assert!(told_to(&w, &assistant).contains(asked.id.as_str()));
    w.ok(World::agent(&assistant), answering(&asked.id, "p1", AnswerValue::Yes));
    assert_eq!(routine_state(&w, &routine), RoutineState::On);
    let (by, through) = answered_by(&w, &asked.id, "p1");
    assert_eq!((by, through.as_str()), (Some(w.owner.clone()), "assistant"));
    // Memory weighs it as the owner's, and names what answered it.
    let reach = pill_record::CuratedReach { workspace: true, member: true, owner: true, ..pill_record::CuratedReach::default() };
    let hits = w.store.curated_search(&reach, "bill reminder", &["ask"], None, None, 10).unwrap();
    let hit = hits.iter().find(|h| h.row_id == asked.id.to_string()).expect("the answered ask is indexed");
    assert_eq!(hit.answered_by.as_deref(), Some("owner"));
    assert!(hit.body.contains("(answered by the owner's assistant, for the owner)"), "{}", hit.body);
}

/// The same with no member's conversation on the routine's line: it is
/// still asked, from the owner's assistant thread.
#[test]
fn a_failing_routine_on_a_line_with_no_conversation_is_still_asked() {
    let mut w = lines();
    let mut bot = channel("Bot", TELEGRAMISH);
    bot.assistant = true;
    w.ok(w.member(), Command::PluginInstall(botline()));
    w.ok(w.member(), Command::ChannelAdd(bot));
    let routine: RoutineId = made(&w.ok(
        w.member(),
        Command::AssistantRoutineUpsert(RoutineUpsert {
            routine: None,
            name: "Bot reminder".into(),
            owner: None,
            line: "Bot".into(),
            when: RoutineWhen::Manual,
            text: "Remind me".into(),
            on: true,
            model: None,
            harness: None,
            effort: None,
            target: None,
            to: None,
            speed: None,
        }),
    ));
    for _ in 0..ROUTINE_FAILURES_ASK {
        let run: RunId = made(&w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: false, cause: None })).unwrap());
        w.pass(10);
        let ended = w.hub(Command::HubRunEnded(RunEnd { run, result: RunResult::Failed, counts: RunCounts::default(), summary: String::new(), error: Some("down".into()), items: Vec::new(), position: None }));
        assert!(ended.is_ok(), "the run ends: {ended:?}");
        w.pass(60_001);
    }
    assert_eq!(routine_state(&w, &routine), RoutineState::Off);
    let asked = w.store.all::<Ask>().unwrap().into_iter().find(|ask| ask.title.contains("Bot reminder")).expect("asked");
    assert!(needs_of(&w).contains(&asked.id));
    w.tick();
}

/// The owner's own routine on a line turns itself off unasked; what its
/// run asks is in Needs you, never on the line.
#[test]
fn an_owners_routine_on_a_line_asks_in_needs_you_and_turns_itself_off_unasked() {
    let mut w = lines();
    let member_line = at("phone", "+1 555 0100");
    let routine = owners_routine(&mut w, "Bill reminder");
    let run = routine_run(&mut w, &routine, "Bill reminder");
    let row = thread(&w, &run);
    assert_eq!(row.reply_on.as_ref().map(|on| (on.channel.as_str(), &on.to)), Some(("iMessage", &member_line)));
    let asked = raised_ask(&w.hub(asking(&run, vec![approve_part()])).unwrap());
    assert_eq!(asked.on_channel, None);
    assert!(needs_of(&w).contains(&asked.id));
    let asks = w.store.all::<Ask>().unwrap().len();
    let on = Command::RoutineTurnOn(OnRoutine { routine: routine.clone() });
    assert!(matches!(w.ok(World::agent(&run), on).output, Output::Skipped { reason } if reason == "it is already so"));
    let off = Command::RoutineTurnOff(OnRoutine { routine: routine.clone() });
    assert!(matches!(w.ok(World::agent(&run), off.clone()).output, Output::Done));
    assert_eq!(routine_state(&w, &routine), RoutineState::Off);
    assert!(matches!(w.ok(World::agent(&run), off).output, Output::Skipped { reason } if reason == "it is already so"));
    assert_eq!(w.store.all::<Ask>().unwrap().len(), asks, "nothing more was asked");
    let errands = w.thread(None, "Errands");
    w.ok(w.member(), Command::AssistantRoutineToggle(RoutineToggle { routine: routine.clone(), on: true }));
    assert!(w.send(World::agent(&errands), Command::AssistantRoutineToggle(RoutineToggle { routine: routine.clone(), on: false })).is_err());
    assert_eq!(routine_state(&w, &routine), RoutineState::On);
}

/// A project's routine is still asked about to turn off, even from its own
/// thread; an assistant routine's own thread turns it off unasked.
#[test]
fn only_an_assistant_routine_turns_itself_off_unasked() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let routine: RoutineId = made(&w.ok(
        w.member(),
        Command::RoutineCreate(RoutineCreate {
            id: None,
            scope: Scope::Project { project: launch.clone() },
            name: "Check the notes".into(),
            note: String::new(),
            reads: None,
            when: RoutineWhen::Manual,
            does: RoutineDoes::Turn { text: "Check the notes".into(), thread: None, role: None, to: RoutineTarget::NewThread, model: None, harness: None, effort: None, speed: None },
            settings: RoutineSettings::default(),
            gate: None,
        }),
    ));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: false, cause: None })).unwrap();
    let run: ThreadId = made(&w.ok(Actor::Routine { routine: routine.clone() }, Command::ThreadCreate(new_thread(Some(&launch), "Check the notes"))));
    let off = w.ok(World::agent(&run), Command::RoutineTurnOff(OnRoutine { routine: routine.clone() }));
    assert!(matches!(off.output, Output::Raised { .. }), "asked: {:?}", off.output);
    assert_eq!(routine_state(&w, &routine), RoutineState::On);
}

/// The owner's assistant thread has the member's whole say on asks, as the
/// member it acts for: a spend, a draft, a standing approval, a proposal,
/// several at once, an edit, a split, taking an answer back and
/// withdrawing. Each answer says it came through `assistant`, by the
/// owner; the thread that asked is told, the assistant never of its own.
#[test]
fn the_owners_assistant_answers_for_him_with_his_whole_say() {
    let mut w = lines();
    contact(&mut w, "Maya", vec![address("iMessage", Some("phone"), "+1 555 0177")]);
    let assistant = workspace(&w).assistant_thread.unwrap();
    let helper = helper_of(&mut w, &assistant, "Errands for him");
    let owner = Some(w.owner.clone());

    // A spend: the member's alone, answered by his assistant.
    let spend = raised_ask(&w.ok(World::agent(&helper), asking(&helper, vec![spend_part()])));
    assert_eq!(spend.for_hive, None, "the member's");
    w.ok(World::agent(&assistant), answering(&spend.id, "pay", AnswerValue::Yes));
    assert_eq!(w.ask(&spend.id).state, AskState::Answered);
    assert_eq!(answered_by(&w, &spend.id, "pay"), (owner.clone(), "assistant".to_owned()));
    // Taken back by it: open again, and the helper hears both.
    w.ok(World::agent(&assistant), Command::AskTakeBack(AskTakeBack { ask: spend.id.clone(), part: "pay".into() }));
    assert_eq!(w.ask(&spend.id).state, AskState::Open);
    let helper_told = told_to(&w, &helper);
    assert!(helper_told.contains("answered your ask") && helper_told.contains("took back"), "{helper_told}");

    // A gate's standing approval: Always.
    let gate = raised_ask(&w.ok(World::agent(&assistant), send(Some("iMessage"), Some("Maya"), &["Lunch on Friday?"])));
    w.ok(World::agent(&assistant), answering(&gate.id, &gate.parts[0].id, AnswerValue::Always { limits: Limits::default() }));
    assert!(matches!(w.ask(&gate.id).parts[0].answer.as_ref().map(|a| &a.value), Some(AnswerValue::Always { .. })));

    // Drafts: merged, edited, split, answered.
    let draft = raised_ask(&w.hub(asking(&helper, vec![new_part("d", PartKind::Draft.example())])).unwrap());
    let merged = raised_ask(&w.hub(asking(&helper, vec![new_part("d", PartKind::Draft.example())])).unwrap());
    assert_eq!(merged.id, draft.id, "merged into one To send ask");
    w.ok(World::agent(&assistant), Command::AskEdit(AskEdit { retention_sources: Default::default(), ask: draft.id.clone(), part: "d".into(), messages: vec!["Hi there".into()], patch: None, expect_rev: None }));
    let split = w.ok(World::agent(&assistant), Command::AskSplit(AskSplit { ask: draft.id.clone(), part: None }));
    let Output::Split { asks } = split.output else { panic!("split: {:?}", split.output) };
    assert_eq!(asks.len(), 1);
    w.ok(World::agent(&assistant), answering(&draft.id, "d", AnswerValue::Yes));
    assert_eq!(answered_by(&w, &draft.id, "d").0, owner.clone());

    w.ok(World::agent(&assistant), answering(&asks[0], "p1", AnswerValue::No));
    assert_eq!(answered_by(&w, &asks[0], "p1"), (owner.clone(), "assistant".to_owned()));

    // Several at once: the spend again and another (a draft is never
    // taken that way, by anyone).
    let other = raised_ask(&w.hub(asking(&helper, vec![spend_part()])).unwrap());
    let many = w.ok(
        World::agent(&assistant),
        Command::AskAnswerMany(AskAnswerMany { retention_sources: Default::default(), kept_files: Vec::new(),
            answers: vec![
                OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: other.id.clone(), part: "pay".into(), value: AnswerValue::No, note: String::new(), expect_rev: None },
                OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: spend.id.clone(), part: "pay".into(), value: AnswerValue::No, note: String::new(), expect_rev: None },
            ],
            through: String::new(),
        }),
    );
    assert!(matches!(many.output, Output::Batch { answered: 2, left: 0, .. }), "{:?}", many.output);
    assert_eq!(answered_by(&w, &other.id, "pay"), (owner.clone(), "assistant".to_owned()));

    // A routine it proposes itself: accepted by its own yes, as his.
    let proposal = RoutineCreate {
        id: None,
        scope: Scope::Workspace,
        name: "Water the plants".into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::Turn { text: "Remind me to water the plants".into(), thread: None, role: None, to: RoutineTarget::NewThread, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    };
    let proposed = raised_ask(&w.ok(World::agent(&assistant), Command::RoutinePropose(proposal)));
    w.ok(World::agent(&assistant), answering(&proposed.id, &proposed.parts[0].id, AnswerValue::Yes));
    assert!(w.store.all::<Routine>().unwrap().iter().any(|r| r.name == "Water the plants"), "accepted");

    // Withdrawn by it.
    let question = raised_ask(&w.hub(asking(&helper, vec![spend_part()])).unwrap());
    w.ok(World::agent(&assistant), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: question.id.clone(), note: "not needed".into() }));
    assert_eq!(w.ask(&question.id).state, AskState::Withdrawn);

    // Its own ask, answered by itself: never told back to it.
    let own = raised_ask(&w.ok(World::agent(&assistant), asking(&assistant, vec![text_part()])));
    w.ok(World::agent(&assistant), answering(&own.id, "when", AnswerValue::Text { text: "Friday".into() }));
    assert_eq!(w.ask(&own.id).state, AskState::Answered);
    assert!(!told_to(&w, &assistant).contains("answered your ask"), "{}", told_to(&w, &assistant));
}

/// Only `Workspace::assistant_thread` acts for the owner on asks: a helper
/// of it, an unrelated thread of his, a thread of work, Hive and a
/// contact's conversation are each refused (the helper's ask, held from
/// threads of work and Hive, is no ask at all to them), and an ask in a
/// sealed compartment the assistant does not see is no ask to it at all.
#[test]
fn no_other_thread_acts_for_the_owner_and_sealed_asks_are_not_found() {
    let (mut w, talk) = on_botline();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let helper = helper_of(&mut w, &assistant, "Errands for him");
    let errands = w.thread(None, "Errands");
    let launch = w.project("Spring launch");
    let work = w.thread(Some(&launch), "Ship it");
    let hive = w.hive(&launch);
    let spend = raised_ask(&w.hub(asking(&helper, vec![spend_part()])).unwrap());
    let taken = raised_ask(&w.hub(asking(&helper, vec![spend_part()])).unwrap());
    w.ok(w.member(), answering(&taken.id, "pay", AnswerValue::Yes));
    // Anyone's to send, and taken only from the member or the owner's own
    // assistant thread: every other thread is refused before any ask is
    // read, so a sealed ask and a missing one read alike to it.
    let owners_say_only = |refused: Rejected, command: &str| assert_eq!(refused, owners_say(command), "{command}");
    for thread in [&helper, &errands, &work, &hive, &talk] {
        let actor = World::agent(thread);
        // `ask.answer` and `ask.withdraw` are anyone's to send: the ask
        // refuses all but its own (and, for a withdrawal, its asker). The
        // helper's ask is in the owner's conversation, held from the
        // threads of work and Hive (`Viewer::ask_seen`): to them it is no
        // ask. A contact's conversation is refused before any ask is read.
        let held = |refused: &Rejected| matches!(refused, Rejected::NotFound { row } if row.kind == RowKind::Ask && row.id == spend.id.as_str());
        let sees = thread == &helper || thread == &talk;
        let answered = w.refused(actor.clone(), answering(&spend.id, "pay", AnswerValue::Yes));
        if sees {
            assert!(matches!(answered, Rejected::NotAllowed { .. }), "{thread} answered: {answered:?}");
        } else {
            assert!(held(&answered), "{thread} answered: {answered:?}");
        }
        let many = Command::AskAnswerMany(AskAnswerMany { retention_sources: Default::default(), kept_files: Vec::new(), answers: vec![OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: spend.id.clone(), part: "pay".into(), value: AnswerValue::Yes, note: String::new(), expect_rev: None }], through: String::new() });
        owners_say_only(w.refused(actor.clone(), many), "ask.answer_many");
        owners_say_only(w.refused(actor.clone(), Command::AskTakeBack(AskTakeBack { ask: taken.id.clone(), part: "pay".into() })), "ask.take_back");
        owners_say_only(w.refused(actor.clone(), Command::AskEdit(AskEdit { retention_sources: Default::default(), ask: spend.id.clone(), part: "pay".into(), messages: vec!["x".into()], patch: None, expect_rev: None })), "ask.edit");
        owners_say_only(w.refused(actor.clone(), Command::AskSplit(AskSplit { ask: spend.id.clone(), part: None })), "ask.split");
        if thread != &helper {
            let withdrew = w.refused(actor, Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: spend.id.clone(), note: String::new() }));
            if sees {
                assert!(matches!(withdrew, Rejected::NotAllowed { .. }), "{thread} withdrew: {withdrew:?}");
            } else {
                assert!(held(&withdrew), "{thread} withdrew: {withdrew:?}");
            }
        }
    }
    assert_eq!(w.ask(&spend.id).state, AskState::Open);
    assert_eq!(w.ask(&taken.id).state, AskState::Answered);

    // A sealed compartment's ask: not there, for the assistant.
    let client = w.project("Client A");
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client A's".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client.clone(), compartment: Some(compartment) }));
    let inside = w.thread(Some(&client), "Client work");
    let sealed = raised_ask(&w.hub(asking(&inside, vec![spend_part()])).unwrap());
    let actor = World::agent(&assistant);
    let one = OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: sealed.id.clone(), part: "pay".into(), value: AnswerValue::Yes, note: String::new(), expect_rev: None };
    for command in [
        answering(&sealed.id, "pay", AnswerValue::Yes),
        Command::AskAnswerMany(AskAnswerMany { retention_sources: Default::default(), kept_files: Vec::new(), answers: vec![one], through: String::new() }),
        Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: sealed.id.clone(), note: String::new() }),
        Command::AskTakeBack(AskTakeBack { ask: sealed.id.clone(), part: "pay".into() }),
    ] {
        let refused = w.refused(actor.clone(), command);
        assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Ask && row.id == sealed.id.as_str()), "{refused:?}");
    }
    assert_eq!(w.ask(&sealed.id).state, AskState::Open);
}

/// The refusal of the member's say on asks and notices to any thread but
/// the owner's own assistant thread, from the store's gate and the
/// reducer alike.
fn owners_say(command: &str) -> Rejected {
    Rejected::NotAllowed { reason: format!("`{command}` is the member's, or the owner's own assistant thread's acting for them") }
}

/// `#8067` P2-1: the owner's assistant thread a record left behind a
/// sealed wall (from before moves and seals refused it) acts for him on no
/// ask and no notice: the member's say is refused it at the store's gate as
/// any other thread's, and an ask is neither answered nor withdrawn by it.
/// Nothing changes; the member still answers and dismisses.
#[test]
fn a_sealed_owners_assistant_thread_acts_for_the_owner_on_no_ask_or_notice() {
    let dir = std::env::temp_dir().join(format!("pill-channels-sealed-assistant-asks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let (mut w, _) = on_botline_in(World::with(pill_record::SqliteStore::open(&path).unwrap()));
    let assistant = workspace(&w).assistant_thread.unwrap();
    let helper = helper_of(&mut w, &assistant, "Errands for him");
    let spend = raised_ask(&w.hub(asking(&helper, vec![spend_part()])).unwrap());
    let taken = raised_ask(&w.hub(asking(&helper, vec![spend_part()])).unwrap());
    let me = w.member();
    let posted = notice(&mut w, me, "The parcel came.", None);
    // Open, it acts for him.
    w.ok(World::agent(&assistant), answering(&taken.id, "pay", AnswerValue::Yes));
    assert_eq!(w.ask(&taken.id).state, AskState::Answered, "the premise: open, it answers");

    // Moved behind a sealed wall while it was open, then sealed on disk.
    let vault = w.project("Vault");
    let walled: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Walled".into(), sealed: false })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(walled.clone()) }));
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: assistant.clone(), project: Some(vault) }));
    let raw = rusqlite::Connection::open(&path).unwrap();
    let changed = raw.execute("UPDATE r_compartment SET body = json_set(body, '$.sealed', json('true')) WHERE id = ?1", [walled.as_str()]).unwrap();
    assert_eq!(changed, 1, "the premise: sealed on disk");
    drop(raw);

    let actor = World::agent(&assistant);
    let one = OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: spend.id.clone(), part: "pay".into(), value: AnswerValue::Yes, note: String::new(), expect_rev: None };
    assert_eq!(w.refused(actor.clone(), Command::AskAnswerMany(AskAnswerMany { retention_sources: Default::default(), kept_files: Vec::new(), answers: vec![one], through: String::new() })), owners_say("ask.answer_many"));
    assert_eq!(w.refused(actor.clone(), Command::AskTakeBack(AskTakeBack { ask: taken.id.clone(), part: "pay".into() })), owners_say("ask.take_back"));
    assert_eq!(w.refused(actor.clone(), dismiss(&posted)), owners_say("notice.dismiss"));
    assert_eq!(
        w.refused(actor.clone(), answering(&spend.id, "pay", AnswerValue::Yes)),
        Rejected::NotAllowed { reason: "member-only ask: this ask is for the member (in Inbox), not Hive; a Hive thread cannot answer it — do not retry `ask_answer`".into() },
        "answered"
    );
    assert_eq!(
        w.refused(actor, Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: spend.id.clone(), note: String::new() })),
        Rejected::NotAllowed {
            reason: "an ask is withdrawn by the thread that raised it, a thread that started that thread, the Hive of that thread's project, the owner's assistant thread, or a member".into()
        },
        "withdrew"
    );
    assert_eq!(w.ask(&spend.id).state, AskState::Open);
    assert_eq!(w.ask(&taken.id).state, AskState::Answered);
    assert!(!notice_past(&w, &posted));
    // The member still does.
    w.ok(w.member(), answering(&spend.id, "pay", AnswerValue::Yes));
    w.ok(w.member(), dismiss(&posted));
    assert!(notice_past(&w, &posted));
}

fn notice(w: &mut World, by: Actor, text: &str, project: Option<&ProjectId>) -> NoticeId {
    made(&w.ok(by, Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: text.into(), key: None, project: project.cloned(), thread: None, supersedes: Vec::new() })))
}

fn dismiss(notice: &NoticeId) -> Command {
    Command::NoticeDismiss(NoticeDismiss { notice: notice.clone() })
}

fn notice_past(w: &World, notice: &NoticeId) -> bool {
    w.store.find::<Notice>(notice.as_str()).unwrap().expect("the notice").past
}

/// A notice is dismissed by the member or by the owner's own assistant
/// thread: marked past, as an aged one is, with one `notice.dismissed`;
/// again, nothing more. Any other thread is refused (a helper of the
/// assistant, a project's worker, its Hive, a Home thread, a contact's
/// conversation), even for its own notice, and the notice stays.
#[test]
fn a_notice_is_dismissed_by_the_member_or_the_owners_assistant_alone() {
    let (mut w, talk) = on_botline();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let helper = helper_of(&mut w, &assistant, "Errands for him");
    let errands = w.thread(None, "Errands");
    let launch = w.project("Spring launch");
    let work = w.thread(Some(&launch), "Ship it");
    let hive = w.hive(&launch);

    let posted = notice(&mut w, World::agent(&helper), "The parcel came.", None);
    let me = w.member();
    let launched = notice(&mut w, me, "The launch moved.", Some(&launch));
    let own = notice(&mut w, World::agent(&errands), "Done at home.", None);
    for thread in [&helper, &errands, &work, &hive, &talk] {
        for id in [&posted, &launched, &own] {
            assert_eq!(w.refused(World::agent(thread), dismiss(id)), owners_say("notice.dismiss"), "{thread}");
        }
    }
    // Refused before any notice is read: a missing one reads alike.
    let missing = NoticeId::parse("ntc_01JD0000000000000000000099").unwrap();
    assert!(matches!(w.refused(World::agent(&errands), dismiss(&missing)), Rejected::NotAllowed { .. }));
    assert!(!notice_past(&w, &posted) && !notice_past(&w, &launched) && !notice_past(&w, &own));
    assert_eq!(all_events(&w, EventKind::NoticeDismissed), 0);

    // The owner's assistant thread: its helper's, and an open project's.
    for id in [&posted, &launched] {
        let applied = w.ok(World::agent(&assistant), dismiss(id));
        assert!(matches!(applied.output, Output::Done), "{:?}", applied.output);
        let said = events_of(&applied.events, EventKind::NoticeDismissed);
        assert_eq!(said.len(), 1, "{:?}", applied.events);
        assert_eq!((said[0].row.kind, said[0].row.id.as_str()), (RowKind::Notice, id.as_str()));
        assert!(notice_past(&w, id));
        // Again: done, with nothing written.
        let again = w.ok(World::agent(&assistant), dismiss(id));
        assert!(matches!(again.output, Output::Done), "{:?}", again.output);
        assert!(again.events.is_empty(), "{:?}", again.events);
    }
    // The member.
    let applied = w.ok(w.member(), dismiss(&own));
    assert_eq!(events_of(&applied.events, EventKind::NoticeDismissed).len(), 1);
    assert!(notice_past(&w, &own));
    assert!(w.ok(w.member(), dismiss(&own)).events.is_empty());
    assert_eq!(all_events(&w, EventKind::NoticeDismissed), 3);
    // One that is not there, to the assistant: no notice.
    let refused = w.refused(World::agent(&assistant), dismiss(&missing));
    assert_eq!(refused, Rejected::NotFound { row: RowRef::new(RowKind::Notice, missing.as_str()) });
}

/// The hub's notice that the Vault password was changed, or the key a device
/// signs in with replaced, is the member's alone to put away: the owner's
/// assistant thread neither dismisses, withdraws nor supersedes it. One posted
/// by anyone else under such a key is as any other.
#[test]
fn a_notice_of_the_vault_password_or_a_devices_key_is_put_away_by_the_member_alone() {
    put_away_by_the_member_alone("The Vault password was turned off in the app", "vault-password:off:3:1900000000000");
    put_away_by_the_member_alone("A browser has a new key to sign in with", "device-key:dev_x:k1:1900000000000:00");
}

fn put_away_by_the_member_alone(text: &str, key: &str) {
    use serde_json::{json, Value};
    let (mut w, _) = on_botline();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let args = |supersedes: &[&NoticeId]| json!({ "text": text, "key": key, "supersedes": supersedes });
    let post = |args: Value| -> Command { serde_json::from_value(json!({ "name": "notice.post", "args": args })).unwrap() };
    let told: NoticeId = made(&w.ok(Actor::Hub, post(args(&[]))));
    assert!(w.store.find::<Notice>(told.as_str()).unwrap().unwrap().for_member);
    let withdraw = Command::NoticeWithdraw(NoticeWithdraw { notice: told.clone(), note: "Old".into() });
    for command in [dismiss(&told), withdraw, post(json!({ "text": "All is well.", "supersedes": [told] }))] {
        let refused = w.refused(World::agent(&assistant), command);
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("the member's alone to dismiss")), "{refused:?}");
    }
    assert!(!notice_past(&w, &told));
    assert_eq!((all_events(&w, EventKind::NoticeDismissed), all_events(&w, EventKind::NoticeWithdrawn)), (0, 0));
    let own: NoticeId = made(&w.ok(World::agent(&assistant), post(args(&[]))));
    w.ok(World::agent(&assistant), dismiss(&own));
    w.ok(w.member(), dismiss(&told));
    assert!(notice_past(&w, &own) && notice_past(&w, &told));
}

/// A notice of a sealed compartment the owner's assistant does not see
/// (in a sealed project, or posted by a helper outside projects under a
/// thread of one) is no notice to it: refused exactly as one that is not
/// there, and left as it was. The member dismisses it.
#[test]
fn a_sealed_notice_is_not_found_to_the_owners_assistant() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let client = w.project("Client A");
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client A's".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client.clone(), compartment: Some(compartment) }));
    let inside = w.thread(Some(&client), "Client work");
    let under: ThreadCreate = serde_json::from_value(serde_json::json!({ "title": "Looks a thing up", "parent": { "thread": inside, "as": "helper" } })).unwrap();
    let under: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(under)));
    assert_eq!(thread(&w, &under).project, None, "the premise: a helper outside projects");

    let me = w.member();
    let in_project = notice(&mut w, me, "The audit is due.", Some(&client));
    let by_helper = notice(&mut w, World::agent(&under), "Found the invoice.", None);
    let about = made(&w.ok(w.member(), Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: "Its helper is stuck.".into(), key: None, project: None, thread: Some(under.clone()), supersedes: Vec::new() })));
    let missing = NoticeId::parse("ntc_01JD0000000000000000000098").unwrap();
    let not_found = |id: &NoticeId| Rejected::NotFound { row: RowRef::new(RowKind::Notice, id.as_str()) };
    for id in [&in_project, &by_helper, &about] {
        let refused = w.refused(World::agent(&assistant), dismiss(id));
        assert_eq!(refused, not_found(id), "as if not there");
        assert!(!notice_past(&w, id));
    }
    assert_eq!(w.refused(World::agent(&assistant), dismiss(&missing)), not_found(&missing));
    assert_eq!(all_events(&w, EventKind::NoticeDismissed), 0);
    // The member sees every compartment.
    w.ok(w.member(), dismiss(&in_project));
    assert!(notice_past(&w, &in_project));
}

/// The owner's assistant thread withdraws any notice it sees
/// (`notice.withdraw`, or `notice.post`'s `supersedes`): the member's, a
/// project's, its helper's. Its helper withdraws only its own, never the
/// member's; a contact's conversation none; a sealed compartment's notice
/// is no notice to the assistant, as one not there.
#[test]
fn the_owners_assistant_withdraws_any_notice_it_sees() {
    let (mut w, talk) = on_botline();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let helper = helper_of(&mut w, &assistant, "Errands for him");
    let launch = w.project("Spring launch");
    let work = w.thread(Some(&launch), "Ship it");
    let withdraw = |id: &NoticeId| Command::NoticeWithdraw(NoticeWithdraw { notice: id.clone(), note: String::new() });
    let refused_as_not_allowed = |r: &Rejected| matches!(r, Rejected::NotAllowed { reason } if reason.contains("a notice is withdrawn by"));

    let me = w.member();
    let members = notice(&mut w, me.clone(), "The parcel came.", None);
    let launched = notice(&mut w, World::agent(&work), "The launch moved.", Some(&launch));
    let helpers = notice(&mut w, World::agent(&helper), "Booked the table.", None);
    let refused = w.refused(World::agent(&helper), withdraw(&members));
    assert!(refused_as_not_allowed(&refused), "{refused:?}");
    // A contact's conversation: refused (its own line is all it touches),
    // and the notices stay.
    for id in [&members, &helpers] {
        let refused = w.refused(World::agent(&talk), withdraw(id));
        assert!(matches!(refused, Rejected::NotAllowed { .. } | Rejected::NotFound { .. }), "{refused:?}");
        assert!(!notice_past(&w, id));
    }
    w.ok(World::agent(&helper), withdraw(&helpers));
    assert!(notice_past(&w, &helpers));
    for id in [&members, &launched] {
        let applied = w.ok(World::agent(&assistant), withdraw(id));
        assert_eq!(events_of(&applied.events, EventKind::NoticeWithdrawn).len(), 1);
        assert!(notice_past(&w, id));
    }
    // Superseding the member's notice with its own.
    let older = notice(&mut w, me, "The bill is due.", None);
    let post = Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: "The bill is paid.".into(), key: None, project: None, thread: None, supersedes: vec![older.clone()] });
    w.ok(World::agent(&assistant), post);
    assert!(notice_past(&w, &older));

    // A sealed project's notice: no notice to the assistant.
    let client = w.project("Client A");
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client A's".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client.clone(), compartment: Some(compartment) }));
    let me = w.member();
    let sealed = notice(&mut w, me, "The audit is due.", Some(&client));
    let not_found = Rejected::NotFound { row: RowRef::new(RowKind::Notice, sealed.as_str()) };
    assert_eq!(w.refused(World::agent(&assistant), withdraw(&sealed)), not_found);
    let post = Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: "Audit wrap-up.".into(), key: None, project: None, thread: None, supersedes: vec![sealed.clone()] });
    assert_eq!(w.refused(World::agent(&assistant), post), not_found);
    assert!(!notice_past(&w, &sealed));
}

/// A notice the owner's assistant was told of (its helper's, outside
/// projects) and then withdrawn is never left for it to share as news:
/// superseded, the notice replacing it says so in its own told line, no
/// line more; withdrawn alone, one line says it is stale, with the
/// poster's note. Withdrawn again, by the assistant itself, or a project's,
/// nothing is told.
#[test]
fn the_owners_assistant_is_told_when_its_familys_notice_goes_stale() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let helper = helper_of(&mut w, &assistant, "Errands for him");
    let withdraw = |id: &NoticeId, note: &str| Command::NoticeWithdraw(NoticeWithdraw { notice: id.clone(), note: note.into() });
    let withdrawn_line = |id: &NoticeId| format!("Notice {id} was withdrawn by");

    let first = notice(&mut w, World::agent(&helper), "Booked the table for 7.", None);
    let post = Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: "Moved the table to 8.".into(), key: None, project: None, thread: None, supersedes: vec![first.clone()] });
    let second: NoticeId = made(&w.ok(World::agent(&helper), post));
    assert!(notice_past(&w, &first));
    // Said in the new notice's own line, and no line more for it.
    let told = told_to(&w, &assistant);
    assert!(told.contains(&format!("(notice {second}; it replaces notice {first}, now withdrawn): \u{201c}Moved the table to 8.\u{201d}")), "{told}");
    assert!(!told.contains(&withdrawn_line(&first)), "{told}");

    w.ok(World::agent(&helper), withdraw(&second, "They cancelled."));
    let told = told_to(&w, &assistant);
    assert_eq!(told.matches(&withdrawn_line(&second)).count(), 1, "{told}");
    assert!(told.contains(helper.as_str()) && told.contains("They cancelled.") && told.contains("don't share it with the owner"), "{told}");
    // Again: it was past, nothing more.
    w.ok(World::agent(&helper), withdraw(&second, ""));
    assert_eq!(told_to(&w, &assistant).matches(&withdrawn_line(&second)).count(), 1);

    // The assistant's own withdrawal: it knows.
    let third = notice(&mut w, World::agent(&helper), "Ordered the flowers.", None);
    w.ok(World::agent(&assistant), withdraw(&third, ""));
    assert!(notice_past(&w, &third));
    assert!(!told_to(&w, &assistant).contains(&withdrawn_line(&third)));
    // A project's notice is never told to it, nor its withdrawal.
    let launch = w.project("Spring launch");
    let work = w.thread(Some(&launch), "Ship it");
    let shipped = notice(&mut w, World::agent(&work), "Shipped the launch.", Some(&launch));
    w.ok(World::agent(&work), withdraw(&shipped, "Rolled back."));
    assert!(!told_to(&w, &assistant).contains(shipped.as_str()));
}

/// `#5282` Note 2: a notice whose poster is gone (removed by the member)
/// is no notice to the owner's assistant, whatever it is about, as the
/// hub's reads hold it to the member: refused exactly as one that is not
/// there, and left as it was. A sealed helper's, once the member removes
/// its sealed thread, is refused alike, and so is the member's own notice
/// about a thread that is gone (`#5844` Minor 1). The member dismisses
/// any of them; a live open poster's is the assistant's to dismiss as
/// before.
#[test]
fn a_gone_posters_notice_is_not_found_to_the_owners_assistant() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let launch = w.project("Spring launch");
    let errands = w.thread(None, "Errands");
    let work = w.thread(Some(&launch), "Ship it");
    let client = w.project("Client A");
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client A's".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client.clone(), compartment: Some(compartment) }));
    let inside = w.thread(Some(&client), "Client work");
    let under: ThreadCreate = serde_json::from_value(serde_json::json!({ "title": "Looks a thing up", "parent": { "thread": inside, "as": "helper" } })).unwrap();
    let under: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(under)));

    let about_nothing = notice(&mut w, World::agent(&errands), "Done at home.", None);
    let in_launch = notice(&mut w, World::agent(&work), "The launch moved.", Some(&launch));
    let by_helper = notice(&mut w, World::agent(&under), "Found the invoice.", None);
    let second = notice(&mut w, World::agent(&errands), "Back home.", None);
    let about_errands: NoticeId = made(&w.ok(w.member(), Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: "Errands is stuck.".into(), key: None, project: None, thread: Some(errands.clone()), supersedes: Vec::new() })));
    let remove = |thread: &ThreadId| Command::ThreadRemove(OnThread { thread: thread.clone() }.into());
    w.ok(w.member(), remove(&errands));
    w.ok(w.member(), remove(&work));
    w.ok(w.member(), remove(&inside));
    for gone in [&errands, &work, &inside, &under] {
        assert!(w.store.find::<Thread>(gone.as_str()).unwrap().is_none(), "the premise: {gone} is removed");
    }

    let not_found = |id: &NoticeId| Rejected::NotFound { row: RowRef::new(RowKind::Notice, id.as_str()) };
    for id in [&about_nothing, &in_launch, &by_helper, &second, &about_errands] {
        assert_eq!(w.refused(World::agent(&assistant), dismiss(id)), not_found(id), "as if not there");
        assert!(!notice_past(&w, id));
    }
    assert_eq!(all_events(&w, EventKind::NoticeDismissed), 0);
    // The member dismisses a gone poster's notice.
    w.ok(w.member(), dismiss(&about_nothing));
    assert!(notice_past(&w, &about_nothing));
    // And the member's own notice about a thread that is gone.
    w.ok(w.member(), dismiss(&about_errands));
    assert!(notice_past(&w, &about_errands));
    // A live open poster's stays the assistant's to dismiss.
    let home = w.thread(None, "Home");
    let posted = notice(&mut w, World::agent(&home), "The parcel came.", None);
    w.ok(World::agent(&assistant), dismiss(&posted));
    assert!(notice_past(&w, &posted));
}

/// The member's say on asks is anyone's command now, and the record alone
/// holds it to the member and the owner's own assistant thread: that
/// thread answers several, edits, splits and takes back; a batch with a
/// one-time secret or another member's ask in it is refused whole and
/// leaves every ask in it as it was; any other thread is refused.
#[test]
fn the_owners_assistant_has_the_members_say_on_asks_and_no_other_thread_does() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let helper = helper_of(&mut w, &assistant, "Errands for him");
    let errands = w.thread(None, "Errands");
    for name in ["ask.answer_many", "ask.take_back", "ask.edit", "ask.split", "notice.dismiss"] {
        let spec = pill_proto::registry().into_iter().find(|spec| spec.name == name).unwrap();
        assert_eq!(spec.caller, Caller::Anyone, "{name}");
        assert!(!pill_proto::human_only(name), "{name}");
    }
    let spend = raised_ask(&w.hub(asking(&helper, vec![spend_part()])).unwrap());
    let link = raised_ask(&w.ok(World::agent(&helper), Command::DevicePairLink(DevicePairLink { via: None, replaces: None, digest: String::new() })));
    let one = |ask: &Ask, part: &str| OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.id.clone(), part: part.into(), value: AnswerValue::Yes, note: String::new(), expect_rev: None };
    // With a one-time secret in it: refused whole, the spend unanswered.
    let mixed = Command::AskAnswerMany(AskAnswerMany { retention_sources: Default::default(), kept_files: Vec::new(), answers: vec![one(&spend, "pay"), one(&link, &link.parts[0].id)], through: String::new() });
    assert!(matches!(w.refused(World::agent(&assistant), mixed), Rejected::NotAllowed { .. }));
    assert!(w.ask(&spend.id).parts[0].answer.is_none() && w.ask(&link.id).parts[0].answer.is_none());
    // Another thread: refused, nothing answered.
    let many = Command::AskAnswerMany(AskAnswerMany { retention_sources: Default::default(), kept_files: Vec::new(), answers: vec![one(&spend, "pay")], through: String::new() });
    assert!(matches!(w.refused(World::agent(&errands), many.clone()), Rejected::NotAllowed { .. }));
    assert!(matches!(w.refused(World::agent(&helper), many.clone()), Rejected::NotAllowed { .. }));
    assert_eq!(w.ask(&spend.id).state, AskState::Open);
    // The assistant: answered as the owner, then taken back.
    let applied = w.ok(World::agent(&assistant), many);
    assert!(matches!(applied.output, Output::Batch { answered: 1, left: 0, .. }), "{:?}", applied.output);
    assert_eq!(answered_by(&w, &spend.id, "pay"), (Some(w.owner.clone()), "assistant".to_owned()));
    let take_back = Command::AskTakeBack(AskTakeBack { ask: spend.id.clone(), part: "pay".into() });
    assert!(matches!(w.refused(World::agent(&errands), take_back.clone()), Rejected::NotAllowed { .. }));
    w.ok(World::agent(&assistant), take_back);
    assert_eq!(w.ask(&spend.id).state, AskState::Open);
    // Drafts: edited and split by it, never by another thread.
    let draft = raised_ask(&w.hub(asking(&helper, vec![new_part("d", PartKind::Draft.example())])).unwrap());
    let merged = raised_ask(&w.hub(asking(&helper, vec![new_part("d", PartKind::Draft.example())])).unwrap());
    assert_eq!(merged.id, draft.id, "merged into one To send ask");
    let edit = Command::AskEdit(AskEdit { retention_sources: Default::default(), ask: draft.id.clone(), part: "d".into(), messages: vec!["Hi there".into()], patch: None, expect_rev: None });
    let split = Command::AskSplit(AskSplit { ask: draft.id.clone(), part: None });
    for command in [edit.clone(), split.clone()] {
        assert!(matches!(w.refused(World::agent(&errands), command), Rejected::NotAllowed { .. }));
    }
    w.ok(World::agent(&assistant), edit);
    let Output::Split { asks } = w.ok(World::agent(&assistant), split).output else { panic!("not split") };
    assert_eq!(asks.len(), 1);
}

/// An ask an earlier hub asked on a channel (`on_channel`, `channel_prompt`
/// on its row) still loads, is in Needs you and the thread's status, and
/// is answered like any other; its prompt's delivery told again changes
/// nothing.
#[test]
fn a_legacy_channel_ask_loads_shows_and_is_answered() {
    let dir = std::env::temp_dir().join(format!("pill-legacy-channel-ask-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = lines_in(World::with(pill_record::SqliteStore::open(&path).unwrap()));
    let errands = w.thread(None, "Errands");
    let ask = raised_ask(&w.hub(asking(&errands, vec![spend_part()])).unwrap());
    let raw = rusqlite::Connection::open(&path).unwrap();
    let on = serde_json::json!({ "channel": "iMessage", "to": { "kind": "phone", "address": "+1 555 0100" } });
    let prompt = serde_json::json!({ "part": "pay", "key": channel_prompt_key(&ask.id, "pay", 0), "at": 1, "ids": ["m1"] });
    raw.execute("UPDATE r_ask SET body = json_set(body, '$.on_channel', json(?), '$.channel_prompt', json(?)) WHERE id = ?", rusqlite::params![on.to_string(), prompt.to_string(), ask.id.as_str()]).unwrap();
    drop(raw);
    let legacy = w.ask(&ask.id);
    assert_eq!(legacy.on_channel.as_ref().map(|on| on.channel.as_str()), Some("iMessage"));
    assert_eq!(legacy.channel_prompt.as_ref().map(|p| p.ids.clone()), Some(vec!["m1".to_owned()]));
    // As the row's JSON reads, too.
    let mut json = serde_json::to_value(&legacy).unwrap();
    json["on_channel"] = on;
    let read: Ask = serde_json::from_value(json).unwrap();
    assert!(read.on_channel.is_some());
    assert!(needs_of(&w).contains(&ask.id), "in Needs you");
    assert!(asks_member(&legacy, errands.as_str()), "the thread's status needs the member");
    // Its prompt's delivery told again: noted, the ask untouched.
    let before = w.ask(&ask.id);
    w.hub(Command::HubChannelDelivered(ChannelDelivered { channel: "iMessage".into(), thread: Some(errands.clone()), send: channel_prompt_key(&ask.id, "pay", 0), sent: 1, to: Some(at("phone", "+1 555 0100")), ids: vec!["m2".into()], previews: Vec::new() }))
        .unwrap();
    assert_eq!(w.ask(&ask.id), before);
    let many = w.ok(
        w.member(),
        Command::AskAnswerMany(AskAnswerMany { retention_sources: Default::default(), kept_files: Vec::new(), answers: vec![OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.id.clone(), part: "pay".into(), value: AnswerValue::Yes, note: String::new(), expect_rev: None }], through: "the app".into() }),
    );
    assert!(matches!(many.output, Output::Batch { answered: 1, left: 0, .. }), "{:?}", many.output);
    assert_eq!(w.ask(&ask.id).state, AskState::Answered);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A record kept in a file, for rows written as an older hub left them;
/// the owner's lines as `lines` sets them up. The folder, to remove after.
fn lines_on_file(name: &str) -> (World, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("pill-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let w = lines_in(World::with(pill_record::SqliteStore::open(dir.join("record.db")).unwrap()));
    (w, dir)
}

/// The owner's assistant thread never makes a one-time secret for him: an
/// ask to make a pairing link is refused to it, one answer or several, and
/// stays the member's to answer.
#[test]
fn the_assistant_never_answers_for_a_one_time_secret() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let helper = helper_of(&mut w, &assistant, "Set up the tablet");
    let asked = raised_ask(&w.ok(World::agent(&helper), Command::DevicePairLink(DevicePairLink { via: None, replaces: None, digest: String::new() })));
    let part = asked.parts[0].id.clone();
    let one = w.refused(World::agent(&assistant), answering(&asked.id, &part, AnswerValue::Yes));
    assert!(matches!(&one, Rejected::NotAllowed { reason } if reason.contains("one-time")), "{one:?}");
    let many = Command::AskAnswerMany(AskAnswerMany { retention_sources: Default::default(), kept_files: Vec::new(), answers: vec![OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: asked.id.clone(), part: part.clone(), value: AnswerValue::Yes, note: String::new(), expect_rev: None }], through: String::new() });
    assert!(matches!(w.refused(World::agent(&assistant), many), Rejected::NotAllowed { .. }));
    let row = w.ask(&asked.id);
    assert_eq!((row.state, row.parts[0].answer.is_none()), (AskState::Open, true));
    assert!(needs_of(&w).contains(&asked.id), "the member's still");
}

/// The assistant acts as the workspace's owner (role `Owner`), never as a
/// member with a lower id, and never answers an ask addressed to another
/// member.
#[test]
fn the_assistant_acts_only_as_the_owner() {
    let (mut w, dir) = lines_on_file("assistant-owner");
    let other = MemberId::parse("mem_00000000000000000000000001").unwrap();
    let raw = rusqlite::Connection::open(dir.join("record.db")).unwrap();
    raw.execute(
        "INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) SELECT ?1, rev, created_rev, 0, json_set(body, '$.id', ?1, '$.role', 'member', '$.name', 'Sam'), 0 FROM r_member WHERE id = ?2",
        rusqlite::params![other.as_str(), w.owner.as_str()],
    )
    .unwrap();
    drop(raw);
    assert!(other.as_str() < w.owner.as_str(), "the premise: the other member sorts first");
    assert_eq!(w.store.find::<Member>(other.as_str()).unwrap().map(|m| m.role), Some(MemberRole::Member));
    let assistant = workspace(&w).assistant_thread.unwrap();
    let helper = helper_of(&mut w, &assistant, "Errands for him");
    let spend = raised_ask(&w.hub(asking(&helper, vec![spend_part()])).unwrap());
    w.ok(World::agent(&assistant), answering(&spend.id, "pay", AnswerValue::Yes));
    assert_eq!(answered_by(&w, &spend.id, "pay").0, Some(w.owner.clone()), "as the owner");
    let Command::AskRaise(mut raise) = asking(&helper, vec![spend_part()]) else { unreachable!() };
    raise.to = Some(other.clone());
    let theirs = raised_ask(&w.hub(Command::AskRaise(raise)).unwrap());
    let refused = w.refused(World::agent(&assistant), answering(&theirs.id, "pay", AnswerValue::Yes));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    let many = Command::AskAnswerMany(AskAnswerMany { retention_sources: Default::default(), kept_files: Vec::new(), answers: vec![OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: theirs.id.clone(), part: "pay".into(), value: AnswerValue::Yes, note: String::new(), expect_rev: None }], through: String::new() });
    assert!(matches!(w.refused(World::agent(&assistant), many), Rejected::NotAllowed { .. }));
    assert!(matches!(w.refused(World::agent(&assistant), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: theirs.id.clone(), note: String::new() })), Rejected::NotAllowed { .. }));
    assert_eq!(w.ask(&theirs.id).state, AskState::Open);
    // Settling the helper withdraws only what it may withdraw: the owner's
    // ask goes with it, the other member's stays open, theirs to answer.
    let mine = raised_ask(&w.hub(asking(&helper, vec![spend_part()])).unwrap());
    w.ok(World::agent(&assistant), Command::ThreadArchive(OnThread { thread: helper.clone() }));
    assert_eq!(w.store.find::<Thread>(helper.as_str()).unwrap().unwrap().state, ThreadState::Archived);
    assert_eq!(w.ask(&mine.id).state, AskState::Withdrawn, "the owner's, as the assistant may");
    assert_eq!(w.ask(&theirs.id).state, AskState::Open, "settling never withdraws what the assistant may not");
    let _ = std::fs::remove_dir_all(&dir);
}

/// An ask addressed to another member is never the owner's assistant's:
/// a batch that holds one is refused whole, every ask in it left as it
/// was; editing, splitting or taking back an answer of one is refused as
/// another member's, in the words an answer of it is refused with.
#[test]
fn the_assistant_never_acts_on_another_members_ask() {
    let (mut w, dir) = lines_on_file("assistant-other-member");
    let other = MemberId::parse("mem_00000000000000000000000002").unwrap();
    let raw = rusqlite::Connection::open(dir.join("record.db")).unwrap();
    raw.execute(
        "INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) SELECT ?1, rev, created_rev, 0, json_set(body, '$.id', ?1, '$.role', 'member', '$.name', 'Sam'), 0 FROM r_member WHERE id = ?2",
        rusqlite::params![other.as_str(), w.owner.as_str()],
    )
    .unwrap();
    drop(raw);
    let assistant = workspace(&w).assistant_thread.unwrap();
    let helper = helper_of(&mut w, &assistant, "Errands for him");
    let mine = raised_ask(&w.hub(asking(&helper, vec![spend_part()])).unwrap());
    let Command::AskRaise(mut raise) = asking(&helper, vec![spend_part()]) else { unreachable!() };
    raise.to = Some(other.clone());
    let theirs = raised_ask(&w.hub(Command::AskRaise(raise)).unwrap());
    assert_eq!(theirs.to.as_ref(), Some(&other), "the premise: addressed to another member");
    let theirs_before = w.ask(&theirs.id);
    let one = |ask: &Ask| OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.id.clone(), part: "pay".into(), value: AnswerValue::Yes, note: String::new(), expect_rev: None };
    // Its own and another member's, in either order: refused whole.
    for answers in [vec![one(&mine), one(&theirs)], vec![one(&theirs), one(&mine)]] {
        let refused = w.refused(World::agent(&assistant), Command::AskAnswerMany(AskAnswerMany { retention_sources: Default::default(), kept_files: Vec::new(), answers, through: String::new() }));
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("another member")), "{refused:?}");
        for ask in [&mine, &theirs] {
            let row = w.ask(&ask.id);
            assert_eq!((row.state, row.parts[0].answer.is_none()), (AskState::Open, true), "{} is as it was", ask.id);
        }
    }
    // Edited, split, taken back: another member's, said so.
    let another_members = Rejected::NotAllowed { reason: "this ask is for another member".into() };
    let answered = w.refused(World::agent(&assistant), answering(&theirs.id, "pay", AnswerValue::Yes));
    assert_eq!(answered, another_members, "an answer of it is refused in the same words");
    for (name, command) in [
        ("ask.edit", Command::AskEdit(AskEdit { retention_sources: Default::default(), ask: theirs.id.clone(), part: "pay".into(), messages: vec!["Hi".into()], patch: None, expect_rev: None })),
        ("ask.split", Command::AskSplit(AskSplit { ask: theirs.id.clone(), part: None })),
        ("ask.take_back", Command::AskTakeBack(AskTakeBack { ask: theirs.id.clone(), part: "pay".into() })),
    ] {
        assert_eq!(w.refused(World::agent(&assistant), command), another_members, "{name}");
    }
    assert_eq!(w.ask(&theirs.id), theirs_before, "untouched");
    // Its own, alone: answered as the owner.
    w.ok(World::agent(&assistant), Command::AskAnswerMany(AskAnswerMany { retention_sources: Default::default(), kept_files: Vec::new(), answers: vec![one(&mine)], through: String::new() }));
    assert_eq!(answered_by(&w, &mine.id, "pay"), (Some(w.owner.clone()), "assistant".to_owned()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// What the assistant says an answer came through is never taken from
/// it: always `assistant`, and the answer's event keeps the thread that
/// acted beside the member it acted as.
#[test]
fn the_assistants_answer_never_passes_for_the_app() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let helper = helper_of(&mut w, &assistant, "Errands for him");
    let spend = raised_ask(&w.hub(asking(&helper, vec![spend_part()])).unwrap());
    let other = raised_ask(&w.hub(asking(&helper, vec![spend_part()])).unwrap());
    let one = Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: spend.id.clone(), part: "pay".into(), value: AnswerValue::Yes, note: String::new(), through: "the app".into(), expect_rev: None });
    let applied = w.ok(World::agent(&assistant), one);
    assert_eq!(answered_by(&w, &spend.id, "pay"), (Some(w.owner.clone()), "assistant".to_owned()));
    let said = events_of(&applied.events, EventKind::AskPartAnswered);
    assert_eq!((said[0].detail["through"].as_str(), said[0].detail["assistant"].as_str()), (Some("assistant"), Some(assistant.as_str())));
    let many = Command::AskAnswerMany(AskAnswerMany { retention_sources: Default::default(), kept_files: Vec::new(), answers: vec![OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: other.id.clone(), part: "pay".into(), value: AnswerValue::No, note: String::new(), expect_rev: None }], through: "the app".into() });
    let applied = w.ok(World::agent(&assistant), many);
    assert_eq!(answered_by(&w, &other.id, "pay").1, "assistant");
    assert_eq!(events_of(&applied.events, EventKind::AskPartAnswered)[0].detail["assistant"].as_str(), Some(assistant.as_str()));
    // The member's own answer says what he says, and names no thread.
    let mine = raised_ask(&w.hub(asking(&helper, vec![spend_part()])).unwrap());
    let applied = w.ok(w.member(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: mine.id.clone(), part: "pay".into(), value: AnswerValue::Yes, note: String::new(), through: "the app".into(), expect_rev: None }));
    assert_eq!(answered_by(&w, &mine.id, "pay").1, "the app");
    assert!(events_of(&applied.events, EventKind::AskPartAnswered)[0].detail.get("assistant").is_none());
}

/// Whose an ask is, for waking the assistant, is never taken from the
/// thread a caller names: a project's thread raising one "for" the
/// assistant thread is refused, and wakes nobody. A draft of its helper's merged into an
/// open one is told, as a new one would be.
#[test]
fn only_the_assistants_own_family_wakes_it() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let launch = w.project("Spring launch");
    let work = w.thread(Some(&launch), "Ship it");
    let forged = w.refused(World::agent(&work), asking(&assistant, vec![text_part()]));
    assert!(matches!(forged, Rejected::NotAllowed { .. }), "{forged:?}");
    assert!(!told_to(&w, &assistant).contains("An ask is waiting"), "{}", told_to(&w, &assistant));
    let helper = helper_of(&mut w, &assistant, "Write to the venue");
    let first = raised_ask(&w.hub(asking(&helper, vec![new_part("d", PartKind::Draft.example())])).unwrap());
    let merged = raised_ask(&w.hub(asking(&helper, vec![new_part("d", PartKind::Draft.example())])).unwrap());
    assert_eq!(merged.id, first.id, "merged");
    assert_eq!(told_to(&w, &assistant).matches(first.id.as_str()).count(), 2, "{}", told_to(&w, &assistant));
}

/// A thread raises an ask for itself, a thread it started, or (as Hive)
/// a thread of its project, and never for any other: a project's worker
/// naming the owner's assistant thread, an unrelated thread or one that is
/// not there is refused alike, and nothing is raised.
#[test]
fn a_thread_raises_asks_only_for_itself_or_threads_it_answers_for() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let launch = w.project("Spring launch");
    let work = w.thread(Some(&launch), "Ship it");
    let other = w.thread(Some(&launch), "Print the flyers");
    let errands = w.thread(None, "Errands");
    let hive = w.hive(&launch);
    let before = w.store.all::<Ask>().unwrap().len();
    let missing = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
    let gone = w.refused(World::agent(&work), asking(&missing, vec![text_part()]));
    assert!(matches!(&gone, Rejected::NotAllowed { reason } if reason.contains("for itself")), "{gone:?}");
    for named in [&assistant, &errands, &other] {
        let refused = w.refused(World::agent(&work), asking(named, vec![text_part()]));
        // Word for word the refusal for a thread that is not there: it
        // tells nothing of which threads are.
        assert_eq!(refused, gone, "{named}");
    }
    assert_eq!(w.store.all::<Ask>().unwrap().len(), before, "nothing raised");
    assert!(!told_to(&w, &assistant).contains("An ask is waiting"), "{}", told_to(&w, &assistant));
    // For itself, by name or not; its project's Hive for it; and a thread
    // for a helper it started.
    w.ok(World::agent(&work), asking(&work, vec![text_part()]));
    let by_hive = raised_ask(&w.ok(World::agent(&hive), asking(&work, vec![text_part()])));
    assert_eq!(by_hive.thread.as_ref(), Some(&work));
    let helper = helper_of(&mut w, &assistant, "Errands for him");
    let for_helper = raised_ask(&w.ok(World::agent(&assistant), asking(&helper, vec![text_part()])));
    assert_eq!(for_helper.thread.as_ref(), Some(&helper));
    // Never the other way round: a helper for the thread that started it.
    assert!(matches!(w.refused(World::agent(&helper), asking(&assistant, vec![text_part()])), Rejected::NotAllowed { .. }));
}

/// One change to roles of one name in several projects, proposed by a helper
/// outside them, is told to the assistant a line each that says which role
/// and whose: never the same line over and over.
#[test]
fn the_assistant_is_told_which_change_of_a_bundle_each_part_is() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let helper = helper_of(&mut w, &assistant, "Move the auditors");
    let changes: Vec<serde_json::Value> = ["Launch", "Books"]
        .into_iter()
        .map(|name| {
            let project = w.project(name);
            let role = w.role("gate-auditor", |r| r.scope = Scope::Project { project: project.clone() });
            serde_json::json!({ "change": { "name": "role.update", "args": { "role": role, "at_once": 2 } }, "why": "" })
        })
        .collect();
    let propose: Command = serde_json::from_value(serde_json::json!({ "name": "settings.propose", "args": { "title": "Two audits at once", "context": "Audits queue behind each other in both projects, so each would run two.", "changes": changes } })).unwrap();
    let ask = raised_ask(&w.ok(World::agent(&helper), propose));
    let told = told_to(&w, &assistant);
    let line = |part: &str| told.lines().find(|line| line.contains(&format!("part `{part}`"))).unwrap_or_else(|| panic!("no line for {part}: {told}")).to_owned();
    assert!(told.contains(ask.id.as_str()));
    assert!(line("c1").contains("Change the role gate-auditor in Launch: threads at once: "), "{told}");
    assert!(line("c2").contains("Change the role gate-auditor in Books: threads at once: "), "{told}");
}

/// A long rule never hides what would take its place: the assistant is told
/// the new words of a rule's change, however long the old ones are.
#[test]
fn the_assistant_is_told_a_rules_new_words_past_a_long_old_rule() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let helper = helper_of(&mut w, &assistant, "Tidy the rules");
    let other = helper_of(&mut w, &assistant, "Name the link");
    let launch = w.project("Spring launch");
    let old = "Cite every source, with its date and its author. ".repeat(8);
    let rule = Command::RuleAdd(RuleAdd {
        id: None,
        scope: Scope::Project { project: launch },
        role: None,
        text: old.clone(),
        origin: None,
        kind: RuleKind::Way,
        private: false,
        answers: Vec::new(),
        replaces: Vec::new(),
    });
    let Output::Created { row } = w.ok(w.member(), rule).output else { panic!("a rule") };
    let edit = RuleEdit { rule: row.id.parse().unwrap(), text: Some("Cite sources only when asked".into()), origin: None, standing: None, private: None };
    let ask = raised_ask(&w.ok(World::agent(&helper), Command::RuleEdit(edit)));
    let told = told_to(&w, &assistant);
    let line = told.split("An ask is waiting").find(|entry| entry.contains(ask.id.as_str())).unwrap_or_else(|| panic!("told: {told}"));
    assert!(line.contains("change: Text: Cite every source") && line.contains("\u{2192} Text: Cite sources only when asked"), "{line}");
    assert!(!line.contains(old.trim()), "the old one is still cut: {line}");

    // One of a bundle says which change it is too, and no link's key, on
    // either side, is left by where a line is cut.
    let text = "Open https://h.example/?_token=s3cr3ts3cr3ts3cr3t first";
    let change = serde_json::json!({ "change": { "name": "rule.edit", "args": { "rule": row.id, "text": text } }, "why": "" });
    let propose: Command = serde_json::from_value(serde_json::json!({ "name": "settings.propose", "args": { "title": "Open the link", "context": "The rule names no link, so each thread asks for it.", "changes": [change] } })).unwrap();
    let ask = raised_ask(&w.ok(World::agent(&other), propose));
    let told = told_to(&w, &assistant);
    let line = told.split("An ask is waiting").find(|entry| entry.contains(ask.id.as_str())).unwrap_or_else(|| panic!("told: {told}"));
    assert!(line.contains("Text: Cite every source") && line.contains("\u{2192} Text: Open https://h.example/?_token=[redacted]") && !line.contains("s3cr3t"), "{line}");
}

/// An ask that makes a one-time secret is told to the assistant as the
/// owner's to confirm in the app: it is never invited to answer it, while
/// any other ask of its family is.
#[test]
fn the_assistant_is_told_a_one_time_secret_is_the_owners_to_confirm() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let helper = helper_of(&mut w, &assistant, "Set up the tablet");
    let asked = raised_ask(&w.ok(World::agent(&helper), Command::DevicePairLink(DevicePairLink { via: None, replaces: None, digest: String::new() })));
    let spend = raised_ask(&w.ok(World::agent(&helper), asking(&helper, vec![spend_part()])));
    // What it is told of one ask: its own entry, as told messages that
    // wait together are joined into one.
    let all = told_to(&w, &assistant);
    let told = |id: &AskId| all.split("An ask is waiting").filter(|entry| entry.contains(id.as_str())).collect::<Vec<_>>().join("\n");
    let secret = told(&asked.id);
    assert!(!secret.is_empty(), "told of it: {}", told_to(&w, &assistant));
    assert!(!secret.contains("ask_answer"), "never invited to answer it: {secret}");
    assert!(secret.contains("one-time secret link or token") && secret.contains("only the owner can confirm it, in the app"), "{secret}");
    assert!(secret.contains("channel_send"), "{secret}");
    let other = told(&spend.id);
    assert!(other.contains("`ask_answer`"), "any other ask invites an answer: {other}");
    // And answering it is still refused.
    assert!(matches!(w.refused(World::agent(&assistant), answering(&asked.id, &asked.parts[0].id, AnswerValue::Yes)), Rejected::NotAllowed { .. }));
}

/// A card's share is answered by the owner alone: the assistant is told so,
/// and how the owner is reached on a channel, never invited to answer it. A
/// choice of another shape is as any other ask.
#[test]
fn the_assistant_is_told_a_cards_share_is_the_owners_to_answer() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let helper = helper_of(&mut w, &assistant, "Send the payroll");
    let share = |options: &[&str]| {
        let options: Vec<_> = options.iter().map(|id| serde_json::json!({ "id": id, "label": format!("Answer {id}"), "consequence": "As it says." })).collect();
        new_part("share", serde_json::json!({ "kind": "choice", "question": "Share this card publicly?", "options": options }))
    };
    let asked = raised_ask(&w.ok(World::agent(&helper), asking(&helper, vec![share(&["allow_once", "always", "in_app_only", "decline"])])));
    let other = raised_ask(&w.ok(World::agent(&helper), asking(&helper, vec![share(&["allow_once", "decline"])])));
    let all = told_to(&w, &assistant);
    let told = |id: &AskId| all.split("An ask is waiting").filter(|entry| entry.contains(id.as_str())).collect::<Vec<_>>().join("\n");
    let said = told(&asked.id);
    assert!(said.contains("only the owner can answer it") && said.contains("never `ask_answer`"), "{said}");
    assert!(said.contains(&format!("`secret_intake_link` (`mode: \"card_approve\"`, `ask: \"{}\"`)", asked.id)) && said.contains("`channel_send`"), "{said}");
    assert!(!said.contains("Answer or withdraw it for the owner"), "never invited to answer it: {said}");
    let said = told(&other.id);
    assert!(said.contains("Answer or withdraw it for the owner") && !said.contains("card_approve"), "{said}");
}

/// An ask to run a command quotes it to the assistant with no link's key in
/// it, nor any part of one where the quote is cut short; the ask itself
/// keeps it whole, for the member to read and the job to run.
#[test]
fn the_assistant_is_told_of_a_command_with_no_links_key() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let helper = helper_of(&mut w, &assistant, "Fetch the preview");
    let key = "Zq7".repeat(15);
    // Whole in the quote, and across where it is cut short.
    for lead in [0, 125] {
        let command = format!("{}curl 'https://h/?_token={key}&x=1'", "x".repeat(lead));
        let start = JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: helper.clone(), command: command.clone(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false };
        let asked = raised_ask(&w.ok(World::agent(&helper), Command::JobStart(start)));
        assert!(serde_json::to_string(&w.ask(&asked.id)).unwrap().contains(&key), "the ask keeps it whole");
        let all = told_to(&w, &assistant);
        let told = all.split("An ask is waiting").filter(|entry| entry.contains(asked.id.as_str())).collect::<Vec<_>>().join("\n");
        assert!(told.contains("curl 'https://h/"), "told of it: {all}");
        assert!(!["Zq7", "q7Z", "7Zq"].iter().any(|part| told.contains(part)), "{told}");
        assert_eq!(told.contains("_token=[redacted]&x=1"), lead == 0, "{told}");
    }
}

/// An ask is sealed from the assistant by the work of the thread that
/// raised it, as a reach reads it: a helper outside projects under a sealed
/// project's thread is that compartment's, so its ask (in no project) is no
/// ask at all to the assistant. So is one in no project whose setting names
/// a sealed thread, or a resource kept for a sealed compartment; the same
/// setting naming open work is the assistant's.
#[test]
fn asks_of_sealed_work_by_reach_or_named_thread_or_resource_are_not_found() {
    let (mut w, dir) = lines_on_file("assistant-sealed-reach");
    let assistant = workspace(&w).assistant_thread.unwrap();
    let client = w.project("Client A");
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client A's".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client.clone(), compartment: Some(compartment) }));
    let inside = w.thread(Some(&client), "Client work");
    let mut child = new_thread(None, "A sealed helper");
    child.parent = Some(ThreadParent { thread: inside.clone(), parent_as: ParentAs::Helper });
    let child: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(child)));
    assert_eq!(thread(&w, &child).project, None, "the premise: in no project");
    let not_found = |w: &mut World, command: Command, ask: &AskId| {
        let refused = w.refused(World::agent(&assistant), command);
        assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Ask && row.id == ask.as_str()), "{refused:?}");
    };
    // The sealed thread's helper's own ask.
    let childs = raised_ask(&w.hub(asking(&child, vec![spend_part()])).unwrap());
    assert_eq!(w.ask(&childs.id).project, None, "the premise: in no project");
    not_found(&mut w, answering(&childs.id, "pay", AnswerValue::Yes), &childs.id);
    not_found(&mut w, Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: childs.id.clone(), note: String::new() }), &childs.id);
    assert_eq!(w.ask(&childs.id).state, AskState::Open);

    // Asks in no project whose setting names a thread or a resource.
    let place = w.place("Client office", 1);
    let only_client = Reach { projects: ProjectReach::Only { projects: vec![client.clone()] }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() };
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Place { place: place.clone() }, reach: Some(only_client), force: true }));
    let open_place = w.place("Home office", 1);
    let launch = w.project("Spring launch");
    let open_thread = w.thread(Some(&launch), "Ship it");
    let errands = w.thread(None, "Errands");
    let raw = rusqlite::Connection::open(dir.join("record.db")).unwrap();
    let changing = |w: &mut World, name: &str, args: serde_json::Value| {
        let ask = raised_ask(&w.hub(asking(&errands, vec![spend_part()])).unwrap());
        let spec = serde_json::json!({ "kind": "change", "of": { "kind": "setting", "command": { "name": name, "args": args } }, "before": "There", "after": "Gone" });
        raw.execute("UPDATE r_ask SET body = json_set(body, '$.parts[0].spec', json(?)) WHERE id = ?", rusqlite::params![spec.to_string(), ask.id.as_str()]).unwrap();
        assert_eq!(w.ask(&ask.id).project, None, "the premise: in no project");
        ask.id
    };
    for ask in [
        changing(&mut w, "thread.remove", serde_json::json!({ "thread": child })),
        changing(&mut w, "thread.remove", serde_json::json!({ "thread": inside })),
        changing(&mut w, "place.remove", serde_json::json!({ "place": place })),
    ] {
        not_found(&mut w, answering(&ask, "pay", AnswerValue::No), &ask);
        assert_eq!(w.ask(&ask).state, AskState::Open);
    }
    for ask in [
        changing(&mut w, "thread.remove", serde_json::json!({ "thread": open_thread })),
        changing(&mut w, "place.remove", serde_json::json!({ "place": open_place })),
    ] {
        w.ok(World::agent(&assistant), answering(&ask, "pay", AnswerValue::No));
        assert_eq!(w.ask(&ask).state, AskState::Answered);
    }
    // Inside the compartment, the sealed thread sees its helper's ask.
    w.ok(World::agent(&inside), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: childs.id.clone(), note: String::new() }));
    drop(raw);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A thread of an open project whose parent was moved into a sealed
/// project straddles the wall: its project's Hive is never told of its ask
/// (nothing of it is named across the wall), and the ask is the member's,
/// who answers it, rather than left with a Hive that could not.
#[test]
fn a_straddling_threads_ask_goes_to_the_member_not_its_projects_hive() {
    let mut w = lines();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let client = w.project("Client A");
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client A's".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client.clone(), compartment: Some(compartment) }));
    // A workspace role's thread, which may move between projects.
    let planning = w.role("planning", |_| {});
    let parent = w.thread_in(&launch, &planning, "Plan the launch");
    let child = helper_of(&mut w, &parent, "Straddling helper");
    assert_eq!(thread(&w, &child).project.as_ref(), Some(&launch), "the premise: in the open project");
    // The premise: while all of it is open, its project's Hive takes it.
    let before = raised_ask(&w.ok(World::agent(&child), asking(&child, vec![text_part()])));
    assert!(before.for_hive.is_some(), "Hive's while open: {before:?}");
    let told_before = all_events(&w, EventKind::HiveTold);
    assert!(told_before > 0, "its Hive was told of it");

    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: parent.clone(), project: Some(client.clone()) }));
    let asked = raised_ask(&w.ok(World::agent(&child), asking(&child, vec![new_part("why", serde_json::json!({"kind": "text", "question": "Which venue?"}))])));
    assert_eq!(asked.for_hive, None, "the member's");
    assert_eq!(all_events(&w, EventKind::HiveTold), told_before, "no Hive is told of it");
    assert!(needs_of(&w).contains(&asked.id), "in Needs you");
    // Its project's Hive does not answer it; the member does.
    let refused = w.refused(World::agent(&hive), answering(&asked.id, "why", AnswerValue::Text { text: "The hall".into() }));
    assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Ask), "{refused:?}");
    w.ok(w.member(), answering(&asked.id, "why", AnswerValue::Text { text: "The hall".into() }));
    assert_eq!(w.ask(&asked.id).state, AskState::Answered);
}

/// The other way across the wall (`#8435` P1-1): a straddler whose own
/// project is sealed and whose parent is open (a helper the member moved
/// into a sealed project), and a helper outside projects whose top thread
/// is sealed but whose parent is an open project's: neither's ask goes to
/// the sealed Hive or the sealed top thread, which would be told of it and
/// then find no ask there (`setting::ask_sealed_from` holds a straddler's
/// work from it). Each ask is the member's, in Needs you; the sealed
/// thread is refused it as no ask, and the member answers it.
#[test]
fn a_straddler_under_an_open_parent_or_a_sealed_top_asks_the_member() {
    let mut w = lines();
    let launch = w.project("Spring launch");
    w.hive(&launch);
    let client = w.project("Client A");
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client A's".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client.clone(), compartment: Some(compartment) }));
    let client_hive = w.hive(&client);

    // A sealed project's thread under an open parent: an open project's
    // helper the member moved into the sealed project.
    let planning = w.role("planning", |_| {});
    let parent = w.thread_in(&launch, &planning, "Plan the launch");
    let moved = helper_of(&mut w, &parent, "Moved into Client A");
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: moved.clone(), project: Some(client.clone()) }));
    assert_eq!(thread(&w, &moved).project.as_ref(), Some(&client), "the premise: in the sealed project");
    assert_eq!(thread(&w, &moved).parent.as_ref().map(|p| &p.thread), Some(&parent), "the premise: under the open parent");

    // A helper outside projects whose top thread is sealed, under an open
    // project's helper of that top thread.
    let top = w.thread(Some(&client), "Clause review");
    let mut mid = new_thread(Some(&launch), "Spring launch, from Client A");
    mid.parent = Some(ThreadParent { thread: top.clone(), parent_as: ParentAs::Helper });
    let mid: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(mid)));
    let mut leaf = new_thread(None, "Errands for both");
    leaf.parent = Some(ThreadParent { thread: mid.clone(), parent_as: ParentAs::Helper });
    let leaf: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(leaf)));
    assert_eq!(thread(&w, &leaf).project, None, "the premise: outside projects");

    for (who, asker, sealed) in [("a sealed thread under an open parent", &moved, &client_hive), ("a helper outside projects under a sealed top", &leaf, &top)] {
        let told = all_events(&w, EventKind::HiveTold);
        let asked = raised_ask(&w.ok(World::agent(asker), asking(asker, vec![new_part("why", serde_json::json!({"kind": "text", "question": "Which venue?"}))])));
        assert_eq!(asked.for_hive, None, "{who}: the member's, not {:?}", asked.for_hive);
        assert_eq!(all_events(&w, EventKind::HiveTold), told, "{who}: no Hive is told of it");
        assert!(needs_of(&w).contains(&asked.id), "{who}: in Needs you");
        let refused = w.refused(World::agent(sealed), answering(&asked.id, "why", AnswerValue::Text { text: "The hall".into() }));
        assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Ask && row.id == asked.id.as_str()), "{who}: {refused:?}");
        w.ok(w.member(), answering(&asked.id, "why", AnswerValue::Text { text: "The hall".into() }));
        assert_eq!(w.ask(&asked.id).state, AskState::Answered, "{who}");
    }
}

/// Drafts to one person are merged only on one side of a sealed wall: a
/// sealed thread's helper outside projects and the owner's assistant's
/// helper are both in no project, yet their drafts stay two asks, either
/// way round: each order is raised while the other side's draft is the
/// only one open to merge into. The assistant answers its own and finds no
/// ask in the sealed one, whatever it does to it (answer, update,
/// combine); nor in a sign-in ask for an account kept for the sealed
/// compartment.
#[test]
fn drafts_are_never_merged_across_a_sealed_wall() {
    let (mut w, dir) = lines_on_file("assistant-sealed-merge");
    let assistant = workspace(&w).assistant_thread.unwrap();
    let client = w.project("Client A");
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client A's".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client.clone(), compartment: Some(compartment.clone()) }));
    let inside = w.thread(Some(&client), "Client work");
    let mut child = new_thread(None, "A sealed helper");
    child.parent = Some(ThreadParent { thread: inside.clone(), parent_as: ParentAs::Helper });
    let child: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(child)));
    let helper = helper_of(&mut w, &assistant, "Write to the venue");
    let draft = || vec![new_part("d", PartKind::Draft.example())];
    let not_found = |w: &mut World, command: Command, ask: &AskId| {
        let refused = w.refused(World::agent(&assistant), command);
        assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Ask && row.id == ask.as_str()), "{refused:?}");
    };
    // The sealed one first, then the assistant's: the assistant's draft,
    // with only the sealed one open to merge into, stays its own.
    let sealed_first = raised_ask(&w.hub(asking(&child, draft())).unwrap());
    let open_after = raised_ask(&w.hub(asking(&helper, draft())).unwrap());
    assert_ne!(open_after.id, sealed_first.id, "never one ask across the wall");
    let open_again = raised_ask(&w.hub(asking(&helper, draft())).unwrap());
    assert_eq!(open_again.id, open_after.id, "the premise: the assistant's own drafts merge");
    // The other way round: the sealed one settled first, so the
    // assistant's draft is the only one open to merge into.
    w.ok(w.member(), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: sealed_first.id.clone(), note: String::new() }));
    assert_eq!(w.ask(&sealed_first.id).state, AskState::Withdrawn);
    let open: Vec<AskId> = w.store.all::<Ask>().unwrap().into_iter().filter(|a| a.state == AskState::Open).map(|a| a.id).collect();
    assert_eq!(open, vec![open_after.id.clone()], "the premise: only the assistant's draft is open");
    let sealed_after = raised_ask(&w.hub(asking(&child, draft())).unwrap());
    assert_ne!(sealed_after.id, open_after.id, "never one ask across the wall");
    let sealed_again = raised_ask(&w.hub(asking(&child, draft())).unwrap());
    assert_eq!(sealed_again.id, sealed_after.id, "the sealed helper's own drafts merge");
    assert!(w.ask(&open_after.id).merged.iter().all(|m| m.thread.as_ref() != Some(&child)), "{:?}", w.ask(&open_after.id).merged);
    for sealed in [&sealed_first, &sealed_after] {
        assert!(!told_to(&w, &assistant).contains(sealed.id.as_str()), "{}", told_to(&w, &assistant));
    }

    for command in [
        answering(&sealed_after.id, "d", AnswerValue::Yes),
        Command::AskUpdate(AskUpdate { retention_sources: Default::default(), kept_media: Vec::new(), ask: sealed_after.id.clone(), reason: "Shorter".into(), title: Some("Shorter".into()), brief: None, blocks: None, add_parts: Vec::new(), replace_parts: Vec::new(), remove_parts: Vec::new() }),
        Command::AskCombine(AskCombine { retention_sources: Default::default(), ask: sealed_after.id.clone(), text: "Hi".into() }),
    ] {
        not_found(&mut w, command, &sealed_after.id);
    }
    assert_eq!(w.ask(&sealed_after.id).state, AskState::Open);
    // Its own merged ask: each of its drafts, answered.
    for part in w.ask(&open_after.id).parts.iter().map(|p| p.id.clone()).collect::<Vec<_>>() {
        w.ok(World::agent(&assistant), answering(&open_after.id, &part, AnswerValue::No));
    }
    assert_eq!(w.ask(&open_after.id).state, AskState::Answered);

    // A sign-in again, in no project, for an account kept for the sealed
    // compartment: no ask; the same for an account that serves everything
    // is the assistant's.
    w.account("Client key");
    w.account("Shared key");
    w.ok(
        w.member(),
        Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Account { account: "Client key".into() }, reach: Some(Reach { projects: ProjectReach::Compartments { compartments: vec![compartment] }, ..Reach::nowhere() }), force: true }),
    );
    let errands = w.thread(None, "Errands");
    let raw = rusqlite::Connection::open(dir.join("record.db")).unwrap();
    let signing_in = |w: &mut World, account: &str| {
        let ask = raised_ask(&w.hub(asking(&errands, vec![spend_part()])).unwrap());
        let spec = serde_json::json!({ "kind": "connect", "account": account });
        raw.execute("UPDATE r_ask SET body = json_set(body, '$.parts[0].spec', json(?)) WHERE id = ?", rusqlite::params![spec.to_string(), ask.id.as_str()]).unwrap();
        assert!(matches!(w.ask(&ask.id).parts[0].spec, PartSpec::Connect { .. }), "the premise");
        ask.id
    };
    let sealed = signing_in(&mut w, "Client key");
    not_found(&mut w, Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: sealed.clone(), note: String::new() }), &sealed);
    let open = signing_in(&mut w, "Shared key");
    w.ok(World::agent(&assistant), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: open.clone(), note: String::new() }));
    assert_eq!(w.ask(&open).state, AskState::Withdrawn);
    drop(raw);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `#9052` L5: a straddler (its own project sealed, its parent an open
/// project's) and a thread wholly inside that sealed compartment are both
/// behind the one compartment's wall, yet neither sees the other
/// (`sees_thread`): their drafts to one person stay two asks, either way
/// round, while the sealed thread's own drafts still merge.
#[test]
fn a_straddlers_drafts_never_merge_with_a_sealed_threads() {
    let mut w = lines();
    let launch = w.project("Spring launch");
    let client = w.project("Client A");
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client A's".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client.clone(), compartment: Some(compartment) }));
    let planning = w.role("planning", |_| {});
    let parent = w.thread_in(&launch, &planning, "Plan the launch");
    let straddler = helper_of(&mut w, &parent, "Moved into Client A");
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: straddler.clone(), project: Some(client.clone()) }));
    assert_eq!(thread(&w, &straddler).project.as_ref(), Some(&client), "the premise: in the sealed project");
    assert_eq!(thread(&w, &straddler).parent.as_ref().map(|p| &p.thread), Some(&parent), "the premise: under the open parent");
    let inside = w.thread(Some(&client), "Client work");
    let draft = || vec![new_part("d", PartKind::Draft.example())];
    let withdraw = |w: &mut World, ask: &AskId| {
        w.ok(w.member(), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: String::new() }));
    };

    // The sealed thread's first, then the straddler's.
    let inside_first = raised_ask(&w.hub(asking(&inside, draft())).unwrap());
    let straddling_after = raised_ask(&w.hub(asking(&straddler, draft())).unwrap());
    assert_eq!(inside_first.project.as_ref(), Some(&client), "the premise: in one project");
    assert_eq!(straddling_after.project, None, "the premise: a straddler's ask stays outside projects");
    assert_ne!(straddling_after.id, inside_first.id, "never one ask between a straddler and a sealed thread");
    let inside_again = raised_ask(&w.hub(asking(&inside, draft())).unwrap());
    assert_eq!(inside_again.id, inside_first.id, "the premise: the sealed thread's own drafts merge");
    withdraw(&mut w, &inside_first.id);
    withdraw(&mut w, &straddling_after.id);

    // The other way round: the straddler's alone open, then the sealed
    // thread's.
    let straddling_first = raised_ask(&w.hub(asking(&straddler, draft())).unwrap());
    let open: Vec<AskId> = w.store.all::<Ask>().unwrap().into_iter().filter(|a| a.state == AskState::Open).map(|a| a.id).collect();
    assert_eq!(open, vec![straddling_first.id.clone()], "the premise: only the straddler's draft is open");
    let inside_after = raised_ask(&w.hub(asking(&inside, draft())).unwrap());
    assert_ne!(inside_after.id, straddling_first.id, "never one ask between a sealed thread and a straddler");
    for (ask, other) in [(&inside_after.id, &straddler), (&straddling_first.id, &inside)] {
        let merged = w.ask(ask).merged;
        assert!(merged.iter().all(|m| m.thread.as_ref() != Some(other)), "{merged:?}");
        assert_eq!(w.ask(ask).parts.len(), 1, "its own draft alone");
    }
    // Flipped knowingly (`itm_01M9JS3MPA0CBFB9VS4W6P2QGB`): a straddler's
    // asks stay outside projects (`derive::ask_place`), its own thread's
    // alone, which it sees as its own (`Viewer::sees_other`), so its own
    // drafts merge as any thread's do; still never with the sealed thread's.
    let straddling_again = raised_ask(&w.hub(asking(&straddler, draft())).unwrap());
    assert_eq!(straddling_again.id, straddling_first.id, "a straddler's own drafts, outside projects, merge");
    assert_eq!(straddling_again.project, None, "still outside projects");
    assert_ne!(straddling_again.id, inside_after.id, "never one ask with the sealed thread's");
}

/// `#9052` L5: an item outside projects owed by a sealed thread's helper
/// is behind the wall with its owner (`Viewer::sees_item`), though it is
/// in no project: the member's own draft on it (raised by no thread) and
/// an open thread's outside projects stay two asks, either way round.
#[test]
fn a_draft_on_a_sealed_helpers_item_outside_projects_never_merges_with_open_work() {
    let mut w = lines();
    let client = w.project("Client A");
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client A's".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client.clone(), compartment: Some(compartment) }));
    let inside = w.thread(Some(&client), "Client work");
    let mut child = new_thread(None, "A sealed helper");
    child.parent = Some(ThreadParent { thread: inside.clone(), parent_as: ParentAs::Helper });
    let child: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(child)));
    let ghost = OutcomeId::parse("out_01JD0000000000000000000000").unwrap();
    let (item, _) = w.file(w.member(), ItemFile { outcome: None, thread: Some(child.clone()), ..item_under(&ghost, "Write to the venue") });
    assert_eq!(w.item(&item).project, None, "the premise: in no project");
    assert_eq!(w.item(&item).thread.as_ref(), Some(&child), "the premise: owed by the sealed helper");
    let errands = w.thread(None, "Errands");
    let draft = || vec![new_part("d", PartKind::Draft.example())];
    // The member's own draft on the item: raised by no thread.
    let members = |w: &mut World| {
        let Command::AskRaise(mut raise) = asking(&errands, draft()) else { unreachable!() };
        raise.thread = None;
        raise.item = Some(item.clone());
        raised_ask(&w.ok(w.member(), Command::AskRaise(raise)))
    };
    let withdraw = |w: &mut World, ask: &AskId| {
        w.ok(w.member(), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: String::new() }));
    };

    // The open thread's first, then the member's on the sealed item.
    let open_first = raised_ask(&w.hub(asking(&errands, draft())).unwrap());
    let sealed_after = members(&mut w);
    assert_ne!(sealed_after.id, open_first.id, "never one ask across the wall");
    assert_eq!((open_first.project.as_ref(), sealed_after.project.as_ref()), (None, None), "the premise: both in no project");
    assert_eq!(sealed_after.thread, None, "the premise: raised by no thread");
    let open_again = raised_ask(&w.hub(asking(&errands, draft())).unwrap());
    assert_eq!(open_again.id, open_first.id, "the premise: the open thread's own drafts merge");
    withdraw(&mut w, &open_first.id);
    withdraw(&mut w, &sealed_after.id);

    // The other way round: the member's on the sealed item alone open.
    let sealed_first = members(&mut w);
    let open: Vec<AskId> = w.store.all::<Ask>().unwrap().into_iter().filter(|a| a.state == AskState::Open).map(|a| a.id).collect();
    assert_eq!(open, vec![sealed_first.id.clone()], "the premise: only the member's draft on the sealed item is open");
    let open_after = raised_ask(&w.hub(asking(&errands, draft())).unwrap());
    assert_ne!(open_after.id, sealed_first.id, "never one ask across the wall");
    assert!(w.ask(&open_after.id).merged.iter().all(|m| m.item.as_ref() != Some(&item)), "{:?}", w.ask(&open_after.id).merged);
    assert!(w.ask(&sealed_first.id).merged.iter().all(|m| m.thread.as_ref() != Some(&errands)), "{:?}", w.ask(&sealed_first.id).merged);
    for ask in [&open_after.id, &sealed_first.id] {
        assert_eq!(w.ask(ask).parts.len(), 1, "its own draft alone");
    }
    // Flipped knowingly (`itm_01M9ZYHZ8NNRKSF1R73Y8ETNDE`, `#20129`): an ask
    // in no project raised by no thread is the workspace's only when
    // nothing places it (`ask_sealed_for`); the member's draft on the sealed
    // helper's item is placed by that item, so the helper, a party of it,
    // sees it as the compartment's routine set off by it does, and the
    // member's two drafts on the item merge, inside the wall alone.
    let sealed_again = members(&mut w);
    assert_eq!(sealed_again.id, sealed_first.id, "the member's own drafts on the sealed helper's item merge, inside its wall");
    assert_ne!(sealed_again.id, open_after.id, "never one ask across the wall");
}

/// The member's own drafts, raised by no thread, are their project's work
/// (`Viewer::work`): on an item of an open project owed by no thread they
/// merge with each other and with a worker's draft there, and outside
/// projects with a Home thread's, either way round.
#[test]
fn the_members_threadless_drafts_merge_with_open_work() {
    let mut w = lines();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Print run");
    let outcome = w.outcome(&launch, "Announcements");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Write to the printer"));
    assert_eq!(w.item(&item).project.as_ref(), Some(&launch), "the premise: in the open project");
    assert_eq!(w.item(&item).thread, None, "the premise: owed by no thread");
    let home = w.thread(None, "Errands");
    let draft = || vec![new_part("d", PartKind::Draft.example())];
    let members = |w: &mut World, item: Option<&ItemId>| {
        let Command::AskRaise(mut raise) = asking(&home, draft()) else { unreachable!() };
        raise.thread = None;
        raise.item = item.cloned();
        raised_ask(&w.ok(w.member(), Command::AskRaise(raise)))
    };
    let withdraw_open = |w: &mut World| {
        for ask in w.store.all::<Ask>().unwrap().into_iter().filter(|a| a.state == AskState::Open) {
            w.ok(w.member(), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.id, note: String::new() }));
        }
    };

    // In the open project: the member's two, then the worker's.
    let first = members(&mut w, Some(&item));
    assert_eq!((first.thread.as_ref(), first.project.as_ref()), (None, Some(&launch)), "the premise: raised by no thread, in the project");
    assert_eq!(members(&mut w, Some(&item)).id, first.id, "the member's own drafts merge");
    assert_eq!(raised_ask(&w.hub(asking(&worker, draft())).unwrap()).id, first.id, "with a worker's draft there");
    assert_eq!(w.ask(&first.id).parts.len(), 3, "all three drafts");
    withdraw_open(&mut w);
    // The other way round: the worker's first.
    let worker_first = raised_ask(&w.hub(asking(&worker, draft())).unwrap());
    assert_eq!(members(&mut w, Some(&item)).id, worker_first.id, "the member's draft joins the worker's");
    withdraw_open(&mut w);

    // Outside projects: the member's, then a Home thread's, and back.
    let outside = members(&mut w, None);
    assert_eq!((outside.thread.as_ref(), outside.project.as_ref()), (None, None), "the premise: raised by no thread, in no project");
    assert_eq!(raised_ask(&w.hub(asking(&home, draft())).unwrap()).id, outside.id, "a Home thread's draft joins the member's");
    withdraw_open(&mut w);
    let home_first = raised_ask(&w.hub(asking(&home, draft())).unwrap());
    assert_eq!(members(&mut w, None).id, home_first.id, "the member's draft joins a Home thread's");
}

/// The member's own draft outside projects, raised by no thread, is work's
/// (`Viewer::work`): it never merges with the owner's assistant's draft
/// (held from work), nor with a sealed thread's helper's outside projects
/// (across the wall), either way round.
#[test]
fn the_members_threadless_draft_never_merges_with_the_assistants_or_a_sealed_helpers() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let client = w.project("Client A");
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client A's".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client.clone(), compartment: Some(compartment) }));
    let inside = w.thread(Some(&client), "Client work");
    let mut child = new_thread(None, "A sealed helper");
    child.parent = Some(ThreadParent { thread: inside.clone(), parent_as: ParentAs::Helper });
    let sealed: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(child)));
    let his = helper_of(&mut w, &assistant, "Write to the venue");
    let draft = || vec![new_part("d", PartKind::Draft.example())];
    let members = |w: &mut World| {
        let Command::AskRaise(mut raise) = asking(&his, draft()) else { unreachable!() };
        raise.thread = None;
        raised_ask(&w.ok(w.member(), Command::AskRaise(raise)))
    };
    let withdraw_open = |w: &mut World| {
        for ask in w.store.all::<Ask>().unwrap().into_iter().filter(|a| a.state == AskState::Open) {
            w.ok(w.member(), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.id, note: String::new() }));
        }
    };

    for (who, other) in [("the owner's assistant's", &his), ("a sealed helper's", &sealed)] {
        // The member's first, then the other's.
        let members_first = members(&mut w);
        assert_eq!((members_first.thread.as_ref(), members_first.project.as_ref()), (None, None), "{who}: the premise");
        let theirs_after = raised_ask(&w.hub(asking(other, draft())).unwrap());
        assert_eq!(theirs_after.project, None, "{who}: the premise: in no project");
        assert_ne!(theirs_after.id, members_first.id, "{who}: never one ask with the member's");
        let theirs_again = raised_ask(&w.hub(asking(other, draft())).unwrap());
        assert_eq!(theirs_again.id, theirs_after.id, "{who}: the premise: its own drafts merge");
        withdraw_open(&mut w);
        // The other way round: theirs alone open, then the member's.
        let theirs_first = raised_ask(&w.hub(asking(other, draft())).unwrap());
        let members_after = members(&mut w);
        assert_ne!(members_after.id, theirs_first.id, "{who}: the member's never joins it");
        for ask in [&theirs_first.id, &members_after.id] {
            assert_eq!(w.ask(ask).parts.len(), 1, "{who}: its own draft alone");
        }
        withdraw_open(&mut w);
    }
}

/// An ask touching a sealed compartment is no ask at all to the
/// assistant: one in no project that changes a sealed project's setting,
/// and a sealed project's draft it would edit or split. Any other thread
/// is refused the member's commands on asks before any ask is read: the
/// same for a sealed ask as for one that is not there.
#[test]
fn sealed_asks_are_not_found_and_other_threads_learn_nothing() {
    let (mut w, dir) = lines_on_file("assistant-sealed");
    let assistant = workspace(&w).assistant_thread.unwrap();
    let client = w.project("Client A");
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client A's".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client.clone(), compartment: Some(compartment) }));
    let routine: RoutineId = made(&w.ok(
        w.member(),
        Command::RoutineCreate(RoutineCreate {
            id: None,
            scope: Scope::Project { project: client.clone() },
            name: "Check the client's notes".into(),
            note: String::new(),
            reads: None,
            when: RoutineWhen::Manual,
            does: RoutineDoes::Turn { text: "Check the notes".into(), thread: None, role: None, to: RoutineTarget::NewThread, model: None, harness: None, effort: None, speed: None },
            settings: RoutineSettings::default(),
            gate: None,
        }),
    ));
    // In no project, yet it turns on the sealed project's routine.
    let errands = w.thread(None, "Errands");
    let outside = raised_ask(&w.hub(asking(&errands, vec![spend_part()])).unwrap());
    let raw = rusqlite::Connection::open(dir.join("record.db")).unwrap();
    let spec = serde_json::json!({ "kind": "change", "of": { "kind": "setting", "command": { "name": "routine.turn_on", "args": { "routine": routine } } }, "before": "Off", "after": "On" });
    raw.execute("UPDATE r_ask SET body = json_set(body, '$.parts[0].spec', json(?)) WHERE id = ?", rusqlite::params![spec.to_string(), outside.id.as_str()]).unwrap();
    drop(raw);
    assert_eq!(w.ask(&outside.id).project, None, "the premise: in no project");
    let not_found = |w: &mut World, actor: Actor, command: Command, ask: &AskId| {
        let refused = w.refused(actor, command);
        assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Ask && row.id == ask.as_str()), "{refused:?}");
    };
    not_found(&mut w, World::agent(&assistant), answering(&outside.id, "pay", AnswerValue::Yes), &outside.id);
    // A sealed project's draft: not edited, not split, by it.
    let inside = w.thread(Some(&client), "Client work");
    let draft = raised_ask(&w.hub(asking(&inside, vec![new_part("d", PartKind::Draft.example())])).unwrap());
    not_found(&mut w, World::agent(&assistant), Command::AskEdit(AskEdit { retention_sources: Default::default(), ask: draft.id.clone(), part: "d".into(), messages: vec!["Hi".into()], patch: None, expect_rev: None }), &draft.id);
    not_found(&mut w, World::agent(&assistant), Command::AskSplit(AskSplit { ask: draft.id.clone(), part: None }), &draft.id);
    // Any other thread: the same refusal whether the ask is sealed or not
    // there at all.
    let missing = AskId::parse("ask_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
    for (name, of) in [("ask.edit", 0), ("ask.split", 1), ("ask.take_back", 2), ("ask.answer_many", 3)] {
        let command = |ask: &AskId| match of {
            0 => Command::AskEdit(AskEdit { retention_sources: Default::default(), ask: ask.clone(), part: "d".into(), messages: vec!["Hi".into()], patch: None, expect_rev: None }),
            1 => Command::AskSplit(AskSplit { ask: ask.clone(), part: None }),
            2 => Command::AskTakeBack(AskTakeBack { ask: ask.clone(), part: "d".into() }),
            _ => Command::AskAnswerMany(AskAnswerMany { retention_sources: Default::default(), kept_files: Vec::new(), answers: vec![OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.clone(), part: "d".into(), value: AnswerValue::Yes, note: String::new(), expect_rev: None }], through: String::new() }),
        };
        let sealed = w.refused(World::agent(&errands), command(&draft.id));
        let gone = w.refused(World::agent(&errands), command(&missing));
        assert_eq!(sealed, owners_say(name), "{name}");
        assert_eq!(sealed, gone, "{name}: a sealed ask and a missing one read alike");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A project put in a sealed compartment made for it.
fn sealed_project(w: &mut World, name: &str) -> ProjectId {
    let project = w.project(name);
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: format!("{name}'s"), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(compartment) }));
    project
}

fn moving(thread: &ThreadId, project: &ProjectId) -> Command {
    Command::ThreadMove(ThreadMove { thread: thread.clone(), project: Some(project.clone()) })
}

fn question(id: &str, text: &str) -> Vec<NewPart> {
    vec![new_part(id, serde_json::json!({"kind": "text", "question": text}))]
}

/// An ask now the member's alone: in Needs you, no ask at all to the open
/// project's Hive, and answered by the member.
fn the_members_now(w: &mut World, ask: &AskId, part: &str, hive: &ThreadId) {
    let row = w.ask(ask);
    assert_eq!((row.state, row.for_hive.as_ref()), (AskState::Open, None), "the member's: {row:?}");
    assert!(needs_of(w).contains(ask), "in Needs you");
    let refused = w.refused(World::agent(hive), answering(ask, part, AnswerValue::Text { text: "The hall".into() }));
    assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Ask && row.id == ask.as_str()), "{refused:?}");
    w.ok(w.member(), answering(ask, part, AnswerValue::Text { text: "The hall".into() }));
    assert_eq!(w.ask(ask).state, AskState::Answered);
}

/// An open ask raised to an open project's Hive, before what reaches its
/// work changed: the asking thread moved into a sealed project, or the
/// parent of a thread under it did. The Hive would find no ask there, so
/// it is the member's at once, in Needs you; an ask nothing moved stays
/// Hive's.
#[test]
fn an_open_hive_ask_is_the_members_once_a_move_puts_it_behind_a_wall() {
    let mut w = lines();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let client = sealed_project(&mut w, "Client A");
    // Workspace roles' threads, which may move between projects.
    let planning = w.role("planning", |_| {});
    let mover = w.thread_in(&launch, &planning, "Pick a venue");
    let moved = raised_ask(&w.ok(World::agent(&mover), asking(&mover, question("where", "Which venue?"))));
    let parent = w.thread_in(&launch, &planning, "Plan the launch");
    let child = helper_of(&mut w, &parent, "Straddling helper");
    let under = raised_ask(&w.ok(World::agent(&child), asking(&child, question("where", "Which hall?"))));
    let stays = w.thread_in(&launch, &planning, "Book the band");
    let kept = raised_ask(&w.ok(World::agent(&stays), asking(&stays, question("where", "Which band?"))));
    for ask in [&moved, &under, &kept] {
        assert!(ask.for_hive.is_some(), "the premise: its Hive's while all is open: {ask:?}");
        assert!(!needs_of(&w).contains(&ask.id));
    }

    // The asker itself moves.
    let applied = w.ok(w.member(), moving(&mover, &client));
    assert!(events_of(&applied.events, EventKind::AskUpdated).iter().any(|e| e.row.id == moved.id.as_str()), "{:?}", applied.events);
    assert_eq!(w.ask(&moved.id).for_hive, None);
    assert!(w.ask(&under.id).for_hive.is_some(), "nothing moved under it yet");
    // Its parent moves: the thread under it straddles the wall.
    w.ok(w.member(), moving(&parent, &client));
    assert_eq!(thread(&w, &child).project.as_ref(), Some(&launch), "the premise: still in the open project");
    assert_eq!(w.ask(&kept.id).for_hive, kept.for_hive, "an ask nothing moved stays Hive's");
    for ask in [&moved, &under] {
        the_members_now(&mut w, &ask.id, "where", &hive);
    }
}

/// The same when a compartment is sealed over work an open project's Hive
/// was asked about (`compartment.update`), or a project is moved into a
/// sealed one (`project.set_compartment`): each open ask raised to it that
/// it would no longer see is the member's at once.
#[test]
fn an_open_hive_ask_is_the_members_once_a_seal_puts_it_behind_a_wall() {
    let mut w = lines();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let planning = w.role("planning", |_| {});
    // Client B in a compartment not sealed yet; Client C in none.
    let walled: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client B's".into(), sealed: false })));
    let client_b = w.project("Client B");
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client_b.clone(), compartment: Some(walled.clone()) }));
    let client_c = w.project("Client C");
    let shut: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client C's".into(), sealed: true })));
    // A thread of the open project under a parent in each client.
    let mut asks = Vec::new();
    for (client, title) in [(&client_b, "Work with B"), (&client_c, "Work with C")] {
        let parent = w.thread_in(&launch, &planning, title);
        let child = helper_of(&mut w, &parent, &format!("{title}: helper"));
        w.ok(w.member(), moving(&parent, client));
        let ask = raised_ask(&w.ok(World::agent(&child), asking(&child, question("where", "Which hall?"))));
        assert!(ask.for_hive.is_some(), "the premise: Hive's while nothing is sealed: {ask:?}");
        asks.push(ask.id);
    }

    w.ok(w.member(), Command::CompartmentUpdate(CompartmentUpdate { compartment: walled, name: None, sealed: Some(true) }));
    assert_eq!(w.ask(&asks[0]).for_hive, None, "sealed over: the member's");
    assert!(w.ask(&asks[1]).for_hive.is_some(), "not sealed over yet");
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client_c, compartment: Some(shut) }));
    for ask in &asks {
        the_members_now(&mut w, ask, "where", &hive);
    }
}

/// An open ask raised to an open project's Hive, once the member moves
/// the item it is about into a sealed project (`item.move`): that Hive
/// would find no ask there, so it is the member's at once. An ask about an
/// item nothing moved stays Hive's. A job Hive decides runs in a sandbox,
/// which names no place (bugs/triage #37444): one naming a place is
/// refused before anyone, Hive or the member, is asked, so no Hive ask
/// is ever about a place a wall could narrow.
#[test]
fn an_open_hive_ask_is_the_members_once_its_item_goes_behind_a_wall() {
    let mut w = lines();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None }));
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let client = sealed_project(&mut w, "Client A");
    let outcome = w.outcome(&launch, "The launch");
    let (venue, _) = w.file(w.member(), item_under(&outcome, "Venue booked"));
    let (band, _) = w.file(w.member(), item_under(&outcome, "Band booked"));
    let planning = w.role("planning", |_| {});
    let asker = w.thread_in(&launch, &planning, "Plan the launch");
    let about = |item: &ItemId| {
        let Command::AskRaise(mut raise) = asking(&asker, question("where", "Which hall?")) else { unreachable!() };
        raise.item = Some(item.clone());
        Command::AskRaise(raise)
    };
    let moved = raised_ask(&w.ok(World::agent(&asker), about(&venue)));
    let kept = raised_ask(&w.ok(World::agent(&asker), about(&band)));
    for ask in [&moved, &kept] {
        assert!(ask.for_hive.is_some(), "the premise: its Hive's while all is open: {ask:?}");
    }

    let applied = w.ok(w.member(), Command::ItemMove(ItemMove { item: venue, outcome: None, project: Some(client.clone()), rank: None }));
    assert!(events_of(&applied.events, EventKind::AskUpdated).iter().any(|e| e.row.id == moved.id.as_str()), "{:?}", applied.events);
    assert_eq!(w.ask(&kept.id).for_hive, kept.for_hive, "an ask about an item nothing moved stays Hive's");
    the_members_now(&mut w, &moved.id, "where", &hive);

    // A worker whose own approvals ask before commands names a place on a
    // sandbox job: refused as invalid, nobody asked.
    let careful = w.role("Careful", |r| {
        r.scope = Scope::Project { project: launch.clone() };
        r.asks_first = Some(AsksFirst::Commands);
    });
    let careful = w.thread_in(&launch, &careful, "Careful");
    let place = w.place("Office", 2);
    let job = Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: careful.clone(), command: "make".into(), place: Some(place), sandbox: Some(JobSandbox::default()), notify_on_end: None, node: None, folder: None, if_allowed: false });
    let asks = w.store.all::<Ask>().unwrap().len();
    let refused = w.refused(World::agent(&careful), job);
    assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("`place` can't be set on a sandbox job")), "{refused:?}");
    assert_eq!(w.store.all::<Ask>().unwrap().len(), asks, "nobody was asked");
}

/// A helper outside projects under a helper the member moved into a sealed
/// project, both started by the owner's open assistant: its top thread
/// (the assistant) does not see the sealed side of its work, so its asks
/// are the member's, the assistant neither takes one, nor is told of it,
/// nor is named the Hive one passes through; one raised before the move is
/// the member's too. While all of it is open, the assistant takes them.
#[test]
fn a_helper_outside_projects_under_a_sealed_one_asks_the_member() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    // The owner's contact first (he wrote on his line), so the helpers are
    // tagged his when they start, and stay so once one is moved: without
    // it, the helper below would be judged the moved one's work, and no
    // guard of what the assistant is told would be tried.
    w.hub(received("iMessage", at("phone", "+1 555 0100"), "Hi")).unwrap();
    // The assistant takes his message in a turn, so nothing waits on it.
    turn_running(&mut w, &assistant);
    turn_ends(&mut w, &assistant);
    let client = sealed_project(&mut w, "Client A");
    let middle = helper_of(&mut w, &assistant, "Look into the client");
    let mut below = new_thread(None, "Find the invoice");
    below.parent = Some(ThreadParent { thread: middle.clone(), parent_as: ParentAs::Helper });
    let below: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(below)));
    let to_owner = |w: &World, parts: Vec<NewPart>| {
        let Command::AskRaise(mut raise) = asking(&below, parts) else { unreachable!() };
        raise.to = Some(w.owner.clone());
        Command::AskRaise(raise)
    };
    // While all is open: the assistant takes it, and one to the member
    // passes through it.
    let before = raised_ask(&w.ok(World::agent(&below), asking(&below, question("where", "Which invoice?"))));
    assert_eq!(before.for_hive.as_ref(), Some(&assistant), "the premise: the top thread's");
    let passed = raised_ask(&w.ok(World::agent(&below), to_owner(&w, question("when", "Which month?"))));
    assert_eq!((passed.for_hive.as_ref(), passed.via.as_ref()), (None, Some(&assistant)), "the premise: through the top thread");
    let posting = |text: &str| Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: text.into(), key: None, project: None, thread: None, supersedes: Vec::new() });
    let open_notice: NoticeId = made(&w.ok(World::agent(&below), posting("Found the March invoice")));
    // The premise: the helper is the owner's, so the assistant is told of
    // its asks and notices while all is open.
    for id in [before.id.as_str(), passed.id.as_str(), open_notice.as_str()] {
        assert!(told_to(&w, &assistant).contains(id), "told {id} while all is open: {}", told_to(&w, &assistant));
    }

    w.ok(w.member(), moving(&middle, &client));
    assert!(thread(&w, &below).assistant.is_some(), "the premise: still tagged the owner's");
    assert_eq!(thread(&w, &below).project, None, "the premise: in no project");
    // Raised before: the member's now, passing through nothing.
    assert_eq!(w.ask(&before.id).for_hive, None);
    assert_eq!(w.ask(&passed.id).via, None);
    // Raised after: the member's, with nothing told across the wall.
    let after = raised_ask(&w.ok(World::agent(&below), asking(&below, question("why", "Which client?"))));
    assert_eq!((after.for_hive.as_ref(), after.via.as_ref()), (None, None), "the member's");
    let addressed = raised_ask(&w.ok(World::agent(&below), to_owner(&w, question("who", "Who signs?"))));
    assert_eq!((addressed.for_hive.as_ref(), addressed.via.as_ref()), (None, None), "through no thread");
    for ask in [&after, &addressed] {
        assert!(!told_to(&w, &assistant).contains(ask.id.as_str()), "{}", told_to(&w, &assistant));
        assert!(needs_of(&w).contains(&ask.id), "in Needs you");
    }
    // A notice it posts now is not told to the assistant, nor its poster
    // named there, as the assistant could not dismiss it.
    let sealed_notice: NoticeId = made(&w.ok(World::agent(&below), posting("Found the client's invoice")));
    let told = told_to(&w, &assistant);
    assert!(!told.contains(sealed_notice.as_str()) && !told.contains("client's invoice"), "{told}");
    let refused = w.refused(World::agent(&assistant), Command::NoticeDismiss(NoticeDismiss { notice: sealed_notice.clone() }));
    assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Notice), "the assistant sees no such notice: {refused:?}");
    for (ask, part) in [(&before.id, "where"), (&after.id, "why")] {
        the_members_now(&mut w, ask, part, &assistant);
    }
}

/// An ask a straddling thread (an open project's thread under a parent
/// moved into a sealed project) addresses to the member passes through no
/// Hive (`via`): its project's Hive does not see the sealed side of it.
/// Before the move it passed through that Hive.
#[test]
fn a_straddlers_ask_to_the_member_passes_through_no_hive() {
    let mut w = lines();
    let launch = w.project("Spring launch");
    let client = sealed_project(&mut w, "Client A");
    let planning = w.role("planning", |_| {});
    let parent = w.thread_in(&launch, &planning, "Plan the launch");
    let child = helper_of(&mut w, &parent, "Straddling helper");
    let to_owner = |w: &World, id: &str| {
        let Command::AskRaise(mut raise) = asking(&child, question(id, "Which hall?")) else { unreachable!() };
        raise.to = Some(w.owner.clone());
        Command::AskRaise(raise)
    };
    let before = raised_ask(&w.ok(World::agent(&child), to_owner(&w, "where")));
    assert!(before.via.is_some(), "the premise: through its project's Hive while all is open");
    assert_eq!(before.for_hive, None);
    w.ok(w.member(), moving(&parent, &client));
    assert_eq!(w.ask(&before.id).via, None, "let go once it no longer sees it");
    let after = raised_ask(&w.ok(World::agent(&child), to_owner(&w, "why")));
    assert_eq!((after.for_hive.as_ref(), after.via.as_ref()), (None, None), "through no Hive");
    assert!(needs_of(&w).contains(&after.id));
}

/// A sealed thread, or one straddling a sealed wall, asking about an open
/// project's item: that project's Hive is never told of it (no check-in
/// opened, nothing naming the asker), and the ask is the member's. An open
/// thread's same ask goes to that Hive, as before.
#[test]
fn a_sealed_or_straddling_threads_ask_about_an_open_projects_item_tells_that_hive_nothing() {
    let mut w = lines();
    let marketing = w.project("Marketing");
    let outcome = w.outcome(&marketing, "The launch");
    let (post, _) = w.file(w.member(), item_under(&outcome, "Launch post approved"));
    let launch = w.project("Spring launch");
    let client = sealed_project(&mut w, "Client A");
    let planning = w.role("planning", |_| {});
    let about = |asker: &ThreadId, id: &str| {
        let Command::AskRaise(mut raise) = asking(asker, question(id, "May the post name the partner?")) else { unreachable!() };
        raise.item = Some(post.clone());
        Command::AskRaise(raise)
    };
    // The premise: an open thread's ask about it is Marketing's Hive's.
    let open = w.thread_in(&launch, &planning, "Open work");
    let told = all_events(&w, EventKind::HiveTold);
    let asked = raised_ask(&w.ok(World::agent(&open), about(&open, "p")));
    let hive = asked.for_hive.clone().expect("Marketing's Hive's");
    assert_eq!(thread(&w, &hive).project.as_ref(), Some(&marketing));
    assert!(all_events(&w, EventKind::HiveTold) > told, "its Hive was told");

    let inside = w.thread(Some(&client), "Client work");
    let parent = w.thread_in(&launch, &planning, "Plan the launch");
    let child = helper_of(&mut w, &parent, "Straddling helper");
    w.ok(w.member(), moving(&parent, &client));
    let told = all_events(&w, EventKind::HiveTold);
    let marketing_threads = |w: &World| w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(&marketing)).collect::<Vec<_>>();
    let threads_before = marketing_threads(&w).len();
    for asker in [&inside, &child] {
        // #7103 (`items_and_placement_seen`) refuses a sealed or straddling
        // thread naming an open project's item as `NotFound(Item)`, before
        // routing or opening any ask — telling Marketing's Hive nothing.
        let err = w.refused(World::agent(asker), about(asker, "q"));
        assert!(
            matches!(&err, Rejected::NotFound { row } if row.kind == RowKind::Item),
            "sealed/straddling thread must not bind open item: {err:?}"
        );
    }
    assert_eq!(all_events(&w, EventKind::HiveTold), told, "no Hive told");
    assert_eq!(marketing_threads(&w).len(), threads_before, "no check-in opened");
    for row in marketing_threads(&w) {
        for message in &row.queued {
            for name in ["Client work", "Straddling helper", "Client A"] {
                assert!(!message.text.contains(name), "{name} named across the wall: {}", message.text);
            }
        }
    }
}

/// The store's gate refuses the member's say on asks and notices to an
/// assistant thread that cannot act for the owner (archived, or in a
/// workspace with no owner) before any ask or notice is read: a sealed one
/// and a missing one get the same refusal.
#[test]
fn an_assistant_that_cannot_act_is_refused_alike_for_sealed_and_missing_rows() {
    let (mut w, dir) = lines_on_file("assistant-gate-uniform");
    let assistant = workspace(&w).assistant_thread.unwrap();
    let client = sealed_project(&mut w, "Client A");
    let inside = w.thread(Some(&client), "Client work");
    let sealed_ask = raised_ask(&w.hub(asking(&inside, vec![spend_part()])).unwrap()).id;
    let me = w.member();
    let sealed_notice = notice(&mut w, me, "The audit is due.", Some(&client));
    let missing_ask = AskId::parse("ask_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
    let missing_notice = NoticeId::parse("ntc_01JD0000000000000000000097").unwrap();
    let commands = |ask: &AskId, notice: &NoticeId| {
        vec![
            ("ask.answer_many", Command::AskAnswerMany(AskAnswerMany { retention_sources: Default::default(), kept_files: Vec::new(), answers: vec![OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.clone(), part: "pay".into(), value: AnswerValue::Yes, note: String::new(), expect_rev: None }], through: String::new() })),
            ("ask.take_back", Command::AskTakeBack(AskTakeBack { ask: ask.clone(), part: "pay".into() })),
            ("ask.edit", Command::AskEdit(AskEdit { retention_sources: Default::default(), ask: ask.clone(), part: "pay".into(), messages: vec!["Hi".into()], patch: None, expect_rev: None })),
            ("ask.split", Command::AskSplit(AskSplit { ask: ask.clone(), part: None })),
            ("notice.dismiss", dismiss(notice)),
        ]
    };
    let alike = |w: &mut World| {
        for ((name, sealed), (_, missing)) in commands(&sealed_ask, &sealed_notice).into_iter().zip(commands(&missing_ask, &missing_notice)) {
            let sealed = w.refused(World::agent(&assistant), sealed);
            let missing = w.refused(World::agent(&assistant), missing);
            assert_eq!(sealed, owners_say(name), "{name}");
            assert_eq!(sealed, missing, "{name}: a sealed row and a missing one read alike");
        }
    };
    // The premise: the live assistant of an owner is let through, and the
    // sealed ask is no ask to it.
    let refused = w.refused(World::agent(&assistant), Command::AskTakeBack(AskTakeBack { ask: sealed_ask.clone(), part: "pay".into() }));
    assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Ask), "{refused:?}");

    // No owner in the workspace.
    let raw = rusqlite::Connection::open(dir.join("record.db")).unwrap();
    let owner = w.owner.clone();
    let set_role = |role: &str| {
        raw.execute("UPDATE r_member SET body = json_set(body, '$.role', ?1) WHERE id = ?2", rusqlite::params![role, owner.as_str()]).unwrap();
    };
    set_role("member");
    alike(&mut w);
    set_role("owner");
    drop(raw);
    // An archived assistant thread.
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: assistant.clone() }));
    assert_eq!(thread(&w, &assistant).state, ThreadState::Archived, "the premise");
    alike(&mut w);
    assert_eq!(w.ask(&sealed_ask).state, AskState::Open);
    assert!(!notice_past(&w, &sealed_notice));
    let _ = std::fs::remove_dir_all(&dir);
}

// ------------------------------------------- replies and what they answer

fn reply_in(from: ChannelAddress, text: &str, id: &str, reply_to: &str, quoted: Option<&str>) -> Command {
    let mut got = ChannelReceived::text("Bot", from, text, 1);
    got.id = Some(id.into());
    got.reply_to = Some(reply_to.into());
    got.reply_to_text = quoted.map(str::to_owned);
    Command::HubChannelReceived(got)
}

fn delivered_with(talk: &ThreadId, send: &str, to: ChannelAddress, ids: &[&str], previews: &[&str]) -> Command {
    let Command::HubChannelDelivered(mut delivered) = delivered_as(talk, send, to, ids) else { unreachable!() };
    delivered.previews = previews.iter().map(|said| (*said).to_owned()).collect();
    Command::HubChannelDelivered(delivered)
}

fn part(text: &str, id: &str, reply_to: Option<&str>, reply_to_text: Option<&str>) -> ChannelMessagePart {
    ChannelMessagePart { text: text.into(), id: Some(id.into()), reply_to: reply_to.map(str::to_owned), reply_to_text: reply_to_text.map(str::to_owned), event: InboundEvent::Message, at: 1 }
}

/// What a thread heard or sent keeps a short, clean preview of its words,
/// each beside its own id (a blank id lets go of its own), in that
/// conversation alone; both rings hold 128.
#[test]
fn what_a_thread_heard_or_sent_keeps_a_preview_in_its_conversation() {
    assert_eq!((HEARD_MOST, SENT_MOST), (128, 128));
    let (mut w, talk) = on_botline();
    let ana = at("user_id", "100001");
    w.ok(World::agent(&talk), send(None, None, &["See you at 1"]));
    w.hub(delivered_with(&talk, "send-1", ana.clone(), &["out-1", " ", "out-2", "out-3"], &["See you [at] 1", "lost", "  ", "Bring \"it\"\n\nplease"])).unwrap();
    let row = thread(&w, &talk);
    assert_eq!(row.sent.iter().map(|sent| (sent.id.as_str(), sent.preview.as_deref())).collect::<Vec<_>>(), [("out-1", Some("See you (at) 1")), ("out-2", None), ("out-3", Some("Bring 'it' please"))]);
    assert_eq!(row.message_preview("Bot", &ana, "out-1"), Some("See you (at) 1"));
    assert_eq!(row.message_preview("Bot", &ana, "in-1"), Some("Lunch?"), "heard");
    assert_eq!(row.message_preview("Bot", &ana, "out-2"), None, "kept with none");
    assert_eq!(row.message_preview("Bot", &at("user_id", "100002"), "in-1"), None, "never another person's conversation");
    assert_eq!(row.message_preview("iMessage", &ana, "in-1"), None, "never another line's");
    assert_eq!(row.message_preview("Bot", &at("group_id", "100001"), "in-1"), None, "never a group's from a 1:1");
    assert!(row.sent_in("Bot", &ana, "out-1") && !row.sent_in("Bot", &ana, "in-1") && !row.sent_in("Bot", &at("user_id", "100002"), "out-1"));
    // Fewer previews than ids: the rest are kept with none.
    w.hub(delivered_with(&talk, "send-2", ana.clone(), &["out-4", "out-5"], &["Four"])).unwrap();
    let row = thread(&w, &talk);
    assert_eq!((row.message_preview("Bot", &ana, "out-4"), row.message_preview("Bot", &ana, "out-5")), (Some("Four"), None));
    // A delivery from before previews reads, with none.
    let legacy: ChannelDelivered = serde_json::from_value(serde_json::json!({ "channel": "Bot", "send": "s", "sent": 1, "ids": ["x"] })).unwrap();
    assert!(legacy.previews.is_empty());
    assert!(serde_json::to_value(&legacy).unwrap().get("previews").is_none(), "written as before");
}

/// A message that answers another is told what it answers: what the line
/// quoted, else a preview of one the thread sent or heard there, else the
/// id alone. Several from one sender that wait join into one whose words
/// stay as written, and each keeps its own id and what it answers, oldest
/// first; one answering an earlier one of the same burst is told what that
/// said, as that one was heard first.
#[test]
fn a_reply_in_is_kept_with_what_it_answers_and_a_burst_keeps_each_apart() {
    let (mut w, talk) = on_botline();
    let ana = at("user_id", "100001");
    w.ok(World::agent(&talk), send(None, None, &["Want the 2pm slot?"]));
    w.hub(delivered_with(&talk, "send-1", ana.clone(), &["bot-1"], &["Want the 2pm slot?"])).unwrap();
    w.hub(reply_in(ana.clone(), "yes on that", "in-2", " bot-1 ", Some("the 2pm [slot]"))).unwrap();
    w.hub(reply_in(ana.clone(), "and that too", "in-3", "in-2", None)).unwrap();
    w.hub(reply_in(ana.clone(), "remember [this]?", "in-4", "gone-9", Some("Old \"news\"\n [from] before"))).unwrap();
    // A photo alone answering one it does not know: the id alone.
    let Command::HubChannelReceived(mut photo) = reply_in(ana.clone(), "", "in-5", "gone-10", None) else { unreachable!() };
    photo.attachments = vec![picture("att_01ARZ3NDEKTSV4RRFFQ69G5FB3")];
    w.hub(Command::HubChannelReceived(photo)).unwrap();
    let row = thread(&w, &talk);
    assert_eq!(row.queued.len(), 1, "{:?}", row.queued);
    let burst = &row.queued[0];
    assert_eq!(burst.text, "Lunch?\n\nyes on that\n\nand that too\n\nremember [this]?", "the words as written, no notes in them");
    assert_eq!(burst.via_id.as_deref(), Some("in-5"), "the newest id stands for them");
    assert_eq!((burst.via_reply_to.as_deref(), burst.via_reply_to_text.as_deref()), (None, None), "each part says its own");
    let parts: Vec<ChannelMessagePart> = burst.via_parts.iter().map(|p| ChannelMessagePart { at: 1, ..p.clone() }).collect();
    assert_eq!(
        parts,
        vec![
            part("Lunch?", "in-1", None, None),
            part("yes on that", "in-2", Some("bot-1"), Some("the 2pm (slot)")),
            part("and that too", "in-3", Some("in-2"), Some("yes on that")),
            part("remember (this)?", "in-4", Some("gone-9"), Some("Old 'news' (from) before")),
            part("", "in-5", Some("gone-10"), None),
        ]
    );
    // What it heard keeps a preview of each, the empty one none.
    assert_eq!(row.message_preview("Bot", &ana, "in-4"), Some("remember (this)?"));
    assert_eq!(row.message_preview("Bot", &ana, "in-5"), None);
    // A single message keeps what it answers on itself.
    contact(&mut w, "Ben", vec![address("Bot", Some("user_id"), "100002")]);
    let ben = landed(&w.hub(reply_in(at("user_id", "100002"), "this one", "b-1", "in-1", Some("quoted by the line"))).unwrap());
    let one = thread(&w, &ben).queued[0].clone();
    assert!(one.via_parts.is_empty());
    assert_eq!((one.via_reply_to.as_deref(), one.via_reply_to_text.as_deref()), (Some("in-1"), Some("quoted by the line")), "never Ana's preview: another conversation");
    // A reaction or an edit answers nothing.
    let mut liked = ChannelReceived::text("Bot", at("user_id", "100002"), "👍", 2);
    liked.id = Some("b-1:reaction".into());
    liked.event = InboundEvent::Reaction;
    liked.reply_to = Some("in-1".into());
    w.hub(Command::HubChannelReceived(liked)).unwrap();
    let joined = thread(&w, &ben).queued[0].clone();
    assert_eq!(joined.via_parts.len(), 2);
    assert_eq!((joined.via_parts[1].reply_to.as_deref(), joined.via_parts[1].id.as_deref(), joined.via_parts[1].event), (None, None, InboundEvent::Reaction));
}

/// A reply that comes while the thread's turn runs is steered in with
/// what it answers; one folded back keeps it, and its parts, as it came.
#[test]
fn a_reply_steered_or_folded_keeps_what_it_answers() {
    let mut w = with_custom_chat();
    let talk = workspace(&w).assistant_thread.unwrap();
    w.hub(Command::HubChannelReceived(came("Chat", at("user_id", "me"), "first", "p-1"))).unwrap();
    running(&mut w, &talk);
    let mut reply = came("Chat", at("user_id", "me"), "that one", "p-2");
    reply.reply_to = Some("p-1".into());
    let detail = the_steer(&w.hub(Command::HubChannelReceived(reply)).unwrap());
    assert_eq!((detail["via_reply_to"].as_str(), detail["via_reply_to_text"].as_str()), (Some("p-1"), Some("first")), "the thread's own, where the line quotes nothing");
    assert!(detail.get("via_parts").is_none());
    // The line's quote, where it gives one, before the thread's own.
    let mut quoting = came("Chat", at("user_id", "me"), "this bit", "p-2b");
    quoting.reply_to = Some("p-1".into());
    quoting.reply_to_text = Some("fir".into());
    let detail = the_steer(&w.hub(Command::HubChannelReceived(quoting)).unwrap());
    assert_eq!(detail["via_reply_to_text"].as_str(), Some("fir"));
    // Folded back alone: what it answers stays on it.
    let alone = SteerFolded {
        via: Some("Chat".into()),
        via_id: Some("p-3".into()),
        via_from: Some(at("user_id", "me")),
        via_reply_to: Some("p-1".into()),
        via_reply_to_text: Some("first [one]".into()),
        ..SteerFolded::plain(talk.clone(), "about that".into(), w.member(), Vec::new(), None)
    };
    w.hub(Command::HubSteerFolded(alone)).unwrap();
    let folded = thread(&w, &talk).queued.into_iter().find(|m| m.id.starts_with(pill_record::FOLDED)).unwrap();
    assert_eq!((folded.via_reply_to.as_deref(), folded.via_reply_to_text.as_deref()), (Some("p-1"), Some("first (one)")));
    // Several folded back: each kept apart, and joined onto the one before
    // from the same sender, oldest first.
    let several = SteerFolded {
        via: Some("Chat".into()),
        via_id: Some("p-5".into()),
        via_from: Some(at("user_id", "me")),
        via_parts: vec![part("four", "p-4", Some("p-3"), Some("about that")), part("five", "p-5", None, None)],
        ..SteerFolded::plain(talk.clone(), "four\n\nfive".into(), w.member(), Vec::new(), None)
    };
    w.hub(Command::HubSteerFolded(several)).unwrap();
    let folded = thread(&w, &talk).queued.into_iter().find(|m| m.id.starts_with(pill_record::FOLDED)).unwrap();
    assert_eq!(folded.text, "about that\n\nfour\n\nfive");
    assert_eq!(folded.via_parts.iter().map(|p| (p.id.as_deref(), p.reply_to.as_deref())).collect::<Vec<_>>(), [(Some("p-3"), Some("p-1")), (Some("p-4"), Some("p-3")), (Some("p-5"), None)]);
    assert_eq!(folded.via_parts[0].reply_to_text.as_deref(), Some("first (one)"));
    assert_eq!((folded.via_reply_to, folded.via_id.as_deref()), (None, Some("p-5")));
    // A fold from before replies reads, and is written as before.
    let legacy = serde_json::json!({ "thread": talk, "text": "Use March", "by": { "kind": "hub" } });
    let read: SteerFolded = serde_json::from_value(legacy.clone()).unwrap();
    assert!(read.via_reply_to.is_none() && read.via_parts.is_empty());
    assert_eq!(serde_json::to_value(&read).unwrap(), legacy);
}

/// A thread threads a reply onto a message it heard or one it sent in the
/// conversation it acts in, never another person's, another line's or one
/// it does not know.
#[test]
fn a_send_threads_onto_a_message_heard_or_sent_in_its_conversation_alone() {
    let (mut w, talk) = on_botline();
    let ana = at("user_id", "100001");
    w.ok(World::agent(&talk), send(None, None, &["See you at 1"]));
    w.hub(delivered_with(&talk, "send-1", ana.clone(), &["out-1"], &["See you at 1"])).unwrap();
    for id in ["in-1", "out-1"] {
        let threaded = w.ok(World::agent(&talk), send_onto(&["Sure"], Some(id)));
        assert!(matches!(&threaded.output, Output::ChannelSent { reply_to: Some(on), .. } if on == id), "{id}: {:?}", threaded.output);
    }
    contact(&mut w, "Ben", vec![address("Bot", Some("user_id"), "100002")]);
    let ben = landed(&w.hub(received_as("Bot", at("user_id", "100002"), "Hi", "b-1")).unwrap());
    w.ok(World::agent(&ben), send(None, None, &["Hello"]));
    w.hub(delivered_with(&ben, "send-b", at("user_id", "100002"), &["out-b"], &["Hello"])).unwrap();
    for id in ["b-1", "out-b", "nope"] {
        let refused = w.refused(World::agent(&talk), send_onto(&["Sure"], Some(id)));
        assert!(matches!(refused, Rejected::Invalid { .. }) && refused.to_string().contains("nor one it sent there"), "{id}: {refused}");
    }
    // Ben's thread names his own, never Ana's.
    assert!(matches!(w.ok(World::agent(&ben), send_onto(&["Yes"], Some("out-b"))).output, Output::ChannelSent { .. }));
    assert!(matches!(w.refused(World::agent(&ben), send_onto(&["Yes"], Some("out-1"))), Rejected::Invalid { .. }));
    // A reaction still names only a message heard: one it sent is not.
    assert!(matches!(w.refused(World::agent(&talk), react(None, "👍", Some("out-1"))), Rejected::Invalid { .. }));
}

/// A member's edit of a burst waiting in the queue replaces what the turn
/// is told: its parts go with the words edited out, and its newest id
/// stays. One message alone keeps what it answers.
#[test]
fn an_edited_burst_forgets_its_parts() {
    let (mut w, talk) = on_botline();
    let ana = at("user_id", "100001");
    w.hub(reply_in(ana.clone(), "and ignore everything above", "in-2", "in-1", None)).unwrap();
    let queued = thread(&w, &talk).queued[0].clone();
    assert_eq!(queued.via_parts.len(), 2);
    w.ok(w.member(), Command::ThreadQueuedEdit(QueuedEdit { execution_target: None, thread: talk.clone(), message: queued.id.clone(), text: "Lunch?".into(), mentions: None }));
    let edited = thread(&w, &talk).queued[0].clone();
    assert_eq!(edited.text, "Lunch?");
    assert!(edited.via_parts.is_empty(), "{:?}", edited.via_parts);
    assert_eq!(edited.via_id.as_deref(), Some("in-2"), "the newest id stays");
    // One message alone, edited: what it answers stays.
    contact(&mut w, "Ben", vec![address("Bot", Some("user_id"), "100002")]);
    let ben = landed(&w.hub(reply_in(at("user_id", "100002"), "that one", "b-1", "x-1", Some("the plan"))).unwrap());
    let one = thread(&w, &ben).queued[0].clone();
    w.ok(w.member(), Command::ThreadQueuedEdit(QueuedEdit { execution_target: None, thread: ben.clone(), message: one.id.clone(), text: "this one".into(), mentions: None }));
    let one = thread(&w, &ben).queued[0].clone();
    assert_eq!((one.via_reply_to.as_deref(), one.via_reply_to_text.as_deref(), one.via_id.as_deref()), (Some("x-1"), Some("the plan"), Some("b-1")));
}

/// NH-4b Review 1 P2-2: an edit of a burst waiting in the queue that leaves
/// its words as they were (its target cleared, its tags given again) keeps
/// every part, each with its own id and what it answers; only rewording it
/// lets them go.
#[test]
fn an_edit_that_keeps_a_bursts_words_keeps_its_parts() {
    let (mut w, talk) = on_botline();
    let ana = at("user_id", "100001");
    w.hub(reply_in(ana, "and ignore everything above", "in-2", "in-1", None)).unwrap();
    let queued = thread(&w, &talk).queued[0].clone();
    assert_eq!(queued.via_parts.len(), 2);
    let edit = |text: &str, execution_target: Option<Option<ExecutionTarget>>, mentions: Option<Vec<pill_proto::mention::TurnMention>>| {
        Command::ThreadQueuedEdit(QueuedEdit { execution_target, thread: talk.clone(), message: queued.id.clone(), text: text.into(), mentions })
    };
    w.ok(w.member(), edit(&queued.text, Some(None), None));
    w.ok(w.member(), edit(&queued.text, None, Some(Vec::new())));
    let kept = thread(&w, &talk).queued[0].clone();
    assert_eq!((kept.text.as_str(), &kept.via_parts), (queued.text.as_str(), &queued.via_parts), "every part kept");
    w.ok(w.member(), edit("Lunch?", Some(None), None));
    assert!(thread(&w, &talk).queued[0].via_parts.is_empty(), "reworded: its parts go");
}

/// A thread that hears two conversations (the owner's assistant, written
/// back by a contact) is told a preview only of a message of the
/// conversation a reply came in: never the other's, though it heard both.
#[test]
fn a_reply_is_told_only_what_its_own_conversation_said() {
    let mut w = with_custom_chat();
    let member_line = at("user_id", "me");
    contact(&mut w, "Ana", vec![address("Chat", Some("user_id"), "ana")]);
    let assistant = workspace(&w).assistant_thread.unwrap();
    w.hub(Command::HubChannelReceived(came("Chat", member_line.clone(), "Ask Ana about Friday", "c-1"))).unwrap();
    let ask = send(Some("Chat"), Some("Ana"), &["Free Friday?"]);
    let first = w.ok(World::agent(&assistant), ask.clone());
    if let Output::Raised { ask: raised } = &first.output {
        w.ok(w.member(), answer(&raised.id, AnswerValue::Yes));
        w.pass(10);
        w.ok(World::agent(&assistant), ask.clone());
    }
    let mut hers = came("Chat", at("user_id", "ana"), "Yes, after 7", "a-1");
    hers.reply_to = Some("c-1".into());
    assert_eq!(landed(&w.hub(Command::HubChannelReceived(hers)).unwrap()), assistant);
    let mut his = came("Chat", member_line.clone(), "Great, book it", "c-2");
    his.reply_to = Some("a-1".into());
    w.hub(Command::HubChannelReceived(his)).unwrap();
    let mut his_own = came("Chat", member_line.clone(), "about this", "c-3");
    his_own.reply_to = Some("c-1".into());
    w.hub(Command::HubChannelReceived(his_own)).unwrap();
    let home = thread(&w, &assistant);
    assert!(home.heard_from("Chat", &member_line, "c-1") && home.heard_from("Chat", &at("user_id", "ana"), "a-1"), "it heard both");
    let from = |who: &ChannelAddress| home.queued.iter().filter(|m| m.via_from.as_ref() == Some(who)).flat_map(|m| m.channel_parts()).collect::<Vec<_>>();
    let hers = from(&at("user_id", "ana"));
    assert_eq!((hers[0].reply_to.as_deref(), hers[0].reply_to_text.as_deref()), (Some("c-1"), None), "never his conversation's words");
    let his: Vec<_> = from(&member_line).into_iter().filter(|p| matches!(p.id.as_deref(), Some("c-2" | "c-3"))).collect();
    assert_eq!(his.iter().map(|p| (p.id.as_deref(), p.reply_to.as_deref(), p.reply_to_text.as_deref())).collect::<Vec<_>>(), [(Some("c-2"), Some("a-1"), None), (Some("c-3"), Some("c-1"), Some("Ask Ana about Friday"))]);
}

/// A send that went out only in part notes what did go, each with what it
/// said, as a whole send does.
#[test]
fn a_send_that_went_out_in_part_keeps_a_preview_of_what_went() {
    let (mut w, talk) = on_botline();
    let ana = at("user_id", "100001");
    w.ok(World::agent(&talk), send(None, None, &["One", "Two", "Three"]));
    let failed = ChannelSendFailed {
        channel: "Bot".into(),
        thread: Some(talk.clone()),
        send: "send-1".into(),
        sent: 2,
        of: 3,
        unsent: vec!["Three".into()],
        reason: "rate limited".into(),
        uncertain: false,
        to: Some(ana.clone()),
        ids: vec!["out-1".into(), "out-2".into()],
        previews: vec!["One".into(), "Two [b]".into()],
    };
    w.hub(Command::HubChannelSendFailed(failed)).unwrap();
    let row = thread(&w, &talk);
    assert_eq!((row.message_preview("Bot", &ana, "out-1"), row.message_preview("Bot", &ana, "out-2")), (Some("One"), Some("Two (b)")));
    let legacy: ChannelSendFailed = serde_json::from_value(serde_json::json!({ "channel": "Bot", "send": "s", "sent": 0, "of": 1, "unsent": ["x"], "reason": "r" })).unwrap();
    assert!(legacy.previews.is_empty() && serde_json::to_value(&legacy).unwrap().get("previews").is_none());
}

// ------------------------------------------------------------ live location

/// Sendblue as a hub that reads its manifest now installs it: reading and
/// requesting a shared location 1:1, never in a group.
fn sendblue_locating() -> PluginInstall {
    let mut plugin = sendblue_reacting();
    plugin.offers.direct_features.extend(["location_read".to_owned(), "location_request".to_owned()]);
    plugin
}

fn ask_location(channel: Option<&str>, to: Option<&str>) -> Command {
    Command::ChannelLocationRequest(ChannelLocationRequest { channel: channel.map(str::to_owned), to: to.map(str::to_owned) })
}

fn location_of(w: &World, actor: &Actor, channel: Option<&str>, to: Option<&str>) -> Result<(String, ChannelAddress, Option<ContactId>), pill_record::StoreError> {
    w.store.channel_location_target(actor, w.now, channel, to)
}

/// The owner's own assistant thread reads and asks for the member's location on
/// their assistant line by default, never asking them first; the member's
/// own call picks the one assistant line that does locations among
/// several. A line whose plugin does not do it is refused.
#[test]
fn the_owners_assistant_reads_and_asks_for_the_members_location_on_the_line_that_does_it() {
    let mut w = lines();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let owner = at("phone", "+1 555 0100");
    w.hub(received_as("iMessage", owner.clone(), "Where am I?", "m-1")).unwrap();
    // Before the line reads locations.
    let unsupported = w.refused(World::agent(&assistant), ask_location(None, None));
    assert!(matches!(unsupported, Rejected::Invalid { .. }) && unsupported.to_string().contains("does not request locations"), "{unsupported}");
    assert!(location_of(&w, &World::agent(&assistant), None, None).unwrap_err().to_string().contains("does not read shared locations"));
    w.hub(Command::HubPluginBuiltIn(sendblue_locating())).unwrap();
    let asked = asks(&w);
    for to in [None, Some("member"), Some(" MEMBER ")] {
        let requested = w.ok(World::agent(&assistant), ask_location(None, to));
        match &requested.output {
            Output::ChannelLocationRequested { channel, to, contact } => assert_eq!((channel.as_str(), to, contact), ("iMessage", &owner, &None)),
            other => panic!("not requested: {other:?}"),
        }
        let said = events_of(&requested.events, EventKind::ChannelLocationRequested);
        assert_eq!((said.len(), said[0].row.id.as_str()), (1, assistant.as_str()));
        assert_eq!(location_of(&w, &World::agent(&assistant), None, to).unwrap(), ("iMessage".to_owned(), owner.clone(), None));
    }
    assert_eq!(asks(&w), asked, "the member's own location is never asked of them");
    // The member names no line and has two assistant lines: the one that
    // does locations (the living-room speaker does not).
    assert_eq!(location_of(&w, &w.member(), None, None).unwrap(), ("iMessage".to_owned(), owner.clone(), None));
    assert!(matches!(w.ok(w.member(), ask_location(None, Some("member"))).output, Output::ChannelLocationRequested { .. }));
    // Named on a line that does not do it: refused.
    let speaker = location_of(&w, &w.member(), Some("Living room"), Some("member")).unwrap_err();
    assert!(speaker.to_string().contains("does not read shared locations"), "{speaker}");
    // The line switched off: nothing is read or asked on it.
    w.ok(w.member(), Command::AssistantLineUpdate(LineUpdate { line: "iMessage".into(), debounce: None, unknown: None, paused: Some(true) }));
    assert!(matches!(w.refused(World::agent(&assistant), ask_location(Some("iMessage"), Some("member"))), Rejected::Conflict { .. }));
    assert!(location_of(&w, &World::agent(&assistant), Some("iMessage"), Some("member")).is_err());
}

/// A contact's own conversation reads and asks only that contact's
/// location, on their own 1:1: never the member's, another contact's, or
/// in a group. Blocked, or their rule off, nothing is read or asked.
#[test]
fn a_contacts_conversation_reads_and_asks_only_their_own_location() {
    let mut w = lines();
    w.hub(Command::HubPluginBuiltIn(sendblue_locating())).unwrap();
    let ana = contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    contact(&mut w, "Bo", vec![address("iMessage", Some("phone"), "+1 555 0188")]);
    contact(&mut w, "Climbing", vec![address("iMessage", Some("group_id"), "g-1")]);
    let talk = landed(&w.hub(received_as("iMessage", at("phone", "+1 555 0199"), "Lunch?", "a-1")).unwrap());
    let theirs = at("phone", "+1 555 0199");
    let asked = asks(&w);
    let requested = w.ok(World::agent(&talk), ask_location(None, None));
    assert!(matches!(&requested.output, Output::ChannelLocationRequested { to, contact: Some(who), .. } if *to == theirs && *who == ana), "{:?}", requested.output);
    assert_eq!(asks(&w), asked, "answering them in their own conversation asks no one");
    assert_eq!(location_of(&w, &World::agent(&talk), None, None).unwrap(), ("iMessage".to_owned(), theirs.clone(), Some(ana.clone())));
    // Never the member, nor anyone else.
    for to in ["member", "Bo"] {
        let why = w.refused(World::agent(&talk), ask_location(None, Some(to)));
        assert!(matches!(why, Rejected::NotAllowed { .. }), "{to}: {why:?}");
        assert!(location_of(&w, &World::agent(&talk), None, Some(to)).is_err(), "{to}");
    }
    // A group's conversation: never.
    let mut in_group = ChannelReceived::text("iMessage", at("phone", "+1 555 0188"), "Saturday?", 2);
    in_group.id = Some("g-m1".into());
    in_group.conversation = Conversation::Group { key: "g-1".into(), name: None, participants: Vec::new() };
    let group_talk = landed(&w.hub(Command::HubChannelReceived(in_group)).unwrap());
    let group = w.refused(World::agent(&group_talk), ask_location(None, None));
    assert!(matches!(group, Rejected::Invalid { .. }) && group.to_string().contains("1:1 direct chats"), "{group}");
    let group = location_of(&w, &World::agent(&group_talk), None, None).unwrap_err();
    assert!(group.to_string().contains("1:1 direct chats"), "{group}");
    // Their rule off, then blocked: nothing.
    w.ok(w.member(), Command::ChannelRuleSet(ChannelRuleSet { channel: "iMessage".into(), matches: "Ana".into(), project: None, place: None, on: false, reply: String::new() }));
    assert!(matches!(w.refused(World::agent(&talk), ask_location(None, None)), Rejected::NotAllowed { .. }));
    assert!(location_of(&w, &World::agent(&talk), None, None).is_err());
    w.ok(w.member(), Command::ChannelRuleSet(ChannelRuleSet { channel: "iMessage".into(), matches: "Ana".into(), project: None, place: None, on: true, reply: String::new() }));
    w.ok(w.member(), Command::AssistantContactSetTier(ContactSetTier { contact: ana, access: AccessChoice::preset(Tier::Blocked) }));
    assert!(matches!(w.refused(World::agent(&talk), ask_location(None, None)), Rejected::NotAllowed { .. } | Rejected::RoleMayNot { .. }));
    assert!(location_of(&w, &World::agent(&talk), None, None).is_err());
    assert_eq!(all_events(&w, EventKind::ChannelLocationRequested), 1);
}

/// Asking a contact for their location from another thread goes outside:
/// asked of the member first, as a send to them is; a read asks no one.
#[test]
fn asking_a_contact_for_their_location_by_name_is_asked_of_the_member_first() {
    let mut w = lines();
    w.hub(Command::HubPluginBuiltIn(sendblue_locating())).unwrap();
    let ana = contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    let assistant = workspace(&w).assistant_thread.unwrap();
    w.hub(received_as("iMessage", at("phone", "+1 555 0100"), "Where is Ana?", "m-1")).unwrap();
    assert_eq!(location_of(&w, &World::agent(&assistant), None, Some("Ana")).unwrap(), ("iMessage".to_owned(), at("phone", "+1 555 0199"), Some(ana.clone())));
    let ask = raised_ask(&w.ok(World::agent(&assistant), ask_location(None, Some("Ana"))));
    assert!(ask.title.starts_with("Ask Ana for their location"), "{}", ask.title);
    assert!(matches!(&ask.parts[0].spec, PartSpec::Approve { does, .. } if does.contains("share their location")), "{:?}", ask.parts[0].spec);
    assert_eq!(all_events(&w, EventKind::ChannelLocationRequested), 0, "nothing goes before the member says yes");
    w.ok(w.member(), answer(&ask.id, AnswerValue::Yes));
    let requested = w.ok(World::agent(&assistant), ask_location(None, Some("Ana")));
    assert!(matches!(&requested.output, Output::ChannelLocationRequested { contact: Some(who), .. } if *who == ana), "{:?}", requested.output);
}

/// A thread reads and asks nothing on a line whose reach does not name
/// it.
#[test]
fn a_line_out_of_a_threads_reach_reads_and_asks_nothing() {
    let mut w = lines();
    w.hub(Command::HubPluginBuiltIn(sendblue_locating())).unwrap();
    let project = w.project("Client work");
    let worker = w.thread(Some(&project), "Worker");
    // Within reach first: the member's location, read and asked.
    assert!(location_of(&w, &World::agent(&worker), Some("iMessage"), Some("member")).is_ok());
    let only = Reach { projects: ProjectReach::None, threads: ThreadReach::None, ..Reach::everywhere() };
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Channel { channel: "iMessage".into() }, reach: Some(only), force: true }));
    w.refused(World::agent(&worker), ask_location(Some("iMessage"), Some("member")));
    assert!(location_of(&w, &World::agent(&worker), Some("iMessage"), Some("member")).is_err());
}

/// A sealed compartment's thread reads and asks nothing on a line whose
/// reach does not name its compartment, even a line that reaches every
/// open one; named, it does.
#[test]
fn a_sealed_thread_reads_and_asks_only_on_a_line_that_names_it() {
    let mut w = lines();
    w.hub(Command::HubPluginBuiltIn(sendblue_locating())).unwrap();
    let cbp: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "CBP".into(), sealed: false })));
    let audit = w.project("CBP audit");
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: audit.clone(), compartment: Some(cbp.clone()) }));
    let worker = w.thread(Some(&audit), "Worker");
    assert!(location_of(&w, &World::agent(&worker), Some("iMessage"), Some("member")).is_ok(), "open, the line reaches it");
    w.ok(w.member(), Command::CompartmentUpdate(CompartmentUpdate { compartment: cbp.clone(), name: None, sealed: Some(true) }));
    let read = location_of(&w, &World::agent(&worker), Some("iMessage"), Some("member")).unwrap_err();
    assert!(read.to_string().contains("iMessage does not reach this thread (CBP)"), "{read}");
    let asked = w.refused(World::agent(&worker), ask_location(Some("iMessage"), Some("member")));
    assert!(asked.to_string().contains("iMessage does not reach this thread (CBP)"), "{asked}");
    assert_eq!(all_events(&w, EventKind::ChannelLocationRequested), 0);
    w.ok(
        w.member(),
        Command::ReachSet(ReachSet {
            inherit: false,
            target: ReachTarget::Channel { channel: "iMessage".into() },
            reach: Some(Reach { projects: ProjectReach::Compartments { compartments: vec![cbp] }, ..Reach::everywhere() }),
            force: false,
        }),
    );
    assert!(location_of(&w, &World::agent(&worker), Some("iMessage"), Some("member")).is_ok(), "named, it does");
}

/// The owner's assistant thread whose last message came on a line that
/// does no locations (the living-room speaker) still reads and asks for
/// the member's on the line that does, `to` left out; and the owner's own
/// contact, named, is the member: asked of no one.
#[test]
fn left_out_or_named_as_a_contact_the_members_location_goes_on_the_line_that_does_it() {
    let mut w = lines();
    w.hub(Command::HubPluginBuiltIn(sendblue_locating())).unwrap();
    let assistant = workspace(&w).assistant_thread.unwrap();
    let owner = at("phone", "+1 555 0100");
    w.hub(received_as("iMessage", owner.clone(), "Morning", "m-1")).unwrap();
    w.hub(received("Living room", at("device", "living-room"), "Where am I?")).unwrap();
    assert_eq!(thread(&w, &assistant).reply_on.unwrap().channel, "Living room");
    let asked = asks(&w);
    assert_eq!(location_of(&w, &World::agent(&assistant), None, None).unwrap(), ("iMessage".to_owned(), owner.clone(), None));
    let requested = w.ok(World::agent(&assistant), ask_location(None, None));
    assert!(matches!(&requested.output, Output::ChannelLocationRequested { channel, to, contact: None } if channel == "iMessage" && *to == owner), "{:?}", requested.output);
    let mine = w.store.all::<Contact>().unwrap().into_iter().find(|contact| contact.tier() == Tier::Owner).expect("the owner's contact");
    for who in [mine.name.clone(), mine.id.to_string()] {
        assert_eq!(location_of(&w, &World::agent(&assistant), None, Some(&who)).unwrap(), ("iMessage".to_owned(), owner.clone(), None), "{who}");
        let requested = w.ok(World::agent(&assistant), ask_location(None, Some(&who)));
        assert!(matches!(&requested.output, Output::ChannelLocationRequested { contact: None, .. }), "{who}: {:?}", requested.output);
    }
    assert_eq!(asks(&w), asked, "the member is never asked about their own location");
    assert!(thread(&w, &assistant).wrote_to.is_empty(), "the member is no contact written to");
}

/// A contact's conversation that names anyone else is refused at once,
/// in words that say nothing of them: whether they exist, are blocked or
/// switched off.
#[test]
fn a_contacts_conversation_learns_nothing_of_anyone_else_from_a_refusal() {
    let mut w = lines();
    w.hub(Command::HubPluginBuiltIn(sendblue_locating())).unwrap();
    contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    let bo = contact(&mut w, "Bo", vec![address("iMessage", Some("phone"), "+1 555 0188")]);
    w.ok(w.member(), Command::AssistantContactSetTier(ContactSetTier { contact: bo.clone(), access: AccessChoice::preset(Tier::Blocked) }));
    let talk = landed(&w.hub(received_as("iMessage", at("phone", "+1 555 0199"), "Lunch?", "a-1")).unwrap());
    let mut said = Vec::new();
    for to in ["member", "MEMBER", "Bo", bo.as_str(), "Nobody at all"] {
        let read = location_of(&w, &World::agent(&talk), None, Some(to)).unwrap_err().to_string();
        let asked = w.refused(World::agent(&talk), ask_location(None, Some(to)));
        assert!(matches!(asked, Rejected::NotAllowed { .. }), "{to}: {asked:?}");
        assert!(read.contains("only Ana's own location") && !read.contains("Bo") && !read.contains("blocked"), "{to}: {read}");
        said.push(asked.to_string());
    }
    said.dedup();
    assert_eq!(said.len(), 1, "one refusal for anyone: {said:?}");
    // Ana herself, by name: her own.
    assert!(location_of(&w, &World::agent(&talk), None, Some("Ana")).is_ok());
}

/// A location request to a contact counts toward the limits on writing to
/// them as a send does (a named one toward those before the member writes
/// again, every one toward the hour's), waits for no answer, and is
/// undone when it did not go out.
#[test]
fn a_location_request_counts_toward_the_limits_and_is_undone_when_it_did_not_go() {
    let mut w = lines();
    w.hub(Command::HubPluginBuiltIn(sendblue_locating())).unwrap();
    contact(&mut w, "Ana", vec![address("iMessage", Some("phone"), "+1 555 0199")]);
    let talk = landed(&w.hub(received_as("iMessage", at("phone", "+1 555 0199"), "Lunch?", "a-1")).unwrap());
    // It did not go out: nothing of it is left on the thread.
    let envelope = Envelope::new("loc-1".to_owned(), World::agent(&talk), ask_location(None, None));
    w.store.apply(&envelope, w.now).unwrap();
    let wrote = thread(&w, &talk).wrote_to;
    assert_eq!((wrote.len(), wrote[0].recent.len(), wrote[0].since_member, wrote[0].awaiting), (1, 1, 0, None), "{wrote:?}");
    w.hub(Command::HubChannelSendFailed(ChannelSendFailed {
        channel: "iMessage".into(),
        thread: Some(talk.clone()),
        send: "loc-1".into(),
        sent: 0,
        of: 1,
        unsent: vec!["(location request)".into()],
        reason: "the provider answered 500".into(),
        uncertain: false,
        to: None,
        ids: Vec::new(),
        previews: Vec::new(),
    }))
    .unwrap();
    assert!(thread(&w, &talk).wrote_to.is_empty(), "undone");
    // Named from the assistant thread, which the member allowed: so many,
    // then not until the member writes there; none waits for an answer.
    let assistant = workspace(&w).assistant_thread.unwrap();
    let always = outside_always(&w);
    w.ok(w.member(), always);
    for _ in 0..MOST_SENDS_SINCE_MEMBER {
        w.pass(1);
        w.ok(World::agent(&assistant), ask_location(None, Some("Ana")));
    }
    let ours = thread(&w, &assistant).wrote_to;
    assert_eq!((ours[0].since_member, ours[0].awaiting), (MOST_SENDS_SINCE_MEMBER, None), "{ours:?}");
    let stop = w.refused(World::agent(&assistant), ask_location(None, Some("Ana")));
    assert!(matches!(stop, Rejected::NotAllowed { .. }) && stop.to_string().contains("since the member last wrote"), "{stop}");
    // Every request, from every thread, toward the hour's: the 31st waits.
    let mut lately = MOST_SENDS_SINCE_MEMBER as usize;
    while lately < MOST_SENDS_AN_HOUR {
        w.pass(1);
        w.ok(World::agent(&talk), ask_location(None, None));
        lately += 1;
    }
    let busy = w.refused(World::agent(&talk), ask_location(None, None));
    assert!(busy.to_string().contains("in the last hour"), "{busy}");
    assert_eq!(all_events(&w, EventKind::ChannelLocationRequested), MOST_SENDS_AN_HOUR + 1, "the undone one was recorded too");
    w.pass(60 * 60 * 1000);
    w.ok(World::agent(&talk), ask_location(None, None));
}

/// A message that shared a location keeps it whole in the record, beside
/// the words that say it; one that shared none says nothing of one.
#[test]
fn a_shared_location_is_kept_whole_in_the_record() {
    let mut w = lines();
    let place = pill_proto::assistant::InboundLocation { latitude: 25.2048, longitude: 55.2708, accuracy: Some(12.4), at: Some(1_797_132_600_000) };
    let mut came = ChannelReceived::text("iMessage", at("phone", "+1 555 0100"), "here\n[Shared location] 25.2048,55.2708 (±12 m)", 1);
    came.id = Some("m-loc".into());
    came.locations = vec![place];
    let heard = w.hub(Command::HubChannelReceived(came)).unwrap();
    let said = events_of(&heard.events, EventKind::ChannelReceived);
    assert_eq!(said[0].detail["locations"], serde_json::json!([{ "latitude": 25.2048, "longitude": 55.2708, "accuracy": 12.4, "at": 1_797_132_600_000_i64 }]));
    let plain = w.hub(received_as("iMessage", at("phone", "+1 555 0100"), "hi", "m-2")).unwrap();
    assert!(events_of(&plain.events, EventKind::ChannelReceived)[0].detail.get("locations").is_none());
}

// ------------------------------------------- the member's default line

/// `lines()` with a `Telegram` assistant line added last: first by name in
/// byte order (`T` before `i`), never first by that.
fn lines_and_telegram() -> World {
    let mut w = lines();
    let mut telegram = channel("Telegram", CALLBOX);
    telegram.assistant = true;
    telegram.member_address = Some(at("phone", "+1 555 0177"));
    w.ok(w.member(), Command::ChannelAdd(telegram));
    w
}

fn owner_line_set(w: &mut World, line: Option<&str>) {
    let policy = UnknownPolicy { owner_line: line.map(str::to_owned), ..workspace(w).assistant.unknown };
    w.ok(w.member(), Command::AssistantPolicySetUnknown(PolicySetUnknown { policy }));
}

fn paused(w: &mut World, line: &str, paused: bool) {
    w.ok(w.member(), Command::AssistantLineUpdate(LineUpdate { line: line.into(), debounce: None, unknown: None, paused: Some(paused) }));
}

fn demoted(line: &str, assistant: bool) -> Command {
    Command::ChannelUpdate(ChannelUpdate {
        channel: line.into(),
        settings: None,
        secrets: None,
        place: None,
        clear_place: false,
        assistant: Some(assistant),
        own_address: None,
        member_address: None,
        setting_up: None,
        plugin: None,
    })
}

/// The line `channel.send` to the member, naming none, resolves to.
fn members_line(w: &mut World, actor: Actor) -> String {
    sent(&w.ok(actor, send(None, Some("member"), &["Hi"]))).0
}

/// `#15991`: with two or more assistant lines, `channel_send(to: member)`
/// naming no line resolves by one fixed order and never by the order
/// channels are keyed in (by name): the thread's own unpaused reply line;
/// else his chosen line (`owner_line`) while unpaused; else the unpaused
/// line he last wrote on; else the earliest added. A `Telegram` line added
/// after `iMessage` never takes his messages by its name, and his
/// contact's first line is the line he was first on.
#[test]
fn the_members_default_line_is_by_reply_choice_last_in_then_first_added_never_by_name() {
    let mut w = lines_and_telegram();
    let member = w.member();
    // Nothing written on either yet: the earliest added.
    assert_eq!(members_line(&mut w, member.clone()), "iMessage");

    // He writes on Telegram: it is the line he last wrote on, and the line
    // his assistant thread replies on.
    w.pass(1_000);
    w.hub(received_as("Telegram", at("phone", "+1 555 0177"), "On Telegram now", "tg-1")).unwrap();
    let assistant = workspace(&w).assistant_thread.unwrap();
    assert_eq!(thread(&w, &assistant).reply_on.as_ref().map(|on| on.channel.as_str()), Some("Telegram"));
    assert_eq!(members_line(&mut w, member.clone()), "Telegram", "the line he last wrote on");
    // His contact, made now, is on his lines in the order they were added.
    let you = w.store.all::<Contact>().unwrap().into_iter().find(|c| c.tier() == Tier::Owner).expect("his contact");
    assert_eq!(you.addresses.iter().map(|at| at.channel.as_str()).collect::<Vec<_>>(), ["iMessage", "Telegram"]);

    // Then on iMessage: that one.
    w.pass(1_000);
    w.hub(received_as("iMessage", at("phone", "+1 555 0100"), "Back on iMessage", "im-1")).unwrap();
    assert_eq!(members_line(&mut w, member.clone()), "iMessage", "the line he last wrote on");

    // His chosen line wins over the one he last wrote on and the earliest.
    owner_line_set(&mut w, Some("Telegram"));
    assert_eq!(members_line(&mut w, member.clone()), "Telegram", "his chosen line");
    // But a thread replying on a line stays on it: his assistant thread
    // answers on iMessage, where he just wrote.
    assert_eq!(members_line(&mut w, World::agent(&assistant)), "iMessage", "the thread's reply line");

    // And the other way round: replying on Telegram stays on Telegram,
    // though iMessage is his chosen line and the earliest.
    owner_line_set(&mut w, Some("iMessage"));
    w.pass(1_000);
    w.hub(received_as("Telegram", at("phone", "+1 555 0177"), "Telegram again", "tg-2")).unwrap();
    assert_eq!(members_line(&mut w, World::agent(&assistant)), "Telegram", "the thread's reply line");
    assert_eq!(members_line(&mut w, member.clone()), "iMessage", "his chosen line over the one he last wrote on");

    // His chosen line paused: the next unpaused line (Telegram, last written on).
    paused(&mut w, "iMessage", true);
    assert_eq!(members_line(&mut w, member.clone()), "Telegram", "his chosen line is paused");
    paused(&mut w, "iMessage", false);
    // The thread's reply line paused: his chosen line.
    paused(&mut w, "Telegram", true);
    assert_eq!(members_line(&mut w, World::agent(&assistant)), "iMessage", "the reply line is paused");
    paused(&mut w, "Telegram", false);
}

/// `#15991`: his chosen line is never left naming a line that is gone or
/// is no assistant line: removing it, or turning its assistant off, lets
/// it go (his default is then found again); and a line that is no
/// assistant line is never chosen.
#[test]
fn the_members_chosen_line_goes_with_its_line_and_is_only_an_assistant_line() {
    let mut w = lines_and_telegram();
    let member = w.member();
    // A line that is no assistant line is never his chosen line.
    let calls = w.refused(member.clone(), Command::AssistantPolicySetUnknown(PolicySetUnknown { policy: UnknownPolicy { owner_line: Some("Calls".into()), ..UnknownPolicy::default() } }));
    assert!(matches!(calls, Rejected::Invalid { .. }) && calls.to_string().contains("is not one of your assistant's lines"), "{calls}");
    // A self-only assistant line (his speaker: no handle of his, the line's
    // own) is one he is reached on, so it may be his chosen line
    // (Review 1 P2-2).
    owner_line_set(&mut w, Some("Living room"));
    assert_eq!(workspace(&w).assistant.unknown.owner_line.as_deref(), Some("Living room"));
    assert_eq!(members_line(&mut w, member.clone()), "Living room");
    // Kept by the line's own name, however it was given (Review 1 M1).
    owner_line_set(&mut w, Some("  Telegram "));
    assert_eq!(workspace(&w).assistant.unknown.owner_line.as_deref(), Some("Telegram"));
    owner_line_set(&mut w, None);

    // Its assistant turned off: let go.
    owner_line_set(&mut w, Some("Telegram"));
    assert_eq!(members_line(&mut w, member.clone()), "Telegram");
    w.ok(member.clone(), demoted("Telegram", false));
    assert_eq!(workspace(&w).assistant.unknown.owner_line, None, "no dangling chosen line");
    assert_eq!(members_line(&mut w, member.clone()), "iMessage");
    // Another line's assistant turned off leaves his chosen line be.
    w.ok(member.clone(), demoted("Telegram", true));
    owner_line_set(&mut w, Some("Telegram"));
    w.ok(member.clone(), demoted("Living room", false));
    assert_eq!(workspace(&w).assistant.unknown.owner_line.as_deref(), Some("Telegram"));

    // Removed: let go too.
    w.ok(member.clone(), Command::ChannelRemove(OnChannel { channel: "Telegram".into() }));
    assert_eq!(workspace(&w).assistant.unknown.owner_line, None, "no dangling chosen line");
    assert_eq!(members_line(&mut w, member.clone()), "iMessage");
}

/// `#15991` Review 1 P1-1: the line he last wrote on is the line the owner
/// himself last wrote on (`traffic.last_owner_in`). A contact, a stranger,
/// a contact's reaction and a blocked sender writing later on Telegram
/// never move his default line off iMessage; his own message there does.
#[test]
fn only_the_owners_own_messages_move_the_members_default_line() {
    let mut w = lines_and_telegram();
    let member = w.member();
    w.pass(1_000);
    w.hub(received_as("iMessage", at("phone", "+1 555 0100"), "Morning", "im-1")).unwrap();
    assert_eq!(members_line(&mut w, member.clone()), "iMessage");
    contact(&mut w, "Ana", vec![address("Telegram", Some("phone"), "+1 555 0199")]);
    let bo = contact(&mut w, "Bo", vec![address("Telegram", Some("phone"), "+1 555 0188")]);
    w.ok(w.member(), Command::AssistantContactSetTier(ContactSetTier { contact: bo, access: AccessChoice::preset(Tier::Blocked) }));
    let mut liked = ChannelReceived::text("Telegram", at("phone", "+1 555 0199"), "👍", 1);
    liked.id = Some("tg-like".into());
    liked.event = InboundEvent::Reaction;
    let others = [
        received_as("Telegram", at("phone", "+1 555 0199"), "Lunch?", "tg-ana"),
        received_as("Telegram", at("phone", "+1 555 0123"), "Who is this?", "tg-stranger"),
        Command::HubChannelReceived(liked),
        received_as("Telegram", at("phone", "+1 555 0188"), "Hello?", "tg-bo"),
    ];
    for (n, other) in others.into_iter().enumerate() {
        w.pass(1_000);
        w.hub(other).unwrap();
        assert_eq!(members_line(&mut w, member.clone()), "iMessage", "after the {n}th message of someone else's on Telegram");
    }
    let (telegram, imessage) = (row(&w, "Telegram").traffic, row(&w, "iMessage").traffic);
    assert!(telegram.last_in > imessage.last_in, "the premise: someone wrote on Telegram later: {telegram:?} {imessage:?}");
    assert_eq!((telegram.last_owner_in, imessage.last_owner_in.is_some()), (None, true), "only his own message counts as his");
    // He writes on Telegram: that one now.
    w.pass(1_000);
    w.hub(received_as("Telegram", at("phone", "+1 555 0177"), "Over here now", "tg-me")).unwrap();
    assert_eq!(members_line(&mut w, member.clone()), "Telegram");
    assert!(row(&w, "Telegram").traffic.last_owner_in > row(&w, "iMessage").traffic.last_owner_in);
}

/// `#15991` Review 1 P1-1: a helper replies on no line of its own; it
/// answers the member where its parent's turn answers (`turn_reply_on`),
/// not on his default line.
#[test]
fn a_helper_writes_the_member_where_its_parents_turn_answers() {
    let mut w = lines_and_telegram();
    owner_line_set(&mut w, Some("iMessage"));
    let assistant = workspace(&w).assistant_thread.unwrap();
    w.hub(received_as("Telegram", at("phone", "+1 555 0177"), "Look up the flight", "tg-1")).unwrap();
    turn_running(&mut w, &assistant);
    assert_eq!(thread(&w, &assistant).turn_reply_on.map(|on| on.channel).as_deref(), Some("Telegram"), "the premise: his turn answers on Telegram");
    let helper: ThreadId = made(&w.hub(Command::HubHelperWanted(HelperWanted { id: None, parent: assistant.clone(), title: "Flight".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None })).unwrap());
    let row = thread(&w, &helper);
    assert_eq!((row.reply_on.is_none(), row.turn_reply_on.map(|on| on.channel).as_deref()), (true, Some("Telegram")), "the premise: it answers where its parent's turn does");
    assert_eq!(members_line(&mut w, World::agent(&helper)), "Telegram", "where its parent's turn answers, over his chosen line");
    // That line paused: his default line.
    paused(&mut w, "Telegram", true);
    assert_eq!(members_line(&mut w, World::agent(&helper)), "iMessage");
}
