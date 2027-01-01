//! A vault policy that grants nothing (VS-1R2): let go for the owner's own
//! secret (the default needs no row), kept for a synced login (where it
//! narrows its source's default), and let go of either when cleared.

use crate::common;

use common::*;
use pill_proto::vault::{GrantMode, GrantRule, VaultPolicy};
use pill_proto::*;

fn ask_each_time(secret: &str) -> Command {
    Command::SecretSetPolicy(VaultPolicy { secret: secret.into(), assistant: GrantRule { mode: GrantMode::AskEachTime, ..Default::default() }, ..Default::default() })
}

fn clear(secret: &str) -> Command {
    Command::SecretSetPolicy(VaultPolicy { secret: secret.into(), clear: true, ..Default::default() })
}

fn kept(w: &World) -> Vec<String> {
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().vault_policies.into_iter().map(|policy| policy.secret).collect()
}

#[test]
fn vault_ask_each_time_is_kept_on_a_synced_login_alone_until_cleared() {
    let mut w = World::new();
    let owner = w.member();
    // The owner's own card: nothing granted is no row.
    let said = w.ok(owner.clone(), ask_each_time("visa"));
    assert!(matches!(said.output, Output::Skipped { .. }), "{:?}", said.output);
    // A synced login: its `ask_each_time` narrows its source's default.
    let said = w.ok(owner.clone(), ask_each_time("kp/github"));
    assert_eq!(said.output, Output::Done);
    assert_eq!(kept(&w), ["kp/github"]);
    let said = w.ok(owner.clone(), ask_each_time("kp/github"));
    assert!(matches!(said.output, Output::Skipped { .. }), "the same again: {:?}", said.output);
    // Cleared: back to its source's default; clearing none is nothing.
    assert_eq!(w.ok(owner.clone(), clear("kp/github")).output, Output::Done);
    assert!(kept(&w).is_empty());
    assert!(matches!(w.ok(owner.clone(), clear("kp/github")).output, Output::Skipped { .. }));
    // A grant cleared goes whatever the rest of it says.
    let blanket = Command::SecretSetPolicy(VaultPolicy { secret: "visa".into(), assistant: GrantRule { mode: GrantMode::Blanket, ..Default::default() }, ..Default::default() });
    assert_eq!(w.ok(owner.clone(), blanket).output, Output::Done);
    let cleared = Command::SecretSetPolicy(VaultPolicy { secret: "visa".into(), assistant: GrantRule { mode: GrantMode::Blanket, ..Default::default() }, clear: true, ..Default::default() });
    assert_eq!(w.ok(owner, cleared).output, Output::Done);
    assert!(kept(&w).is_empty());
}

/// AVW-1: the hub alone gives an agent-made secret the policy it starts
/// with: it takes the place of one left behind by a secret gone, grants
/// something, never a channel's approval, and names projects there are.
#[test]
fn vault_an_agent_made_secrets_first_policy_is_the_hubs_to_give() {
    let mut w = World::new();
    let owner = w.member();
    let blanket = || GrantRule { mode: GrantMode::Blanket, ..Default::default() };
    let first = |secret: &str| VaultPolicy { secret: secret.into(), assistant: blanket(), home: blanket(), ..Default::default() };
    // Never a member's, nor a thread's, to send.
    assert!(matches!(w.send(owner.clone(), Command::HubVaultPolicyFirst(first("acme"))), Err(Rejected::HubOnly { .. })));
    // One left behind goes with it.
    let stale = VaultPolicy { secret: "acme".into(), channels_may_approve: true, ..Default::default() };
    w.ok(owner.clone(), Command::SecretSetPolicy(stale));
    w.hub(Command::HubVaultPolicyFirst(first("acme"))).unwrap();
    let kept_now = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().vault_policies;
    assert_eq!(kept_now, [first("acme")]);
    for bad in [
        VaultPolicy { secret: "acme".into(), ..Default::default() },
        VaultPolicy { channels_may_approve: true, ..first("acme") },
        VaultPolicy { anywhere: true, ..first("acme") },
        VaultPolicy { clear: true, ..first("acme") },
        first("1p/acme"),
        VaultPolicy { projects: [(ProjectId::parse("prj_01JD0000000000000000000009").unwrap(), blanket())].into(), ..first("acme") },
    ] {
        assert!(w.hub(Command::HubVaultPolicyFirst(bad.clone())).is_err(), "{bad:?}");
    }
    assert_eq!(kept(&w), ["acme"]);
    // One left with no secret under its name is let go of whole, and
    // nothing else is.
    let gone = |secret: &str| Command::HubVaultPolicyFirst(VaultPolicy { secret: secret.into(), clear: true, ..Default::default() });
    w.hub(Command::HubVaultPolicyFirst(first("other"))).unwrap();
    assert_eq!(w.hub(gone("acme")).unwrap().output, Output::Done);
    assert_eq!(kept(&w), ["other"]);
    assert!(matches!(w.hub(gone("acme")).unwrap().output, Output::Skipped { .. }));
    assert!(w.hub(gone("1p/acme")).is_err() && matches!(w.send(owner, gone("other")), Err(Rejected::HubOnly { .. })));
}
