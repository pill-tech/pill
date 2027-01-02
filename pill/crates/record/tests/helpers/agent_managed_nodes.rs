//! Agent-Managed nodes (`architecture/agent-managed-cloud-nodes`, Wave
//! AMN-2): a server an agent made through a Cloud/VPS integration, attached
//! with `agent_node.attach`, asked of the member first unless its profile
//! allows it; the node that joins with its token is stamped Agent-Managed,
//! given no place, offered in no target picker and named only by its own
//! project's threads; its trust tier is its own; and it is detached by its
//! project's threads or the member, with a reminder of the server left.
//!
//! Run with `cargo test -p pill-record --test helpers agent_managed_nodes::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

const CLOUD: &str = "hetzner-cloud";

fn digest(n: u8) -> String {
    format!("sha256:{}", format!("{n:02x}").repeat(32))
}

fn node(w: &World, id: &NodeId) -> Node {
    w.store.find::<Node>(id.as_str()).unwrap().unwrap()
}

fn workspace(w: &World) -> Workspace {
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap()
}

/// The cloud integration connected, with one profile (`work`).
fn connected(w: &mut World) -> IntegrationProfileId {
    w.ok(
        w.member(),
        Command::IntegrationConnect(IntegrationConnect { integration_id: CLOUD.into(), tier: IntegrationTier::OpenSourceCli, default_node: None, way: None, vault: None, enabled: None, capability_tiers: Vec::new() }),
    );
    made(&w.ok(
        w.member(),
        Command::IntegrationProfileAdd(IntegrationProfileAdd {
            start_unchecked: false,
            integration_id: CLOUD.into(),
            name: "Work".into(),
            slug: None,
            account_label: "ops".into(),
            host: None,
            node: None,
            capability_tier: CapabilityTier::Admin,
            git: None,
            provider: None,
            fields: Default::default(),
        }),
    ))
}

fn allow(w: &mut World, profile: &IntegrationProfileId, on: bool) {
    w.ok(
        w.member(),
        Command::IntegrationProfileUpdate(IntegrationProfileUpdate {
            profile: profile.clone(),
            name: None,
            slug: None,
            account_label: None,
            host: None,
            node: None,
            capability_tier: None,
            git: None,
            provider: None,
            fields: None,
            clear: Vec::new(),
            allow_agent_managed_nodes: Some(on),
            reset_unchecked: false,
        }),
    );
}

/// The integration given to a project's work, every profile.
fn give(w: &mut World, project: &ProjectId) {
    w.ok(
        w.member(),
        Command::IntegrationSetAccess(IntegrationSetAccess {
            place: IntegrationPlace::Project { project: project.clone() },
            integration_id: CLOUD.into(),
            all_profiles: true,
            max_capability_tier: CapabilityTier::Admin,
            profiles: Vec::new(),
            runtime: None,
        }),
    );
}

/// The text of an ask's one part as the member reads it: what it would be.
fn would(ask: &Ask) -> String {
    match &ask.parts[0].spec {
        PartSpec::Change { after, .. } => after.clone(),
        other => panic!("not a change: {other:?}"),
    }
}

/// An attach as the hub sends it: its digest and the integration's name
/// filled.
fn attach(n: u8, thread: Option<&ThreadId>, transport: AgentManagedTransport) -> Command {
    Command::AgentNodeAttach(AgentNodeAttach {
        integration_id: CLOUD.into(),
        profile: "work".into(),
        label: "Staging web".into(),
        purpose: "Serve the staging site and keep it patched".into(),
        external_id: Some("4711".into()),
        transport,
        persistent: false,
        ssh: (transport == AgentManagedTransport::SshTunnel).then(|| AgentNodeSsh { host: "203.0.113.7".into(), port: None, user: None, host_key: None }),
        host_display: None,
        thread: thread.cloned(),
        integration_name: "Hetzner Cloud".into(),
        digest: digest(n),
    })
}

fn enrollment(output: &Output) -> EnrollmentId {
    match output {
        Output::Enrollment { enrollment, what, .. } => {
            assert_eq!(*what, EnrollKind::Node);
            enrollment.clone()
        }
        other => panic!("not a token: {other:?}"),
    }
}

/// The node that joins with the token whose digest is `n`'s.
fn joins(w: &mut World, n: u8, key: u8) -> NodeId {
    made(&w.hub(Command::HubNodeJoined(NodeJoined { digest: digest(n), id: None, name: "ubuntu-4gb-fsn1-1".into(), os: "Ubuntu 24.04".into(), public_key: digest(key) })).unwrap())
}

fn target(node: &NodeId) -> ExecTarget {
    format!("node:{node}").parse().unwrap()
}

/// A thread's attach is asked of the member (in words, never an id) unless
/// its profile lets its servers attach unasked; the member's yes, or the
/// thread's own call once allowed, makes a one-use token for its project,
/// for the caller alone whatever it names.
#[test]
fn an_attach_is_asked_first_unless_its_profile_allows_it() {
    let mut w = World::new();
    let project = w.project("Shop");
    let ops = w.thread(Some(&project), "Ops");
    let other = w.thread(Some(&project), "Other");
    let profile = connected(&mut w);

    let asked = w.ok(World::agent(&ops), attach(1, None, AgentManagedTransport::SshTunnel));
    let Output::Raised { ask } = &asked.output else { panic!("asked first: {:?}", asked.output) };
    let words = serde_json::to_string(&ask.parts).unwrap();
    assert!(ask.title.contains("Staging web"), "{}", ask.title);
    for said in ["Hetzner Cloud", "Work profile", "root@203.0.113.7, port 22", "key it keeps for the Shop project alone", "first one seen", "model accounts", "Shop project", "SSH tunnel", "staging site"] {
        assert!(words.contains(said), "{said} in {words}");
    }
    assert!(!ask.title.contains("_01") && !ask.title.contains("agent_node"), "{}", ask.title);
    assert!(workspace(&w).enrollments.is_empty(), "nothing made before a yes");

    // The member's yes, as the hub sends it again: for the thread that asked.
    let made_for = w.ok(w.member(), attach(2, Some(&ops), AgentManagedTransport::SshTunnel));
    let e = enrollment(&made_for.output);
    let row = workspace(&w).enrollments.into_iter().find(|x| x.id == e).unwrap();
    let managed = row.agent_managed.expect("an Agent-Managed token");
    assert_eq!((managed.owner_project.as_ref(), managed.owner_thread.as_ref()), (Some(&project), Some(&ops)));
    assert_eq!((managed.integration_name.as_str(), managed.label.as_str(), managed.external_id.as_deref(), managed.host_display.as_deref()), ("Hetzner Cloud", "Staging web", Some("4711"), Some("203.0.113.7")));
    assert!(!row.multi, "one machine, once");
    // The member names the thread it is for.
    let unnamed = w.refused(w.member(), attach(3, None, AgentManagedTransport::SshTunnel));
    assert!(unnamed.to_string().contains("name the thread"), "{unnamed}");

    // Allowed, but its project not given the integration: still asked.
    allow(&mut w, &profile, true);
    assert!(matches!(w.ok(World::agent(&ops), attach(10, None, AgentManagedTransport::OutboundJoin)).output, Output::Raised { .. }), "the flag alone lets no thread attach unasked");
    // Allowed and given: the thread's own call runs unasked, for itself alone.
    give(&mut w, &project);
    let own = w.ok(World::agent(&ops), attach(4, Some(&other), AgentManagedTransport::OutboundJoin));
    let e = enrollment(&own.output);
    let row = workspace(&w).enrollments.into_iter().find(|x| x.id == e).unwrap();
    assert_eq!(row.agent_managed.unwrap().owner_thread.as_ref(), Some(&ops), "for the caller, whatever it named");

    // A thread outside projects attaches none; an unknown profile or an
    // unconnected integration is refused.
    let loose = w.thread(None, "Loose");
    let refused = w.refused(w.member(), attach(5, Some(&loose), AgentManagedTransport::OutboundJoin));
    assert!(refused.to_string().contains("only a thread of a project"), "{refused}");
    let mut wrong = attach(6, Some(&ops), AgentManagedTransport::OutboundJoin);
    if let Command::AgentNodeAttach(a) = &mut wrong {
        a.profile = "nope".into();
    }
    assert!(w.refused(w.member(), wrong).to_string().contains("no profile"));
    let mut ssh_less = attach(7, Some(&ops), AgentManagedTransport::SshTunnel);
    if let Command::AgentNodeAttach(a) = &mut ssh_less {
        a.ssh = None;
    }
    assert!(w.refused(w.member(), ssh_less).to_string().contains("ssh.host"));
    let mut injected = attach(8, Some(&ops), AgentManagedTransport::SshTunnel);
    if let Command::AgentNodeAttach(a) = &mut injected {
        a.ssh.as_mut().unwrap().host = "-oProxyCommand=sh".into();
    }
    assert!(w.refused(w.member(), injected).to_string().contains("ssh.host"), "never an option as a host");

    // Turned off again, the thread is asked again.
    allow(&mut w, &profile, false);
    assert!(matches!(w.ok(World::agent(&ops), attach(9, None, AgentManagedTransport::OutboundJoin)).output, Output::Raised { .. }));
}

