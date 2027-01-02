// Category 7: chaos, concurrency and failover.
//   burst: N sandboxes at once (--burst, default 5): create, exec, destroy,
//     each throttled answer (rate_limited, capacity_exhausted) retried;
//   list pages: while the burst runs, `list` followed through its pages names
//     each burst sandbox exactly once;
//   WS drop: a WebSocket through the private endpoint cut mid-stream (the
//     mock's edge proxy drops it from the far side; live, the suite cuts it),
//     then dialed again and streaming;
//   hub restart (one restart, two rows): a job running in a sandbox when the
//     test hub stops; the hub started again on the same data reattaches to it
//     (it keeps running in the sandbox it had, #41574), its looks go on from
//     where its output was read to (a tick it prints after the restart comes
//     back; nothing shown twice, nothing lost), and once the job is stopped
//     it says it reattached, past all the job printed, and destroys that
//     sandbox; and (mock alone) a sandbox a job that already ended left behind
//     (its destroy fault-injected to fail until the hub is down) is reaped by
//     the restarted hub (live: skipped, live_not_forceable);
//   sandbox:auto failover: a fault-injected failing provider #1 (the bundled
//     mock, failing create with capacity_exhausted) ahead of the target #2:
//     a heavy job lands on #2. Plugin-direct, the spec's order rule is shown
//     on the target's own answers too.

import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { sleep } from "../../lib/proc.mjs";
import { createRunning } from "../lib/jobproto.mjs";
import { openWs, startProbe, urlAt } from "../lib/probe.mjs";
import { skip } from "../lib/scorecard.mjs";
import { baseArgs, box, drop, mockCalls, needCap, needField, needHub, needLifecycle, needMock, noteHubSandboxes, throttled } from "./common.mjs";
import { probePort } from "./cat3-thread-lifecycle.mjs";

export const id = 7;

/** The spec's rule for sandboxes tried in order: these codes end the tries; any other passes on. */
export const ENDS_TRIES = ["invalid_input", "bad_args", "unsupported", "not_found"];
export const passesOn = (code) => !ENDS_TRIES.includes(String(code ?? "").trim().toLowerCase());

