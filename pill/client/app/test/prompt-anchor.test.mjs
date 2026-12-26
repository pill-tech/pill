// Prompt-to-Top (thread/promptAnchor.ts), with no page: a message sent is held at the top of the thread's screen with
// room below it for its reply; the reply grows into the room with nothing written; once it fills the screen the screen
// parks; the reader's own scroll, Jump to latest, another thread and the turn's end let go of it; a pending bubble's copy
// coming in its place keeps it held; the room never goes from under a screen standing on it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const A = await load("thread/promptAnchor");
const { IDLE, awaits, unanswered, unheldAt, BREATH, EBB_STEP, EBB_SLACK, ebbReach, holdFor, reachFor, roomFor, holds, send, release, live, measure, pickPrompt, pendingN } = A;

const VIEW = 700;
const PAD = 10 + BREATH;
/** A look as Thread.tsx makes it: where the turns end, the room left out (`turnsEnd`, never the scroll's height). */
const look = (s, { turns, scrollTop, promptTop, view = VIEW }) => measure(s, { view, scrollTop, height: turns, promptTop, topPad: PAD });

test("room and reach: the prompt's top under the scroller's top, room only as much as the turns lack", () => {
  assert.equal(holdFor(1018, PAD), 1000);
  assert.equal(holdFor(5, PAD), 0, "never above the top");
  assert.equal(reachFor(1000, VIEW), 1700);
  assert.equal(reachFor(0, VIEW), null, "at the very top: nothing to push down from");
  // The spec's spacer: viewport less the prompt and what follows it, less the top inset.
  assert.equal(roomFor(1000, VIEW, 1100), 600);
  assert.equal(roomFor(1000, VIEW, 1700), 0, "a reply that fills the screen");
  assert.equal(roomFor(1000, VIEW, 2500), 0, "a prompt taller than the screen");
  assert.equal(roomFor(0, VIEW, 300), 0, "a first message: already at the top, no room pushed under it");
});

test("idle → anchored: the prompt put at the top, the room drawn first, the follow held off", () => {
  assert.equal(holds(IDLE), false);
  const s0 = send(IDLE, "pnd4");
  assert.equal(s0.phase, "anchored");
  assert.equal(holds(s0), true, "anchored: the thread never puts itself at its end");
  // Sent from the end of a long thread: the prompt drawn at the foot (its top at 2018), the screen at the end (1420).
  const r = look(s0, { turns: 2120, scrollTop: 1420, promptTop: 2018 });
  assert.equal(r.next.phase, "anchored");
  assert.equal(r.next.reach, 2000 + VIEW);
  assert.equal(r.scrollTo, 2000, "the prompt at the top");
  assert.equal(r.parked, false);
  // The next look, the screen there: nothing more to do.
  const r2 = look(r.next, { turns: 2120, scrollTop: 2000, promptTop: 2018 });
  assert.equal(r2.next, r.next, "the same state: nothing drawn again");
  assert.equal(r2.scrollTo, null);
});

test("anchored: the reply grows into the room with nothing written, then parks once it fills the screen", () => {
  let s = look(send(IDLE, "pnd1"), { turns: 2120, scrollTop: 1420, promptTop: 2018 }).next;
  for (const turns of [2200, 2400, 2600, 2700, 2701]) {
    const r = look(s, { turns, scrollTop: 2000, promptTop: 2018 });
    assert.equal(r.scrollTo, null, `nothing written as it grows to ${turns}`);
    assert.equal(r.parked, false, `room left at ${turns}`);
    assert.equal(r.next.reach, 2700);
    s = r.next;
  }
  const p = look(s, { turns: 2760, scrollTop: 2000, promptTop: 2018 });
  assert.equal(p.parked, true, "the reply reaches past the screen");
  assert.equal(p.next.phase, "parked");
  assert.equal(p.next.reach, null, "the room goes: the turns hold the screen up themselves");
  assert.equal(p.scrollTo, null, "parked where it is: never chasing the end");
  assert.equal(holds(p.next), false);
  // Parked, the reply streams on below the fold: nothing moves.
  const q = look(p.next, { turns: 4000, scrollTop: 2000, promptTop: 2018 });
  assert.equal(q.scrollTo, null);
  assert.equal(q.next, p.next);
});