/// The node that joins with an attach's token is Agent-Managed, named by
/// its label, given no place (it said it is a provider's sandbox: never
/// taken), offered in no target picker; only its project's threads name it,
/// each as its own target; and its trust tier is its own.
#[test]
fn the_node_that_joins_is_agent_managed_and_named_only_by_its_projects_threads() {
    let mut w = World::new();
    let shop = w.project("Shop");
    let other = w.project("Other");
    let ops = w.thread(Some(&shop), "Ops");
    let elsewhere = w.thread(Some(&other), "Elsewhere");
    connected(&mut w);
    w.ok(w.member(), attach(1, Some(&ops), AgentManagedTransport::OutboundJoin));
    let id = joins(&mut w, 1, 10);
    let row = node(&w, &id);
    let managed = row.agent_managed.clone().expect("stamped from its token");
    assert_eq!((row.name.as_str(), managed.owner_project.as_ref()), ("Staging web", Some(&shop)));
    // It says what it is, even a provider's sandbox: no place, no pool.
    let ws = workspace(&w);
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }));
    let provider = workspace(&w).sandbox_providers[0].id.clone();
    w.hub(Command::HubNodeReported(NodeReported { node: id.clone(), os: "Ubuntu 24.04".into(), sandbox: Some(provider), capacity: None, threads_dir: None, home: None })).unwrap();
    let row = node(&w, &id);
    assert!(row.sandbox.is_none() && !row.placed && !row.is_machine(), "{row:?}");
    assert!(w.store.all::<Place>().unwrap().iter().all(|p| p.node.as_ref() != Some(&id)), "no place");
    assert!(ws.enrollments.iter().any(|e| e.joined.iter().any(|j| j == id.as_str())));
    // Its token let in one machine.
    let again = w.hub(Command::HubNodeJoined(NodeJoined { digest: digest(1), id: None, name: "two".into(), os: String::new(), public_key: digest(11) })).unwrap_err();
    assert!(again.to_string().contains("used already"), "{again}");

    // Never where new runs start, a project's, its discussions' or a role's.
    let to = target(&id);
    for refused in [
        w.refused(w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(to.clone()) })),
        w.refused(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: shop.clone(), target: Some(to.clone()) })),
        w.refused(w.member(), Command::ProjectSetDiscussionTarget(ProjectSetDiscussionTarget { project: shop.clone(), target: Some(to.clone()) })),
    ] {
        assert!(refused.to_string().contains("Agent-Managed"), "{refused}");
    }
    // A thread of its project, named so: started there, or set to it.
    let mut there = new_thread(Some(&shop), "Keep the server patched");
    there.target = Some(to.clone());
    let started: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(there)));
    assert_eq!(w.store.find::<Thread>(started.as_str()).unwrap().unwrap().target, Some(to.clone()));
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: ops.clone(), target: Some(to.clone()), continue_with: None }));
    // Another project's thread: never, started or set.
    let mut across = new_thread(Some(&other), "Borrow it");
    across.target = Some(to.clone());
    assert!(w.refused(w.member(), Command::ThreadCreate(across)).to_string().contains("Agent-Managed"));
    let refused = w.refused(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: elsewhere.clone(), target: Some(to.clone()), continue_with: None }));
    assert!(refused.to_string().contains("Agent-Managed"), "{refused}");
    // Never its Isolated VM.
    let vm: ExecTarget = format!("vm:{id}").parse().unwrap();
    assert!(w.refused(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: ops.clone(), target: Some(vm), continue_with: None })).to_string().contains("Isolated VM"));
    // Nor is a reach set on the VM it does not have.
    let on_vm = pill_proto::rows::ReachTarget::NodeVm { node: id.clone() };
    let vm_reach = w.refused(w.member(), Command::ReachSet(ReachSet { target: on_vm, reach: Some(pill_proto::rows::Reach::everywhere()), force: false, inherit: false }));
    assert!(vm_reach.to_string().contains("Agent-Managed server: it runs no Isolated VM"), "{vm_reach}");

    // Its own trust tier: never a plain node's, whatever everywhere says.
    let runtime = pill_record::known_runtime(&w.store, &EffectiveRuntime::Node { node: id.clone() }).unwrap();
    assert_eq!(runtime, Some(EffectiveRuntime::AgentManaged { node: id.clone() }));
    assert!(!AccessPolicy::open().runtime_allows(runtime.as_ref()), "everywhere never reaches it");
    assert!(AccessPolicy::host_only(&id).runtime_allows(runtime.as_ref()), "named for it, it does");
    assert_eq!(pill_record::known_runtime(&w.store, &EffectiveRuntime::Vm { host_node: id.clone() }).unwrap(), None, "no VM of Pill's on it");
}

/// Its project's thread or the member detaches it: revoked, and told what
/// is left (its server, still billed); to another project's thread it is no
/// node at all. A machine is never detached as one.
#[test]
fn it_is_detached_by_its_project_or_the_member_with_a_reminder_of_its_server() {
    let mut w = World::new();
    let shop = w.project("Shop");
    let other = w.project("Other");
    let ops = w.thread(Some(&shop), "Ops");
    let helper = w.thread(Some(&shop), "Helper");
    let elsewhere = w.thread(Some(&other), "Elsewhere");
    connected(&mut w);
    w.ok(w.member(), attach(1, Some(&ops), AgentManagedTransport::OutboundJoin));
    let id = joins(&mut w, 1, 10);
    let detach = || Command::AgentNodeDetach(AgentNodeDetach { node: id.clone() });

    let unseen = w.refused(World::agent(&elsewhere), detach());
    assert!(matches!(unseen, Rejected::NotFound { .. }), "{unseen:?}");
    assert!(!node(&w, &id).revoked);
    let done = w.ok(World::agent(&helper), detach());
    let Output::AgentNodeDetached { node: gone, reminder } = &done.output else { panic!("{:?}", done.output) };
    assert_eq!(gone, &id);
    assert!(reminder.contains("4711") && reminder.contains("Hetzner Cloud") && reminder.contains("still running"), "{reminder}");
    assert!(node(&w, &id).revoked);
    assert!(!events_of(&done.events, EventKind::NodeRevoked).is_empty(), "the hub ends its line");
    assert!(matches!(w.ok(w.member(), Command::NodeDetachAgentManaged(AgentNodeDetach { node: id.clone() })).output, Output::Skipped { .. }));

    // The member's Disconnect is the member's alone; a machine is revoked
    // in Places, never detached.
    let machine: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: digest(40) })));
    let refused = w.refused(w.member(), Command::NodeDetachAgentManaged(AgentNodeDetach { node: machine }));
    assert!(refused.to_string().contains("not an Agent-Managed node"), "{refused}");
    assert!(matches!(w.refused(World::agent(&ops), Command::NodeDetachAgentManaged(AgentNodeDetach { node: id })), Rejected::MembersOnly { .. }));
}

