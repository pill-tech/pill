//! The node's desktop lease: only one thread drives the machine's desktop
//! at a time, and the others wait their turn, first come first served.
//!
//! A thread asks with [`CuaLeaseManager::acquire`]. A free desktop, or one
//! the thread holds already, is its at once. One held by another thread
//! puts it in the queue: it is told its place ([`LeaseChange`]), and woken
//! when the threads before it are done. A wait that is dropped (the call
//! was cancelled, its turn stopped) takes its place out of the queue.
//!
//! The holder lets go when its turn ends ([`CuaLeaseManager::release`]),
//! when its agent is done with the desktop ([`CuaLeaseManager::release_if_idle`]),
//! when the member stops it ([`CuaLeaseManager::stop`]), when it used no
//! computer-use tool for the idle time ([`CuaLeaseManager::expire_idle`]),
//! or when computer use is turned off ([`CuaLeaseManager::clear`]). Each
//! change is handed back to the caller as [`LeaseChange`]s, each for one
//! thread alone, to be said to that thread and no other.
//!
//! A person may take the desktop over from the holder's agent, and hand it
//! back ([`CuaLeaseManager::takeover`]). The hold is the thread's all along:
//! nothing changes hands, so it makes no [`LeaseChange`]. While a person
//! drives, the hold is not idle however long the agent calls nothing; a
//! person who does nothing for [`HUMAN_TAKEOVER_IDLE_MS`] is taken to have
//! left ([`CuaLeaseManager::expire_human`]).

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use pill_proto::cua::{CuaController, CuaLeaseState, CuaLeaseSummary, HUMAN_TAKEOVER_IDLE_MS};
use pill_proto::{Millis, ThreadId};
use tokio::sync::oneshot;
use tokio::time::Instant;

/// One change of one thread's hold, to be said to that thread alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaseChange {
    pub thread: ThreadId,
    pub state: CuaLeaseState,
}

/// Why a thread may not have the desktop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LeaseError {
    /// The member stopped the thread's computer use while it waited.
    Stopped,
    /// Computer use was turned off while it waited.
    Disabled,
}

impl std::fmt::Display for LeaseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LeaseError::Stopped => f.write_str("the person stopped this thread's computer use"),
            LeaseError::Disabled => f.write_str("computer use was turned off on this machine"),
        }
    }
}

/// How a thread came to hold the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Acquired {
    /// It held it already.
    Held,
    /// It was free: the thread holds it now.
    Granted,
    /// It waited for other threads first.
    AfterWaiting,
}

struct Holder {
    thread: ThreadId,
    since: Millis,
    last_used: Instant,
    /// Calls of the holder's under way: it is never idle while one runs.
    in_flight: u32,
    /// The person who drives it in place of the holder's agent, if one does.
    human: Option<Human>,
}

/// A person who took the desktop over.
struct Human {
    since: Millis,
    last_active: Instant,
}

struct Waiter {
    id: u64,
    reply: oneshot::Sender<Result<(), LeaseError>>,
}

/// One thread waiting, with every call of its that waits.
struct Queued {
    thread: ThreadId,
    waiters: Vec<Waiter>,
}

#[derive(Default)]
struct Inner {
    holder: Option<Holder>,
    queue: VecDeque<Queued>,
    next_id: u64,
}

/// Where changes the manager makes on its own go (a wait that was
/// dropped): the runtime says each in its own thread.
type Sink = Box<dyn Fn(Vec<LeaseChange>) + Send + Sync>;

pub struct CuaLeaseManager {
    inner: Mutex<Inner>,
    idle: Duration,
    sink: std::sync::OnceLock<Sink>,
}

/// Takes a dropped wait's place out of the queue.
struct WaitGuard<'a> {
    lease: &'a CuaLeaseManager,
    thread: ThreadId,
    id: u64,
    armed: bool,
}

impl Drop for WaitGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.lease.forget_waiter(&self.thread, self.id);
        }
    }
}

impl CuaLeaseManager {
    pub fn new(idle: Duration) -> Self {
        Self { inner: Mutex::new(Inner::default()), idle, sink: std::sync::OnceLock::new() }
    }

