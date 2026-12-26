//! Who may use a skill or an MCP server the hub keeps, and where
//! (`pill_proto::AccessPolicy`; `architecture/centralized-skills-and-mcp`).
//!
//! One evaluator, pure, failing closed ([`AccessPolicy::allows`], in
//! `pill-proto` so the record and the nodes' slices share it), for every
//! caller, fed here what the record knows: what a turn is
//! given, what a proxied call may reach, what a thread may read. A use is
//! allowed only when every one of these holds:
//!
//! - the skill or server is on;
//! - the caller is a thread of work the record knows, never a contact's
//!   conversation (an external person's thread gets none, whatever the
//!   policy says), and every side of its work ([`Reaching::sides`]: itself,
//!   the parents between, its root) passes the audience:
//!   - `All`: a side in a project outside any sealed compartment, or a side
//!     outside projects (the owner's assistant and Home threads);
//!   - `Scoped { projects, assistant }`: a side in a project named (a sealed
//!     one too: naming it is the member's say), or a side outside projects
//!     when `assistant`;
//! - the runtime is one the record knows ([`known_runtime`]: a node in a
//!   provider's sandbox is that sandbox), and passes the runtime scope:
//!   `All`; or `Scoped` with a node named (`All` or `Specific`), a sandbox
//!   only with `sandboxes`, a VM only with `vms` (never by its host node).
//!
//! Anything missing or unknown (no thread, no project, no node, a revoked
//! node, a sandbox provider the workspace has not, no runtime) is a no.

use pill_proto::{AccessPolicy, EffectiveRuntime, Reaching, Thread, ThreadId};
use pill_record::{SqliteStore, StoreError};

/// Whose use it is.
#[derive(Clone, Debug, PartialEq)]
pub enum Audience {
    /// A thread of work, by every side of its work.
    Work(Box<Reaching>),
    /// A contact's conversation: never given any.
    Contact,
    /// A thread, or a project of its work, the record does not know.
    Unknown,
}

/// Whether the audience lets this caller use it
/// ([`AccessPolicy::audience_allows`]).
pub fn audience_allows(policy: &AccessPolicy, audience: &Audience) -> bool {
    match audience {
        Audience::Work(reaching) => policy.audience_allows(reaching),
        Audience::Contact | Audience::Unknown => false,
    }
}

/// Whether the runtime scope lets it be used there
/// ([`AccessPolicy::runtime_allows`]). None (no runtime known) is a no.
pub fn runtime_allows(policy: &AccessPolicy, runtime: Option<&EffectiveRuntime>) -> bool {
    policy.runtime_allows(runtime)
}

/// Whether a skill or MCP server that is `on` with `policy` may be used by
/// this caller, on this runtime ([`AccessPolicy::allows`]).
pub fn allows(on: bool, policy: &AccessPolicy, audience: &Audience, runtime: Option<&EffectiveRuntime>) -> bool {
    let work = match audience {
        Audience::Work(reaching) => Some(reaching.as_ref()),
        Audience::Contact | Audience::Unknown => None,
    };
    policy.allows(on, work, runtime)
}

/// Whose use a thread's is, from the record: [`Audience::Unknown`] for a
/// thread, or a project of its work, the record does not have;
/// [`Audience::Contact`] for a contact's conversation.
pub fn audience_of(store: &SqliteStore, thread: &ThreadId) -> Result<Audience, StoreError> {
    let Some(row) = store.find::<Thread>(thread.as_str())? else { return Ok(Audience::Unknown) };
    audience_of_row(store, &row)
}

/// [`audience_of`], for a thread row in hand.
pub fn audience_of_row(store: &SqliteStore, row: &Thread) -> Result<Audience, StoreError> {
    if row.contact_conversation() {
        return Ok(Audience::Contact);
    }
    let reaching = crate::reach::reaching(store, row)?;
    for side in reaching.sides() {
        if let Some(project) = &side.project {
            if store.find::<pill_proto::Project>(project.as_str())?.is_none() {
                return Ok(Audience::Unknown);
            }
        }
    }
    Ok(Audience::Work(Box::new(reaching)))
}