export async function run(ctx, cat) {
  const p = ctx.plugin;
  let burstIds = [];
  let ws = null;
  let wsBox = null;
  try {
    await cat.check("parallel-burst", async () => {
      needLifecycle(ctx);
      if (ctx.aborted) throw new Error("aborting");
      const n = ctx.opts.burst;
      let retries = 0;
      const t0 = Date.now();
      const results = await Promise.allSettled(
        Array.from({ length: n }, async (_, i) => {
          const made = await throttled(() => createRunning(p, baseArgs(ctx, `c7-burst-${i}`)), { onRetry: () => retries++ });
          burstIds.push(made.id);
          const r = await p.call(["exec", "--", made.id, "sh", "-c", `echo burst-${i}`]);
          if (r.stdout.trim() !== `burst-${i}`) throw new Error(`sandbox ${i}: exec gave ${JSON.stringify(r.stdout.trim())}`);
          return { id: made.id, ms: Date.now() - t0 };
        }),
      );
      const failed = results.filter((r) => r.status === "rejected");
      cat.metric("burstN", n);
      cat.metric("burstRetries", retries);
      cat.metric("burstMs", Date.now() - t0);
      if (failed.length) throw new Error(`${failed.length} of ${n} failed: ${failed.map((f) => f.reason?.message).join("; ").slice(0, 600)}`);
      if (new Set(burstIds).size !== n) throw new Error("two creates answered the same id");
      return `${n} sandboxes at once: all created, ran, distinct ids, in ${Date.now() - t0} ms (${retries} throttled answer(s) retried)`;
    });

    await cat.check("list-pagination-consistency", async () => {
      needField(ctx, "live_sandboxes");
      if (!burstIds.length) skip("needs_burst", "no burst sandboxes");
      const { items, pages } = await p.follow(["list"], "sandboxes");
      const ids = items.map((s) => s.id);
      const dups = ids.filter((x, i) => ids.indexOf(x) !== i);
      if (dups.length) throw new Error(`list repeats ${[...new Set(dups)].join(", ")} across pages`);
      const missing = burstIds.filter((x) => !ids.includes(x));
      if (missing.length) throw new Error(`list misses ${missing.length} burst sandbox(es)`);
      if (p.fields().owning_thread) {
        const untagged = items.filter((s) => burstIds.includes(s.id) && !String(s.thread ?? "").startsWith(ctx.prefix));
        if (untagged.length) throw new Error("burst sandboxes are listed without the thread they were made for");
      }
      return `${items.length} item(s) over ${pages} page(s); each of the ${burstIds.length} burst sandboxes exactly once`;
    });

    await cat.check("burst-destroy", async () => {
      if (!burstIds.length) skip("needs_burst", "no burst sandboxes");
      const r = await Promise.allSettled(burstIds.map((sid) => p.ok(["destroy", "--", sid])));
      const bad = r.filter((x) => x.status === "rejected");
      if (bad.length) throw new Error(`${bad.length} destroy(s) failed: ${bad[0].reason?.message}`);
      const left = burstIds;
      burstIds = [];
      return `${left.length} destroyed at once`;
    });

    await cat.check("ws-drop-reconnect", async () => {
      needLifecycle(ctx);
      needCap(ctx, "endpoint");
      wsBox = (await createRunning(p, baseArgs(ctx, "c7-ws"))).id;
      const port = await probePort(ctx);
      try {
        await startProbe(p, wsBox, port, { stateDir: ctx.stateDir });
      } catch (e) {
        if (e.noRuntime) skip("sandbox_has_no_probe_runtime", e.message);
        throw e;
      }
      const ep = await p.ok(["endpoint", "--", wsBox, "--port", String(port)]);
      ctx.secrets.addEndpoint(ep);
      const url = urlAt(ep.url, "/ws");
      let tries = 0;
      for (;;) {
        try {
          ws = await openWs(url, ep.headers ?? {});
          break;
        } catch (e) {
          if (++tries > 15) throw e;
          await sleep(1000);
        }
      }
      ws.send("before");
      if ((await ws.next()) !== "before") throw new Error("no echo before the drop");
      let how;
      if (ctx.mock) {
        // The far side drops it: the mock's edge proxy cuts every connection of the sandbox.
        writeFileSync(join(ctx.mock.state, "boxes", wsBox, "drop-connections"), "1");
        if (!(await ws.whenClosed(10_000))) throw new Error("the injected drop did not close the WebSocket");
        how = "dropped by the provider edge (fault injected)";
      } else {
        ws.cut();
        how = "cut on the suite's side (a network drop)";
      }
      ws = await openWs(url, ep.headers ?? {});
      for (let i = 0; i < 5; i++) ws.send(`after ${i}`);
      for (let i = 0; i < 5; i++) if ((await ws.next()) !== `after ${i}`) throw new Error("the reconnected stream is out of order");
      return `WebSocket mid-stream ${how}; dialed again with the same endpoint, 5 frames streamed in order`;
    });

    await cat.check("failover-order-rule", async () => {
      // Plugin-direct: provider #1 (the failing mock) refuses with capacity_exhausted → the next is tried; the target (#2) makes it.
      needLifecycle(ctx);
      const f = ctx.failover;
      const r1 = await f.plugin.call(["create", "--image", ctx.opts.image, "--thread", ctx.tag("c7-failover-1")]);
      const code = f.plugin.errorCode(r1);
      if (r1.code === 0) throw new Error("the fault-injected provider #1 made a sandbox");
      if (!passesOn(code)) throw new Error(`#1 failed with ${code}, which would end the tries`);
      const made = await box(ctx, "c7-failover-2");
      await drop(ctx, made.id);
      // The target's own answers to what the hub must not pass on: an unknown create option / bad input ends the tries.
      const bad = await p.call(["create", "--image", ctx.opts.image, "--thread", ctx.tag("c7-bad"), "--pill-e2e-unknown-option", "x"]);
      if (bad.code === 0 && bad.json?.id) await drop(ctx, bad.json.id);
      const badCode = p.errorCode(bad);
      return `#1 → ${code} (passes on), #2 made ${made.id}; an unknown create option → ${badCode ?? `exit ${bad.code}`}${badCode && !passesOn(badCode) ? " (ends the tries)" : ""}`;
    });

    await cat.check("hub-sandbox-auto-failover", async () => {
      needHub(ctx, { node: true });
      const reg = await ctx.hub.registry();
      if (!reg.has("sandbox_provider.reorder")) skip("needs_hub_command", "the hub has no sandbox_provider.reorder");
      const f = ctx.failover;
      if (!f.hubProvider) f.hubProvider = await ctx.hub.addProvider({ program: f.plugin.program, name: `${ctx.prefix} failing`, credential: f.credential, heavy: true });
      const upd = await ctx.hub.cmd("sandbox_provider.update", { provider: ctx.hubProvider.id, use_for_heavy_jobs: true });
      if (!upd.ok) throw new Error(`sandbox_provider.update: ${JSON.stringify(upd).slice(0, 300)}`);
      const order = [f.hubProvider.id, ...(await ctx.hub.providers()).map((x) => x.id).filter((x) => x !== f.hubProvider.id)];
      const ro = await ctx.hub.cmd("sandbox_provider.reorder", { providers: order });
      if (!ro.ok) throw new Error(`sandbox_provider.reorder: ${JSON.stringify(ro).slice(0, 300)}`);
      const { thread } = await ctx.hubMachineThread();
      const before = mockCalls(f.mock).filter((c) => c.cmd === "create").length;
      const j = await ctx.hub.jobStart({ thread, command: "echo failed-over", sandbox: { upload: false } });
      if (!j.id) throw new Error(`job.start: ${JSON.stringify(j.out).slice(0, 300)}`);
      const row = await ctx.hub.jobEnd(j.id, 300_000);
      const text = await ctx.hub.jobOutput(j.id);
      const tried = mockCalls(f.mock).filter((c) => c.cmd === "create").length - before;
      if (row.state !== "done" || !text.includes("failed-over")) throw new Error(`the job ${row.state} (${row.reason ?? ""})`);
      if (tried < 1) throw new Error("provider #1 was never tried: the job did not go through sandbox:auto in order");
      // Back to the target alone for heavy jobs.
      await ctx.hub.cmd("sandbox_provider.update", { provider: f.hubProvider.id, use_for_heavy_jobs: false });
      return `job.start sandbox:{} with #1 failing (capacity_exhausted, tried ${tried}×) → ran on #2 (${ctx.hubProvider.name}), done`;
    });

    // One hub restart, two rows: the reattach (every provider) and the orphan reap (a fault only the bundled mock
    // can inject). `reap` is what the restart found of the orphan: null until the restart ran with one set up.
    let reap = null;
    await cat.check("hub-restart-reattaches-running-job", async () => {
      needHub(ctx, { node: true });
      needField(ctx, "live_sandboxes");
      // The job's sandbox is found at the provider by the thread it was made for: without owning_thread it could not be told apart.
      needField(ctx, "owning_thread");
      const { thread } = await ctx.hubMachineThread();
      const at = async (id) => (await p.follow(["list"], "sandboxes")).items.some((s) => s.id === id);
      // An orphan (mock alone: the fault is the mock's): a job that ended while its provider could not destroy
      // its sandbox. The hub notes that sandbox as left behind; no job of it runs any more. The fault stays on
      // until the hub is down, so only the restarted hub can be what destroys it. Its own row
      // (hub-restart-reaps-orphans) tells how that went: a failure here is noted for it, never this row's.
      const faultsFile = ctx.mock ? join(ctx.mock.state, "faults.json") : null;
      const faultsBefore = faultsFile && existsSync(faultsFile) ? JSON.parse(readFileSync(faultsFile, "utf8")) : (ctx.opts.faults ?? {});
      let orphan = null;
      let orphanError = null;
      let restored = !ctx.mock;
      // The ticking job, and whether it was stopped: one this check leaves (it threw after starting it) is stopped
      // on the way out, not left ticking for 1200 s.
      let j = null;
      let stopped = false;
      const restore = () => {
        if (!restored) ctx.mock.faults(faultsBefore);
        restored = true;
      };
      try {
        if (ctx.mock) {
          try {
            ctx.mock.faults({ ...faultsBefore, destroy_fail: true });
            const o = await ctx.hub.jobStart({ thread, command: "echo left-behind", sandbox: { provider: ctx.hubProvider.id, upload: false } });
            if (!o.id) throw new Error(`job.start (orphan): ${JSON.stringify(o.out).slice(0, 300)}`);
            const orow = await ctx.hub.jobEnd(o.id, 300_000);
            const otext = await ctx.hub.jobOutput(o.id);
            const made = otext.match(/\bmade (\S+) on \S/)?.[1] ?? null;
            if (!made) throw new Error(`the orphan job (${orow.state}) never said which sandbox it made`);
            ctx.ledger.noteHubMade(made);
            if (!/could not be destroyed/.test(otext) || !(await at(made))) throw new Error(`the orphan job's sandbox ${made} was destroyed despite the injected destroy fault`);
            orphan = made;
          } catch (e) {
            orphanError = e.message;
            // No orphan to keep for the restarted hub: the fault goes now, not only once the hub is down.
            restore();
          }
        }
        // A job running in its sandbox when the hub stops. `Running` is recorded once the job is placed, before its
        // sandbox is made; the hub notes the job in its journal (what a restarted hub reattaches by) only right
        // before it asks the command to start. Output reaches the hub only through looks after that start, so the
        // marker in the job's output proves the note is there. Its sandbox is the one the same output says it made.
        // It then prints a numbered tick each second: one printed after the restart coming back proves the
        // restarted hub's looks go on, and the ticks running 1..N once each that they go on from where its
        // output was read to (nothing shown twice, nothing lost).
        const STARTED = "pill-e2e-c7-started";
        const TICK = "pill-e2e-c7-tick-";
        const ticks = (text) => [...text.matchAll(new RegExp(`(?:^|\\n)${TICK}(\\d+)(?=\\r?\\n)`, "g"))].map((m) => ({ n: Number(m[1]), at: m.index }));
        j = await ctx.hub.jobStart({ thread, command: `echo ${STARTED}; i=0; while [ "$i" -lt 1200 ]; do i=$((i+1)); echo ${TICK}$i; sleep 1; done`, sandbox: { provider: ctx.hubProvider.id, upload: false } });
        if (!j.id) throw new Error(`job.start: ${JSON.stringify(j.out).slice(0, 300)}`);
        let sb = null;
        let started = false;
        let jrow = null;
        let text = "";
        // As long as the hub itself gives the job to get there: placed, then made (CREATE_WITHIN, 300 s) and booted
        // (RUNNING_WITHIN, 300 s), one after the other, then started. A job that gets there sooner, or ends, ends the wait.
        const end = Date.now() + 600_000;
        while (!(sb && started) && Date.now() < end) {
          text = await ctx.hub.jobOutput(j.id);
          const made = text.match(/\bmade (\S+) on \S/)?.[1];
          if (made) sb = { id: made };
          started = text.split("\n").some((l) => l.trim() === STARTED);
          jrow = await ctx.hub.job(j.id);
          if (jrow && !["queued", "running", "starting", "asked"].includes(jrow.state)) break;
          if (!(sb && started)) await sleep(1000);
        }
        if (!sb) throw new Error(`the job never said which sandbox it made (job ${jrow?.state})`);
        if (!started) throw new Error(`the job's command never printed ${STARTED} in ${sb.id} (job ${jrow?.state} ${jrow?.reason ?? ""})`);
        if (jrow?.state !== "running") throw new Error(`the job is ${jrow?.state} (${jrow?.reason ?? ""}) before the hub stops, not running`);
        if (!(await at(sb.id))) throw new Error(`the job's sandbox ${sb.id} is not at the provider`);
        // Everything the hub made so far (category 3's thread sandboxes too), noted before it stops: the restarted
        // hub's own list may not show a thread sandbox from before, and the sweep destroys these by id.
        ctx.ledger.noteHubMade(sb.id);
        await noteHubSandboxes(ctx);
        const tickBefore = ticks(await ctx.hub.jobOutput(j.id)).at(-1)?.n ?? 0;
        const t0 = Date.now();
        ctx.hub = await ctx.hub.restart({ whileDown: restore });
        restore();
        // The last tick the restarted hub shows at first: the hub before it may have taken in more than `tickBefore`
        // while it stopped, and that output is read back from its disk. Only a tick past this one is the restarted
        // hub's own look at the sandbox.
        const tickRestarted = Math.max(tickBefore, ticks(await ctx.hub.jobOutput(j.id)).at(-1)?.n ?? 0);
        // After the restart, two things are watched at once, within 240 s of it: the reattach to the job still
        // running (#41574; this row), seen as its ticks go on, and, with an orphan left, the hub destroying it (its own
        // row). Neither waits on the other: a slow reap, or a provider list that fails while looking for the orphan,
        // never holds back or fails the reattach; each one's time is from the restart to the moment it was first seen.
        if (orphanError) reap = { error: `the orphan was never left behind: ${orphanError}` };
        let reattachMs = null;
        let reapMs = null;
        let reapPending = Boolean(orphan);
        let reapLookedAt = 0;
        try {
          while ((reattachMs === null || reapPending) && Date.now() - t0 < 240_000) {
            if (reattachMs === null && ticks(await ctx.hub.jobOutput(j.id)).some((t) => t.n > tickRestarted)) reattachMs = Date.now() - t0;
            if (reapPending && Date.now() - reapLookedAt >= 2000) {
              reapLookedAt = Date.now();
              try {
                if (!(await at(orphan))) {
                  reapMs = Date.now() - t0;
                  reapPending = false;
                }
              } catch (e) {
                reap = { error: `the provider's list failed while looking for orphan sandbox ${orphan} after the restart: ${e.message}` };
                reapPending = false;
              }
            }
            if (reattachMs === null || reapPending) await sleep(1000);
          }
        } finally {
          // The orphan's row is told whatever became of this loop. Marked reaped only once it is gone: one still
          // there is in the ledger, so the sweep destroys it.
          if (orphan && !reap) {
            if (reapMs !== null) {
              ctx.reaped.add(orphan);
              cat.metric("reapMs", reapMs);
              reap = { detail: `hub stopped with orphan sandbox ${orphan} left behind (its destroy failed until then); started again on the same data, it destroyed it in ${reapMs} ms` };
            } else {
              reap = { error: `the hub restarted but orphan sandbox ${orphan} was still at the provider ${Math.round((Date.now() - t0) / 1000)} s later (its job ended before the restart)` };
            }
          }
        }
        const reattached = reattachMs !== null;
        const row = await ctx.hub.job(j.id);
        if (!reattached) throw new Error(`the restarted hub never reattached to job ${j.id} in ${sb.id}: no tick past ${tickRestarted} came back (job ${row?.state}; last tick before the stop: ${tickBefore})`);
        if (row?.state !== "running") throw new Error(`the reattached job is ${row?.state} (${row?.reason ?? ""}), not running`);
        if (!(await at(sb.id))) throw new Error(`the restarted hub destroyed sandbox ${sb.id}, which its reattached job still runs in`);
        // From the restart to the first tick of the restarted hub's own, however long the orphan's reap took.
        cat.metric("reattachMs", reattachMs);
        // Nothing shown twice, nothing lost: read while the job runs, and again once it was stopped.
        const onceEach = (out) => {
          const all = ticks(out).map((t) => t.n);
          const broken = all.findIndex((n, i) => n !== i + 1);
          if (broken !== -1) throw new Error(`the job's ticks do not run 1..N once each across the restart: tick ${all[broken]} where ${broken + 1} was due (around: ${all.slice(Math.max(0, broken - 3), broken + 4).join(", ")})`);
          const startedTimes = out.split("\n").filter((l) => l.trim() === STARTED).length;
          if (startedTimes !== 1) throw new Error(`${STARTED} shown ${startedTimes} times: output from before the restart was shown again`);
          return all.length;
        };
        cat.metric("ticksAcrossRestart", onceEach(await ctx.hub.jobOutput(j.id)));
        // Stopped on the restarted hub, the reattached job's sandbox (made for it alone) goes with it.
        const t1 = Date.now();
        const stop = await ctx.hub.cmd("job.stop", { job: j.id });
        if (!stop.ok) throw new Error(`job.stop: ${JSON.stringify(stop).slice(0, 300)}`);
        stopped = true;
        const ended = await ctx.hub.jobEnd(j.id, 120_000);
        // The hub says it reattached only once it no longer looks at the job (said sooner, the line would move the
        // offsets of what the job printed): in its output now, past every tick.
        text = await ctx.hub.jobOutput(j.id);
        const shown = onceEach(text);
        const said = `hub restarted; reattached to ${sb.id}`;
        const saidAt = text.indexOf(said);
        if (saidAt === -1) throw new Error(`the stopped job (${ended.state}) never said "${said}"`);
        const late = ticks(text).find((t) => t.at > saidAt);
        if (late) throw new Error(`tick ${late.n} is shown after "${said}", which is said past all the job printed`);
        let gone = false;
        while (!gone && Date.now() - t1 < 240_000) {
          gone = !(await at(sb.id));
          if (!gone) await sleep(2000);
        }
        ctx.reaped.add(sb.id);
        if (!gone) throw new Error(`the reattached job was stopped (${ended.state}) but its sandbox ${sb.id} was left at the provider`);
        cat.metric("stopReapMs", Date.now() - t1);
        return `hub stopped mid-job (tick ${tickBefore} shown); started again on the same data, it reattached to job ${j.id} in ${sb.id}, still running; its looks went on: ticks 1..${shown} once each, ${shown - tickRestarted} of them first shown after the restart; stopped, it said it reattached, and its sandbox was destroyed in ${Date.now() - t1} ms (job ${ended.state})`;
      } finally {
        restore();
        if (j?.id && !stopped) await ctx.hub.cmd("job.stop", { job: j.id }).catch(() => {});
      }
    });

    await cat.check("hub-restart-reaps-orphans", async () => {
      needHub(ctx, { node: true });
      needField(ctx, "live_sandboxes");
      needField(ctx, "owning_thread");
      needMock(ctx, "a destroy that fails until the hub is down");
      if (!reap) skip("needs_hub_restart", "the hub was never restarted with an orphan to reap: see hub-restart-reattaches-running-job");
      if (reap.error) throw new Error(reap.error);
      return reap.detail;
    });
  } finally {
    try {
      ws?.close();
    } catch {}
    for (const sid of burstIds) await drop(ctx, sid);
    await drop(ctx, wsBox);
  }
}