    /// Where the changes of a dropped wait go; the first one set stays.
    pub fn set_sink(&self, sink: Sink) {
        let _ = self.sink.set(sink);
    }

    fn locked(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Who holds the desktop and who waits, first first.
    pub fn summary(&self) -> CuaLeaseSummary {
        let inner = self.locked();
        let human = inner.holder.as_ref().and_then(|holder| holder.human.as_ref());
        CuaLeaseSummary {
            holder: inner.holder.as_ref().map(|holder| holder.thread.clone()),
            since: inner.holder.as_ref().map(|holder| holder.since),
            queued: inner.queue.iter().map(|queued| queued.thread.clone()).collect(),
            controller: if human.is_some() { CuaController::Human } else { CuaController::Agent },
            human_since: human.map(|human| human.since),
        }
    }

    pub fn holder(&self) -> Option<ThreadId> {
        self.locked().holder.as_ref().map(|holder| holder.thread.clone())
    }

    /// `thread` holds the desktop now.
    pub fn holds(&self, thread: &ThreadId) -> bool {
        self.locked().holder.as_ref().is_some_and(|holder| holder.thread == *thread)
    }

    /// A person drives the desktop `thread` holds.
    pub fn is_human(&self, thread: &ThreadId) -> bool {
        self.locked().holder.as_ref().is_some_and(|holder| holder.thread == *thread && holder.human.is_some())
    }

    /// A person takes over the desktop `thread` holds, or hands it back to
    /// its agent, which then has a whole idle time to go on. Whether that
    /// changed who drives. Taken over again, nothing changes: only what the
    /// person does ([`Self::touch_human`]) says they are still there, never a
    /// screen left open that asks again by itself. Handed back with nobody
    /// there, or once the thread let go, there is nothing to do either.
    pub fn takeover(&self, thread: &ThreadId, controller: CuaController, now: Millis) -> Result<bool, String> {
        let mut inner = self.locked();
        let holder = inner.holder.as_mut().filter(|holder| holder.thread == *thread);
        match (holder, controller) {
            (None, CuaController::Human) => Err("this thread isn't using the desktop now: there is nothing to take over".into()),
            (None, CuaController::Agent) => Ok(false),
            (Some(holder), CuaController::Human) => {
                let taken = holder.human.is_none();
                holder.human.get_or_insert(Human { since: now, last_active: Instant::now() });
                Ok(taken)
            }
            (Some(holder), CuaController::Agent) => {
                holder.last_used = Instant::now();
                Ok(holder.human.take().is_some())
            }
        }
    }

    /// The person who drives `thread`'s desktop did something with it.
    pub fn touch_human(&self, thread: &ThreadId) {
        if let Some(human) = self.locked().holder.as_mut().filter(|holder| holder.thread == *thread).and_then(|holder| holder.human.as_mut()) {
            human.last_active = Instant::now();
        }
    }

    /// The person who took the desktop over did nothing for
    /// [`HUMAN_TAKEOVER_IDLE_MS`]: it is the agent's again, which keeps it as
    /// after a hand back. The thread whose it is, when that happened.
    pub fn expire_human(&self) -> Option<ThreadId> {
        let mut inner = self.locked();
        let holder = inner.holder.as_mut()?;
        holder.human.as_ref().filter(|human| human.last_active.elapsed() >= Duration::from_millis(HUMAN_TAKEOVER_IDLE_MS))?;
        holder.human = None;
        holder.last_used = Instant::now();
        Some(holder.thread.clone())
    }

    /// The desktop for `thread`, once it is its turn. `changed` is told of
    /// each change this makes (its place in the queue, then that it holds
    /// it), for this thread alone. The returned future may be dropped while
    /// it waits: the thread's place is given up then, and the threads
    /// behind it are told their new places.
    pub async fn acquire(&self, thread: &ThreadId, now: Millis, changed: impl Fn(LeaseChange)) -> Result<Acquired, LeaseError> {
        let (id, waiting, position, holder) = {
            let mut inner = self.locked();
            match &mut inner.holder {
                Some(holder) if holder.thread == *thread => {
                    holder.last_used = Instant::now();
                    holder.in_flight += 1;
                    return Ok(Acquired::Held);
                }
                None => {
                    inner.holder = Some(Holder { thread: thread.clone(), since: now, last_used: Instant::now(), in_flight: 1, human: None });
                    drop(inner);
                    changed(LeaseChange { thread: thread.clone(), state: CuaLeaseState::Active });
                    return Ok(Acquired::Granted);
                }
                Some(_) => {}
            }
            let holder = inner.holder.as_ref().map(|holder| holder.thread.clone()).expect("held");
            let id = inner.next_id;
            inner.next_id += 1;
            let (reply, waiting) = oneshot::channel();
            let position = match inner.queue.iter().position(|queued| queued.thread == *thread) {
                Some(at) => {
                    inner.queue[at].waiters.push(Waiter { id, reply });
                    at
                }
                None => {
                    inner.queue.push_back(Queued { thread: thread.clone(), waiters: vec![Waiter { id, reply }] });
                    inner.queue.len() - 1
                }
            };
            (id, waiting, position as u32 + 1, holder)
        };
        let mut guard = WaitGuard { lease: self, thread: thread.clone(), id, armed: true };
        changed(LeaseChange { thread: thread.clone(), state: CuaLeaseState::Queued { position, holder_thread_id: holder } });
        let answer = waiting.await;
        guard.armed = false;
        match answer {
            Ok(Ok(())) => {
                // Counted as under way only now that it runs: a wait woken
                // and then dropped before it ran leaves no call behind. One
                // stopped after it was woken and before it ran holds nothing:
                // its call never reaches the driver.
                {
                    let mut inner = self.locked();
                    let Some(holder) = inner.holder.as_mut().filter(|holder| holder.thread == *thread) else {
                        return Err(LeaseError::Stopped);
                    };
                    holder.in_flight += 1;
                    holder.last_used = Instant::now();
                }
                changed(LeaseChange { thread: thread.clone(), state: CuaLeaseState::Active });
                Ok(Acquired::AfterWaiting)
            }
            Ok(Err(why)) => Err(why),
            // The manager went away.
            Err(_) => Err(LeaseError::Disabled),
        }
    }

    /// A call of the holder's ended: the idle time runs from now.
    pub fn done_with_call(&self, thread: &ThreadId) {
        let mut inner = self.locked();
        if let Some(holder) = inner.holder.as_mut().filter(|holder| holder.thread == *thread) {
            holder.in_flight = holder.in_flight.saturating_sub(1);
            holder.last_used = Instant::now();
        }
    }

    /// Every thread in the queue and its place now.
    fn places(inner: &Inner) -> Vec<LeaseChange> {
        let Some(holder) = &inner.holder else { return Vec::new() };
        inner
            .queue
            .iter()
            .enumerate()
            .map(|(at, queued)| LeaseChange { thread: queued.thread.clone(), state: CuaLeaseState::Queued { position: at as u32 + 1, holder_thread_id: holder.thread.clone() } })
            .collect()
    }

    /// A wait was dropped (its call cancelled, its harness gone). When it
    /// was its thread's last, the thread is out of the queue: it is told it
    /// let go, and the threads behind it their new places.
    fn forget_waiter(&self, thread: &ThreadId, id: u64) {
        let changes = {
            let mut inner = self.locked();
            let Some(at) = inner.queue.iter().position(|queued| queued.thread == *thread) else { return };
            inner.queue[at].waiters.retain(|waiter| waiter.id != id);
            if !inner.queue[at].waiters.is_empty() {
                return;
            }
            inner.queue.remove(at);
            let mut changes = vec![LeaseChange { thread: thread.clone(), state: CuaLeaseState::Released }];
            changes.extend(Self::places(&inner).into_iter().skip(at));
            changes
        };
        if let Some(sink) = self.sink.get() {
            sink(changes);
        }
    }

    /// Hands the desktop to the first thread in the queue that still waits.
    fn hand_on(inner: &mut Inner, now: Millis, changes: &mut Vec<LeaseChange>) {
        inner.holder = None;
        while let Some(next) = inner.queue.pop_front() {
            let mut woke = false;
            for waiter in next.waiters {
                woke |= waiter.reply.send(Ok(())).is_ok();
            }
            if woke {
                // Its calls count themselves as they run.
                inner.holder = Some(Holder { thread: next.thread, since: now, last_used: Instant::now(), in_flight: 0, human: None });
                break;
            }
        }
        // The rest moved up a place.
        changes.extend(Self::places(inner));
    }

    /// Takes `thread` off the desktop or out of the queue, saying `state`
    /// to it (and `why` to its waiting calls), and their new places to the
    /// threads behind it. The changes to tell, thread by thread.
    fn take_off_locked(inner: &mut Inner, thread: &ThreadId, now: Millis, state: CuaLeaseState, why: LeaseError) -> Vec<LeaseChange> {
        let mut changes = Vec::new();
        if inner.holder.as_ref().is_some_and(|holder| holder.thread == *thread) {
            changes.push(LeaseChange { thread: thread.clone(), state });
            Self::hand_on(inner, now, &mut changes);
        } else if let Some(at) = inner.queue.iter().position(|queued| queued.thread == *thread)
            && let Some(queued) = inner.queue.remove(at)
        {
            for waiter in queued.waiters {
                let _ = waiter.reply.send(Err(why.clone()));
            }
            changes.push(LeaseChange { thread: thread.clone(), state });
            changes.extend(Self::places(inner).into_iter().skip(at));
        }
        changes
    }

    /// `thread`'s turn ended (done, failed or interrupted): it lets go.
    pub fn release(&self, thread: &ThreadId, now: Millis) -> Vec<LeaseChange> {
        Self::take_off_locked(&mut self.locked(), thread, now, CuaLeaseState::Released, LeaseError::Stopped)
    }

    /// `thread`'s agent is done with the desktop, though its turn goes on: it
    /// lets go, in one step, unless another of its calls is under way, or a
    /// person drives it. A thread that only waits keeps its place.
    pub fn release_if_idle(&self, thread: &ThreadId, now: Millis) -> Vec<LeaseChange> {
        let mut inner = self.locked();
        if !inner.holder.as_ref().is_some_and(|holder| holder.thread == *thread && holder.in_flight == 0 && holder.human.is_none()) {
            return Vec::new();
        }
        Self::take_off_locked(&mut inner, thread, now, CuaLeaseState::Released, LeaseError::Stopped)
    }

    /// The member stopped `thread`'s computer use.
    pub fn stop(&self, thread: &ThreadId, now: Millis) -> Vec<LeaseChange> {
        Self::take_off_locked(&mut self.locked(), thread, now, CuaLeaseState::StoppedByUser, LeaseError::Stopped)
    }

    /// The member let the desktop go, whoever holds it: the holder is
    /// stopped, in one step. Its thread, when there was one, and the
    /// changes.
    pub fn release_holder(&self, now: Millis) -> (Option<ThreadId>, Vec<LeaseChange>) {
        let mut inner = self.locked();
        let Some(holder) = inner.holder.as_ref().map(|holder| holder.thread.clone()) else { return (None, Vec::new()) };
        let changes = Self::take_off_locked(&mut inner, &holder, now, CuaLeaseState::StoppedByUser, LeaseError::Stopped);
        (Some(holder), changes)
    }

    /// The holder used no computer-use tool for the idle time, and none of
    /// its calls runs: it lets go, in one step (a call that starts meanwhile
    /// keeps it). Never while a person drives it.
    pub fn expire_idle(&self, now: Millis) -> Vec<LeaseChange> {
        let mut inner = self.locked();
        let idle = inner.holder.as_ref().filter(|holder| holder.human.is_none() && holder.in_flight == 0 && holder.last_used.elapsed() >= self.idle).map(|holder| holder.thread.clone());
        match idle {
            Some(thread) => Self::take_off_locked(&mut inner, &thread, now, CuaLeaseState::Released, LeaseError::Stopped),
            None => Vec::new(),
        }
    }

    /// Computer use was turned off: nobody holds the desktop, nobody waits.
    pub fn clear(&self) -> Vec<LeaseChange> {
        let mut inner = self.locked();
        let mut changes = Vec::new();
        if let Some(holder) = inner.holder.take() {
            changes.push(LeaseChange { thread: holder.thread, state: CuaLeaseState::Released });
        }
        for queued in inner.queue.drain(..) {
            for waiter in queued.waiters {
                let _ = waiter.reply.send(Err(LeaseError::Disabled));
            }
            changes.push(LeaseChange { thread: queued.thread, state: CuaLeaseState::Released });
        }
        changes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn thread(n: u8) -> ThreadId {
        ThreadId::parse(&format!("thr_01M9ECNYV31QHP2887N7N1083{n}")).unwrap()
    }

    fn recorder() -> (Arc<Mutex<Vec<LeaseChange>>>, impl Fn(LeaseChange) + Clone) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let into = seen.clone();
        (seen, move |change| into.lock().unwrap().push(change))
    }

    #[tokio::test]
    async fn one_thread_acquires_renews_and_releases() {
        let lease = CuaLeaseManager::new(Duration::from_secs(60));
        let (seen, tell) = recorder();
        assert_eq!(lease.acquire(&thread(1), 1, &tell).await, Ok(Acquired::Granted));
        assert_eq!(lease.acquire(&thread(1), 2, &tell).await, Ok(Acquired::Held));
        assert_eq!(*seen.lock().unwrap(), vec![LeaseChange { thread: thread(1), state: CuaLeaseState::Active }], "said once, not on a renewal");
        assert!(lease.holds(&thread(1)));
        let changes = lease.release(&thread(1), 3);
        assert_eq!(changes, vec![LeaseChange { thread: thread(1), state: CuaLeaseState::Released }]);
        assert_eq!(lease.summary(), CuaLeaseSummary::default());
        assert!(lease.release(&thread(1), 4).is_empty(), "a thread that holds nothing lets go of nothing");
    }

    #[tokio::test]
    async fn others_wait_first_come_first_served() {
        let lease = Arc::new(CuaLeaseManager::new(Duration::from_secs(60)));
        let (_, tell) = recorder();
        lease.acquire(&thread(1), 1, &tell).await.unwrap();
        let (seen2, tell2) = recorder();
        let (seen3, tell3) = recorder();
        let l2 = lease.clone();
        let second = tokio::spawn(async move { l2.acquire(&thread(2), 2, tell2).await });
        tokio::task::yield_now().await;
        while lease.summary().queued.is_empty() {
            tokio::task::yield_now().await;
        }
        let l3 = lease.clone();
        let third = tokio::spawn(async move { l3.acquire(&thread(3), 3, tell3).await });
        while lease.summary().queued.len() < 2 {
            tokio::task::yield_now().await;
        }
        assert_eq!(lease.summary().queued, vec![thread(2), thread(3)]);
        assert_eq!(seen2.lock().unwrap()[0].state, CuaLeaseState::Queued { position: 1, holder_thread_id: thread(1) });
        assert_eq!(seen3.lock().unwrap()[0].state, CuaLeaseState::Queued { position: 2, holder_thread_id: thread(1) });

        let changes = lease.release(&thread(1), 4);
        assert_eq!(second.await.unwrap(), Ok(Acquired::AfterWaiting));
        assert!(lease.holds(&thread(2)));
        assert_eq!(seen2.lock().unwrap().last().unwrap().state, CuaLeaseState::Active);
        // Each change is said to its own thread alone.
        assert!(changes.contains(&LeaseChange { thread: thread(1), state: CuaLeaseState::Released }));
        assert!(changes.contains(&LeaseChange { thread: thread(3), state: CuaLeaseState::Queued { position: 1, holder_thread_id: thread(2) } }));
        assert!(changes.iter().all(|change| change.thread != thread(2)), "the new holder is told by its own wait");

        lease.done_with_call(&thread(2));
        lease.release(&thread(2), 5);
        assert_eq!(third.await.unwrap(), Ok(Acquired::AfterWaiting));
        assert!(lease.holds(&thread(3)));
    }

    #[tokio::test]
    async fn a_person_takes_the_hold_over_and_hands_it_back() {
        let lease = CuaLeaseManager::new(Duration::from_secs(60));
        let (seen, tell) = recorder();
        assert!(lease.takeover(&thread(1), CuaController::Human, 1).is_err(), "nothing is held");
        assert_eq!(lease.takeover(&thread(1), CuaController::Agent, 1), Ok(false));
        lease.acquire(&thread(1), 1, &tell).await.unwrap();
        assert!(lease.takeover(&thread(2), CuaController::Human, 2).is_err(), "another's hold");
        assert_eq!(lease.takeover(&thread(1), CuaController::Human, 5), Ok(true));
        assert_eq!(lease.takeover(&thread(1), CuaController::Human, 9), Ok(false), "asked again, nothing changes");
        let held = lease.summary();
        assert_eq!((held.holder, held.since, held.controller, held.human_since), (Some(thread(1)), Some(1), CuaController::Human, Some(5)));
        assert!(lease.is_human(&thread(1)) && !lease.is_human(&thread(2)));
        assert_eq!(seen.lock().unwrap().len(), 1, "the thread's list is told of no change");

        // Its agent's last call ends, done with the app: the hold stays.
        lease.done_with_call(&thread(1));
        assert!(lease.release_if_idle(&thread(1), 10).is_empty() && lease.holds(&thread(1)));
        assert_eq!(lease.takeover(&thread(2), CuaController::Agent, 11), Ok(false));
        assert!(lease.is_human(&thread(1)));
        assert_eq!(lease.takeover(&thread(1), CuaController::Agent, 12), Ok(true));
        let back = lease.summary();
        assert_eq!((back.holder, back.controller, back.human_since), (Some(thread(1)), CuaController::Agent, None));

        // A stop, a turn's end and a switch off let go whoever drives.
        for let_go in [CuaLeaseManager::stop, CuaLeaseManager::release] {
            lease.acquire(&thread(1), 13, &tell).await.unwrap();
            lease.takeover(&thread(1), CuaController::Human, 14).unwrap();
            assert_eq!(let_go(&lease, &thread(1), 15).len(), 1);
            assert_eq!(lease.summary(), CuaLeaseSummary::default());
        }
        lease.acquire(&thread(1), 16, &tell).await.unwrap();
        assert!(!lease.is_human(&thread(1)), "a new hold is its agent's");
        lease.takeover(&thread(1), CuaController::Human, 17).unwrap();
        lease.clear();
        assert_eq!(lease.summary(), CuaLeaseSummary::default());
    }

    #[tokio::test(start_paused = true)]
    async fn a_hold_a_person_drives_is_idle_only_once_they_leave() {
        let lease = CuaLeaseManager::new(Duration::from_secs(60));
        let (_, tell) = recorder();
        lease.acquire(&thread(1), 1, &tell).await.unwrap();
        lease.done_with_call(&thread(1));
        lease.takeover(&thread(1), CuaController::Human, 2).unwrap();
        tokio::time::advance(Duration::from_secs(299)).await;
        assert!(lease.expire_idle(3).is_empty() && lease.expire_human().is_none());
        lease.touch_human(&thread(1));
        tokio::time::advance(Duration::from_secs(299)).await;
        assert_eq!(lease.expire_human(), None, "they did something meanwhile");
        assert_eq!(lease.takeover(&thread(1), CuaController::Human, 4), Ok(false));
        tokio::time::advance(Duration::from_secs(1)).await;
        assert_eq!(lease.expire_human(), Some(thread(1)), "a screen that asks again is no sign of them");
        assert!(lease.holds(&thread(1)) && !lease.is_human(&thread(1)), "handed back, never let go");
        tokio::time::advance(Duration::from_secs(59)).await;
        assert!(lease.expire_idle(5).is_empty(), "the agent has a whole idle time from then");
        tokio::time::advance(Duration::from_secs(1)).await;
        assert_eq!(lease.expire_idle(6).len(), 1);
    }

    #[tokio::test]
    async fn a_dropped_wait_says_it_let_go_and_moves_the_rest_up() {
        let lease = Arc::new(CuaLeaseManager::new(Duration::from_secs(60)));
        let told = Arc::new(Mutex::new(Vec::new()));
        let into = told.clone();
        lease.set_sink(Box::new(move |changes| into.lock().unwrap().extend(changes)));
        lease.acquire(&thread(1), 1, |_| {}).await.unwrap();
        let (l2, l3) = (lease.clone(), lease.clone());
        let second = tokio::spawn(async move { l2.acquire(&thread(2), 2, |_| {}).await });
        while lease.summary().queued.is_empty() {
            tokio::task::yield_now().await;
        }
        let third = tokio::spawn(async move { l3.acquire(&thread(3), 3, |_| {}).await });
        while lease.summary().queued.len() < 2 {
            tokio::task::yield_now().await;
        }
        second.abort();
        let _ = second.await;
        assert_eq!(lease.summary().queued, [thread(3)]);
        assert_eq!(
            *told.lock().unwrap(),
            [
                LeaseChange { thread: thread(2), state: CuaLeaseState::Released },
                LeaseChange { thread: thread(3), state: CuaLeaseState::Queued { position: 1, holder_thread_id: thread(1) } },
            ],
            "no stale place is left: the one who left is told, the one behind moves up"
        );
        // A waiter taken out by the member also moves the rest up.
        let changes = lease.stop(&thread(3), 4);
        assert_eq!(changes, [LeaseChange { thread: thread(3), state: CuaLeaseState::StoppedByUser }]);
        assert_eq!(third.await.unwrap(), Err(LeaseError::Stopped));
    }

    #[tokio::test(start_paused = true)]
    async fn a_woken_wait_dropped_before_it_runs_leaves_no_call_behind() {
        let lease = Arc::new(CuaLeaseManager::new(Duration::from_secs(60)));
        lease.acquire(&thread(1), 1, |_| {}).await.unwrap();
        let l2 = lease.clone();
        let second = tokio::spawn(async move { l2.acquire(&thread(2), 2, |_| {}).await });
        while lease.summary().queued.is_empty() {
            tokio::task::yield_now().await;
        }
        lease.done_with_call(&thread(1));
        // Woken by the release, then dropped before it is polled again.
        lease.release(&thread(1), 3);
        second.abort();
        let _ = second.await;
        assert_eq!(lease.holder(), Some(thread(2)));
        tokio::time::advance(Duration::from_secs(61)).await;
        assert_eq!(lease.expire_idle(4), vec![LeaseChange { thread: thread(2), state: CuaLeaseState::Released }], "no call left counted: it idles out");
    }

    #[tokio::test]
    async fn a_wait_stopped_after_it_was_woken_holds_nothing() {
        let lease = Arc::new(CuaLeaseManager::new(Duration::from_secs(60)));
        lease.acquire(&thread(1), 1, |_| {}).await.unwrap();
        let l2 = lease.clone();
        let second = tokio::spawn(async move { l2.acquire(&thread(2), 2, |_| {}).await });
        while lease.summary().queued.is_empty() {
            tokio::task::yield_now().await;
        }
        // Woken, then stopped before it runs: its call never goes on.
        lease.release(&thread(1), 3);
        lease.stop(&thread(2), 4);
        assert_eq!(second.await.unwrap(), Err(LeaseError::Stopped));
        assert_eq!(lease.holder(), None);
    }

    #[tokio::test]
    async fn a_dropped_wait_gives_up_its_place() {
        let lease = Arc::new(CuaLeaseManager::new(Duration::from_secs(60)));
        lease.acquire(&thread(1), 1, |_| {}).await.unwrap();
        let l2 = lease.clone();
        let waiting = tokio::spawn(async move { l2.acquire(&thread(2), 2, |_| {}).await });
        while lease.summary().queued.is_empty() {
            tokio::task::yield_now().await;
        }
        waiting.abort();
        let _ = waiting.await;
        assert!(lease.summary().queued.is_empty(), "the cancelled wait left the queue");
        lease.release(&thread(1), 3);
        assert_eq!(lease.holder(), None, "nobody was handed a desktop nobody waits for");
    }

    #[tokio::test]
    async fn the_member_stops_the_holder_or_a_waiter() {
        let lease = Arc::new(CuaLeaseManager::new(Duration::from_secs(60)));
        lease.acquire(&thread(1), 1, |_| {}).await.unwrap();
        let l2 = lease.clone();
        let waiting = tokio::spawn(async move { l2.acquire(&thread(2), 2, |_| {}).await });
        while lease.summary().queued.is_empty() {
            tokio::task::yield_now().await;
        }
        let changes = lease.stop(&thread(2), 3);
        assert_eq!(changes, vec![LeaseChange { thread: thread(2), state: CuaLeaseState::StoppedByUser }]);
        assert_eq!(waiting.await.unwrap(), Err(LeaseError::Stopped));
        let (holder, changes) = lease.release_holder(4);
        assert_eq!(holder, Some(thread(1)));
        assert_eq!(changes, vec![LeaseChange { thread: thread(1), state: CuaLeaseState::StoppedByUser }]);
        assert_eq!(lease.holder(), None);
    }

    #[tokio::test(start_paused = true)]
    async fn an_idle_holder_lets_go_but_never_mid_call() {
        let lease = CuaLeaseManager::new(Duration::from_secs(60));
        lease.acquire(&thread(1), 1, |_| {}).await.unwrap();
        tokio::time::advance(Duration::from_secs(120)).await;
        assert!(lease.expire_idle(2).is_empty(), "a call is still under way");
        lease.done_with_call(&thread(1));
        tokio::time::advance(Duration::from_secs(30)).await;
        assert!(lease.expire_idle(3).is_empty(), "not idle long enough");
        tokio::time::advance(Duration::from_secs(31)).await;
        assert_eq!(lease.expire_idle(4), vec![LeaseChange { thread: thread(1), state: CuaLeaseState::Released }]);
    }

    #[tokio::test]
    async fn a_holder_done_with_the_desktop_hands_it_on_but_never_mid_call() {
        let lease = Arc::new(CuaLeaseManager::new(Duration::from_secs(60)));
        assert!(lease.release_if_idle(&thread(1), 1).is_empty(), "nobody holds it");
        // Two calls of the holder's, side by side.
        lease.acquire(&thread(1), 1, |_| {}).await.unwrap();
        lease.acquire(&thread(1), 1, |_| {}).await.unwrap();
        let (l2, l3) = (lease.clone(), lease.clone());
        let second = tokio::spawn(async move { l2.acquire(&thread(2), 2, |_| {}).await });
        while lease.summary().queued.is_empty() {
            tokio::task::yield_now().await;
        }
        let third = tokio::spawn(async move { l3.acquire(&thread(3), 3, |_| {}).await });
        while lease.summary().queued.len() < 2 {
            tokio::task::yield_now().await;
        }
        assert!(lease.release_if_idle(&thread(1), 4).is_empty(), "both calls are under way");
        lease.done_with_call(&thread(1));
        assert!(lease.release_if_idle(&thread(1), 5).is_empty(), "one still is");
        lease.done_with_call(&thread(1));
        assert!(lease.release_if_idle(&thread(2), 6).is_empty(), "one that waits holds nothing to let go of");
        assert_eq!((lease.holder(), lease.summary().queued), (Some(thread(1)), vec![thread(2), thread(3)]), "and keeps its place");

        let changes = lease.release_if_idle(&thread(1), 7);
        assert_eq!(
            changes,
            [
                LeaseChange { thread: thread(1), state: CuaLeaseState::Released },
                LeaseChange { thread: thread(3), state: CuaLeaseState::Queued { position: 1, holder_thread_id: thread(2) } },
            ]
        );
        assert_eq!(second.await.unwrap(), Ok(Acquired::AfterWaiting));
        assert_eq!(lease.holder(), Some(thread(2)));
        lease.done_with_call(&thread(2));
        lease.release_if_idle(&thread(2), 8);
        assert_eq!(third.await.unwrap(), Ok(Acquired::AfterWaiting));
    }

    #[tokio::test]
    async fn turning_it_off_lets_everyone_go() {
        let lease = Arc::new(CuaLeaseManager::new(Duration::from_secs(60)));
        lease.acquire(&thread(1), 1, |_| {}).await.unwrap();
        let l2 = lease.clone();
        let waiting = tokio::spawn(async move { l2.acquire(&thread(2), 2, |_| {}).await });
        while lease.summary().queued.is_empty() {
            tokio::task::yield_now().await;
        }
        let changes = lease.clear();
        assert_eq!(changes.len(), 2);
        assert_eq!(waiting.await.unwrap(), Err(LeaseError::Disabled));
        assert_eq!(lease.summary(), CuaLeaseSummary::default());
    }
}