test("the screen made shorter under a held prompt (the composer grown): no park while the turns are short of it, the reach brought in", () => {
  // Phone, as WebKit drew it: held at 1689 on a 643 screen (reach 2332), the turns ending at 2000.
  let s = look(send(IDLE, "pnd1"), { turns: 2000, scrollTop: 1300, promptTop: 1689 + PAD, view: 643 }).next;
  assert.equal(s.reach, 1689 + 643);
  // The composer grows 48px: a 595 screen. The scroll's height may still say 2332 (WebKit's room box a frame stale);
  // the turns are what is read, and they end at 2000, well short of 1689 + 595.
  const r = look(s, { turns: 2000, scrollTop: 1689, promptTop: 1689 + PAD, view: 595 });
  assert.equal(r.parked, false, "never parked by a stale room");
  assert.equal(r.next.phase, "anchored");
  assert.equal(r.next.reach, 1689 + 595, "the reach brought in to the shorter screen's foot");
  assert.equal(r.scrollTo, null, "the scroll left where it stands");
  // Looked at again, the same: still held, still nothing written.
  const again = look(r.next, { turns: 2000, scrollTop: 1689, promptTop: 1689 + PAD, view: 595 });
  assert.equal(again.parked, false);
  assert.equal(again.scrollTo, null);
  // And it parks only once the turns themselves reach past the shorter screen.
  assert.equal(look(r.next, { turns: 2300, scrollTop: 1689, promptTop: 1689 + PAD, view: 595 }).parked, true);
});

test("a prompt taller than the screen: its top shown, parked at once (no room)", () => {
  const r = look(send(IDLE, "pnd2"), { turns: 3400, scrollTop: 2700, promptTop: 2018 });
  assert.equal(r.parked, true);
  assert.equal(r.next.reach, null);
  assert.equal(r.scrollTo, 2000, "the prompt's top at the top of the screen");
});

test("a thread's first message: at the top already, no room; parked once the reply runs past the screen", () => {
  const s = send(IDLE, "pnd1");
  const r = look(s, { turns: 200, scrollTop: 0, promptTop: 12 });
  assert.equal(r.next.phase, "anchored");
  assert.equal(r.next.reach, null, "never pushed down");
  assert.equal(r.scrollTo, null);
  assert.equal(look(r.next, { turns: 690, scrollTop: 0, promptTop: 12 }).parked, false);
  const p = look(r.next, { turns: 900, scrollTop: 0, promptTop: 12 });
  assert.equal(p.parked, true);
  assert.equal(p.scrollTo, null, "stays at the top: the prompt read top-down");
});

test("anchored, its prompt not drawn yet: held as it is, nothing written", () => {
  const s = send(IDLE, "pnd9");
  const r = look(s, { turns: 2000, scrollTop: 1300, promptTop: null });
  assert.equal(r.next, s);
  assert.equal(r.scrollTo, null);
});

test("let go of: the reader's scroll leaves the room to ebb, Jump to latest drops it", () => {
  const s = look(send(IDLE, "pnd1"), { turns: 2120, scrollTop: 1420, promptTop: 2018 }).next;
  const ebb = release(s, "ebb");
  assert.equal(ebb.phase, "idle");
  assert.equal(ebb.reach, 2700, "the room stays under the screen standing on it");
  assert.equal(holds(ebb), true, "the follow still held off while the room is drawn");
  // The reader reads up: the room steps down to a whole step past the screen's foot (with the slack), never closer, so
  // it never clamps the scroll.
  const up = look(ebb, { turns: 2120, scrollTop: 1700, promptTop: null });
  assert.equal(up.scrollTo, null, "never written while idle");
  assert.equal(up.next.reach, 2432, "ceil((1700 + 700 + 16) / 128) * 128");
  assert.ok(up.next.reach >= 1700 + VIEW + EBB_SLACK, "the screen's foot within the scroll, with the slack: no clamp");
  // Further up, past the turns' end: the room is not on screen any more and goes.
  const gone = look(up.next, { turns: 2120, scrollTop: 1300, promptTop: null });
  assert.equal(gone.next.reach, 2048);
  const gone2 = look(gone.next, { turns: 2120, scrollTop: 1000, promptTop: null });
  assert.equal(gone2.next, IDLE, "the turns reach past what is left of it");
  // Back at the top of a short thread (within the slack): none.
  assert.equal(look({ ...ebb, reach: 900 }, { turns: 300, scrollTop: 0, promptTop: null }).next, IDLE);
  assert.equal(look({ ...ebb, reach: 900 }, { turns: 300, scrollTop: EBB_SLACK, promptTop: null }).next, IDLE);
  // Jump to latest, another thread, a window jumped to: dropped at once.
  assert.equal(release(s, "drop"), IDLE);
  assert.equal(release(IDLE, "ebb"), IDLE);
});