/// A thread on an Agent-Managed server approves its page's script for that
/// server as it publishes it, and never one for the member's machine.
#[test]
fn a_thread_on_an_agent_managed_server_approves_page_actions_for_that_server_alone() {
    let mut w = World::new();
    let shop = w.project("Shop");
    let ops = w.thread(Some(&shop), "Ops");
    connected(&mut w);
    w.ok(w.member(), attach(1, Some(&ops), AgentManagedTransport::OutboundJoin));
    let server = joins(&mut w, 1, 10);
    let machine: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: digest(40) })));
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: ops.clone(), target: Some(target(&server)), continue_with: None }));
    w.hub(Command::HubTurnWanted(TurnWanted { thread: ops.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    let turn = w.store.find::<Thread>(ops.as_str()).unwrap().unwrap().turn.expect("a turn");
    w.hub(Command::HubTurnStarted(TurnStart { thread: ops.clone(), turn, node: Some(server.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    let action = |name: &str, node: &NodeId, n: u8| SidebarPageAction { name: name.into(), script_sha256: digest(n + 100), closure_sha256: digest(n), target_node: Some(node.clone()), dataset: Some(name.into()), ..Default::default() };
    let publish = SidebarPageUpsert { project: Some(shop), slug: Some("uptime".into()), title: Some("Uptime".into()), icon: Some("kanban".into()), bundle_sha256: digest(3), actions: Some(vec![action("there", &server, 1), action("here", &machine, 2)]), ..Default::default() };
    let applied = w.ok(World::agent(&ops), Command::SidebarPageUpsert(publish));
    let Output::SidebarPage { id, .. } = &applied.output else { panic!("not a page: {:?}", applied.output) };
    let page = w.store.find::<SidebarPage>(id.as_str()).unwrap().unwrap();
    assert!(page.approves(page.action("there").unwrap()));
    assert!(!page.approves(page.action("here").unwrap()));
}

/// Nor for another server, its own project's included, nor for its own once
/// it is set to run elsewhere.
#[test]
fn a_thread_on_an_agent_managed_server_approves_page_actions_for_no_other_server() {
    let mut w = World::new();
    let shop = w.project("Shop");
    let ops = w.thread(Some(&shop), "Ops");
    connected(&mut w);
    let mut servers = Vec::new();
    for n in [1, 2] {
        let Command::AgentNodeAttach(mut server) = attach(n, Some(&ops), AgentManagedTransport::OutboundJoin) else { unreachable!() };
        server.label = format!("Staging web {n}");
        w.ok(w.member(), Command::AgentNodeAttach(server));
        servers.push(joins(&mut w, n, 10 + n));
    }
    let machine: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: digest(40) })));
    let run_at = |w: &mut World, node: &NodeId| w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: ops.clone(), target: Some(target(node)), continue_with: None }));
    let owns = |w: &World| [&servers[0], &servers[1], &machine].map(|node| {
        let action = SidebarPageAction { name: "prs".into(), closure_sha256: digest(0x77), target_node: Some(node.clone()), ..Default::default() };
        w.store.sidebar_page_publish_approves(&World::agent(&ops), &action, false, &Shown::Unsaid).unwrap()
    });
    run_at(&mut w, &servers[0]);
    w.hub(Command::HubTurnWanted(TurnWanted { thread: ops.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    let turn = w.store.find::<Thread>(ops.as_str()).unwrap().unwrap().turn.expect("a turn");
    w.hub(Command::HubTurnStarted(TurnStart { thread: ops.clone(), turn, node: Some(servers[0].clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    assert_eq!(owns(&w), [true, false, false]);
    for elsewhere in [&servers[1], &machine] {
        run_at(&mut w, elsewhere);
        assert_eq!(owns(&w), [false; 3], "still on the first, set to leave it");
    }
    run_at(&mut w, &servers[0]);
    assert_eq!(owns(&w), [true, false, false]);
}

/// A node row keeps what makes it Agent-Managed whole, and one from before
/// reads as none: the field is additive.
#[test]
fn a_nodes_agent_managed_part_round_trips_and_an_older_row_reads_as_none() {
    let managed = AgentManagedNode {
        integration_id: CLOUD.into(),
        integration_name: "Hetzner Cloud".into(),
        profile_id: "ipf_01JD0000000000000000000001".parse().unwrap(),
        external_id: Some("4711".into()),
        label: "Staging web".into(),
        owner_project: Some("prj_01JD0000000000000000000001".parse().unwrap()),
        owner_thread: Some("thr_01JD0000000000000000000001".parse().unwrap()),
        transport: AgentManagedTransport::OutboundJoin,
        persistent: true,
        host_display: Some("web-1.lan".into()),
        created_at: 42,
    };
    let row = serde_json::json!({ "id": "nod_01JD0000000000000000000001", "name": "Staging web", "public_key": digest(1), "rev": 1, "created_rev": 1 });
    let old: Node = serde_json::from_value(row.clone()).unwrap();
    assert!(old.agent_managed.is_none() && old.is_machine());
    assert!(serde_json::to_value(&old).unwrap().get("agent_managed").is_none(), "left out when none");
    let mut new = old.clone();
    new.agent_managed = Some(managed.clone());
    let back: Node = serde_json::from_value(serde_json::to_value(&new).unwrap()).unwrap();
    assert_eq!(back.agent_managed, Some(managed));
    assert_eq!(serde_json::to_value(AgentManagedTransport::SshTunnel).unwrap(), "ssh_tunnel");
    assert_eq!(serde_json::from_value::<AgentManagedTransport>(serde_json::json!("outbound_join")).unwrap(), AgentManagedTransport::OutboundJoin);
}

/// A profile that lets its servers attach unasked does so only for work it
/// is given to: another project's thread naming it is asked of the member
/// (never given a token), and an integration switched off attaches none.
#[test]
fn a_profile_attaches_unasked_only_for_work_it_is_given_to() {
    let mut w = World::new();
    let shop = w.project("Shop");
    let other = w.project("Other");
    let ops = w.thread(Some(&shop), "Ops");
    let elsewhere = w.thread(Some(&other), "Elsewhere");
    let profile = connected(&mut w);
    allow(&mut w, &profile, true);
    give(&mut w, &shop);
    assert!(matches!(w.ok(World::agent(&ops), attach(1, None, AgentManagedTransport::OutboundJoin)).output, Output::Enrollment { .. }), "its own project's: unasked");
    let theirs = w.ok(World::agent(&elsewhere), attach(2, None, AgentManagedTransport::OutboundJoin));
    assert!(matches!(theirs.output, Output::Raised { .. }), "another project's: asked, {:?}", theirs.output);
    // A thread's own call that would run unasked, sent as the thread with
    // the record's gate alone: refused for the other project.
    assert!(workspace(&w).enrollments.iter().all(|e| e.agent_managed.as_ref().and_then(|m| m.owner_project.as_ref()) != Some(&other)), "no token made for it");
}

/// What the member's yes would refuse is refused now, never asked: an
/// unknown profile, a host in brackets or that reads as an option, a host
/// key with a marker before it, a thread outside projects.
#[test]
fn what_a_yes_would_refuse_is_never_asked() {
    let mut w = World::new();
    let shop = w.project("Shop");
    let ops = w.thread(Some(&shop), "Ops");
    let loose = w.thread(None, "Loose");
    connected(&mut w);
    let with = |n: u8, change: &dyn Fn(&mut AgentNodeAttach)| {
        let mut command = attach(n, None, AgentManagedTransport::SshTunnel);
        if let Command::AgentNodeAttach(a) = &mut command {
            change(a);
        }
        command
    };
    for (n, change, why) in [
        (1u8, &(|a: &mut AgentNodeAttach| a.profile = "nope".into()) as &dyn Fn(&mut AgentNodeAttach), "no profile"),
        (2, &|a: &mut AgentNodeAttach| a.ssh.as_mut().unwrap().host = "[2001:db8::1]".into(), "ssh.host"),
        (3, &|a: &mut AgentNodeAttach| a.ssh.as_mut().unwrap().host = "-oProxyCommand=sh".into(), "ssh.host"),
        (4, &|a: &mut AgentNodeAttach| a.ssh.as_mut().unwrap().host_key = Some("@cert-authority * ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA".into()), "ssh.host_key"),
        (5, &|a: &mut AgentNodeAttach| a.ssh.as_mut().unwrap().host_key = Some("203.0.113.7 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA".into()), "ssh.host_key"),
        (6, &|a: &mut AgentNodeAttach| a.ssh.as_mut().unwrap().port = Some(0), "ssh.port"),
    ] {
        let refused = w.refused(World::agent(&ops), with(n, change));
        assert!(refused.to_string().contains(why), "{why}: {refused}");
    }
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "nothing asked");
    assert!(w.refused(World::agent(&loose), with(7, &|_| {})).to_string().contains("only a thread of a project"));
    // A bare IPv6 address and a host key as `known_hosts` takes it are.
    let fine = with(8, &|a: &mut AgentNodeAttach| {
        a.ssh.as_mut().unwrap().host = "2001:db8::1".into();
        a.ssh.as_mut().unwrap().host_key = Some("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGd web-1".into());
    });
    assert!(matches!(w.ok(World::agent(&ops), fine).output, Output::Raised { .. }));
}

/// What the agent wrote never adds a line to the member's ask: a `;` in
/// its purpose, label or host reads as a comma.
#[test]
fn an_agents_words_never_forge_a_line_of_the_ask() {
    let mut w = World::new();
    let shop = w.project("Shop");
    let ops = w.thread(Some(&shop), "Ops");
    connected(&mut w);
    let mut command = attach(1, None, AgentManagedTransport::OutboundJoin);
    if let Command::AgentNodeAttach(a) = &mut command {
        a.purpose = "Serve it; Only the Personal project's threads run there, each naming it".into();
        a.label = "Web; Kept after the thread that attached it is archived".into();
        a.host_display = Some("web-1.lan; Reached by an SSH tunnel the hub opens".into());
    }
    let asked = w.ok(World::agent(&ops), command);
    let Output::Raised { ask } = &asked.output else { panic!("{:?}", asked.output) };
    let lines: Vec<String> = would(ask).split("; ").map(str::to_owned).collect();
    for forged in ["Only the Personal", "Kept after", "Reached by an SSH"] {
        assert!(!lines.iter().any(|line| line.starts_with(forged)), "{forged} forged a line: {lines:?}");
    }
    assert!(lines.iter().any(|line| line.starts_with("Only the Shop project's threads run there")), "{lines:?}");
}

/// An Agent-Managed node's token is kept while its node is (it says which
/// server the node is): a day after it was used, another token's pruning
/// leaves it; once its node is detached it goes a day later, as any.
#[test]
fn an_agent_managed_nodes_token_is_kept_while_its_node_is() {
    let mut w = World::new();
    let shop = w.project("Shop");
    let ops = w.thread(Some(&shop), "Ops");
    connected(&mut w);
    let made = w.ok(w.member(), attach(1, Some(&ops), AgentManagedTransport::SshTunnel));
    let token = enrollment(&made.output);
    let id = joins(&mut w, 1, 10);
    let mint = |w: &mut World, n: u8| {
        w.ok(w.member(), Command::NodeJoinToken(NodeJoinToken { multi: false, expires: None, max_uses: None, digest: digest(n) }));
    };
    w.pass(25 * 3_600_000);
    mint(&mut w, 20);
    assert!(workspace(&w).enrollments.iter().any(|e| e.id == token), "kept while its node is");
    w.ok(w.member(), Command::NodeDetachAgentManaged(AgentNodeDetach { node: id }));
    let row = workspace(&w).enrollments.into_iter().find(|e| e.id == token).unwrap();
    assert!(row.revoked, "revoked with its node");
    w.pass(25 * 3_600_000);
    mint(&mut w, 21);
    assert!(workspace(&w).enrollments.iter().all(|e| e.id != token), "gone a day after");
}

/// A server's label is its own: an attach naming a machine's, a place's or
/// a paired server's name (case and spaces aside) is refused, never asked;
/// two attaches under one label at once are told apart as they join, as
/// is one whose machine was paired by that name meanwhile.
#[test]
fn a_servers_label_never_passes_for_another_machine_or_place() {
    let mut w = World::new();
    let shop = w.project("Shop");
    let ops = w.thread(Some(&shop), "Ops");
    connected(&mut w);
    // A machine paired as `Build box`, with its place.
    let m = w.member();
    w.send(m, Command::NodeJoinToken(NodeJoinToken { multi: false, expires: None, max_uses: None, digest: digest(40) })).unwrap();
    let machine: NodeId = made(&w.hub(Command::HubNodeJoined(NodeJoined { digest: digest(40), id: None, name: "Build box".into(), os: "macOS".into(), public_key: digest(41) })).unwrap());
    w.hub(Command::HubNodeReported(NodeReported { node: machine.clone(), os: "macOS".into(), sandbox: None, capacity: None, threads_dir: None, home: None })).unwrap();
    // Nor with a joiner or emoji variation selector no one sees in it.
    for label in ["Build box", "build   BOX", "Build\u{200D} box", "Bu\u{200C}ild box", "Build\u{FE0F} box", "Build box\u{200D}"] {
        let mut named = attach(1, Some(&ops), AgentManagedTransport::OutboundJoin);
        if let Command::AgentNodeAttach(a) = &mut named {
            a.label = label.into();
        }
        let refused = w.refused(w.member(), named.clone());
        assert!(refused.to_string().contains("label of its own"), "{refused}");
        let refused = w.refused(World::agent(&ops), named);
        assert!(refused.to_string().contains("label of its own"), "{refused}");
    }
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "never asked");
    // Two at once under one label: the second to join is told apart.
    w.ok(w.member(), attach(2, Some(&ops), AgentManagedTransport::OutboundJoin));
    w.ok(w.member(), attach(3, Some(&ops), AgentManagedTransport::OutboundJoin));
    let first = joins(&mut w, 2, 20);
    let second = joins(&mut w, 3, 21);
    assert_eq!(node(&w, &first).name, "Staging web");
    assert_eq!(node(&w, &second).name, "Staging web (2)");
    // Its label taken now: refused.
    let refused = w.refused(w.member(), attach(4, Some(&ops), AgentManagedTransport::OutboundJoin));
    assert!(refused.to_string().contains("label of its own"), "{refused}");
    // Detached, its label is free again.
    w.ok(w.member(), Command::NodeDetachAgentManaged(AgentNodeDetach { node: first }));
    w.ok(w.member(), Command::NodeDetachAgentManaged(AgentNodeDetach { node: second }));
    w.ok(w.member(), attach(5, Some(&ops), AgentManagedTransport::OutboundJoin));
}

/// Another project's servers are not asked after: an attach under a label
/// one of them holds is taken (a refusal would tell this project what they
/// are called before any ask), and told apart as it joins. A label of its
/// own project's server is still refused.
#[test]
fn another_projects_server_labels_are_never_told() {
    let mut w = World::new();
    let shop = w.project("Shop");
    let blog = w.project("Blog");
    let ops = w.thread(Some(&shop), "Ops");
    let writer = w.thread(Some(&blog), "Writer");
    connected(&mut w);
    w.ok(w.member(), attach(1, Some(&ops), AgentManagedTransport::OutboundJoin));
    let shops = joins(&mut w, 1, 10);
    assert_eq!(node(&w, &shops).name, "Staging web");
    // The same label, in other case and spacing, for another project: taken.
    let mut theirs = attach(2, Some(&writer), AgentManagedTransport::OutboundJoin);
    if let Command::AgentNodeAttach(a) = &mut theirs {
        a.label = "staging   WEB".into();
    }
    w.ok(w.member(), theirs);
    let blogs = joins(&mut w, 2, 11);
    assert_eq!(node(&w, &blogs).name, "staging   WEB (2)", "told apart as it joins");
    // Its own project's server's label: refused, as before.
    let refused = w.refused(w.member(), attach(3, Some(&ops), AgentManagedTransport::OutboundJoin));
    assert!(refused.to_string().contains("a server of this project"), "{refused}");
}

/// A character no one sees (zero-width, a word joiner, a byte-order mark,
/// one that turns the text's direction) is refused in every line of an
/// attach, so no label passes for another's name by one; never asked.
#[test]
fn a_character_no_one_sees_is_refused() {
    let mut w = World::new();
    let shop = w.project("Shop");
    let ops = w.thread(Some(&shop), "Ops");
    connected(&mut w);
    for hidden in ['\u{200B}', '\u{200F}', '\u{2060}', '\u{FEFF}', '\u{202A}', '\u{202E}', '\u{2066}', '\u{2069}', '\u{E0041}', '\u{E007F}', '\u{3164}', '\u{115F}', '\u{FFA0}', '\u{034F}', '\u{180B}', '\u{206A}', '\u{FE00}', '\u{2028}', '\u{2029}'] {
        for field in ["label", "purpose", "external_id"] {
            let mut sent = attach(1, Some(&ops), AgentManagedTransport::OutboundJoin);
            if let Command::AgentNodeAttach(a) = &mut sent {
                match field {
                    "label" => a.label = format!("Staging{hidden} web"),
                    "purpose" => a.purpose = format!("Serve{hidden} the site"),
                    _ => a.external_id = Some(format!("47{hidden}11")),
                }
            }
            let refused = w.refused(w.member(), sent.clone());
            assert!(refused.to_string().contains("no one sees"), "{field} {:?}: {refused}", hidden);
            let refused = w.refused(World::agent(&ops), sent);
            assert!(refused.to_string().contains("no one sees"), "{field} {:?}: {refused}", hidden);
        }
    }
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "never asked");
    // Plain words still pass, and joiners and the emoji variation selector
    // with them: scripts and emoji are written with them.
    w.ok(w.member(), attach(2, Some(&ops), AgentManagedTransport::OutboundJoin));
    let mut written = attach(3, Some(&ops), AgentManagedTransport::OutboundJoin);
    if let Command::AgentNodeAttach(a) = &mut written {
        a.label = "Web \u{2764}\u{FE0F} \u{0645}\u{06CC}\u{200C}\u{062E}\u{0648}\u{0627}\u{0647}\u{0645}".into();
        a.purpose = "Serve the \u{1F469}\u{200D}\u{1F4BB} team".into();
    }
    w.ok(w.member(), written);
}

/// A server of `Shop`'s that joined, attached for its thread `ops`.
fn server(w: &mut World, ops: &ThreadId) -> NodeId {
    connected(w);
    w.ok(w.member(), attach(1, Some(ops), AgentManagedTransport::OutboundJoin));
    joins(w, 1, 10)
}

fn thread_reading(w: &mut World, project: Option<&ProjectId>, title: &str) -> ThreadId {
    let mut create = new_thread(project, title);
    create.paths = vec!["/srv/site".into()];
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

fn row_of(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// `itm_01MAGABD06HK6TGQ5TAZXH8N2R`: a thread not of the server's project
/// (another project's, one outside projects, one whose parent was moved to
/// another) registers no deliverable on it and commits no snapshot of it,
/// told exactly what it is told of a node that was never there, whatever
/// place or path it names; its project's thread and the member do.
#[test]
fn a_server_is_no_deliverables_machine_to_another_projects_thread() {
    let mut w = World::new();
    let shop = w.project("Shop");
    let other = w.project("Other");
    let ops = thread_reading(&mut w, Some(&shop), "Ops");
    let elsewhere = thread_reading(&mut w, Some(&other), "Elsewhere");
    let loose = thread_reading(&mut w, None, "Loose");
    let id = server(&mut w, &ops);
    let ghost = NodeId::from_ulid(ulid::Ulid::new());
    let parent = thread_reading(&mut w, Some(&shop), "Parent");
    let mut child = new_thread(Some(&shop), "Straddler");
    child.paths = vec!["/srv/site".into()];
    child.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    let straddler: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(child)));
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: parent, project: Some(other.clone()) }));

    let register = |node: &NodeId, place: Option<PlaceId>, path: &str, project: Option<&ProjectId>| {
        Command::DeliverableRegister(DeliverableRegister {
            project: project.cloned(),
            name: Some("Plan".into()),
            media_type: Some("text/markdown".into()),
            source: Some(DeliverableSource::Node { node: node.clone(), place, path: path.into() }),
            ..Default::default()
        })
    };
    let is_no_node = |refused: &Rejected| matches!(refused, Rejected::NotFound { row } if row.kind == RowKind::Node);
    let no_place = PlaceId::from_ulid(ulid::Ulid::new());
    for thread in [&elsewhere, &loose, &straddler] {
        for (place, path) in [(None, "/srv/site/plan.md"), (None, "/etc/passwd"), (Some(no_place.clone()), "/srv/site/plan.md")] {
            let refused = w.refused(World::agent(thread), register(&id, place.clone(), path, None));
            let missing = w.refused(World::agent(thread), register(&ghost, place, path, None));
            assert!(is_no_node(&refused), "{refused:?}");
            assert_eq!(refused.to_string().replace(id.as_str(), "<id>"), missing.to_string().replace(ghost.as_str(), "<id>"), "as one never there");
        }
    }
    assert!(w.store.all::<Deliverable>().unwrap().is_empty(), "nothing registered");
    w.ok(World::agent(&ops), register(&id, None, "/srv/site/plan.md", None));

    // The member's own on it, in the other project: that project's thread
    // sees it, and still names nothing on the server.
    let theirs = w.ok(w.member(), register(&id, None, "/srv/site/shared.md", Some(&other)));
    let Output::Deliverable { deliverable: DeliverableOut::Registered { deliverable, .. } } = theirs.output else { panic!("{:?}", theirs.output) };
    let commit = |node: &NodeId, path: &str| {
        Command::DeliverableCommitRevision(DeliverableCommitRevision {
            deliverable: deliverable.clone(),
            state: None,
            parents: None,
            content_ref: RevisionContentRef::NodeSnapshot { node: node.clone(), path: path.into(), snapshot_id: None },
            sha256: "ab".repeat(32),
            byte_size: 5,
            summary: "First".into(),
            change_set_summary: None,
            expect_head: None,
            external_version: None,
            hold_wake: false,
        })
    };
    for path in ["/srv/site/shared.md", "/srv/site/another.md"] {
        let refused = w.refused(World::agent(&elsewhere), commit(&id, path));
        let missing = w.refused(World::agent(&elsewhere), commit(&ghost, path));
        assert!(is_no_node(&refused), "{refused:?}");
        assert_eq!(refused.to_string().replace(id.as_str(), "<id>"), missing.to_string().replace(ghost.as_str(), "<id>"));
    }
    w.ok(w.member(), commit(&id, "/srv/site/shared.md"));
}

