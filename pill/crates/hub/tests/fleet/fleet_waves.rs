//! The rollout over 300 nodes, step by step: the waves in order, a sandbox
//! and an old node left alone, a node away caught up when it is back, the
//! breaker halting the rollout past 5% and a resume that tries again, a
//! node that never comes back failed at the deadline, nodes the release
//! leaves out skipped without halting it, and the hub last (or never, when
//! the desktop app runs it).
//!
//! Each simulated node does what a real one does with an order: says it
//! is staging, then comes back on the new version (or on its old one,
//! saying it rolled back). The record's side is played by applying each
//! step's progress to the rollout, as `hub.fleet_progress` does.

use pill_hub::fleet::{catch_up_available, node_catch_up, node_target_of, reaches, plan, status_nodes, step, swap_keeps_local_node, update_scope, wave_sizes, Book, HubSide, NodeView, Pinned, PinnedNode, UpdateScope, HUB_WAVE, LAST_NODE_WAVE};
use pill_proto::fleet::{FailureCode, FleetCounts, FleetRollout, NodeUpdateState, RolloutState, UpdateOutcome, UpdateReport};

const FROM: &str = "0.1.0";
const TO: &str = "0.2.0";
const DEADLINE: i64 = 15 * 60_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Does {
    Update,
    RollBack,
    /// Never answers: failed at the deadline.
    Silent,
}

struct Sim {
    view: NodeView,
    does: Does,
    /// Away until the rollout reaches this state (or forever).
    away_until: Option<Away>,
    /// The order it holds, and the steps until it is done with it.
    holding: Option<(String, u32)>,
    orders: u32,
    ordered_in_wave: Option<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Away {
    #[allow(dead_code)]
    Wave(u8),
    Done,
}

fn node(i: usize) -> NodeView {
    NodeView {
        id: format!("n{i:04}"),
        name: format!("node {i}"),
        connected: true,
        version: FROM.into(),
        capable: true,
        sandbox: false,
        outcome: None,
        report: None,
        os: "linux".into(),
        arch: "x86_64".into(),
        protocol: 3,
        channel: "stable".into(),
        since: 0,
    }
}

fn rollout() -> FleetRollout {
    FleetRollout {
        target_version: TO.into(),
        channel: "stable".into(),
        state: RolloutState::Rolling,
        wave: 0,
        include_hub: true,
        started_at: 0,
        halted: None,
        halted_code: None,
        counts: FleetCounts::default(),
        updated_at: 0,
        resumed_at: 0,
    }
}

struct World {
    sims: Vec<Sim>,
    book: Book,
    rollout: FleetRollout,
    hub_running: String,
    /// What a node comes back on once ordered: the build the rollout's
    /// machines take.
    node_to: String,
    desktop_managed: bool,
    no_watchdog: bool,
    now: i64,
    hub_due: u32,
    /// The wave each order went out in, in order.
    log: Vec<(String, u8)>,
}

impl World {
    fn new(sims: Vec<Sim>) -> World {
        World { sims, book: Book::default(), rollout: rollout(), hub_running: FROM.into(), node_to: TO.into(), desktop_managed: false, no_watchdog: false, now: 1_000, hub_due: 0, log: Vec::new() }
    }

    fn views(&self) -> Vec<NodeView> {
        self.sims.iter().map(|s| s.view.clone()).collect()
    }

    /// One second: the nodes act, then the hub steps.
    fn tick(&mut self) {
        self.now += 1_000;
        let (state, wave) = (self.rollout.state, self.rollout.wave);
        let to = self.node_to.clone();
        for sim in &mut self.sims {
            if let Some(until) = sim.away_until {
                let back = match until {
                    Away::Wave(w) => wave >= w,
                    Away::Done => state == RolloutState::Done,
                };
                sim.view.connected = back;
                if back {
                    sim.away_until = None;
                }
            }
            let Some((id, left)) = sim.holding.clone() else { continue };
            match (sim.does, left) {
                (Does::Silent, _) => {}
                (_, 2) => {
                    sim.view.report = Some(UpdateReport { id: id.clone(), version: to.clone(), state: NodeUpdateState::Swapping, error: None, code: None, progress: None });
                    sim.holding = Some((id, 1));
                }
                (Does::Update, _) => {
                    sim.view.version = to.clone();
                    sim.view.outcome = Some(UpdateOutcome { id, to: to.clone(), state: NodeUpdateState::Done, error: None, code: None });
                    sim.holding = None;
                }
                (Does::RollBack, _) => {
                    sim.view.outcome = Some(UpdateOutcome { id, to: to.clone(), state: NodeUpdateState::RolledBack, error: Some("its new version did not say healthy".into()), code: Some(FailureCode::StartFailed) });
                    sim.holding = None;
                }
            }
        }
        let views = self.views();
        let hub = HubSide { running: &self.hub_running, desktop_managed: self.desktop_managed, no_watchdog: self.no_watchdog };
        let decided = step(&mut self.book, &self.rollout, &views, Some("local"), &hub, self.now, DEADLINE);
        for (node, id) in &decided.orders {
            let sim = self.sims.iter_mut().find(|s| &s.view.id == node).expect("an order to a node of the fleet");
            assert!(sim.view.connected, "{node} was ordered while away");
            assert!(sim.view.capable && !sim.view.sandbox, "{node} cannot be ordered");
            sim.holding = Some((id.clone(), 2));
            sim.orders += 1;
            sim.ordered_in_wave.get_or_insert(self.rollout.wave);
            sim.view.report = Some(UpdateReport { id: id.clone(), version: to.clone(), state: NodeUpdateState::Staging, error: None, code: None, progress: None });
            self.log.push((node.clone(), self.book.nodes[node].wave));
        }
        if decided.hub_due {
            self.hub_due += 1;
        }
        // The record takes the progress as `hub.fleet_progress` does: a halt
        // from before the member's last resume, and a `paused` report of a
        // rollout the member has not paused (only a member pauses one), are
        // dropped; a member's pause wins over a report that it rolls.
        let p = decided.progress.expect("every step says how it stands");
        let stale_halt = p.state == RolloutState::Halted && p.resumed_at < self.rollout.resumed_at;
        let stale_pause = p.state == RolloutState::Paused && self.rollout.state != RolloutState::Paused;
        if stale_halt || stale_pause {
            return;
        }
        self.rollout.state = match (self.rollout.state, p.state) {
            (RolloutState::Paused, RolloutState::Rolling) => RolloutState::Paused,
            (_, s) => s,
        };
        self.rollout.wave = p.wave;
        self.rollout.halted = p.halted;
        self.rollout.halted_code = p.halted_code;
        self.rollout.counts = p.counts;
    }

    /// The member resumes it, as `fleet.update_resume` does: always after
    /// the resume before it, so the hub (which takes a resume once
    /// `resumed_at` rises) sees it, even in the same millisecond.
    fn resume(&mut self) {
        self.rollout.state = RolloutState::Rolling;
        self.rollout.halted = None;
        self.rollout.halted_code = None;
        self.rollout.resumed_at = self.now.max(self.rollout.resumed_at.saturating_add(1));
    }

    fn orders(&self) -> u32 {
        self.sims.iter().map(|s| s.orders).sum()
    }