test("ebbing in whole steps: a scroll up a pixel at a time moves the reach a handful of times, never closer than the slack", () => {
  let s = release(look(send(IDLE, "pnd1"), { turns: 2120, scrollTop: 1420, promptTop: 2018 }).next, "ebb");
  let changes = 0;
  for (let top = 2000; top >= 1500; top--) {
    const r = look(s, { turns: 2120, scrollTop: top, promptTop: null });
    if (r.next.reach !== s.reach) changes++;
    if (r.next.reach !== null) {
      // Never short of the screen's foot (no clamp); once stepped down, past it by the slack too.
      assert.ok(r.next.reach >= top + VIEW, `the screen's foot (${top + VIEW}) within the reach (${r.next.reach})`);
      if (r.next.reach !== s.reach) assert.ok(r.next.reach >= top + VIEW + EBB_SLACK, `stepped down to ${r.next.reach}: past the foot (${top + VIEW}) by the slack`);
      assert.equal(r.next.reach % EBB_STEP === 0 || r.next.reach === 2700, true, `a whole step: ${r.next.reach}`);
    }
    s = r.next;
  }
  assert.ok(changes > 0 && changes <= Math.ceil(500 / EBB_STEP) + 1, `a few writes for 500 pixels scrolled, not one a pixel: ${changes}`);
  assert.equal(ebbReach(2700, 1700, VIEW), 2432);
  assert.equal(ebbReach(2400, 1900, VIEW), 2400, "never further than it reached");
});

test("ebbing, the screen grown taller as the turn ends (the composer's running row gone): the clamp put back, nothing moves", () => {
  // Held while the turn ran with a shorter screen (the composer's Queue and Stop row: 44px), then let go as it ended.
  let s = look(send(IDLE, "pnd1"), { turns: 2120, scrollTop: 1420, promptTop: 2018, view: 656 }).next;
  assert.equal(s.reach, 2000 + 656);
  s = release(s, "ebb");
  // The row goes: the screen is 700 tall, and the end (the room sized for 656) clamped the scroll 44 up.
  const r = measure(s, { view: 700, scrollTop: 1956, height: 2120, promptTop: null, topPad: PAD, prevTop: 2000, prevView: 656 });
  assert.equal(r.scrollTo, 2000, "the scroll put back where it stood");
  assert.equal(r.next.reach, 2700, "the room reaches the taller screen's foot");
  // The reader's own scroll up with no screen grown: never put back.
  const up = measure(r.next, { view: 700, scrollTop: 1900, height: 2120, promptTop: null, topPad: PAD, prevTop: 2000, prevView: 700 });
  assert.equal(up.scrollTo, null);
  // The same clamp with a finger or a held button on the thread: where the scroll goes is the reader's, never put back.
  const held = measure(s, { view: 700, scrollTop: 1956, height: 2120, promptTop: null, topPad: PAD, prevTop: 2000, prevView: 656, hand: true });
  assert.equal(held.scrollTo, null, "never written under the reader's hand");
  // A scroll up by more than the screen grew: the reader's, never put back.
  const more = measure(s, { view: 700, scrollTop: 1800, height: 2120, promptTop: null, topPad: PAD, prevTop: 2000, prevView: 656 });
  assert.equal(more.scrollTo, null);
});