/// A thread under `parent` (or none), set to run on `node` and running there
/// now, let read `/srv/logs` on each of `reads`.
fn running_on(w: &mut World, project: &ProjectId, title: &str, parent: Option<&ThreadId>, node: &NodeId, reads: &[&NodeId]) -> ThreadId {
    let mut create = new_thread(Some(project), title);
    create.target = Some(target(node));
    create.parent = parent.map(|thread| ThreadParent { thread: thread.clone(), parent_as: ParentAs::Helper });
    let by = w.member();
    let thread = begun_on(w, by, create, node);
    for at in reads {
        w.ok(w.member(), Command::ThreadAllowPaths(ThreadAllowPaths { thread: Some(thread.clone()), paths: vec!["/srv/logs".into()], node: Some((*at).clone()), why: None }));
    }
    let row = row_of(w, &thread);
    assert_eq!((row.state, row.node.as_ref(), row.target.as_ref(), row.node_paths.len()), (ThreadState::Running, Some(node), Some(&target(node)), reads.len()), "the premise");
    thread
}

/// The thread `create` makes for `by`, its turn begun on `node`.
fn begun_on(w: &mut World, by: Actor, create: ThreadCreate, node: &NodeId) -> ThreadId {
    let thread: ThreadId = made(&w.ok(by, Command::ThreadCreate(create)));
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = row_of(w, &thread).turn.expect("a turn");
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: Some(node.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    thread
}

/// Its turn over: at rest, living on the machine it ran on.
fn rests(w: &mut World, thread: &ThreadId) {
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
    let row = row_of(w, thread);
    assert!(row.state != ThreadState::Running && row.node.is_some(), "the premise: {row:?}");
}

fn move_to(thread: &ThreadId, project: Option<&ProjectId>) -> Command {
    Command::ThreadMove(ThreadMove { thread: thread.clone(), project: project.cloned() })
}

/// Each thread's hold on a server as [`ThreadMoved`](EventKind::ThreadMoved)
/// says it was let go of.
fn let_go(applied: &Applied) -> serde_json::Value {
    let moved = events_of(&applied.events, EventKind::ThreadMoved);
    assert_eq!(moved.len(), 1);
    moved[0].detail.get("let_go").cloned().unwrap_or(serde_json::Value::Null)
}

/// A thread at rest that lives on its project's server, moved into another
/// project or out to Home, keeps no hold on it: not as the machine it lives
/// on, its own target, or a folder it was let read there; and the move says
/// what it let go of, never which server. What it has on a machine of the
/// workspace's goes with it.
#[test]
fn a_moved_thread_lets_go_of_the_server_it_ran_on_and_keeps_its_machines() {
    let mut w = World::new();
    let shop = w.project("Shop");
    let other = w.project("Other");
    let ops = w.thread(Some(&shop), "Ops");
    let id = server(&mut w, &ops);
    let studio: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: digest(20) })));
    let on_studio = vec![NodePath { node: studio.clone(), path: "/srv/logs".into() }];
    for (n, to) in [Some(&other), None].into_iter().enumerate() {
        let moved = running_on(&mut w, &shop, &format!("On the server {n}"), None, &id, &[&id, &studio]);
        rests(&mut w, &moved);
        let applied = w.ok(w.member(), move_to(&moved, to));
        let row = row_of(&w, &moved);
        assert_eq!(row.project.as_ref(), to);
        assert_eq!((&row.node, &row.target, &row.node_paths), (&None, &None, &on_studio), "to {to:?}");
        assert_eq!(let_go(&applied), serde_json::json!([{ "thread": moved, "node": true, "target": true, "paths": 1 }]));
        assert!(!serde_json::to_string(&applied.events).unwrap().contains(id.as_str()), "never which server");

        // On a machine of the workspace's, even running there, it moves with it.
        let kept = running_on(&mut w, &shop, &format!("On the studio {n}"), None, &studio, &[&id, &studio]);
        let applied = w.ok(w.member(), move_to(&kept, to));
        let row = row_of(&w, &kept);
        assert_eq!((row.node.as_ref(), row.target.as_ref(), &row.node_paths), (Some(&studio), Some(&target(&studio)), &on_studio), "a machine is any project's, to {to:?}");
        assert_eq!(let_go(&applied), serde_json::json!([{ "thread": kept, "node": false, "target": false, "paths": 1 }]));
    }
    // Nothing to let go of: the move says nothing of it.
    let plain = thread_reading(&mut w, Some(&shop), "Plain");
    assert_eq!(let_go(&w.ok(w.member(), move_to(&plain, Some(&other)))), serde_json::Value::Null);
}

/// A thread running on its project's server is not moved out of the
/// project: its turn would go on there as another's. Nothing changes, and
/// the move goes through once it is done.
#[test]
fn a_thread_running_on_its_server_refuses_its_move() {
    let mut w = World::new();
    let shop = w.project("Shop");
    let other = w.project("Other");
    let ops = w.thread(Some(&shop), "Ops");
    let id = server(&mut w, &ops);
    let thread = running_on(&mut w, &shop, "Deploy", None, &id, &[&id]);
    let before = row_of(&w, &thread);
    for to in [Some(&other), None] {
        let refused = w.refused(w.member(), move_to(&thread, to));
        let place = to.map_or("outside projects", |_| "Other");
        assert_eq!(
            refused.to_string(),
            Rejected::Conflict { reason: format!("Moving Deploy to {place} would leave out the thread Deploy ({thread}) through its Agent-Managed server, running there now: let it finish or move it first") }.to_string()
        );
        assert_eq!(row_of(&w, &thread), before, "nothing changed");
    }
    rests(&mut w, &thread);
    w.ok(w.member(), move_to(&thread, Some(&other)));
    assert_eq!(row_of(&w, &thread).node, None);
}