    fn run_until(&mut self, most: u32, done: impl Fn(&World) -> bool) {
        for _ in 0..most {
            self.tick();
            if done(self) {
                return;
            }
        }
        panic!("not settled after {most} steps: {:?} wave {} {:?}", self.rollout.state, self.rollout.wave, self.rollout.counts);
    }
}

fn sims(n: usize) -> Vec<Sim> {
    (0..n).map(|i| Sim { view: node(i), does: Does::Update, away_until: None, holding: None, orders: 0, ordered_in_wave: None }).collect()
}

#[test]
fn three_hundred_nodes_update_in_waves_then_the_hub() {
    let mut nodes = sims(300);
    // Five sandboxes' nodes, finished on the version they booted.
    for sim in &mut nodes[290..295] {
        sim.view.sandbox = true;
    }
    // Three nodes of a version before self-update.
    for sim in &mut nodes[295..298] {
        sim.view.capable = false;
    }
    // Two already on the target.
    for sim in &mut nodes[298..300] {
        sim.view.version = TO.into();
    }
    // Twenty away until the rollout is done: they catch up after.
    for sim in &mut nodes[100..120] {
        sim.view.connected = false;
        sim.away_until = Some(Away::Done);
    }
    // The hub's own machine's node goes with the hub, never in a wave.
    let mut local = node(9999);
    local.id = "local".into();
    nodes.push(Sim { view: local, does: Does::Update, away_until: None, holding: None, orders: 0, ordered_in_wave: None });

    let mut world = World::new(nodes);
    world.run_until(200, |w| w.hub_due > 0);
    assert_eq!(world.rollout.wave, HUB_WAVE, "the hub's turn comes after the last wave");
    assert_eq!(world.rollout.state, RolloutState::Rolling);
    // The hub came back on the target.
    world.hub_running = TO.into();
    world.run_until(10, |w| w.rollout.state == RolloutState::Done);
    assert_eq!(world.hub_due, 1, "the hub is told once");

    // Waves went out in order: of the nodes that were there all along,
    // never one of a later wave told before one of an earlier wave.
    let waves: Vec<u8> = world.log.iter().filter(|(id, _)| !(100..120).any(|i| id == &format!("n{i:04}"))).map(|(_, w)| *w).collect();
    assert!(waves.windows(2).all(|p| p[0] <= p[1]), "{waves:?}");
    assert_eq!(waves.iter().filter(|w| **w == 0).count(), 2);
    // The canary of a fleet of 50 or more is two nodes.
    let persistent = 300 - 5;
    let sizes = wave_sizes(persistent);
    assert_eq!(sizes[0], 2);
    assert_eq!(world.book.nodes.values().filter(|e| e.wave == 0).count(), 2);

    // The away nodes come back now, and are caught up.
    world.run_until(20, |w| w.sims[100..120].iter().all(|s| s.view.version == TO));
    let by = |s: NodeUpdateState| world.book.nodes.values().filter(|e| e.state == s).count();
    assert_eq!(by(NodeUpdateState::Skipped), 8, "5 sandboxes and 3 old nodes");
    assert_eq!(by(NodeUpdateState::Current), 2);
    assert_eq!(by(NodeUpdateState::Done), 290, "{:?}", world.rollout.counts);
    assert!(world.sims.iter().all(|s| s.orders <= 1), "a node is ordered once");
    assert!(world.sims[290..298].iter().all(|s| s.orders == 0), "a sandbox's or an old node is never ordered");
    assert_eq!(world.sims.last().unwrap().orders, 0, "the hub's own node goes with the hub");
    let old = world.book.nodes.get("n0295").unwrap();
    assert_eq!(old.code, Some(FailureCode::Unsupported), "{old:?}");
    let sandbox = world.book.nodes.get("n0290").unwrap();
    assert_eq!((sandbox.state, sandbox.code), (NodeUpdateState::Skipped, Some(FailureCode::Sandbox)), "a sandbox's says why");
    assert_eq!(world.book.hub.state, NodeUpdateState::Done);
}

#[test]
fn a_bad_release_halts_the_rollout_at_the_canary() {
    let mut nodes = sims(300);
    for sim in &mut nodes {
        sim.does = Does::RollBack;
    }
    let mut world = World::new(nodes);
    world.run_until(20, |w| w.rollout.state == RolloutState::Halted);
    assert_eq!(world.rollout.wave, 0, "halted at the canary");
    let ordered: u32 = world.sims.iter().map(|s| s.orders).sum();
    assert_eq!(ordered, 2, "nothing past the canary was told");
    let halted = world.rollout.halted.clone().unwrap();
    assert_eq!(halted, "2 of 2 nodes tried failed or rolled back, more than 5%");
    assert_eq!(world.rollout.halted_code, Some(FailureCode::TooManyFailed));
    // Held while halted.
    for _ in 0..20 {
        world.tick();
    }
    assert_eq!(world.sims.iter().map(|s| s.orders).sum::<u32>(), 2);
}

#[test]
fn the_breaker_trips_mid_wave_past_five_percent() {
    let mut nodes = sims(300);
    let waves = plan(&nodes.iter().map(|s| &s.view).collect::<Vec<_>>());
    // Every eighth node of the 25% wave rolls back: 12.5% of that wave.
    let mut bad = 0;
    for sim in &mut nodes {
        if waves[&sim.view.id] == 2 && bad % 8 == 0 {
            sim.does = Does::RollBack;
        }
        if waves[&sim.view.id] == 2 {
            bad += 1;
        }
    }
    let mut world = World::new(nodes);
    world.run_until(60, |w| w.rollout.state == RolloutState::Halted);
    assert_eq!(world.rollout.wave, 2);
    let c = world.rollout.counts;
    assert!(c.failed + c.rolled_back > 0);
    assert!(world.sims.iter().filter(|s| waves[&s.view.id] == 3).all(|s| s.orders == 0), "the last wave was never told");

    // Held while halted; the updates under way finish.
    for _ in 0..5 {
        world.tick();
    }
    assert_eq!(world.rollout.state, RolloutState::Halted);
    let bad: Vec<String> = world.book.nodes.iter().filter(|(_, e)| e.state == NodeUpdateState::RolledBack).map(|(id, _)| id.clone()).collect();
    assert!(!bad.is_empty());

    // The member looked, fixed what was wrong on those machines, and
    // resumed: the nodes that rolled back are tried again, the breaker
    // counts their new tries, and the rollout goes on to the end.
    for sim in world.sims.iter_mut() {
        sim.does = Does::Update;
    }
    world.resume();
    world.tick();
    assert_eq!(world.rollout.state, RolloutState::Rolling, "a resume is not undone by the failures before it");
    assert!(bad.iter().all(|id| world.book.nodes[id].state == NodeUpdateState::Staging), "told again");
    world.run_until(60, |w| w.hub_due > 0);
    assert_eq!(world.rollout.wave, HUB_WAVE);
    assert!(world.sims.iter().all(|s| s.view.version == TO), "every node updated");
    assert!(bad.iter().all(|id| world.sims.iter().find(|s| &s.view.id == id).unwrap().orders == 2));
}

#[test]
fn a_resume_that_fails_again_halts_again() {
    let mut nodes = sims(10);
    for sim in &mut nodes {
        sim.does = Does::RollBack;
    }
    let mut world = World::new(nodes);
    world.run_until(20, |w| w.rollout.state == RolloutState::Halted);
    assert_eq!(world.orders(), 1, "the canary alone");
    world.resume();
    world.run_until(20, |w| w.rollout.state == RolloutState::Halted);
    assert_eq!(world.orders(), 2, "the canary was tried once more, and nothing past it");
    assert_eq!(world.rollout.wave, 0);
}

#[test]
fn a_node_that_never_comes_back_fails_at_the_deadline_and_a_pause_holds() {
    let mut nodes = sims(10);
    let waves = plan(&nodes.iter().map(|s| &s.view).collect::<Vec<_>>());
    let canary = waves.iter().find(|(_, w)| **w == 0).unwrap().0.clone();
    nodes.iter_mut().find(|s| s.view.id == canary).unwrap().does = Does::Silent;
    let mut world = World::new(nodes);
    for _ in 0..30 {
        world.tick();
    }
    assert!(matches!(world.book.nodes[&canary].state, NodeUpdateState::Staging | NodeUpdateState::Swapping), "still updating before the deadline");
    world.now += DEADLINE;
    world.tick();
    assert_eq!(world.book.nodes[&canary].state, NodeUpdateState::Failed);
    assert_eq!(world.book.nodes[&canary].code, Some(FailureCode::TimedOut));
    // One of one tried failed: halted.
    assert_eq!(world.rollout.state, RolloutState::Halted);

    // Paused by the member after a resume: no orders while paused.
    world.rollout.state = RolloutState::Paused;
    world.rollout.halted = None;
    let before: u32 = world.sims.iter().map(|s| s.orders).sum();
    for _ in 0..10 {
        world.tick();
    }
    assert_eq!(world.sims.iter().map(|s| s.orders).sum::<u32>(), before);
    assert_eq!(world.rollout.state, RolloutState::Paused);
}

/// A node away when its wave comes is queued, the wave goes on without
/// it, and it is told when it is back.
#[test]
fn a_node_away_is_queued_and_caught_up_when_back() {
    let mut nodes = sims(20);
    let waves = plan(&nodes.iter().map(|s| &s.view).collect::<Vec<_>>());
    let in_ten: Vec<String> = waves.iter().filter(|(_, w)| **w == 1).map(|(id, _)| id.clone()).collect();
    let away = in_ten[0].clone();
    let sim = nodes.iter_mut().find(|s| s.view.id == away).unwrap();
    sim.view.connected = false;
    // Back only once the rollout is done; the hub is not in this one.
    sim.away_until = Some(Away::Done);
    let mut world = World::new(nodes);
    world.rollout.include_hub = false;
    world.run_until(60, |w| w.rollout.state == RolloutState::Done);
    assert_eq!(world.book.nodes[&away].state, NodeUpdateState::QueuedOffline, "the waves went on without it");
    assert_eq!(world.rollout.counts.queued_offline, 1);
    world.run_until(60, |w| w.sims.iter().find(|s| s.view.id == away).unwrap().view.version == TO);
    assert_eq!(world.log.iter().filter(|(id, _)| id == &away).count(), 1, "told once, when it was back");
}

#[test]
fn a_canary_is_one_node_below_fifty() {
    assert_eq!(wave_sizes(49)[0], 1);
    assert_eq!(wave_sizes(50)[0], 2);
    let views: Vec<NodeView> = (0..10).map(node).collect();
    let mut views_away = views.clone();
    // The canary is a node that is there.
    views_away[0].connected = false;
    let waves = plan(&views_away.iter().collect::<Vec<_>>());
    assert_ne!(waves["n0000"], 0);
}

/// A node draining its running work says so now and then: each word puts
/// its deadline off, and it fails only when nothing is heard for a whole
/// deadline.
#[test]
fn each_word_of_progress_puts_the_deadline_off() {
    let mut nodes = sims(3);
    let waves = plan(&nodes.iter().map(|s| &s.view).collect::<Vec<_>>());
    let canary = waves.iter().find(|(_, w)| **w == 0).unwrap().0.clone();
    nodes.iter_mut().find(|s| s.view.id == canary).unwrap().does = Does::Silent;
    let mut world = World::new(nodes);
    world.tick();
    let order = world.book.nodes[&canary].ordered.clone().unwrap().1;
    // Most of a deadline later, it says it is draining.
    world.now += DEADLINE - 60_000;
    world.sims.iter_mut().find(|s| s.view.id == canary).unwrap().view.report = Some(UpdateReport { id: order.clone(), version: TO.into(), state: NodeUpdateState::Draining, error: None, code: None, progress: None });
    world.tick();
    assert_eq!(world.book.nodes[&canary].state, NodeUpdateState::Draining);
    assert_eq!(world.rollout.counts.updating, 1, "draining is updating");
    // Past the first deadline, but not a whole one since it said so.
    world.now += 120_000;
    world.tick();
    assert_eq!(world.book.nodes[&canary].state, NodeUpdateState::Draining);
    world.now += DEADLINE;
    world.tick();
    assert_eq!(world.book.nodes[&canary].code, Some(FailureCode::TimedOut));
}

fn pinned() -> Pinned {
    Pinned {
        version: TO.into(),
        manifest: String::new(),
        signatures: Vec::new(),
        sha256: String::new(),
        min_node_version: "0.1.0".into(),
        interrupts_threads: None,
        node_version: String::new(),
        protocol: (2, 4),
        platforms: vec![("linux".into(), "x86_64".into()), ("macos".into(), "aarch64".into())],
        node_release: None,
    }
}

/// Nodes the release leaves out (no build for their system, older than
/// the oldest it takes, frames it does not speak) and nodes past the
/// target already are never told, and never halt the rollout.
#[test]
fn nodes_the_release_leaves_out_are_skipped_and_never_halt_it() {
    let mut nodes = sims(40);
    for sim in &mut nodes[0..3] {
        sim.view.os = "windows".into();
    }
    for sim in &mut nodes[3..5] {
        sim.view.version = "0.0.9".into();
    }
    for sim in &mut nodes[5..7] {
        sim.view.protocol = 1;
    }
    for sim in &mut nodes[7..9] {
        sim.view.version = "0.3.0".into();
    }
    let mut world = World::new(nodes);
    world.book.pinned = Some(pinned());
    world.rollout.include_hub = false;
    world.run_until(100, |w| w.rollout.state == RolloutState::Done);
    let code = |i: usize| world.book.nodes[&format!("n{i:04}")].code;
    let state = |i: usize| world.book.nodes[&format!("n{i:04}")].state;
    assert!((0..3).all(|i| state(i) == NodeUpdateState::Skipped && code(i) == Some(FailureCode::NoArtifact)));
    assert!((3..7).all(|i| state(i) == NodeUpdateState::Skipped && code(i) == Some(FailureCode::Incompatible)));
    assert!((7..9).all(|i| state(i) == NodeUpdateState::Current), "a node past the target is never told to go back");
    assert!(world.sims[0..9].iter().all(|s| s.orders == 0));
    assert!(world.sims[9..].iter().all(|s| s.view.version == TO));
    assert_eq!(world.rollout.counts.failed + world.rollout.counts.rolled_back, 0);
    assert_eq!(world.rollout.counts.skipped, 7);
}

/// A hub the desktop app runs is the app's to update: the rollout is done
/// without it, and never halts for it.
#[test]
fn a_hub_the_desktop_app_runs_is_skipped_and_the_rollout_finishes() {
    let mut world = World::new(sims(5));
    world.desktop_managed = true;
    world.run_until(60, |w| w.rollout.state == RolloutState::Done);
    assert_eq!(world.hub_due, 0, "the hub is never told");
    assert_eq!(world.book.hub.state, NodeUpdateState::Skipped);
    assert_eq!(world.book.hub.code, Some(FailureCode::DesktopManaged));
    assert_eq!(world.rollout.wave, HUB_WAVE);
}

/// A hub no watchdog runs (`pill-hub run` by hand) cannot swap itself: its
/// wave is skipped and the rollout finishes, never halting.
#[test]
fn a_hub_no_watchdog_runs_is_skipped_and_the_rollout_finishes() {
    let mut world = World::new(sims(5));
    world.no_watchdog = true;
    world.run_until(60, |w| w.rollout.state == RolloutState::Done);
    assert_eq!(world.hub_due, 0, "the hub is never told");
    assert_eq!(world.book.hub.state, NodeUpdateState::Skipped);
    assert_eq!(world.book.hub.code, Some(FailureCode::NoWatchdog));
    assert!(!world.book.hub.halted);
    assert_eq!(world.rollout.wave, HUB_WAVE);
    assert!(world.sims.iter().all(|s| s.view.version == TO), "every node updated");
}

/// A rollout an older hub halted on its own hub's update (no watchdog then
/// failed it) finishes on the member's resume: the hub is skipped, not
/// tried and halted again.
#[test]
fn a_rollout_halted_on_a_hub_with_no_watchdog_finishes_on_resume() {
    let mut world = World::new(sims(5));
    world.run_until(60, |w| w.hub_due > 0);
    world.book.hub = pill_hub::fleet::HubEntry { state: NodeUpdateState::Failed, code: Some(FailureCode::Unsupported), at: world.now, halted: false, progress: None };
    world.run_until(5, |w| w.rollout.state == RolloutState::Halted);
    world.no_watchdog = true;
    world.resume();
    world.run_until(10, |w| w.rollout.state == RolloutState::Done);
    assert_eq!(world.book.hub.state, NodeUpdateState::Skipped);
    assert_eq!(world.book.hub.code, Some(FailureCode::NoWatchdog));
    assert_eq!(world.rollout.halted, None);
}

/// A hub update nothing is heard of fails at the deadline and halts the
/// rollout; a resume tries it again.
#[test]
fn a_hub_update_never_heard_of_fails_at_the_deadline_and_a_resume_tries_again() {
    let mut world = World::new(sims(5));
    world.run_until(60, |w| w.hub_due > 0);
    assert_eq!(world.book.hub.state, NodeUpdateState::Staging);
    world.now += DEADLINE;
    world.tick();
    assert_eq!(world.rollout.state, RolloutState::Halted);
    assert_eq!(world.book.hub.code, Some(FailureCode::TimedOut));
    assert_eq!(world.rollout.halted_code, Some(FailureCode::TimedOut));
    assert_eq!(world.rollout.halted.as_deref(), Some("The hub's update did not finish"));
    world.resume();
    world.tick();
    assert_eq!(world.hub_due, 2, "tried again");
    assert_eq!(world.rollout.state, RolloutState::Rolling);
    world.hub_running = TO.into();
    world.run_until(5, |w| w.rollout.state == RolloutState::Done);
}

/// A rollout of the same version started again is planned again, and
/// counts nothing of the one before.
#[test]
fn a_rollout_started_again_is_planned_again() {
    let mut nodes = sims(5);
    nodes[4].does = Does::RollBack;
    let mut world = World::new(nodes);
    world.rollout.include_hub = false;
    world.book.pinned = Some(pinned());
    world.run_until(60, |w| w.rollout.state == RolloutState::Halted);
    let before = world.book.clone();
    assert!(before.nodes.values().any(|e| e.state == NodeUpdateState::RolledBack));
    // Cancelled, then started again.
    world.sims[4].does = Does::Update;
    world.rollout = FleetRollout { started_at: world.now, ..rollout() };
    world.rollout.include_hub = false;
    world.tick();
    assert_eq!(world.book.started_at, world.rollout.started_at);
    assert!(world.book.nodes.values().all(|e| e.state != NodeUpdateState::RolledBack));
    assert_eq!(world.book.pinned, Some(pinned()), "the same version keeps its pin");
    world.run_until(60, |w| w.rollout.state == RolloutState::Done);
    assert_eq!(world.rollout.wave, LAST_NODE_WAVE);
}

/// [B105 follow-up] A node revoked while it updates, and one revoked while
/// its wave is still to come, settle `skipped`: the wave the first held
/// open goes on, the breaker never counts either, and the rollout ends.
#[test]
fn a_node_revoked_mid_update_is_skipped_and_the_rollout_finishes_without_halting() {
    let mut nodes = sims(20);
    let waves = plan(&nodes.iter().map(|s| &s.view).collect::<Vec<_>>());
    let stuck = waves.iter().find(|(_, w)| **w == 1).unwrap().0.clone();
    let later = waves.iter().find(|(_, w)| **w == 3).unwrap().0.clone();
    // It never answers: left as it is, it would fail at the deadline and
    // halt the rollout (one of three tried).
    nodes.iter_mut().find(|s| s.view.id == stuck).unwrap().does = Does::Silent;
    let mut world = World::new(nodes);
    world.rollout.include_hub = false;
    world.run_until(30, |w| w.book.nodes.get(&stuck).is_some_and(|e| e.state == NodeUpdateState::Staging));
    assert_eq!(world.book.nodes[&later].state, NodeUpdateState::Waiting);

    // Both revoked: gone from the record's nodes.
    world.sims.retain(|s| s.view.id != stuck && s.view.id != later);
    world.tick();
    assert_eq!(world.book.nodes[&stuck].state, NodeUpdateState::Skipped);
    assert_eq!(world.book.nodes[&later].state, NodeUpdateState::Skipped);
    world.run_until(60, |w| w.rollout.state != RolloutState::Rolling);
    assert_eq!(world.rollout.state, RolloutState::Done, "{:?}", world.rollout.halted);
    let c = world.rollout.counts;
    assert_eq!(c, FleetCounts { nodes: 18, done: 18, skipped: 2, ..FleetCounts::default() });
    assert!(world.sims.iter().all(|s| s.view.version == TO), "every node left updated");
}

/// A fleet of both release channels, rolling out a release of `channel`:
/// the nodes of the other channel are skipped (never ordered, never counted
/// by the breaker), those of `channel` are done, and it never halts.
fn mixed_fleet_rolls_out(channel: &str, other: &str) {
    let mut nodes = sims(20);
    // Most of the fleet is on the other channel, so the canary is one of
    // them whatever the plan picks.
    for (i, sim) in nodes.iter_mut().enumerate() {
        sim.view.channel = if i % 5 == 0 { channel.into() } else { other.into() };
    }
    let mut world = World::new(nodes);
    world.rollout.channel = channel.into();
    world.rollout.include_hub = false;
    for _ in 0..200 {
        world.tick();
        assert_ne!(world.rollout.state, RolloutState::Halted, "{:?}", world.rollout.halted);
        if world.rollout.state == RolloutState::Done {
            break;
        }
    }
    assert_eq!(world.rollout.state, RolloutState::Done, "{:?}", world.rollout.counts);
    for sim in &world.sims {
        let entry = &world.book.nodes[&sim.view.id];
        if sim.view.channel == channel {
            assert_eq!((entry.state, sim.orders), (NodeUpdateState::Done, 1), "{}: {entry:?}", sim.view.id);
        } else {
            assert_eq!((entry.state, entry.code, sim.orders), (NodeUpdateState::Skipped, Some(FailureCode::DifferentChannel), 0), "{}: {entry:?}", sim.view.id);
        }
    }
    assert_eq!(world.rollout.counts.skipped, 16);
    assert_eq!((world.rollout.counts.failed, world.rollout.counts.rolled_back), (0, 0));
}

#[test]
fn a_redpill_rollout_skips_the_stable_nodes_and_never_halts_for_them() {
    mixed_fleet_rolls_out("redpill", "stable");
}

#[test]
fn a_stable_rollout_skips_the_redpill_nodes_and_never_halts_for_them() {
    mixed_fleet_rolls_out("stable", "redpill");
}

// ---------------------------------------------------------------------------
// A release that is the hub's alone
// ---------------------------------------------------------------------------

/// A release whose manifest says it does not interrupt threads, carrying
/// forward the node change the fleet already runs.
fn hub_only_pin() -> Pinned {
    Pinned { interrupts_threads: Some(false), node_version: FROM.into(), ..pinned() }
}

fn manifest(interrupts_threads: Option<bool>, node_version: &str) -> pill_release::Manifest {
    pill_release::Manifest {
        schema: 1,
        channel: "stable".into(),
        version: TO.into(),
        manifest_seq: 2,
        published_at: 1,
        expires_at: 2,
        root_version: 1,
        commit: String::new(),
        protocol_range: pill_release::manifest::ProtocolRange { min: 2, max: 4 },
        min_node_version: "0.1.0".into(),
        min_native_version: None,
        schema_version: 0,
        notes: String::new(),
        interrupts_threads,
        node_version: node_version.into(),
        artifacts: Vec::new(),
    }
}

const HUB_ALONE: UpdateScope = UpdateScope { updates_nodes: false, interrupts_threads: false };
const EVERYWHERE: UpdateScope = UpdateScope { updates_nodes: true, interrupts_threads: true };

/// A fleet with a sandbox's node, one that cannot update itself and one
/// on the other channel: the kinds a node-updating rollout marks skipped.
fn mixed_sims() -> Vec<Sim> {
    let mut nodes = sims(12);
    nodes[0].view.sandbox = true;
    nodes[1].view.capable = false;
    nodes[2].view.channel = "redpill".into();
    nodes[3].view.connected = false;
    nodes
}

#[test]
fn a_hub_only_release_says_so_and_a_legacy_or_interrupting_one_updates_the_nodes() {
    let views: Vec<NodeView> = mixed_sims().into_iter().map(|s| s.view).collect();
    assert_eq!(update_scope(&manifest(Some(false), FROM), None, FROM, "stable", &views, Some("local"), false), HUB_ALONE);
    // Saying nothing of node_version: still the hub's alone.
    assert_eq!(update_scope(&manifest(Some(false), ""), None, FROM, "stable", &views, Some("local"), false), HUB_ALONE);
    assert_eq!(update_scope(&manifest(Some(true), FROM), None, FROM, "stable", &views, Some("local"), false), EVERYWHERE);
    // A manifest from before the field is read as interrupting.
    assert_eq!(update_scope(&manifest(None, ""), None, FROM, "stable", &views, Some("local"), false), EVERYWHERE);
}

#[test]
fn a_hub_only_release_that_jumps_a_node_change_updates_the_nodes() {
    let views: Vec<NodeView> = sims(3).into_iter().map(|s| s.view).collect();
    // 0.1.0 -> 0.2.0, where 0.1.5 changed the nodes: the hub jumps it.
    assert_eq!(update_scope(&manifest(Some(false), "0.1.5"), None, FROM, "stable", &views, None, false), EVERYWHERE);
    // A hub already at the node change, with nodes behind it: theirs too.
    assert_eq!(update_scope(&manifest(Some(false), "0.1.5"), None, "0.1.5", "stable", &views, None, false), EVERYWHERE);
    // Hub and nodes at it already: the hub's alone.
    let caught_up: Vec<NodeView> = views.iter().cloned().map(|v| NodeView { version: "0.1.5".into(), ..v }).collect();
    assert_eq!(update_scope(&manifest(Some(false), "0.1.5"), None, "0.1.5", "stable", &caught_up, None, false), HUB_ALONE);
}

#[test]
fn a_hub_only_release_still_updates_the_nodes_when_a_connected_one_is_behind() {
    // The fleet at the node change 0.1.5 the release carries forward, but one.
    let fleet = || -> Vec<NodeView> {
        let mut views: Vec<NodeView> = sims(4).into_iter().map(|s| NodeView { version: "0.1.5".into(), ..s.view }).collect();
        views[2].version = FROM.into();
        views
    };
    let scope = |views: &[NodeView]| update_scope(&manifest(Some(false), "0.1.5"), None, "0.1.5", "stable", views, Some("local"), false);
    assert_eq!(scope(&fleet()), EVERYWHERE);
    // Behind, but away, a sandbox's, the hub's own, or on another channel: the hub's alone.
    let changes: [fn(&mut NodeView); 4] = [|v| v.connected = false, |v| v.sandbox = true, |v| v.id = "local".into(), |v| v.channel = "redpill".into()];
    for change in changes {
        let mut views = fleet();
        change(&mut views[2]);
        assert_eq!(scope(&views), HUB_ALONE, "{:?}", views[2]);
    }
}

/// A machine the release would only skip is no reason to update the nodes
/// or interrupt threads: no build for its system, older than the oldest
/// node the release takes, or speaking frames it does not.
#[test]
fn a_machine_the_release_would_only_skip_leaves_a_hub_only_release_the_hubs_alone() {
    let m = pill_release::Manifest {
        min_node_version: "0.0.9".into(),
        artifacts: vec![pill_release::manifest::Artifact {
            name: "pill-v0.2.0-linux-x86_64.tar.gz".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            kind: "cli".into(),
            sha256: String::new(),
            size: 0,
            url: String::new(),
            mirrors: Vec::new(),
        }],
        ..manifest(Some(false), FROM)
    };
    // Behind the node change the release carries forward, 0.1.0, and taken by it.
    let fleet = || -> Vec<NodeView> {
        let mut views: Vec<NodeView> = sims(4).into_iter().map(|s| s.view).collect();
        views[2].version = "0.0.95".into();
        views
    };
    assert_eq!(update_scope(&m, None, FROM, "stable", &fleet(), None, false), EVERYWHERE);
    let changes: [fn(&mut NodeView); 3] = [|v| v.os = "windows".into(), |v| v.version = "0.0.5".into(), |v| v.protocol = 1];
    for change in changes {
        let mut views = fleet();
        change(&mut views[2]);
        assert_eq!(update_scope(&m, None, FROM, "stable", &views, None, false), HUB_ALONE, "{:?}", views[2]);
    }
}

/// The hub swapping itself for a hub-only release leaves the node on its
/// own machine running (HC-R1): no thread is interrupted. Only a connected
/// local node behind the release's `node_version` (an adopted node kept
/// from an earlier restart, on an older build) is stopped for the swap,
/// cutting its turns. One the desktop app runs, or no `pill-watchdog` runs,
/// never swaps itself; one with no node of its own connected cuts nothing.
#[test]
fn a_hub_only_release_interrupts_the_threads_of_the_hubs_own_node_only_when_it_is_behind() {
    let mut views: Vec<NodeView> = sims(3).into_iter().map(|s| s.view).collect();
    views[0].id = "local".into();
    let m = manifest(Some(false), FROM);
    let local_only = UpdateScope { updates_nodes: false, interrupts_threads: true };
    assert_eq!(update_scope(&m, None, FROM, "stable", &views, Some("local"), true), HUB_ALONE, "its node runs on through the swap");
    assert!(swap_keeps_local_node(&m, FROM, &views, Some("local")));
    // Its node runs an older build than the release asks: stopped for the swap.
    views[0].version = "0.0.9".into();
    assert!(!swap_keeps_local_node(&m, FROM, &views, Some("local")));
    assert_eq!(update_scope(&m, None, FROM, "stable", &views, Some("local"), true), local_only);
    assert_eq!(update_scope(&m, None, FROM, "stable", &views, Some("local"), false), HUB_ALONE, "the hub never swaps itself");
    assert_eq!(update_scope(&m, None, FROM, "stable", &views, None, true), HUB_ALONE, "no node of its own");
    views[0].connected = false;
    assert_eq!(update_scope(&m, None, FROM, "stable", &views, Some("local"), true), HUB_ALONE, "its node is away");
    assert!(swap_keeps_local_node(&m, FROM, &views, Some("local")), "an away node is not held back for");
    // A release with no node build named asks nothing of its node.
    views[0].connected = true;
    assert!(swap_keeps_local_node(&manifest(Some(false), ""), FROM, &views, Some("local")));
    // An interrupting release interrupts either way, and its swap stops the node.
    assert_eq!(update_scope(&manifest(Some(true), FROM), None, FROM, "stable", &views, Some("local"), false), EVERYWHERE);
    assert!(!swap_keeps_local_node(&manifest(Some(true), FROM), FROM, &views, Some("local")));
    assert!(!swap_keeps_local_node(&manifest(None, FROM), FROM, &views, Some("local")), "one that does not say interrupts");
    // A hub that jumps a node change: not the hub's alone.
    assert!(!swap_keeps_local_node(&manifest(Some(false), "0.1.5"), FROM, &views, Some("local")));
}

/// The hub's alone: no machine is planned, told, or marked skipped or
/// incompatible, and the hub's own turn comes at once.
#[test]
fn a_hub_only_rollout_leaves_every_machine_untouched_and_goes_straight_to_the_hub() {
    let mut world = World::new(mixed_sims());
    world.book.pinned = Some(hub_only_pin());
    world.tick();
    assert_eq!(world.hub_due, 1, "the hub's turn came on the first step");
    assert_eq!(world.rollout.wave, HUB_WAVE);
    assert!(world.book.nodes.is_empty(), "{:?}", world.book.nodes);
    assert_eq!(world.rollout.counts, FleetCounts::default());
    assert_eq!(world.orders(), 0);
    world.hub_running = TO.into();
    world.run_until(5, |w| w.rollout.state == RolloutState::Done);
    assert!(world.book.nodes.is_empty());
    assert_eq!(world.rollout.counts, FleetCounts::default());
    assert!(world.sims.iter().all(|s| s.orders == 0 && s.view.version == FROM));
    // The machine that was away comes back: still left alone.
    world.sims[3].view.connected = true;
    world.tick();
    assert!(world.book.nodes.is_empty());
    assert_eq!(world.orders(), 0);
}

/// Planned before the release was had (it could not be fetched yet): the
/// machines it leaves out are taken out again once it is, never told.
#[test]
fn a_hub_only_rollout_planned_before_its_release_was_had_drops_the_machines() {
    let mut nodes = sims(12);
    nodes[5].view.channel = "redpill".into();
    nodes[6].view.sandbox = true;
    let mut world = World::new(nodes);
    world.rollout.include_hub = false;
    world.tick();
    // Planned as any rollout: the canary told already.
    let told: Vec<String> = world.book.nodes.iter().filter(|(_, e)| e.tried).map(|(id, _)| id.clone()).collect();
    assert_eq!(told, vec!["n0000".to_owned()]);
    assert_eq!(world.book.nodes.len(), 12);
    world.book.pinned = Some(hub_only_pin());
    world.run_until(60, |w| w.rollout.state == RolloutState::Done);
    let left: Vec<&String> = world.book.nodes.keys().collect();
    assert_eq!(left, told.iter().collect::<Vec<_>>(), "only the machine told before stays");
    assert_eq!(world.rollout.counts.skipped, 0);
    assert!(world.book.nodes.values().all(|e| e.code.is_none()), "{:?}", world.book.nodes);
}

/// A machine behind what the release asks (a node too old for it) is still
/// updated in a hub-only rollout; the rest are left alone.
#[test]
fn a_hub_only_rollout_updates_a_machine_that_is_behind_and_no_other() {
    let mut nodes = sims(6);
    // Behind the node change the release carries forward.
    let pin = Pinned { node_version: "0.1.5".into(), ..hub_only_pin() };
    for sim in &mut nodes[1..] {
        sim.view.version = "0.1.5".into();
    }
    let mut world = World::new(nodes);
    world.hub_running = "0.1.5".into();
    world.book.pinned = Some(pin);
    world.rollout.include_hub = false;
    world.run_until(60, |w| w.rollout.state == RolloutState::Done);
    assert_eq!(world.book.nodes.len(), 1, "{:?}", world.book.nodes);
    assert_eq!(world.book.nodes["n0000"].state, NodeUpdateState::Done);
    assert_eq!(world.sims[0].orders, 1);
    assert!(world.sims[1..].iter().all(|s| s.orders == 0 && s.view.version == "0.1.5"));
    assert_eq!(world.rollout.counts.nodes, 1);
}

/// One away and behind when a hub-only rollout finished is caught up when
/// it is back.
#[test]
fn a_machine_back_behind_after_a_hub_only_rollout_is_caught_up() {
    let mut nodes = sims(4);
    nodes[2].view.version = "0.0.9".into();
    nodes[2].away_until = Some(Away::Done);
    let mut world = World::new(nodes);
    // Behind the node change, 0.1.0, though the release takes it.
    world.book.pinned = Some(Pinned { min_node_version: "0.0.5".into(), ..hub_only_pin() });
    world.hub_running = TO.into();
    world.run_until(10, |w| w.rollout.state == RolloutState::Done);
    // Away: queued for when it is back, the rest never planned.
    assert_eq!(world.book.nodes.keys().collect::<Vec<_>>(), vec!["n0002"]);
    assert_eq!(world.rollout.counts.queued_offline, 1);
    world.run_until(10, |w| w.sims[2].view.version == TO);
    assert_eq!(world.sims[2].orders, 1);
    assert!(world.sims.iter().enumerate().filter(|(i, _)| *i != 2).all(|(_, s)| s.orders == 0));
}

/// A node-updating rollout says a machine on the other track is on another
/// track, never that it is incompatible.
#[test]
fn a_machine_on_another_track_is_said_to_be_so() {
    let mut nodes = sims(3);
    nodes[1].view.channel = "redpill".into();
    let mut world = World::new(nodes);
    world.book.pinned = Some(Pinned { interrupts_threads: Some(true), ..pinned() });
    world.rollout.include_hub = false;
    world.run_until(60, |w| w.rollout.state == RolloutState::Done);
    assert_eq!(world.book.nodes["n0001"].state, NodeUpdateState::Skipped);
    assert_eq!(world.book.nodes["n0001"].code, Some(FailureCode::DifferentChannel));
    assert_eq!(world.sims[1].orders, 0);
}

/// A legacy manifest (no `interrupts_threads`) rolls out to every machine.
#[test]
fn a_legacy_release_rolls_out_to_every_machine() {
    let mut world = World::new(sims(5));
    world.book.pinned = Some(pinned());
    world.rollout.include_hub = false;
    world.run_until(60, |w| w.rollout.state == RolloutState::Done);
    assert_eq!(world.rollout.counts.nodes, 5);
    assert!(world.sims.iter().all(|s| s.orders == 1 && s.view.version == TO));
}

/// A hub-only rollout never enrolls a machine the release would only skip
/// (no build for its system, frames it does not speak), though it is
/// behind the node change: it is never told, nor marked skipped.
#[test]
fn a_hub_only_rollout_never_enrolls_a_machine_it_would_only_skip() {
    let mut nodes = sims(5);
    for sim in &mut nodes[2..] {
        sim.view.version = "0.1.5".into();
    }
    // Behind 0.1.5, but no build for its system.
    nodes[0].view.os = "windows".into();
    // Behind 0.1.5, but speaking frames the release does not.
    nodes[1].view.protocol = 1;
    let mut world = World::new(nodes);
    world.hub_running = "0.1.5".into();
    world.book.pinned = Some(Pinned { node_version: "0.1.5".into(), ..hub_only_pin() });
    world.tick();
    assert!(world.book.nodes.is_empty(), "{:?}", world.book.nodes);
    assert_eq!(world.rollout.wave, HUB_WAVE, "the hub's turn came on the first step");
    world.hub_running = TO.into();
    world.run_until(5, |w| w.rollout.state == RolloutState::Done);
    assert!(world.book.nodes.is_empty());
    assert_eq!(world.rollout.counts, FleetCounts::default());
    assert_eq!(world.orders(), 0);
}

/// Sims with ids `fleet.status` can name (`nod_…`).
fn named(mut nodes: Vec<Sim>) -> Vec<Sim> {
    for (i, sim) in nodes.iter_mut().enumerate() {
        sim.view.id = format!("nod_01JD{i:022}");
    }
    nodes
}

/// The machines `fleet.status` lists keep their versions through a hub-only
/// rollout and after it: each one the rollout leaves out shows as running
/// what it needs (a sandbox's as skipped, saying why), never the hub's own
/// node, and only those the asker sees.
#[test]
fn the_machines_a_hub_only_rollout_leaves_out_are_still_listed_with_their_versions() {
    let mut nodes = named(mixed_sims());
    let mut local = node(99);
    local.id = "local".into();
    nodes.push(Sim { view: local, does: Does::Update, away_until: None, holding: None, orders: 0, ordered_in_wave: None });
    let mut world = World::new(nodes);
    world.book.pinned = Some(hub_only_pin());
    world.tick();
    assert!(world.book.nodes.is_empty());
    let check = |world: &World| {
        let views = world.views();
        let listed = status_nodes(Some(&world.book), &views, Some("local"), |_, _| true, None);
        assert_eq!(listed.len(), 12, "every machine but the hub's own: {listed:?}");
        for n in &listed {
            let view = views.iter().find(|v| v.id == n.node.as_str()).unwrap();
            assert_eq!(n.version, view.version, "its version is shown");
            if view.sandbox {
                assert_eq!((n.state, n.code), (NodeUpdateState::Skipped, Some(FailureCode::Sandbox)));
            } else {
                assert_eq!((n.state, n.code), (NodeUpdateState::Current, None));
            }
        }
        // A thread never sees a sandbox's node; a filter on state holds.
        assert_eq!(status_nodes(Some(&world.book), &views, Some("local"), |_, sandbox| !sandbox, None).len(), 11);
        assert_eq!(status_nodes(Some(&world.book), &views, Some("local"), |_, _| true, Some(NodeUpdateState::Skipped)).len(), 1);
    };
    // During the rollout, while the hub's turn has come.
    check(&world);
    world.hub_running = TO.into();
    world.run_until(5, |w| w.rollout.state == RolloutState::Done);
    // After it.
    check(&world);
    // With no rollout, the same.
    assert_eq!(status_nodes(None, &world.views(), Some("local"), |_, _| true, None).len(), 12);
}

/// A hub-only rollout that enrolled a machine lists it from its book, and
/// the rest as they are now.
#[test]
fn a_hub_only_rollout_lists_the_machine_it_updates_from_its_book() {
    let mut nodes = named(sims(4));
    for sim in &mut nodes[1..] {
        sim.view.version = "0.1.5".into();
    }
    let first = nodes[0].view.id.clone();
    let mut world = World::new(nodes);
    world.hub_running = "0.1.5".into();
    world.book.pinned = Some(Pinned { node_version: "0.1.5".into(), ..hub_only_pin() });
    world.rollout.include_hub = false;
    world.tick();
    assert_eq!(world.book.nodes.keys().collect::<Vec<_>>(), vec![&first]);
    let views = world.views();
    let listed = status_nodes(Some(&world.book), &views, Some("local"), |_, _| true, None);
    assert_eq!(listed.len(), 4);
    assert_eq!(listed.iter().find(|n| n.node.as_str() == first).unwrap().state, NodeUpdateState::Staging);
    assert!(listed.iter().filter(|n| n.node.as_str() != first).all(|n| n.state == NodeUpdateState::Current && n.version == "0.1.5"));
}

// ---------------------------------------------------------------------------
// A hub-only release naming an older node build (the `.13` → `.15` jump)
// ---------------------------------------------------------------------------

const R13: &str = "0.1.1-redpill.13";
const R14: &str = "0.1.1-redpill.14";
const R15: &str = "0.1.1-redpill.15";

fn linux() -> (String, String) {
    ("linux".into(), "x86_64".into())
}

fn mac() -> (String, String) {
    ("macos".into(), "aarch64".into())
}

/// `.14`, the node build: macOS and Linux.
fn node_build() -> PinnedNode {
    PinnedNode { version: R14.into(), manifest: String::new(), signatures: Vec::new(), sha256: String::new(), min_node_version: "0.1.0".into(), protocol: (2, 4), platforms: vec![linux(), mac()] }
}

/// `.15`: the hub's alone, Linux alone, naming `.14` as its node build,
/// pinned with it.
fn jump_pin() -> Pinned {
    Pinned { version: R15.into(), interrupts_threads: Some(false), node_version: R14.into(), platforms: vec![linux()], node_release: Some(node_build()), ..pinned() }
}

/// A redpill fleet on `.13`: a Linux machine, a Mac, and a Mac away until
/// the rollout is done.
fn redpill_fleet() -> World {
    let mut nodes = named(sims(3));
    for sim in &mut nodes {
        sim.view.version = R13.into();
        sim.view.channel = "redpill".into();
    }
    for sim in &mut nodes[1..] {
        sim.view.os = "macos".into();
        sim.view.arch = "aarch64".into();
    }
    nodes[2].away_until = Some(Away::Done);
    let mut world = World::new(nodes);
    world.rollout.channel = "redpill".into();
    world.rollout.target_version = R15.into();
    world.hub_running = R13.into();
    world.node_to = R14.into();
    world
}

fn jump_manifest(version: &str, node_version: &str, platforms: &[(String, String)]) -> pill_release::Manifest {
    pill_release::Manifest {
        channel: "redpill".into(),
        version: version.into(),
        artifacts: platforms
            .iter()
            .map(|(os, arch)| pill_release::manifest::Artifact {
                name: format!("pill-v{version}-{os}-{arch}.tar.gz"),
                os: os.clone(),
                arch: arch.clone(),
                kind: "cli".into(),
                sha256: String::new(),
                size: 0,
                url: String::new(),
                mirrors: Vec::new(),
            })
            .collect(),
        ..manifest(Some(false), node_version)
    }
}

/// `.13` → `.15`: the machines take `.14` (the Mac, which `.15` has no build
/// for, too), the hub takes `.15`, and once the hub runs it the Mac stays in
/// the rollout as done, never shown as current on `.13`. The Mac away comes
/// back and takes `.14`.
#[test]
fn a_hub_only_jump_updates_the_machines_to_the_node_build_it_names_and_keeps_them() {
    let mut world = redpill_fleet();
    let views = world.views();
    let r15 = jump_manifest(R15, R14, &[linux()]);
    let r14 = jump_manifest(R14, R14, &[linux(), mac()]);
    assert_eq!(update_scope(&r15, Some(&r14), R13, "redpill", &views, None, false), EVERYWHERE);
    // The hub on `.15` already: the machines behind `.14` still are, the Mac
    // too, as `.14` has a build for it.
    let macs: Vec<NodeView> = views[1..].to_vec();
    assert_eq!(update_scope(&r15, Some(&r14), R15, "redpill", &macs, None, false), EVERYWHERE);
    assert_eq!(update_scope(&r15, None, R15, "redpill", &macs, None, false), HUB_ALONE, "as `.15` alone says it, the Mac would be left out");

    world.book.pinned = Some(jump_pin());
    assert_eq!(world.book.pinned.as_ref().unwrap().node_target(), R14);
    world.run_until(30, |w| w.hub_due > 0);
    let (linux_id, mac_id, away_id) = (world.sims[0].view.id.clone(), world.sims[1].view.id.clone(), world.sims[2].view.id.clone());
    assert_eq!(world.rollout.wave, HUB_WAVE);
    for id in [&linux_id, &mac_id] {
        let entry = &world.book.nodes[id];
        assert_eq!((entry.state, entry.code, entry.tried), (NodeUpdateState::Done, None, true), "{id}: {entry:?}");
    }
    assert_eq!(world.book.nodes[&away_id].state, NodeUpdateState::QueuedOffline);
    assert!(world.sims[..2].iter().all(|s| s.orders == 1 && s.view.version == R14));
    assert_eq!(node_target_of(&world.book), R14);

    // The hub swaps onto `.15` and starts again: the book as kept.
    let kept = serde_json::to_string(&world.book).unwrap();
    world.book = serde_json::from_str(&kept).unwrap();
    assert_eq!(world.book.pinned.as_ref().unwrap().node_release, Some(node_build()), "pinned through the restart");
    world.hub_running = R15.into();
    world.run_until(5, |w| w.rollout.state == RolloutState::Done);
    assert!(world.book.nodes.contains_key(&mac_id), "the Mac stays in the rollout: {:?}", world.book.nodes);
    assert_eq!(world.book.nodes[&mac_id].state, NodeUpdateState::Done);
    let listed = status_nodes(Some(&world.book), &world.views(), Some("local"), |_, _| true, None);
    let mac_row = listed.iter().find(|n| n.node.as_str() == mac_id).unwrap();
    assert_eq!((mac_row.state, mac_row.version.as_str()), (NodeUpdateState::Done, R14));

    // The Mac away is back, behind `.14`: caught up to it.
    world.run_until(10, |w| w.sims[2].view.version == R14);
    assert_eq!(world.sims[2].orders, 1);
    world.run_until(5, |w| w.book.nodes[&away_id].state == NodeUpdateState::Done);
    assert_eq!(world.rollout.counts.nodes, 3);
    assert_eq!(world.rollout.counts.done, 3);
    assert_eq!(world.rollout.counts.skipped, 0);
}

/// A pin from before the node build was pinned beside it reads as before:
/// the machines take the release itself.
#[test]
fn a_pin_with_no_node_build_reads_as_before() {
    let old: Pinned = serde_json::from_value(serde_json::json!({ "version": R15, "manifest": "", "signatures": [], "sha256": "" })).unwrap();
    assert_eq!((old.node_release.as_ref(), old.node_target()), (None, R15));
    let text = serde_json::to_string(&old).unwrap();
    assert!(!text.contains("node_release"), "{text}");
    let pin = jump_pin();
    assert_eq!((pin.node_target(), pin.node_platforms().len(), pin.node_protocol()), (R14, 2, (2, 4)));
    assert_eq!(serde_json::from_str::<Pinned>(&serde_json::to_string(&pin).unwrap()).unwrap(), pin);
}

/// The hub on `.15` already, a Mac still on `.13`: `.15`, the one release
/// the workspace runs, is offered to the machines alone, and rolled out with
/// the hub left out: the Macs take `.14`, the build it names. The hub is
/// never staged, and the machines on `.14` already are never told.
#[test]
fn a_node_only_catch_up_updates_the_machines_behind_and_never_the_hub() {
    let mut world = redpill_fleet();
    world.sims[0].view.version = R14.into();
    world.sims[2].away_until = None;
    world.hub_running = R15.into();
    let views = world.views();
    let r15 = jump_manifest(R15, R14, &[linux()]);
    let r14 = jump_manifest(R14, R14, &[linux(), mac()]);
    let offered = node_catch_up(&r15, &r14, R15, "redpill", &views, Some("local"), 7).expect("the Macs are behind");
    assert_eq!((offered.version.as_str(), offered.updates_hub, offered.updates_nodes, offered.interrupts_threads, offered.checked_at), (R15, false, true, true, 7));
    // Behind, but on another track, the hub's own, or away: nothing.
    let mut others = views.clone();
    others[1].channel = "stable".into();
    others[2].connected = false;
    assert!(node_catch_up(&r15, &r14, R15, "redpill", &others, Some("local"), 7).is_none());
    // A release naming no node build, or one newer than itself: nothing.
    assert!(node_catch_up(&jump_manifest(R15, "", &[linux()]), &r14, R15, "redpill", &views, None, 7).is_none());
    assert!(node_catch_up(&jump_manifest(R14, R15, &[linux()]), &jump_manifest(R15, R15, &[mac()]), R15, "redpill", &views, None, 7).is_none());

    world.rollout.include_hub = false;
    world.book.pinned = Some(jump_pin());
    world.run_until(30, |w| w.rollout.state == RolloutState::Done);
    assert_eq!(world.hub_due, 0, "the hub is never staged");
    assert_eq!(world.hub_running, R15);
    assert_eq!(world.sims[0].orders, 0, "on `.14` already");
    assert!(world.sims[1..].iter().all(|s| s.orders == 1 && s.view.version == R14));
    assert!(node_catch_up(&r15, &r14, R15, "redpill", &world.views(), Some("local"), 7).is_none(), "nothing left behind");
    assert_eq!(world.rollout.counts.nodes, 2);
    assert_eq!(world.rollout.counts.done, 2);
}

/// A machine on the build the hub's release certifies is shown as running
/// that release; one behind it, or the hub's own release with nothing
/// certified, shows its own version.
#[test]
fn a_machine_on_the_certified_build_is_shown_on_the_hubs_release() {
    use pill_hub::fleet::certified_display;
    assert_eq!(certified_display(R14, Some(R14), R15).as_deref(), Some(R15));
    assert_eq!(certified_display(R14, Some(R14), "0.1.1-redpill.15+1a2b3c4d5e6f").as_deref(), Some(R15), "the hub's build is dropped");
    assert_eq!(certified_display(R13, Some(R14), R15), None, "behind the build: its own version");
    assert_eq!(certified_display(R15, Some(R14), R15), None, "on the hub's release already");
    assert_eq!(certified_display(R14, None, R15), None, "nothing certified");
    assert_eq!(certified_display("", Some(R14), R15), None, "no version said");
}

/// A catch-up is offered only for the release the hub runs: never for an
/// older one the channel names now (re-pointed, yanked, or a hub deployed
/// past it), whose start is refused, nor a newer one (an update of the hub).
#[test]
fn a_catch_up_is_offered_only_for_the_release_the_hub_runs() {
    let world = redpill_fleet();
    let views = world.views();
    let r15 = jump_manifest(R15, R14, &[linux()]);
    let r14 = jump_manifest(R14, R14, &[linux(), mac()]);
    assert!(node_catch_up(&r15, &r14, R15, "redpill", &views, None, 1).is_some());
    assert!(node_catch_up(&r15, &r14, "0.1.1-redpill.16", "redpill", &views, None, 1).is_none(), "the hub is past it");
    assert!(node_catch_up(&r15, &r14, R14, "redpill", &views, None, 1).is_none(), "an update of the hub's");
    assert!(node_catch_up(&r15, &r14, "0.1.1-redpill.15+1a2b3c4d5e6f", "redpill", &views, None, 1).is_some(), "the hub's build is the same release");
}

/// A look that cannot read the machines keeps the catch-up the record holds
/// while it is still of the release the hub runs: never dropped for it.
#[test]
fn a_look_that_cannot_read_the_machines_keeps_the_catch_up_held() {
    let world = redpill_fleet();
    let r15 = jump_manifest(R15, R14, &[linux()]);
    let r14 = jump_manifest(R14, R14, &[linux(), mac()]);
    let held = node_catch_up(&r15, &r14, R15, "redpill", &world.views(), None, 7).unwrap();
    assert_eq!(catch_up_available(&r15, &r14, R15, "redpill", None, Some(&held), None, 9), Some(held.clone()));
    // Of another release, or the hub's update, or the hub past it: dropped.
    let other = pill_proto::fleet::UpdateAvailable { version: R14.into(), ..held.clone() };
    assert_eq!(catch_up_available(&r15, &r14, R15, "redpill", None, Some(&other), None, 9), None);
    let hubs = pill_proto::fleet::UpdateAvailable { updates_hub: true, ..held.clone() };
    assert_eq!(catch_up_available(&r15, &r14, R15, "redpill", None, Some(&hubs), None, 9), None);
    assert_eq!(catch_up_available(&r15, &r14, "0.1.1-redpill.16", "redpill", None, Some(&held), None, 9), None);
    // With the machines read: as they are now.
    let caught_up: Vec<NodeView> = world.views().into_iter().map(|v| NodeView { version: R14.into(), ..v }).collect();
    assert_eq!(catch_up_available(&r15, &r14, R15, "redpill", Some(&caught_up), Some(&held), None, 9), None);
}

/// Which machines a catch-up reaches: behind the build and taken by it,
/// connected, able to update itself, of the channel, never the hub's own
/// nor a sandbox's; never one past the hub's release.
#[test]
fn a_catch_up_reaches_only_the_machines_behind_the_build_it_names() {
    let r14 = jump_manifest(R14, R14, &[linux(), mac()]);
    let mut mac_view = redpill_fleet().views()[1].clone();
    mac_view.connected = true;
    assert!(reaches(&mac_view, None, "redpill", R14, &r14));
    let changes: [fn(&mut NodeView); 7] = [
        |v| v.version = R14.into(),
        |v| v.version = "0.1.1-redpill.16".into(),
        |v| v.channel = "stable".into(),
        |v| v.capable = false,
        |v| v.sandbox = true,
        |v| v.connected = false,
        |v| v.os = "windows".into(),
    ];
    for change in changes {
        let mut v = mac_view.clone();
        change(&mut v);
        assert!(!reaches(&v, None, "redpill", R14, &r14), "{v:?}");
    }
    assert!(!reaches(&mac_view, Some(mac_view.id.as_str()), "redpill", R14, &r14), "the hub's own goes with the hub");
    // A machine past the hub's release is shown as it runs.
    assert_eq!(pill_hub::fleet::certified_display("0.1.1-redpill.16", Some(R14), R15), None);
}