test("idle with room left: the turns growing past it let it go (the follow resumes)", () => {
  const ebb = release(look(send(IDLE, "pnd1"), { turns: 2120, scrollTop: 1420, promptTop: 2018 }).next, "ebb");
  const still = look(ebb, { turns: 2500, scrollTop: 2000, promptTop: null });
  assert.equal(still.next.reach, 2700, "growing into it");
  const past = look(still.next, { turns: 2800, scrollTop: 2000, promptTop: null });
  assert.equal(past.next, IDLE);
  assert.equal(holds(past.next), false);
});

test("the turn's end: anchored lets go with its room left to ebb (no jump); parked goes idle with an empty room", () => {
  let s = look(send(IDLE, "pnd1"), { turns: 2120, scrollTop: 1420, promptTop: 2018 }).next;
  assert.equal(live(s, false), s, "not ended before it started");
  s = live(s, true);
  assert.equal(s.live, true);
  const ended = live(s, false);
  assert.equal(ended.phase, "idle");
  assert.equal(ended.reach, 2700, "the room stays: taking it away would clamp the screen");
  const parked = look(live(send(IDLE, "pnd2"), true), { turns: 3400, scrollTop: 2700, promptTop: 2018 }).next;
  const done = live(parked, false);
  assert.equal(done.phase, "idle");
  assert.equal(done.reach, 0, "an empty room: the first look after puts back a clamp, or lets it go");
  assert.equal(holds(done), true);
  // Nothing grew: the next look lets it go, nothing written.
  const gone = measure(done, { view: VIEW, scrollTop: 2700, height: 3400, promptTop: null, topPad: PAD, prevTop: 2700, prevView: VIEW });
  assert.equal(gone.next, IDLE);
  assert.equal(gone.scrollTo, null);
  // Steered into a running turn: that turn's end lets go of it.
  const steered = send(IDLE, "pnd3", true);
  assert.equal(live(steered, false).phase, "idle");
});

test("a reply that ran past the screen in the very frame its turn ended (its last piece, a row pressed open): parked by the first look after, never flung to the end", () => {
  const held = live(look(send(IDLE, "pnd1"), { turns: 2120, scrollTop: 1420, promptTop: 2018 }).next, true);
  const ended = live(held, false);
  assert.equal(holds(ended), true, "the follow held off until it is looked at");
  const past = look(ended, { turns: 5000, scrollTop: 2000, promptTop: null });
  assert.equal(past.parked, true, "Jump to latest offered, the end let go of");
  assert.equal(past.scrollTo, null, "nothing written");
  assert.equal(past.next, IDLE);
  // Short of the screen's foot: let go of as ever, and grown past it only later the follow resumes.
  const short = look(ended, { turns: 2500, scrollTop: 2000, promptTop: null });
  assert.equal(short.parked, false);
  assert.equal(short.next.reach, 2700);
  const later = look(short.next, { turns: 2800, scrollTop: 2000, promptTop: null });
  assert.equal(later.parked, false, "looked at since: the follow's own");
  assert.equal(later.next, IDLE);
  // A thread's first message: at the very top, with no room drawn.
  const first = live(look(live(send(IDLE, "pnd1"), true), { turns: 300, scrollTop: 0, promptTop: 10 }).next, false);
  assert.equal(first.reach, 0, "an empty room, so the follow is held off until it is looked at");
  assert.equal(look(first, { turns: 1500, scrollTop: 0, promptTop: null }).parked, true);
  const fits = look(first, { turns: 400, scrollTop: 0, promptTop: null });
  assert.equal(fits.parked, false);
  assert.equal(fits.next, IDLE);
});

test("another send re-anchors on the new prompt, from anchored or parked", () => {
  const s = look(send(IDLE, "pnd1"), { turns: 2120, scrollTop: 1420, promptTop: 2018 }).next;
  const p = look(s, { turns: 2800, scrollTop: 2000, promptTop: 2018 }).next;
  assert.equal(p.phase, "parked");
  const again = send(p, "pnd2");
  assert.equal(again.phase, "anchored");
  assert.equal(again.key, "pnd2");
  const r = look(again, { turns: 3000, scrollTop: 2000, promptTop: 2898 });
  assert.equal(r.scrollTo, 2880);
  assert.equal(r.next.reach, 2880 + VIEW);
});