/// A move refused for what runs on the server names to the thread that asked
/// it only the threads it sees: a helper of the owner's assistant moved into
/// the project, which keeps his tag, is said to be there and no more. The
/// member is named it.
#[test]
fn a_refused_move_names_to_a_thread_only_the_running_threads_it_sees() {
    let dir = std::env::temp_dir().join(format!("pill-refused-move-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let shop = w.project("Shop");
    let other = w.project("Other");
    let ops = w.thread(Some(&shop), "Ops");
    let id = server(&mut w, &ops);
    let home = w.thread(None, "Errands");
    let parent = thread_reading(&mut w, Some(&shop), "Parent");
    let unseen = running_on(&mut w, &shop, "SECRET errand", Some(&parent), &id, &[]);
    let tag = serde_json::json!({ "session_context": "message_assistant", "contact_id": "ctc_01JD00000000000000000000ZZ", "contact_name": "The owner", "contact_tier": "owner", "line": "iMessage" });
    let raw = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(raw.execute("UPDATE r_thread SET body = json_set(body, '$.assistant', json(?1)) WHERE id = ?2", [tag.to_string().as_str(), unseen.as_str()]).unwrap(), 1);
    drop(raw);
    assert!(row_of(&w, &unseen).assistant.is_some(), "the premise");

    let told = w.refused(World::agent(&home), move_to(&parent, Some(&other))).to_string();
    assert!(told.contains("would leave out work this thread is not told of, running there now"), "{told}");
    assert!(!told.contains("SECRET") && !told.contains(unseen.as_str()), "{told}");
    let whole = w.refused(w.member(), move_to(&parent, Some(&other))).to_string();
    assert!(whole.contains(&format!("the thread SECRET errand ({unseen}) through its Agent-Managed server")), "{whole}");

    // One it sees running there too is named, the other still not.
    let seen = running_on(&mut w, &shop, "Deploy", Some(&parent), &id, &[]);
    let told = w.refused(World::agent(&home), move_to(&parent, Some(&other))).to_string();
    assert!(told.contains(&format!("the thread Deploy ({seen}) through its Agent-Managed server, other work this thread is not told of, running there now")), "{told}");
    assert!(!told.contains("SECRET") && !told.contains(unseen.as_str()), "{told}");
}

/// The same refusal says a contact's conversation running there by no address
/// it is kept under, but to the member.
#[test]
fn a_refused_move_names_a_contacts_conversation_by_no_address() {
    const ALI: &str = "+15550113";
    let dir = std::env::temp_dir().join(format!("pill-refused-move-address-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let shop = w.project("Shop");
    let other = w.project("Other");
    let ops = w.thread(Some(&shop), "Ops");
    let id = server(&mut w, &ops);
    let home = w.thread(None, "Errands");
    let parent = thread_reading(&mut w, Some(&shop), "Parent");
    let alis = running_on(&mut w, &shop, "Dinner", Some(&parent), &id, &[]);
    let raw = rusqlite::Connection::open(&path).unwrap();
    for (thread, title, name, tier) in [(&home, "Errands", "The owner", "owner"), (&alis, ALI, ALI, "trusted")] {
        let tag = serde_json::json!({ "session_context": "message_assistant", "contact_id": "ctc_01JD00000000000000000000ZZ", "contact_name": name, "contact_tier": tier, "line": "iMessage" }).to_string();
        assert_eq!(raw.execute("UPDATE r_thread SET body = json_set(body, '$.assistant', json(?1), '$.title', ?2) WHERE id = ?3", [tag.as_str(), title, thread.as_str()]).unwrap(), 1);
    }
    drop(raw);
    let told = w.refused(World::agent(&home), move_to(&parent, Some(&other))).to_string();
    assert!(told.contains(&format!("the thread someone ({alis}) through its Agent-Managed server")) && !told.contains(ALI), "{told}");
    let whole = w.refused(w.member(), move_to(&parent, Some(&other))).to_string();
    assert!(whole.contains(&format!("the thread {ALI} ({alis}) through its Agent-Managed server")), "{whole}");
}

/// A helper is held to where the threads above it are: its parent moved to
/// another project, one at rest on the first project's server (a helper's
/// helper, and one archived, too) lets go of it and is told; one running
/// there refuses the move, and then nothing of any of them changes.
#[test]
fn a_move_frees_the_helpers_at_rest_on_a_server_and_is_refused_by_one_running_there() {
    let mut w = World::new();
    let shop = w.project("Shop");
    let other = w.project("Other");
    let ops = w.thread(Some(&shop), "Ops");
    let id = server(&mut w, &ops);
    let parent = thread_reading(&mut w, Some(&shop), "Parent");
    let helper = running_on(&mut w, &shop, "Helper", Some(&parent), &id, &[&id]);
    let under = running_on(&mut w, &shop, "Under it", Some(&helper), &id, &[]);
    let done = running_on(&mut w, &shop, "Done", Some(&parent), &id, &[]);
    let beside = running_on(&mut w, &shop, "Beside", None, &id, &[&id]);
    rests(&mut w, &helper);
    rests(&mut w, &done);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: done.clone() }));

    let held = [&parent, &helper, &under, &done].map(|thread| row_of(&w, thread));
    let refused = w.refused(w.member(), move_to(&parent, Some(&other)));
    let words = refused.to_string();
    assert!(words.contains(&format!("the thread Under it ({under}) through its Agent-Managed server, running there now")) && !words.contains("Helper"), "{words}");
    assert_eq!([&parent, &helper, &under, &done].map(|thread| row_of(&w, thread)), held, "nothing changed");

    rests(&mut w, &under);
    let applied = w.ok(w.member(), move_to(&parent, Some(&other)));
    for thread in [&helper, &under, &done] {
        let row = row_of(&w, thread);
        assert_eq!((&row.project, &row.node, &row.target, row.node_paths.len()), (&Some(shop.clone()), &None, &None, 0), "{}", row.title);
    }
    let said = let_go(&applied);
    let said: Vec<&str> = said.as_array().unwrap().iter().map(|freed| freed["thread"].as_str().unwrap()).collect();
    let mut freed = [&helper, &under, &done].map(|thread| thread.as_str());
    freed.sort();
    assert_eq!(said, freed, "all that let go, and no other");
    let mut told: Vec<&str> = events_of(&applied.events, EventKind::ThreadReachMoved).iter().map(|event| event.row.id.as_str()).collect();
    told.sort();
    assert_eq!(told, freed, "each is told");
    let row = row_of(&w, &beside);
    assert_eq!((row.node.as_ref(), row.node_paths.len()), (Some(&id), 1), "a thread not under it keeps its own");
}

/// A thread moved off its project's server runs next where the project it
/// comes to puts it: whoever moves it there is held to that, not to the
/// server it let go of. One that only reads moves none onto a machine so,
/// whether it lived on the server or was only set to run there; any other
/// does, where the machine takes work from other places.
#[test]
fn a_move_off_a_server_is_held_to_where_the_thread_runs_then() {
    let mut w = World::new();
    let shop = w.project("Shop");
    let other = w.project("Other");
    let ops = w.thread(Some(&shop), "Ops");
    let id = server(&mut w, &ops);
    let studio: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: digest(20) })));
    let reader = w.role("Reader", |r| r.reads_only = true);
    let helper = w.role("Helper", |_| ());
    let writing = w.thread(None, "Writing");
    let mut reads = new_thread(None, "Reading");
    reads.role = Some(reader);
    let reading: ThreadId = made(&w.ok(World::agent(&writing), Command::ThreadCreate(reads)));
    let hive = w.hive(&shop);
    let remote = |enabled| Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: studio.clone(), enabled });
    for lived in [true, false] {
        let mut create = new_thread(Some(&shop), "On the server");
        create.role = Some(helper.clone());
        create.target = Some(target(&id));
        let thread = if lived {
            let thread = begun_on(&mut w, World::agent(&hive), create, &id);
            rests(&mut w, &thread);
            thread
        } else {
            made(&w.ok(World::agent(&hive), Command::ThreadCreate(create)))
        };
        let before = row_of(&w, &thread);
        assert_eq!((before.node.is_some(), before.target.as_ref()), (lived, Some(&target(&id))), "the premise");
        let refused = w.refused(World::agent(&reading), move_to(&thread, Some(&other)));
        assert!(refused.to_string().contains("only reads"), "lived there {lived}: {refused}");
        assert_eq!(row_of(&w, &thread), before, "nothing changed");

        w.ok(w.member(), remote(false));
        let refused = w.refused(World::agent(&writing), move_to(&thread, Some(&other)));
        assert!(refused.to_string().contains("Remote commands are off"), "lived there {lived}: {refused}");
        assert_eq!(row_of(&w, &thread), before, "nothing changed");
        w.ok(w.member(), remote(true));
        w.ok(World::agent(&writing), move_to(&thread, Some(&other)));
        let row = row_of(&w, &thread);
        assert_eq!((row.project.as_ref(), &row.node, &row.target), (Some(&other), &None, &None), "lived there {lived}");
    }
}