/// The runtime as the record knows it, or none: a node paired and not
/// revoked, a sandbox provider the workspace has. A node that runs in a
/// provider's sandbox (`Node::sandbox`) is no machine of its own: it is
/// that provider's sandbox, held to `sandboxes`, never to `nodes`; and no
/// VM runs on one. A VM's host is a machine paired and not revoked.
/// The record's one copy ([`pill_record::known_runtime`]), which its own
/// commands read too.
pub fn known_runtime(store: &SqliteStore, runtime: &EffectiveRuntime) -> Result<Option<EffectiveRuntime>, StoreError> {
    pill_record::known_runtime(store, runtime)
}

/// Where a thread runs, as far as the record says: the provider whose
/// cloud sandbox its running turn was placed in
/// (`Thread::turn_sandbox_provider`, fixed for that turn, whatever its
/// target becomes meanwhile); else an Isolated VM on the node its target
/// names, its own or one it inherits; else the node it is on (a sandbox's node is that sandbox,
/// [`known_runtime`]); else the sandbox provider its target names, or the
/// node. A thread on none of these (a sandbox not chosen yet among several,
/// or no turn running in one) has no runtime: a no. The record's one copy
/// ([`pill_record::runtime_of`]), which its access requests read too.
pub fn runtime_of(store: &SqliteStore, thread: &Thread) -> Result<Option<EffectiveRuntime>, StoreError> {
    pill_record::runtime_of(store, thread)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::{AudienceScope, CompartmentId, NodeId, NodeScope, ProjectId, ReachCtx, RuntimeScope, SandboxProviderId};

    fn id<T: std::str::FromStr>(prefix: &str, n: u8) -> T
    where
        T::Err: std::fmt::Debug,
    {
        format!("{prefix}01ARZ3NDEKTSV4RRFFQ69G5F{n:02}").parse().unwrap()
    }

    fn side(project: Option<&ProjectId>, sealed: bool) -> ReachCtx {
        ReachCtx { project: project.cloned(), compartment: sealed.then(|| id::<CompartmentId>("cmp_", 1)), sealed, root: None, line: None }
    }

    /// A side sealed in no project and no compartment: a parent missing or
    /// past `ROOT_DEPTH`, which `reaching_of` reads as a wall no one can see.
    fn unknown_wall() -> ReachCtx {
        ReachCtx { project: None, compartment: None, sealed: true, root: Some(id::<ThreadId>("thr_", 9)), line: None }
    }

    fn work(project: Option<&ProjectId>, sealed: bool) -> Audience {
        Audience::Work(Box::new(Reaching::work(side(project, sealed))))
    }

    fn policy(audience: AudienceScope, runtime: RuntimeScope) -> AccessPolicy {
        AccessPolicy { audience, runtime }
    }

    fn scoped(projects: &[&ProjectId], assistant: bool) -> AudienceScope {
        AudienceScope::Scoped { projects: projects.iter().map(|p| (*p).clone()).collect(), assistant }
    }

    #[test]
    fn the_audience_axis_holds_every_cell() {
        let (open, sealed, other) = (id::<ProjectId>("prj_", 1), id::<ProjectId>("prj_", 2), id::<ProjectId>("prj_", 3));
        let callers = [
            ("open project", work(Some(&open), false)),
            ("sealed project", work(Some(&sealed), true)),
            ("other project", work(Some(&other), false)),
            ("assistant / home", work(None, false)),
            ("contact", Audience::Contact),
            ("unknown", Audience::Unknown),
            // Sealed in no project and no compartment: a parent missing or
            // past `ROOT_DEPTH`, a wall no one can see (`#14206 R1`).
            ("unknown wall", Audience::Work(Box::new(Reaching::work(unknown_wall())))),
        ];
        // (audience, [open, sealed, other, assistant, contact, unknown, unknown wall])
        let cells: Vec<(AudienceScope, [bool; 7])> = vec![
            (AudienceScope::All, [true, false, true, true, false, false, false]),
            (scoped(&[], false), [false, false, false, false, false, false, false]),
            (scoped(&[], true), [false, false, false, true, false, false, false]),
            (scoped(&[&open], false), [true, false, false, false, false, false, false]),
            (scoped(&[&sealed], false), [false, true, false, false, false, false, false]),
            (scoped(&[&open, &sealed], true), [true, true, false, true, false, false, false]),
        ];
        for (audience, wanted) in cells {
            let policy = policy(audience.clone(), RuntimeScope::All);
            for ((name, caller), want) in callers.iter().zip(wanted) {
                assert_eq!(audience_allows(&policy, caller), want, "{audience:?} for {name}");
            }
        }
    }

    #[test]
    fn every_side_of_a_threads_work_must_pass() {
        let (open, sealed) = (id::<ProjectId>("prj_", 1), id::<ProjectId>("prj_", 2));
        // An open project's thread under a sealed root: `All` reaches the
        // open side but never the sealed one.
        let straddling = Audience::Work(Box::new(Reaching { own: side(Some(&open), false), root: side(Some(&sealed), true), between: Vec::new() }));
        assert!(!audience_allows(&policy(AudienceScope::All, RuntimeScope::All), &straddling));
        assert!(!audience_allows(&policy(scoped(&[&open], false), RuntimeScope::All), &straddling));
        assert!(audience_allows(&policy(scoped(&[&open, &sealed], false), RuntimeScope::All), &straddling));
        // A helper outside projects under a project's thread is that
        // project's work too: `assistant` alone does not reach it.
        let helper = Audience::Work(Box::new(Reaching { own: side(None, false), root: side(Some(&open), false), between: Vec::new() }));
        assert!(!audience_allows(&policy(scoped(&[], true), RuntimeScope::All), &helper));
        assert!(audience_allows(&policy(scoped(&[&open], true), RuntimeScope::All), &helper));
        // An open project's thread whose root is a wall no one can see (a
        // parent missing or past `ROOT_DEPTH`): no audience reaches it, not
        // even one naming its own project with `assistant`.
        let lost = Audience::Work(Box::new(Reaching { own: side(Some(&open), false), root: unknown_wall(), between: Vec::new() }));
        for audience in [AudienceScope::All, scoped(&[&open], true), scoped(&[&open, &sealed], true)] {
            assert!(!audience_allows(&policy(audience.clone(), RuntimeScope::All), &lost), "{audience:?}");
        }
    }

    #[test]
    fn the_runtime_axis_holds_every_cell() {
        let (a, b) = (id::<NodeId>("nod_", 1), id::<NodeId>("nod_", 2));
        let provider = id::<SandboxProviderId>("sbx_", 1);
        let runtimes = [
            ("node a", Some(EffectiveRuntime::Node { node: a.clone() })),
            ("node b", Some(EffectiveRuntime::Node { node: b.clone() })),
            ("sandbox", Some(EffectiveRuntime::Sandbox { provider })),
            ("vm on a", Some(EffectiveRuntime::Vm { host_node: a.clone() })),
            ("none", None),
        ];
        let scope = |nodes: NodeScope, sandboxes: bool, vms: bool| RuntimeScope::Scoped { nodes, sandboxes, vms };
        // (runtime, [node a, node b, sandbox, vm on a, none])
        let cells: Vec<(RuntimeScope, [bool; 5])> = vec![
            (RuntimeScope::All, [true, true, true, true, false]),
            (scope(NodeScope::None, false, false), [false, false, false, false, false]),
            (scope(NodeScope::All, false, false), [true, true, false, false, false]),
            (scope(NodeScope::Specific { nodes: vec![a.clone()] }, false, false), [true, false, false, false, false]),
            (scope(NodeScope::Specific { nodes: vec![] }, false, false), [false, false, false, false, false]),
            (scope(NodeScope::None, true, false), [false, false, true, false, false]),
            (scope(NodeScope::None, false, true), [false, false, false, true, false]),
            // A VM never inherits its host node's say, nor a sandbox a node's.
            (scope(NodeScope::All, false, false), [true, true, false, false, false]),
            (scope(NodeScope::Specific { nodes: vec![a.clone()] }, true, true), [true, false, true, true, false]),
        ];
        for (runtime, wanted) in cells {
            let policy = policy(AudienceScope::All, runtime.clone());
            for ((name, at), want) in runtimes.iter().zip(wanted) {
                assert_eq!(runtime_allows(&policy, at.as_ref()), want, "{runtime:?} on {name}");
            }
        }
    }

    #[test]
    fn a_sandboxs_node_is_that_sandbox_and_hosts_no_vm() {
        use pill_proto::command::*;
        use pill_proto::{Actor, Command, Envelope, Output};
        use pill_record::RecordStore;
        let mut store = SqliteStore::in_memory().unwrap();
        let now = 1_800_000_000_000;
        let me = Actor::Member { member: store.init("A workspace", "The owner", now).unwrap() };
        let mut n = 0;
        let mut send = |store: &mut SqliteStore, actor: Actor, command: Command| {
            n += 1;
            store.apply(&Envelope::new(format!("c{n}"), actor, command), now).unwrap()
        };
        let made = |output: &Output| match output {
            Output::Created { row } => row.id.parse::<NodeId>().unwrap(),
            other => panic!("{other:?}"),
        };
        let pair = |store: &mut SqliteStore, send: &mut dyn FnMut(&mut SqliteStore, Actor, Command) -> pill_proto::Applied, name: &str, key: &str| {
            made(&send(store, me.clone(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", key.repeat(32)) })).output)
        };
        send(&mut store, me.clone(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: pill_proto::SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }));
        let provider = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
        let machine = pair(&mut store, &mut send, "Studio", "1a");
        let boxed = pair(&mut store, &mut send, "bt-1f2e", "2b");
        let gone = pair(&mut store, &mut send, "Old laptop", "3c");
        send(&mut store, Actor::Hub, Command::HubNodeReported(NodeReported { node: boxed.clone(), os: "Ubuntu 24.04".into(), sandbox: Some(provider.clone()), capacity: None, threads_dir: None }));
        send(&mut store, me.clone(), Command::NodeRevoke(OnNode { node: gone.clone() }));

        let known = |runtime: EffectiveRuntime| known_runtime(&store, &runtime).unwrap();
        assert_eq!(known(EffectiveRuntime::Node { node: machine.clone() }), Some(EffectiveRuntime::Node { node: machine.clone() }));
        assert_eq!(known(EffectiveRuntime::Node { node: boxed.clone() }), Some(EffectiveRuntime::Sandbox { provider: provider.clone() }), "a sandbox's node is that sandbox");
        assert_eq!(known(EffectiveRuntime::Vm { host_node: boxed.clone() }), None, "no VM runs on a sandbox's node");
        assert_eq!(known(EffectiveRuntime::Vm { host_node: machine.clone() }), Some(EffectiveRuntime::Vm { host_node: machine.clone() }));
        assert_eq!(known(EffectiveRuntime::Node { node: gone.clone() }), None, "revoked");
        assert_eq!(known(EffectiveRuntime::Sandbox { provider: id("sbx_", 9) }), None, "a provider the workspace has not");

        // So `NodeScope::All` without `sandboxes` never reaches the sandbox.
        let nodes_only = policy(AudienceScope::All, RuntimeScope::Scoped { nodes: NodeScope::All, sandboxes: false, vms: false });
        assert!(runtime_allows(&nodes_only, known(EffectiveRuntime::Node { node: machine }).as_ref()));
        assert!(!runtime_allows(&nodes_only, known(EffectiveRuntime::Node { node: boxed }).as_ref()));
    }

    #[test]
    fn off_contact_unknown_or_nowhere_is_always_no() {
        let open = id::<ProjectId>("prj_", 1);
        let node = EffectiveRuntime::Node { node: id("nod_", 1) };
        let everything = AccessPolicy::open();
        assert!(allows(true, &everything, &work(Some(&open), false), Some(&node)));
        assert!(!allows(false, &everything, &work(Some(&open), false), Some(&node)), "off");
        assert!(!allows(true, &everything, &Audience::Contact, Some(&node)), "a contact's conversation");
        assert!(!allows(true, &policy(scoped(&[&open], true), RuntimeScope::All), &Audience::Contact, Some(&node)), "even named for the assistant");
        assert!(!allows(true, &everything, &Audience::Unknown, Some(&node)), "unknown");
        assert!(!allows(true, &everything, &work(Some(&open), false), None), "no runtime");
        assert!(!allows(true, &everything, &work(Some(&open), true), Some(&node)), "`All` never reaches a sealed compartment");
    }
}