test("a pending bubble's copy in its place: held on it, never on an older message", () => {
  // Not drawn yet: never the older one.
  assert.equal(pickPrompt(["m1", "m7"], "pnd3", null), null);
  // Drawn: that one, wherever it is.
  assert.equal(pickPrompt(["m1", "pnd3"], "pnd3", null), "pnd3");
  // Its copy come in its place (as many drawn): the newest.
  assert.equal(pickPrompt(["m1", "m9"], "pnd3", 2), "m9");
  // Its copy and a newer one: the newest drawn still the one sent last.
  assert.equal(pickPrompt(["m1", "m9", "pnd4"], "pnd4", 2), "pnd4");
  // Refused and taken away (fewer drawn): none.
  assert.equal(pickPrompt(["m1"], "pnd3", 2), null);
  assert.equal(pickPrompt([], "pnd3", 1), null);
  // The newest asked for (no key).
  assert.equal(pickPrompt(["m1", "m2"], null), "m2");
  // Its copy come in its place while a newer bubble is still drawn as sent: the copy (the list's newest), never the
  // other bubble.
  assert.equal(pickPrompt(["m1", "m9", "pnd5"], "pnd3", 2), "m9");
  // Only bubbles drawn as sent, its own gone: none of them stands for it.
  assert.equal(pickPrompt(["pnd5", "pnd6"], "pnd3", 2), null);
  assert.equal(pendingN("pnd12"), 12);
  assert.equal(pendingN("q3"), null);
  assert.equal(pendingN("m4"), null);
});

test("the copy's box a pixel off the bubble's: the reach not moved for it", () => {
  const s = look(send(IDLE, "pnd1"), { turns: 2120, scrollTop: 1420, promptTop: 2018 }).next;
  const r = look({ ...s, key: "m5" }, { turns: 2121, scrollTop: 2000, promptTop: 2018.6 });
  assert.equal(r.scrollTo, null);
  assert.equal(r.next.reach, s.reach);
});

test("parked as the turn ends, the screen grown under it (the Desk's running row laid over the thread): the clamp put back, nothing moves", () => {
  // Parked at 2700 on a 656 screen, the reply ending 11px past the fold (3367); the turn ends and the screen grows 44px:
  // the end clamps the scroll to 3367 - 700 = 2667, 33px up.
  const parked = look(live(send(IDLE, "pnd1"), true), { turns: 3367, scrollTop: 2700, promptTop: 2018, view: 656 }).next;
  assert.equal(parked.phase, "parked");
  const done = live(parked, false);
  const r = measure(done, { view: 700, scrollTop: 2667, height: 3367, promptTop: null, topPad: PAD, prevTop: 2700, prevView: 656 });
  assert.equal(r.scrollTo, 2700, "the scroll put back where it was parked");
  assert.equal(r.next.reach, 3400, "the room reaches the taller screen's foot");
  assert.equal(r.next.phase, "idle");
  // Then it ebbs as the reader scrolls up, and goes once the turns reach past it.
  const up = measure(r.next, { view: 700, scrollTop: 2400, height: 3367, promptTop: null, topPad: PAD, prevTop: 2700, prevView: 700 });
  assert.equal(up.scrollTo, null);
  assert.ok(up.next.reach === null || up.next.reach < 3400);
  // A finger on the thread as it ends: never written under the reader's hand.
  const held = measure(done, { view: 700, scrollTop: 2667, height: 3367, promptTop: null, topPad: PAD, prevTop: 2700, prevView: 656, hand: true });
  assert.equal(held.scrollTo, null);
  // The turns' end shrinking with it (the turn's live row gone, as WebKit 26 drew it on the phone: the screen 48px
  // taller, the turns 19px shorter): the scroll clamped to the very end, further than the screen grew; still put back.
  const shrank = measure(done, { view: 704, scrollTop: 2644, height: 3348, promptTop: null, topPad: PAD, prevTop: 2700, prevView: 656 });
  assert.equal(shrank.scrollTo, 2700, "clamped to the end: put back");
  assert.equal(shrank.next.reach, 3404);
  // A scroll up of the reader's as the screen grows, the end left behind: never put back.
  const away = measure(done, { view: 704, scrollTop: 2500, height: 3348, promptTop: null, topPad: PAD, prevTop: 2700, prevView: 656 });
  assert.equal(away.scrollTo, null);
});