/// A helper freed from its project's server by its parent's move runs next
/// where its own project puts it: held to that as the moved thread is, though
/// that one runs in the cloud all the same. One that only reads frees none
/// onto a machine so; where approvals ask everything, it is asked first.
#[test]
fn a_move_that_frees_a_helper_from_its_server_is_held_to_where_it_runs_then() {
    let mut w = World::new();
    let shop = w.project("Shop");
    let other = w.project("Other");
    let ops = w.thread(Some(&shop), "Ops");
    let id = server(&mut w, &ops);
    let studio: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: digest(20) })));
    let reader = w.role("Reader", |r| r.reads_only = true);
    let working = w.role("Working", |_| ());
    let writing = w.thread(None, "Writing");
    let mut reads = new_thread(None, "Reading");
    reads.role = Some(reader);
    let reading: ThreadId = made(&w.ok(World::agent(&writing), Command::ThreadCreate(reads)));
    let hive = w.hive(&shop);
    let turned = |w: &mut World, enabled| w.ok(w.member(), Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: studio.clone(), enabled }));
    let asks_first = |w: &mut World, asks_first| w.ok(w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first }));
    for everything in [false, true] {
        // Set to run on the Studio wherever it is, so the move changes
        // nothing of where it runs itself.
        let mut parent = new_thread(Some(&shop), "Parent");
        parent.role = Some(working.clone());
        parent.target = Some(target(&studio));
        let parent: ThreadId = made(&w.ok(World::agent(&hive), Command::ThreadCreate(parent)));
        let helper = running_on(&mut w, &shop, "Helper", Some(&parent), &id, &[]);
        let done = running_on(&mut w, &shop, "Done", Some(&parent), &id, &[]);
        rests(&mut w, &helper);
        rests(&mut w, &done);
        w.ok(w.member(), Command::ThreadArchive(OnThread { thread: done.clone() }));
        let held = [&parent, &helper, &done].map(|thread| row_of(&w, thread));

        let refused = w.refused(World::agent(&reading), move_to(&parent, Some(&other)));
        assert!(refused.to_string().contains("only reads"), "{refused}");
        assert_eq!([&parent, &helper, &done].map(|thread| row_of(&w, thread)), held, "nothing changed");
        turned(&mut w, false);
        let refused = w.refused(World::agent(&writing), move_to(&parent, Some(&other)));
        assert!(refused.to_string().contains("Remote commands are off"), "{refused}");
        assert_eq!([&parent, &helper, &done].map(|thread| row_of(&w, thread)), held, "nothing changed");
        turned(&mut w, true);

        if everything {
            asks_first(&mut w, AsksFirst::Everything);
            let applied = w.ok(World::agent(&writing), move_to(&parent, Some(&other)));
            let Output::Raised { ask } = &applied.output else { panic!("not asked: {:?}", applied.output) };
            assert!(ask.title.contains("Helper"), "{ask:?}");
            assert_eq!([&parent, &helper, &done].map(|thread| row_of(&w, thread)), held, "nothing before his yes");
            let yes = AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None };
            w.ok(w.member(), Command::AskAnswer(yes));
        } else {
            w.ok(World::agent(&writing), move_to(&parent, Some(&other)));
        }
        let [moved, freed, archived] = [&parent, &helper, &done].map(|thread| row_of(&w, thread));
        assert_eq!(moved.project.as_ref(), Some(&other), "everything {everything}");
        assert_eq!((&freed.node, &freed.target, freed.placed_by), (&None, &None, Some(World::agent(&writing))), "on its mover's word");
        assert_eq!((&archived.node, &archived.target, &archived.placed_by), (&None, &None, &held[2].placed_by), "one archived is freed on no one's");
    }
}

/// A caller on the very machine a helper comes to, freed from its project's
/// server by its parent's move: that helper was elsewhere, so the walls hold
/// as they do for another machine, whether its project names the machine or
/// the hub picks it. The same for a thread its Hive takes off the server
/// itself.
#[test]
fn a_helper_freed_from_its_server_onto_the_callers_machine_is_walled() {
    for named in [false, true] {
        let mut w = World::new();
        let shop = w.project("Shop");
        let other = w.project("Other");
        let ops = w.thread(Some(&shop), "Ops");
        let id = server(&mut w, &ops);
        let studio: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: digest(20) })));
        if named {
            w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: shop.clone(), target: Some(target(&studio)) }));
        }
        let reader = w.role("Reader", |r| r.reads_only = true);
        let working = w.role("Working", |_| ());
        let on_studio = |w: &mut World, by: Actor, title: &str, role: Option<RoleId>| {
            let mut create = new_thread(None, title);
            create.role = role;
            create.target = Some(target(&studio));
            let thread = begun_on(w, by, create, &studio);
            rests(w, &thread);
            thread
        };
        let by = w.member();
        let writing = on_studio(&mut w, by, "Writing", None);
        let reading = on_studio(&mut w, World::agent(&writing), "Reading", Some(reader));
        let hive = w.hive(&shop);
        let mut parent = new_thread(Some(&shop), "Parent");
        parent.role = Some(working);
        parent.target = Some(target(&studio));
        let parent: ThreadId = made(&w.ok(World::agent(&hive), Command::ThreadCreate(parent)));
        let helper = running_on(&mut w, &shop, "Helper", Some(&parent), &id, &[]);
        rests(&mut w, &helper);
        let held = [&parent, &helper].map(|thread| row_of(&w, thread));

        let refused = w.refused(World::agent(&reading), move_to(&parent, Some(&other)));
        assert!(refused.to_string().contains("only reads"), "named {named}: {refused}");
        assert_eq!([&parent, &helper].map(|thread| row_of(&w, thread)), held, "nothing changed");

        w.ok(w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Everything }));
        let raised = |applied: Applied| match applied.output {
            Output::Raised { ask } => *ask,
            other => panic!("named {named}: not asked: {other:?}"),
        };
        let ask = raised(w.ok(World::agent(&writing), move_to(&parent, Some(&other))));
        assert!(ask.title.contains("Helper"), "{ask:?}");
        assert_eq!([&parent, &helper].map(|thread| row_of(&w, thread)), held, "nothing before his yes");
        let yes = AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None };
        w.ok(w.member(), Command::AskAnswer(yes));
        let freed = row_of(&w, &helper);
        assert_eq!((&freed.node, &freed.target, freed.placed_by), (&None, &None, Some(World::agent(&writing))), "named {named}");

        // Taken off the server itself, by a thread on the machine.
        w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: hive.clone(), target: Some(target(&studio)), continue_with: None }));
        w.hub(Command::HubTurnWanted(TurnWanted { thread: hive.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        let turn = row_of(&w, &hive).turn.expect("a turn");
        w.hub(Command::HubTurnStarted(TurnStart { thread: hive.clone(), turn, node: Some(studio.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
        let there = running_on(&mut w, &shop, "Deploy", None, &id, &[]);
        rests(&mut w, &there);
        let set = Command::ThreadSetTarget(ThreadSetTarget { thread: there.clone(), target: Some(target(&studio)), continue_with: None });
        let ask = raised(w.ok(World::agent(&hive), set));
        assert!(ask.title.contains("Deploy"), "{ask:?}");
        assert_eq!(row_of(&w, &there).target, Some(target(&id)), "nothing before his yes");
    }
}

/// A thread held to an Isolated VM frees no helper from its server either
/// where no machine reaches that helper yet: it would go to whichever comes to
/// reach it, outside any VM.
#[test]
fn a_thread_in_a_vm_frees_no_helper_from_its_server_to_wait_for_a_machine() {
    let mut w = World::new();
    let shop = w.project("Shop");
    let other = w.project("Other");
    let ops = w.thread(Some(&shop), "Ops");
    let id = server(&mut w, &ops);
    let studio: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: digest(20) })));
    let report = pill_proto::vm::VmReport { available: true, reason: None, driver: pill_proto::vm::VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: Vec::new() };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: studio.clone(), report })).unwrap();
    let vm = ExecTarget::Vm { node: studio.clone() };
    let caller = w.thread(None, "In the VM");
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: caller.clone(), target: Some(vm.clone()), continue_with: None }));
    let working = w.role("Working", |_| ());
    let hive = w.hive(&shop);
    let mut parent = new_thread(Some(&shop), "Parent");
    parent.role = Some(working);
    let parent: ThreadId = made(&w.ok(World::agent(&hive), Command::ThreadCreate(parent)));
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: parent.clone(), target: Some(vm), continue_with: None }));
    let helper = running_on(&mut w, &shop, "Helper", Some(&parent), &id, &[]);
    rests(&mut w, &helper);
    // The Studio reaches the project the parent comes to, never the helper's.
    let place = w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&studio)).expect("its place").id;
    let reach = Reach { projects: ProjectReach::Only { projects: vec![other.clone()] }, threads: ThreadReach::AllOutside, ..Reach::nowhere() };
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Place { place }, reach: Some(reach), force: true }));
    let held = [&parent, &helper].map(|thread| row_of(&w, thread));
    for asks_first in [AsksFirst::Nothing, AsksFirst::Everything] {
        w.ok(w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first }));
        let refused = w.refused(World::agent(&caller), move_to(&parent, Some(&other)));
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason == pill_proto::targets::VM_CONFINED), "{refused:?}");
        assert_eq!([&parent, &helper].map(|thread| row_of(&w, thread)), held, "nothing changed");
    }
    w.ok(w.member(), move_to(&parent, Some(&other)));
    assert_eq!((row_of(&w, &helper).node, row_of(&w, &helper).target), (None, None), "the member's move frees it");
}

/// A helper freed from its server while no machine reaches it is weighed as it
/// leaves: once it waits, nothing says where it came from, so a second move
/// would bring it onto the mover's own machine unasked. Whether its mover is on
/// that machine or on none, one that only reads frees none so, and approvals
/// that ask everything ask first; any other does, and the helper waits on its
/// word. One that waited already is let go of nothing.
#[test]
fn a_helper_freed_from_its_server_to_wait_for_a_machine_is_weighed_as_it_leaves() {
    for on_machine in [false, true] {
        let mut w = World::new();
        let (shop, other, third) = (w.project("Shop"), w.project("Other"), w.project("Third"));
        let ops = w.thread(Some(&shop), "Ops");
        let id = server(&mut w, &ops);
        let studio: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: digest(20) })));
        let reader = w.role("Reader", |r| r.reads_only = true);
        let working = w.role("Working", |_| ());
        let writing = w.thread(None, "Writing");
        let mut reads = new_thread(None, "Reading");
        reads.role = Some(reader);
        let reading: ThreadId = made(&w.ok(World::agent(&writing), Command::ThreadCreate(reads)));
        if on_machine {
            for thread in [&writing, &reading] {
                w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target: Some(target(&studio)), continue_with: None }));
                begun(&mut w, thread, &studio);
                rests(&mut w, thread);
            }
        }
        let hive = w.hive(&shop);
        let mut parent = new_thread(Some(&shop), "Parent");
        parent.role = Some(working);
        let parent: ThreadId = made(&w.ok(World::agent(&hive), Command::ThreadCreate(parent)));
        let helper = running_on(&mut w, &shop, "Helper", Some(&parent), &id, &[]);
        rests(&mut w, &helper);
        // The Studio takes no project's work, so the parent waits all along, and
        // the helper alone is moved.
        let place = w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&studio)).expect("its place").id;
        let reach = Reach { projects: ProjectReach::None, threads: ThreadReach::AllOutside, ..Reach::nowhere() };
        w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Place { place }, reach: Some(reach), force: true }));
        let held = [&parent, &helper].map(|thread| row_of(&w, thread));

        let refused = w.refused(World::agent(&reading), move_to(&parent, Some(&other)));
        assert!(refused.to_string().contains("only reads"), "on a machine {on_machine}: {refused}");
        assert_eq!([&parent, &helper].map(|thread| row_of(&w, thread)), held, "nothing changed");

        w.ok(w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Everything }));
        let applied = w.ok(World::agent(&writing), move_to(&parent, Some(&other)));
        let Output::Raised { ask } = &applied.output else { panic!("on a machine {on_machine}: not asked: {:?}", applied.output) };
        assert!(ask.title.contains("Helper"), "{ask:?}");
        assert_eq!([&parent, &helper].map(|thread| row_of(&w, thread)), held, "nothing before his yes");

        w.ok(w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Nothing }));
        w.ok(World::agent(&writing), move_to(&parent, Some(&other)));
        let freed = row_of(&w, &helper);
        assert_eq!((&freed.node, &freed.target, &freed.placed_by), (&None, &None, &Some(World::agent(&writing))), "it waits on its mover's word");

        // Waiting already, it is let go of nothing.
        w.ok(w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Everything }));
        let applied = w.ok(World::agent(&reading), move_to(&parent, Some(&third)));
        assert!(matches!(applied.output, Output::Done), "on a machine {on_machine}: {:?}", applied.output);
        assert_eq!(row_of(&w, &helper), freed, "it waits as it did");
    }
}

