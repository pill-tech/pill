// One test run of a routine: put on test, run once, and put back as it was. The hub has no one command for it, so it is
// three, and anything may come between them: the line drops, another device resumes or pauses the routine, its schedule
// fires. Pure (what it sends through is given), so the units test each of those with no page
// (test/routines-test-run.test.mjs); the sheet that asks for it is `RoutineActs.tsx`'s.
//
// What holds the three together is `expect`: each says the revision of the routine it was meant for, and the hub refuses
// it if the routine has moved on. The answer to a command that changed the routine carries that revision (`rev`), so the
// next goes by it. A refusal brings the routine as it is now: still as the command needs it (an event joined its next
// run, say), the command is sent again for that revision; else someone else has changed it, and theirs stands. So the
// run is only ever asked of a routine that is on test, where nothing is woken and no program runs.

import type { Answer, Expect, Json, Row } from "@pill/sync";
import { agent, cadence, moment } from "./standing";
import { everyLength, hubText } from "./words";
import type { Names } from "./words";

const MIN = 60_000;
/** The hub starts a routine at most once a minute, a test run counted: a run due sooner than that would be missed. A little over, for the time the commands take. */
const NEAR = MIN + 10_000;
/** How often a command is sent again for a routine that moved on and still stands as it needs. */
const TRIES = 5;

export const OFFLINE = "Not tested. Check the connection and try again.";
export const CHANGED = "Changed elsewhere. Try again.";
export const STARTING = "Its next run is about to start. Test it after that one.";
export const GATHERING = "Events are waiting for its next run. Test it after that one.";
const NOT = "Not tested";

export interface TestHost {
  send: (name: string, args: Record<string, Json>, opts: { expect: Expect[] }) => { answer: Promise<Answer> };
  /** Whether the line to the hub is open: a command made without one waits on the device, and goes whenever it is back. */
  online: () => boolean;
  /** Whether a test of the routine can be one run (`testsOnce`). */
  once: (r: Row) => boolean;
  now?: () => number;
}

const s = (v: unknown): string => (typeof v === "string" ? v : "");
const rowOf = (v: unknown): Row => (v && typeof v === "object" && !Array.isArray(v) ? (v as Row) : {});

/** What each of the two does, side by side: the rows of the sheet's table. `stay`: it is left on test. */
export function compared(r: Row, stay: boolean, n: Names = {}, now = Date.now()): Array<{ label: string; run: string; test: string }> {
  const does = rowOf(r.does);
  const programs = !!r.gate || s(does.kind) === "script" || s(rowOf(r.when).kind) === "watch";
  const every = s(rowOf(r.when).kind) === "every" ? everyLength(r.when) : 0;
  const next = typeof r.next_at === "number" && r.state === "on" ? moment(r.next_at, now) : "";
  const wakes = s(does.kind) === "turn" ? agent(r, n) : does.on_error ? "Agent" : "";
  return [
    ...(wakes ? [{ label: `Wakes ${wakes}`, run: s(does.kind) === "turn" ? "Yes" : "If it fails", test: "No" }] : []),
    ...(programs ? [{ label: "Runs programs", run: "Yes", test: "No" }] : []),
    { label: "Logged as", run: "Run", test: "Test" },
    // Going on test and back starts an interval over; a time of day is what it was. Said before the two times that come of
    // it, which are not the same.
    ...(next && every ? [{ label: cadence(r), run: "Goes on", test: "Starts over" }] : []),
    ...(next ? [{ label: "Next run", run: next, test: stay ? "Also a test" : every ? moment(now + every, now) : next }] : []),
  ];
}

/**
 * Why a routine that is on is not tested just now, or "": its next run is so near that the hub would refuse it for the
 * test's sake, or events wait for it, which the test would take. An interval of a minute or two is never further off, and
 * only starts over.
 */
export function heldUp(r: Row, now = Date.now()): string {
  if (r.state !== "on") return "";
  if (r.pending) return GATHERING;
  if (typeof r.next_at !== "number" || r.next_at - now >= NEAR) return "";
  const when = rowOf(r.when);
  return when.kind === "every" && Number(when.interval) <= 2 * MIN ? "" : STARTING;
}

/** How a command went: `moved` with the routine as it is now (null: gone), `lost` when no answer came. */
type Went = { got: "done"; rev: number } | { got: "refused"; why: string } | { got: "moved"; row: Row | null } | { got: "lost" };

/** Tests `r` once, `stay`: and leaves it on test. "" once all went as asked, else what to say. */
export async function testRun(r: Row, stay: boolean, host: TestHost): Promise<string> {
  const now = host.now ?? Date.now;
  const routine = s(r.id);
  const was = s(r.state);
  if (!host.online()) return OFFLINE;
  const held = heldUp(r, now());
  if (held) return held;

  const send = async (name: string, rev: number, still: (row: Row) => boolean): Promise<Went> => {
    for (let n = 1; ; n++) {
      let a: Answer;
      try {
        a = await host.send(name, { routine }, { expect: [{ row: { kind: "routine", id: routine }, rev }] }).answer;
      } catch {
        return { got: "lost" };
      }
      if (a.ok) return { got: "done", rev: a.rev };
      if (a.rejected?.why !== "expect") return { got: "refused", why: hubText(a.reason) || NOT };
      const seen = rowOf((Array.isArray(a.rejected.current) ? a.rejected.current : [])[0]);
      const row = seen.now ? rowOf(rowOf(seen.now).row) : null;
      if (!row || n >= TRIES || !still(row)) return { got: "moved", row };
      rev = Number(seen.rev);
    }
  };
  const testing = (row: Row): boolean => row.state === "test";

  let rev = Number(r.rev ?? 0);
  let why = "";
  // On test already, as it was found: only run, and left so.
  if (was !== "test") {
    const on = await send("routine.test", rev, (row) => row.state === was && host.once(row) && !heldUp(row, now()));
    // The hub said no, or it is no longer the routine that was asked about: nothing of it was changed.
    if (on.got === "refused") return on.why;
    if (on.got === "moved") return (on.row && on.row.state === was && heldUp(on.row, now())) || CHANGED;
    if (on.got === "done") rev = on.rev;
    else why = NOT;
  }
  // The line may have been slow: its next run is looked at again, as the routine had it before.
  if (!why) why = heldUp(r, now());
  if (!why) {
    const ran = await send("routine.run_now", rev, testing);
    if (ran.got === "done") rev = ran.rev;
    else why = ran.got === "refused" ? ran.why : ran.got === "moved" ? CHANGED : NOT;
  }
  if (stay || was === "test") return why;

  // Put back whatever the run answered, and even when nothing said it went on test: that answer may only have been lost,
  // and then the revision sent is the old one, whose refusal says how the routine stands. One that someone else has taken
  // off test meanwhile, or removed, is left as they have it.
  const back = await send(was === "off" ? "routine.turn_off" : "routine.turn_on", rev, testing);
  if (back.got === "done" || (back.got === "moved" && !(back.row && testing(back.row)))) return why;
  return was === "off" ? "It may still be on test. Pause it to put it back." : "It may still be on test. Resume it to put it back on its schedule.";
}