test("the turn's end growing the screen while the end is far below: a small move up is not the end clamping, never put back", () => {
  // Parked at 2700 on a 656 screen, the reply ending 2000px further down; the screen grows 44px as the turn ends.
  const done = live(look(live(send(IDLE, "pnd1"), true), { turns: 5400, scrollTop: 2700, promptTop: 2018, view: 656 }).next, false);
  assert.equal(done.reach, 0);
  // A wheel up of 40 and the list's own correction of 19, each less than the screen grew.
  for (const fell of [40, 19]) {
    const r = measure(done, { view: 700, scrollTop: 2700 - fell, height: 5400, promptTop: null, topPad: PAD, prevTop: 2700, prevView: 656 });
    assert.equal(r.scrollTo, null, `${fell}px up with the end far below: left where it is`);
    assert.equal(r.next, IDLE, "and the empty room let go of");
  }
});

test("a message sent before the held one's turn is seen to run: given to that turn, never held in its place", () => {
  const held = look(send(IDLE, "pnd1"), { turns: 2120, scrollTop: 1420, promptTop: 2018 }).next;
  assert.equal(held.phase, "anchored");
  assert.equal(awaits(held, false), true, "held, no turn seen, no reply: the next one goes in after it");
  assert.equal(awaits(held, true), false, "answered (a turn too short to be seen running): the next one is held");
  assert.equal(awaits(live(held, true), false), false, "its turn seen running: told by that, not by this");
  assert.equal(awaits(release(held, "ebb"), false), false, "let go of (the reader scrolled away)");
  assert.equal(awaits(IDLE, false), false);
});

test("a prompt taller than the screen, parked at once before its turn is seen to run: the next message is given to that turn too", () => {
  const tall = look(send(IDLE, "pnd1"), { turns: 3400, scrollTop: 1420, promptTop: 2018 }).next;
  assert.equal(tall.phase, "parked");
  assert.equal(tall.live, false);
  assert.equal(awaits(tall, false), true, "parked, no turn seen, no reply");
  assert.equal(awaits(tall, true), false, "answered: the next one is held");
  assert.equal(awaits(live(tall, true), false), false, "its turn seen running: told by that");
  assert.equal(awaits(live(live(tall, true), false), false), false, "its turn over: idle");
});

test("a message sent and never held (a file with it, or right after another) still waits for its reply until a newer one is drawn", () => {
  assert.equal(unanswered(null, "t1"), false, "none sent so");
  assert.equal(unanswered({ ag: "t1" }, "t1"), true, "the newest reply is the one there was as it went");
  assert.equal(unanswered({ ag: "t1" }, "t2"), false, "a newer one: answered, its turn seen to run or not");
  assert.equal(unanswered({ ag: null }, null), true, "a thread with no reply yet");
  assert.equal(unanswered({ ag: null }, "t1"), false, "its first");
});

test("a message never held, as the thread's turn is looked at: its own turn seen lets go of it; the ended one that refused its steer, or that one's late reply, never does", () => {
  assert.equal(unheldAt(null, true, "a", "t1"), null, "none sent so");
  assert.equal(unheldAt(null, false, null, "t1"), null);
  const plain = { ag: "t1" };
  assert.equal(unheldAt(plain, false, null, "t1"), plain, "no turn seen yet");
  assert.equal(unheldAt(plain, true, "a", "t1"), null, "a turn runs: its own");
  assert.equal(unheldAt(plain, true, null, "t1"), null, "one the page has no name for");

  // A steer turn `a` refused, having ended: the page still shows it, and draws its reply (`t2`) only now.
  const resent = { ag: "t1", over: "a" };
  assert.equal(unheldAt(resent, true, "a", "t2"), resent, "looked at again while the page still shows it");
  const waits = unheldAt(resent, false, null, "t2");
  assert.deepEqual(waits, { ag: "t2" }, "seen to end: it waits from that turn's reply on");
  assert.equal(unanswered(waits, "t2"), true);
  assert.equal(unheldAt(waits, true, "b", "t2"), null, "its own turn");
  assert.equal(unheldAt(resent, true, "b", "t2"), null, "its own turn seen with no rest between: let go of, never taken up again as that one ends");
});