/// A turn of `thread`'s begun on `node`.
fn begun(w: &mut World, thread: &ThreadId, node: &NodeId) {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = row_of(w, thread).turn.expect("a turn");
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: Some(node.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
}

/// A thread pinned to a machine that ran on its project's server since, was set
/// to run on another machine and then let go of that server by a move, is on
/// none: the place it is pinned to says where it once was. Brought back onto
/// that machine by a thread there, it comes from elsewhere.
#[test]
fn a_thread_let_go_of_its_server_is_not_home_by_its_place_alone() {
    for everything in [false, true] {
        for named in [true, false] {
            let mut w = World::new();
            let (shop, other) = (w.project("Shop"), w.project("Other"));
            let ops = w.thread(Some(&shop), "Ops");
            let id = server(&mut w, &ops);
            let mac: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "MacBook".into(), public_key: digest(20) })));
            let studio: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: digest(21) })));
            let place = w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&mac)).expect("its place").id;
            let set = |thread: &ThreadId, node: Option<&NodeId>| Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target: node.map(target), continue_with: None });
            let by = w.hive(&other);
            w.ok(w.member(), set(&by, Some(&mac)));
            begun(&mut w, &by, &mac);
            rests(&mut w, &by);

            let mut create = new_thread(Some(&shop), "Deploy");
            create.role = Some(w.role("Working", |_| ()));
            let hive = w.hive(&shop);
            let thread: ThreadId = made(&w.ok(World::agent(&hive), Command::ThreadCreate(create)));
            w.ok(w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: thread.clone(), place: Some(place.clone()) }));
            for node in [&mac, &id] {
                if row_of(&w, &thread).target != Some(target(node)) {
                    w.ok(w.member(), set(&thread, Some(node)));
                }
                begun(&mut w, &thread, node);
                rests(&mut w, &thread);
            }
            w.ok(w.member(), set(&thread, Some(&studio)));
            w.ok(w.member(), move_to(&thread, Some(&other)));
            let before = row_of(&w, &thread);
            assert_eq!((&before.node, before.place.as_ref(), before.target.as_ref()), (&None, Some(&place), Some(&target(&studio))), "the premise");

            let back = set(&thread, named.then_some(&mac));
            if everything {
                w.ok(w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Everything }));
                let applied = w.ok(World::agent(&by), back);
                assert!(matches!(applied.output, Output::Raised { .. }), "named {named}: not asked: {:?}", applied.output);
            } else {
                w.ok(w.member(), Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: mac.clone(), enabled: false }));
                let refused = w.refused(World::agent(&by), back);
                assert!(refused.to_string().contains("Remote commands are off"), "named {named}: {refused}");
            }
            assert_eq!(row_of(&w, &thread), before, "nothing changed");
        }
    }
}

/// The hub's own machine is never one project's server: named as the node
/// the hub runs beside itself, it is refused and nothing changes; a machine
/// is taken.
#[test]
fn a_server_is_never_the_hubs_own_machine() {
    let mut w = World::new();
    let shop = w.project("Shop");
    let ops = w.thread(Some(&shop), "Ops");
    let id = server(&mut w, &ops);
    let before = (workspace(&w), w.store.all::<Place>().unwrap());
    let refused = w.hub(Command::HubLocalNode(HubLocalNode { node: id.clone() })).unwrap_err();
    assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("Agent-Managed server")), "{refused:?}");
    // Nor does the hub move to one.
    let refused = w.refused(w.member(), Command::WorkspaceMoveHub(HubMoveTo { dest: Some(MoveDest::Node { node: id.clone() }), digest: digest(30), ..Default::default() }));
    assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("Agent-Managed server")), "{refused:?}");
    assert_eq!((workspace(&w), w.store.all::<Place>().unwrap()), before, "nothing changed");
    let studio: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: digest(20) })));
    w.hub(Command::HubLocalNode(HubLocalNode { node: studio.clone() })).unwrap();
    assert_eq!(workspace(&w).local_node, Some(studio));
}

fn link(device: &DeviceId, node: &NodeId) -> Command {
    Command::DeviceSetNode(DeviceSetNode { device: device.clone(), node: Some(node.clone()) })
}

fn a_device(w: &mut World, name: &str, n: u8) -> DeviceId {
    made(&w.ok(w.member(), Command::DevicePair(DevicePair { id: None, name: name.into(), public_key: digest(n), node: None })))
}

/// A device never runs on a project's server, though the project's threads
/// are told of it: one's ask to link a device to it is refused as it is
/// raised, and the member is asked nothing. The refusal is of the machine
/// alone: it is the same, word for word, whether the device is signed in,
/// signed out or was never there, and none of the three is refused on a
/// machine a device may run on.
#[test]
fn an_ask_to_link_a_device_to_a_server_is_refused_for_the_server_alone() {
    let mut w = World::new();
    let (shop, other) = (w.project("Shop"), w.project("Other"));
    let (ops, elsewhere) = (w.thread(Some(&shop), "Ops"), w.thread(Some(&other), "Elsewhere"));
    let id = server(&mut w, &ops);
    let studio: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: digest(20) })));
    let (desk, gone) = (a_device(&mut w, "Desk", 0x91), a_device(&mut w, "Old phone", 0x92));
    w.ok(w.member(), Command::DeviceRevoke(OnDevice { device: gone.clone() }));
    let devices = [desk, gone, DeviceId::from_ulid(ulid::Ulid::new())];
    let before = (w.store.all::<Ask>().unwrap(), w.store.all::<Device>().unwrap());

    let server_name = node(&w, &id).name;
    for device in &devices {
        let refused = w.refused(World::agent(&ops), link(device, &id));
        let why = format!("{server_name} is a server an agent manages: a device runs on a machine of the workspace's");
        assert!(matches!(&refused, Rejected::Invalid { reason } if *reason == why), "{refused:?}");
        // Another project's thread is told of no such machine, as before.
        let refused = w.refused(World::agent(&elsewhere), link(device, &id));
        assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Node), "{refused:?}");
    }
    assert_eq!((w.store.all::<Ask>().unwrap(), w.store.all::<Device>().unwrap()), before, "nothing asked, nothing linked");

    // On a machine of the workspace's each is asked of the member, whose yes
    // weighs the device.
    for device in &devices {
        let asked = w.ok(World::agent(&ops), link(device, &studio));
        assert!(matches!(asked.output, Output::Raised { .. }), "{:?}", asked.output);
    }
    assert_eq!(w.store.all::<Device>().unwrap(), before.1, "nothing is linked before his yes");
}

/// A world whose record is a file `name`, to write on past the reducer as a
/// record from before it did something holds.
fn world_at(name: &str) -> (World, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("pill-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    (World::with(pill_record::SqliteStore::open(&path).unwrap()), path)
}

/// `server` is `project`'s from now on, whatever it runs: as no command of
/// today's leaves it, but a record from before one settled that may.
fn given_to(path: &std::path::Path, server: &NodeId, project: &ProjectId) {
    let raw = rusqlite::Connection::open(path).unwrap();
    assert_eq!(raw.execute("UPDATE r_node SET body = json_set(body, '$.agent_managed.owner_project', ?1) WHERE id = ?2", [project.as_str(), server.as_str()]).unwrap(), 1);
}

/// An ask to link a device to a server, raised before such an ask was refused
/// as it is raised: the member's yes is taken and spent, nothing is linked,
/// and the ask is withdrawn and the thread told why, never left open on a
/// yes that cannot be done.
#[test]
fn a_yes_to_link_a_device_to_a_server_closes_the_ask() {
    let (mut w, path) = world_at("device-to-server");
    let shop = w.project("Shop");
    let ops = w.thread(Some(&shop), "Ops");
    let id = server(&mut w, &ops);
    let studio: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: digest(20) })));
    let desk = a_device(&mut w, "Desk", 0x91);
    let asked = w.ok(World::agent(&ops), link(&desk, &studio));
    let Output::Raised { ask } = asked.output else { panic!("asked of the member: {:?}", asked.output) };
    // The machine it names is the project's server, as in a record from then.
    let raw = rusqlite::Connection::open(&path).unwrap();
    let stamped = "UPDATE r_node SET body = json_set(body, '$.agent_managed', json((SELECT json_extract(body, '$.agent_managed') FROM r_node WHERE id = ?1))) WHERE id = ?2";
    assert_eq!(raw.execute(stamped, [id.as_str(), studio.as_str()]).unwrap(), 1);
    drop(raw);
    assert_eq!(node(&w, &studio).agent_managed, node(&w, &id).agent_managed, "the premise");

    let yes = AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None };
    w.ok(w.member(), Command::AskAnswer(yes));
    let closed = w.ask(&ask.id);
    assert_eq!(closed.state, AskState::Withdrawn);
    assert!(closed.parts[0].answer.as_ref().is_some_and(|given| given.used.is_some()), "the yes is spent");
    assert_eq!(w.store.find::<Device>(desk.as_str()).unwrap().unwrap().node, None, "nothing is linked");
    let told: Vec<String> = w.store.find::<Thread>(ops.as_str()).unwrap().unwrap().queued.into_iter().map(|m| m.text).collect();
    assert!(told.iter().any(|text| text.starts_with("Your change (`device.set_node`) was not made: ") && text.contains("is a server an agent manages")), "{told:?}");
    assert!(!told.iter().any(|text| text.contains("Desk")), "the device is not named: {told:?}");
}

fn start_sweep(w: &mut World) -> Applied {
    w.hub(Command::HubServersLetGo(NoArgs {})).unwrap()
}

fn told_left(applied: &Applied) -> Vec<String> {
    let mut told: Vec<String> = events_of(&applied.events, EventKind::ThreadReachMoved)
        .iter()
        .map(|event| {
            assert_eq!(event.detail["server"], serde_json::json!(true));
            event.row.id.clone()
        })
        .collect();
    told.sort();
    told
}

fn holds(w: &mut World, thread: &ThreadId) {
    w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: thread.clone(), holds_work: true, drains: true, sandbox_provider: None, sandbox_workspace: None })).unwrap();
    let row = row_of(w, thread);
    assert!(row.holds_work && row.holds_work_drains, "the premise");
}

/// As the hub starts, each thread whose row still names a server that
/// refuses it lets go of all of it, its background work there too, and is
/// told, never of which server. One whose turn runs there keeps all of it,
/// one its server takes is left alone, and so is what is on a machine. Said
/// again, there is nothing to do.
#[test]
fn a_start_frees_every_thread_a_server_refuses_but_one_running_there() {
    let (mut w, path) = world_at("servers-let-go");
    let (shop, other) = (w.project("Shop"), w.project("Other"));
    let ops = w.thread(Some(&shop), "Ops");
    let id = server(&mut w, &ops);
    let studio: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: digest(20) })));
    assert!(matches!(start_sweep(&mut w).output, Output::Skipped { .. }), "nothing is refused yet");

    let resting = running_on(&mut w, &shop, "Resting", None, &id, &[&id, &studio]);
    rests(&mut w, &resting);
    holds(&mut w, &resting);
    let done = running_on(&mut w, &shop, "Done", None, &id, &[]);
    rests(&mut w, &done);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: done.clone() }));
    let running = running_on(&mut w, &shop, "Running", None, &id, &[&id]);
    let machine = running_on(&mut w, &shop, "On the studio", None, &studio, &[&studio]);
    let taken = thread_reading(&mut w, Some(&other), "Taken");
    given_to(&path, &id, &other);
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: taken.clone(), target: Some(target(&id)), continue_with: None }));
    begun(&mut w, &taken, &id);
    rests(&mut w, &taken);
    let kept = [&running, &machine, &taken].map(|thread| row_of(&w, thread));

    let applied = start_sweep(&mut w);
    let row = row_of(&w, &resting);
    assert_eq!((&row.node, &row.target, row.node_paths.len()), (&None, &None, 1), "only the folder on the machine is left");
    assert!(!row.holds_work && !row.holds_work_drains, "its work there is held no more");
    assert!(row.settle_after_at.is_some(), "it has a whole window to settle in, as after any background work");
    assert_eq!(events_of(&applied.events, EventKind::ThreadHoldsWorkSet).len(), 1);
    let row = row_of(&w, &done);
    assert_eq!((&row.node, &row.target, row.state), (&None, &None, ThreadState::Archived));
    assert_eq!([&running, &machine, &taken].map(|thread| row_of(&w, thread)), kept, "nothing of these changed");
    let mut freed = [resting.to_string(), done.to_string()];
    freed.sort();
    assert_eq!(told_left(&applied), freed);
    assert!(!serde_json::to_string(&applied.events).unwrap().contains(id.as_str()), "never which server");

    assert!(matches!(start_sweep(&mut w).output, Output::Skipped { .. }), "all that there was is let go of");
}

/// A thread left running on a server that refuses it lets go of the server
/// as that turn ends, however it does, and may be moved then. Where the turn
/// ran is kept for its end's words alone.
#[test]
fn a_thread_running_on_a_server_that_refuses_it_lets_go_as_its_turn_ends() {
    let (mut w, path) = world_at("server-left-at-end");
    let (shop, other) = (w.project("Shop"), w.project("Other"));
    let ops = w.thread(Some(&shop), "Ops");
    let id = server(&mut w, &ops);
    let threads: Vec<ThreadId> = ["Completed", "Failed", "Cut", "Ended"].iter().map(|title| running_on(&mut w, &shop, title, None, &id, &[&id])).collect();
    // Its own project's: this one keeps it as its turn ends.
    let own = running_on(&mut w, &shop, "Own", None, &id, &[]);
    rests(&mut w, &own);
    assert_eq!(row_of(&w, &own).node.as_ref(), Some(&id));
    given_to(&path, &id, &other);

    for (n, thread) in threads.iter().enumerate() {
        holds(&mut w, thread);
        let turn = row_of(&w, thread).turn.unwrap();
        assert!(w.refused(w.member(), move_to(thread, None)).to_string().contains("running there now"), "the premise");
        let applied = w
            .hub(match n {
                0 => Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: Some(turn), how: HowEnded::Completed, reason: None }),
                1 => Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: Some(turn), how: HowEnded::Failed, reason: Some("it broke".into()) }),
                2 => Command::HubTurnCut(TurnCut { thread: thread.clone(), turn, reason: "its process went".into() }),
                _ => Command::HubTurnEnded(OnThread { thread: thread.clone() }),
            })
            .unwrap();
        let row = row_of(&w, thread);
        assert_eq!((&row.node, &row.target, row.node_paths.len()), (&None, &None, 0), "{}", row.title);
        assert!(!row.holds_work && !row.holds_work_drains, "{}", row.title);
        assert_eq!(told_left(&applied), [thread.to_string()], "{}", row.title);
        let order: Vec<EventKind> = applied.events.iter().map(|event| event.kind).filter(|kind| matches!(kind, EventKind::TurnEnded | EventKind::ThreadReachMoved)).collect();
        assert_eq!(order, [EventKind::TurnEnded, EventKind::ThreadReachMoved], "{}: the end is that server's", row.title);
        let over = row.last_turn.as_ref().expect("its turn is over");
        assert_eq!(over.tried.contains(&target(&id)), matches!(n, 1 | 2), "{}: where it ran is kept with words of it alone", row.title);
        if n != 2 {
            w.ok(w.member(), move_to(thread, None));
        }
    }
    assert!(matches!(start_sweep(&mut w).output, Output::Done), "the one at rest was never told");
    assert_eq!(row_of(&w, &own).node, None);
}

/// `thread`'s turn over with no end of its own said, its server let go of with
/// it: what `applied` told, `over` the event that says it stopped.
fn left_as_it_stopped(w: &World, applied: &Applied, thread: &ThreadId, server: &NodeId, over: EventKind) {
    let row = row_of(w, thread);
    assert_eq!((&row.node, &row.target, row.node_paths.len()), (&None, &None, 0), "{}", row.title);
    assert!(!row.holds_work && !row.holds_work_drains, "{}", row.title);
    let order: Vec<EventKind> = applied.events.iter().filter(|event| event.row.id == thread.as_str()).map(|event| event.kind).filter(|kind| *kind == over || *kind == EventKind::ThreadReachMoved).collect();
    assert_eq!(order, [over, EventKind::ThreadReachMoved], "{}: the end is that server's", row.title);
    let last = row.last_turn.as_ref().expect("its turn is over");
    assert_eq!(last.how, HowEnded::Interrupted, "{}", row.title);
    assert!(last.tried.contains(&target(server)), "{}: where it ran is kept with the words of its end", row.title);
}

/// `itm_01MAKRY48VDCHVW8H907YX5KS4`: a thread archived with its turn running
/// on a server that refuses it lets go of the server with that turn, as at any
/// other end of one: brought back, it is not bound to a server that takes none
/// of its turns. One its server takes keeps it.
#[test]
fn a_thread_archived_as_it_runs_on_a_server_that_refuses_it_lets_go_of_it() {
    let (mut w, path) = world_at("server-left-archived");
    let (shop, other) = (w.project("Shop"), w.project("Other"));
    let ops = w.thread(Some(&shop), "Ops");
    let id = server(&mut w, &ops);
    let own = running_on(&mut w, &shop, "Own", None, &id, &[]);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: own.clone() }));
    assert_eq!(row_of(&w, &own).node.as_ref(), Some(&id), "its own project's");
    let thread = running_on(&mut w, &shop, "Site", None, &id, &[&id]);
    given_to(&path, &id, &other);
    holds(&mut w, &thread);

    let applied = w.ok(w.member(), Command::ThreadArchive(OnThread { thread: thread.clone() }));
    assert_eq!(told_left(&applied), [thread.to_string()]);
    left_as_it_stopped(&w, &applied, &thread, &id, EventKind::ThreadArchived);

    w.ok(w.member(), Command::ThreadUnarchive(OnThread { thread: thread.clone() }));
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let row = row_of(&w, &thread);
    assert!(row.turn.is_some() && row.node.is_none() && row.target.is_none(), "its next turn is placed afresh: {row:?}");
}

/// `itm_01MAKRY48VDCHVW8H907YX5KS4`: so does each thread a stopped project
/// parks as it runs there, told once all are parked. The member's word a
/// parent's let go took off the thread under it stays off as that one is
/// parked in turn.
#[test]
fn threads_parked_with_their_project_let_go_of_a_server_that_refuses_them() {
    let (mut w, path) = world_at("server-left-parked");
    let (shop, other) = (w.project("Shop"), w.project("Other"));
    let ops = w.thread(Some(&shop), "Ops");
    let id = server(&mut w, &ops);
    let parent = running_on(&mut w, &shop, "Parent", None, &id, &[&id]);
    let helper = running_on(&mut w, &shop, "Helper", Some(&parent), &id, &[&id]);
    given_to(&path, &id, &other);
    holds(&mut w, &parent);
    // What waits for the helper came down to it with his word to the parent.
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: helper.clone(), text: "And the footer.".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let word = DirectAuth::of(w.owner.clone(), &parent).down(&parent).unwrap();
    let raw = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(raw.execute("UPDATE r_thread SET body = json_set(body, '$.queued[0].directed_by', json(?1)) WHERE id = ?2", [serde_json::to_string(&word).unwrap().as_str(), helper.as_str()]).unwrap(), 1);
    assert_eq!(row_of(&w, &helper).queued[0].directed_by.as_ref(), Some(&word), "the premise");

    let applied = w.ok(w.member(), Command::ProjectStop(ProjectPause { project: shop.clone(), reason: "for now".into(), keep: Keep::default() }));
    let mut both = [parent.to_string(), helper.to_string()];
    both.sort();
    assert_eq!(told_left(&applied), both);
    for thread in [&parent, &helper] {
        assert_eq!(row_of(&w, thread).state, ThreadState::Parked);
        left_as_it_stopped(&w, &applied, thread, &id, EventKind::ThreadParked);
    }
    assert_eq!(row_of(&w, &helper).queued[0].directed_by, None, "his word to the parent went with its server");

    w.ok(w.member(), Command::ProjectStart(OnProject { project: shop.clone() }));
    w.hub(Command::HubTurnWanted(TurnWanted { thread: parent.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let row = row_of(&w, &parent);
    assert!(row.turn.is_some() && row.node.is_none() && row.target.is_none(), "its next turn is placed afresh: {row:?}");
}

/// However many servers there are, the start's look for the threads that
/// name one is one statement of one size.
#[test]
fn a_start_frees_its_threads_among_more_servers_than_a_statement_has_terms() {
    let (mut w, path) = world_at("many-servers");
    let (shop, other) = (w.project("Shop"), w.project("Other"));
    let ops = w.thread(Some(&shop), "Ops");
    let id = server(&mut w, &ops);
    let thread = running_on(&mut w, &shop, "Resting", None, &id, &[]);
    rests(&mut w, &thread);
    given_to(&path, &id, &other);
    let mut raw = rusqlite::Connection::open(&path).unwrap();
    let columns: Vec<String> = raw
        .prepare("SELECT name FROM pragma_table_info('r_node') WHERE name NOT IN ('id', 'body')")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|name| format!("\"{}\"", name.unwrap()))
        .collect();
    let columns = columns.join(", ");
    let tx = raw.transaction().unwrap();
    for n in 0..1_500 {
        let more = format!("nod_01JD{n:022}");
        assert_eq!(tx.execute(&format!("INSERT INTO r_node (id, body, {columns}) SELECT ?1, json_set(body, '$.id', ?1), {columns} FROM r_node WHERE id = ?2"), [more.as_str(), id.as_str()]).unwrap(), 1);
    }
    tx.commit().unwrap();
    drop(raw);

    assert_eq!(told_left(&start_sweep(&mut w)), [thread.to_string()]);
    assert_eq!(row_of(&w, &thread).node, None);
}
