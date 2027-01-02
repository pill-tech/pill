// Pictures for #64000 m3 (UI Quality Gate L2): a thread opened again never says where it last ran ("This Mac") on its
// place chip while where work may run is read (`places.targets`), only where it is set to run ("Any place"). The real
// app on the demo's hub, for each size and mode: a thread left and opened again with the hub live, its composer made anew
// (enough others opened meanwhile that its pane is let go of, shell/keptPanes.ts; `bad` if it was not), every word its chip
// draws kept with the frames it stood for, its width and where it starts, and any frame the composer stood without it
// (`no chip`; `painted without`, those of them still so after the frame was painted);
// then opened again with the hub stopped, so the picture is of that very moment (`-1-reading`), the list a press opens
// then (`-2-open-reading`), the same list left open as the hub answers (`-3-open-answered`), and the chip after
// (`-4-answered`), on a phone once a finger has opened its composer, one line at rest with no chip in sight; `-close` is
// the composer or the list alone. The thread is at rest first, so pictures of two builds
// differ in the chip alone. Desktop 1440x900 (a mouse), tablet 834x1194 and phone 390x844 (a finger), Ink (dark) and
// Paper (light). Not a test: exits 1 when a chip said more than one word, moved, came after its composer was painted, or
// its list changed with the answer. Then opened from Inbox as the page's first thread, no shared watch kept (`-cold`), noted alone.
// Then the same thread set to run at a machine, that machine's name throughout (`-machine-`), and at
// cloud sandboxes tried in order, the first and its count throughout (`-chain-`); then with the first of those seen
// paused by its operator, Unavailable in the list from the start (`-paused-`); then a thread that never ran (one that
// lives on a machine stays there, whatever new runs start at), set nowhere, where new runs start at that paused one and
// one machine alone can take work, its chip there from the start all the same (`-paused-start-`).
// CHROME=… node test/place-chip-steady-shots.mjs <folder> [--dist=<a build of the app>] [--only=desktop|tablet|phone]

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { addChain, cmd, must } from "./failover-world.mjs";
import { load } from "./ts.mjs";

const J = JSON.stringify;
const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const arg = (name) => process.argv.find((a) => a.startsWith(`--${name}=`))?.slice(name.length + 3);
const out = resolve(process.argv[2] ?? "shots/place-chip-steady");
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub], { timeout: 30_000 }).toString()).result.map((r) => r.row);
const notes = [];
const bad = [];

const { KEEP_ALIVE_DESKTOP, KEEP_ALIVE_PHONE } = await load("shell/keptPanes");

// The composer on screen, never one of a pane kept out of sight, nor the New thread screen's while it is leaving.
const COMP = `[...document.querySelectorAll('.comp:not([data-parked] *)')].find((c) => !c.__new)`;
const CHIP = `${COMP}?.querySelector('.pkc.plc')`;
const WORD = `(${CHIP}?.textContent.trim() ?? '')`;
const LIST = `document.querySelector('.pkp.plp')`;
// The open list as it is read: its head, its groups, each choice (ticked, unavailable), and whether the focus is in it.
const LISTED = `(() => {
  const p = ${LIST};
  if (!p) return null;
  const w = (e) => e.textContent.trim();
  return { head: w(p.querySelector('.pkh')), groups: [...p.querySelectorAll('.pkgl')].map(w), options: [...p.querySelectorAll('[role=option]')].map((o) => (o.getAttribute('aria-selected') === 'true' ? '✓ ' : '') + w(o)), focus: p.contains(document.activeElement) };
})()`;
// Every word the chip draws, its width and where it starts, and how many frames each stood for, from now until asked.
const WATCH = `(() => {
  const seen = (window.__chip = []);
  window.__chipStop = false;
  window.__chipBare = 0;
  const bare = () => !!${COMP} && !${CHIP};
  const tick = () => {
    // A task posted from a frame runs once it is painted.
    if (bare()) {
      const after = new MessageChannel();
      after.port1.onmessage = () => bare() && window.__chipBare++;
      after.port2.postMessage(0);
    }
    const c = ${CHIP}, b = c?.getBoundingClientRect();
    const at = c ? Math.round(b.width) + ' wide at ' + Math.round(b.left) : '';
    const w = c ? ${WORD} : ${COMP} ? 'no chip' : '';
    if (w) seen.at(-1)?.[0] === w && seen.at(-1)[2] === at ? seen.at(-1)[1]++ : seen.push([w, 1, at]);
    if (!window.__chipStop) requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
  return true;
})()`;

/** The screen, and `box` (an element) alone beside it with 12 round it, twice as large. */
async function shot(app, name, box) {
  const g = await app.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(out, `${name}.png`), Buffer.from(g.data, "base64"));
  const r = await app.run(`(() => { const r = (${box})?.getBoundingClientRect(); return r && { x: r.left, y: r.top, w: r.width, h: r.height, vw: innerWidth, vh: innerHeight }; })()`);
  if (!r) return;
  const x = Math.max(0, r.x - 12), y = Math.max(0, r.y - 12);
  const clip = { x, y, width: Math.min(r.vw, r.x + r.w + 12) - x, height: Math.min(r.vh, r.y + r.h + 12) - y, scale: 2 };
  const c = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false, clip });
  writeFileSync(join(out, `${name}-close.png`), Buffer.from(c.data, "base64"));
}

for (const [device, width, height] of [
  ["desktop", 1440, 900],
  ["tablet", 834, 1194],
  ["phone", 390, 844],
].filter(([d]) => !arg("only") || d === arg("only"))) {
  const touch = device !== "desktop";
  const app = await openApp({ width, height, hover: !touch, quiet: true, dist: arg("dist") ? resolve(arg("dist")) : "" });
  let paused = 0;
  let chain = null;
  // A thread that never ran, so it lives nowhere yet and takes what new runs start at; one for both modes.
  let unrun = null;
  const neverRan = () => {
    const title = "Plan the next release";
    must(app.hub, "thread.create", { project: null, title, harness: "claude-code" });
    const made = rows(app.hub, "thread").find((t) => t.title === title);
    if (!made || made.node || made.sandbox_provider) throw new Error(`the thread just made lives somewhere already: ${J(made)}`);
    return made;
  };
  try {
    const mac = rows(app.hub, "place").find((p) => p.name === "This Mac");
    const threads = rows(app.hub, "thread").filter((t) => t.place === mac.id && !t.target && !t.assistant && !t.parent && t.state !== "running");
    notes.push(`${device}: ${threads.length} threads that last ran at This Mac and name no target`);
    const all = rows(app.hub, "thread").filter((t) => !t.assistant && !t.parent && t.state !== "archived");
    const keep = device === "phone" ? KEEP_ALIVE_PHONE : KEEP_ALIVE_DESKTOP;
    const others = (t) => all.filter((o) => o.id !== t.id).slice(0, keep);
    if (all.length <= keep) throw new Error(`only ${all.length} threads: too few to let go of a pane`);
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: device === "phone" });
    if (touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of ["ink", "paper"]) {
      const tag = `${device}-${mode === "ink" ? "dark" : "light"}`;
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}' && __pill.the().status.caughtUp`, 30_000);
      if (touch) await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "any-hover", value: "none" }, { name: "pointer", value: "coarse" }] });
      const open = (t) => app.run(`__pill.go({ project: ${J(t.project ?? null)}, screen: { kind: "thread", id: ${J(t.id)} } })`);
      // Left for as many others as are kept, so its pane is let go of and it is opened anew.
      const leave = async (t) => {
        await app.run(`(document.querySelectorAll('.comp').forEach((c) => (c.__before = true)), true)`);
        for (const o of others(t)) {
          await open(o);
          await wait(250);
        }
        await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
        await wait(700);
        await app.run(`(document.querySelectorAll('.comp:not([data-parked] *)').forEach((c) => (c.__new = true)), true)`);
      };
      const anew = async (what) => {
        if (await app.run(`${COMP}?.__before === true`)) bad.push(`${what}: its composer was kept, not made anew`);
      };
      // A phone's composer is one line at rest, its chip out of sight, and opens under a finger.
      const written = async () => {
        if (device !== "phone") return;
        const p = await app.run(`(() => { const r = ${COMP}.querySelector('#msg').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [p] });
        await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
        await app.until(`!!${CHIP}?.getClientRects().length`, 5_000);
      };
      // The first of them whose chip rests at Any place: nothing set, nothing inherited.
      let thread = null;
      for (const t of threads.slice(0, 12)) {
        await open(t);
        await app.until(`!!${CHIP}`, 8_000).catch(() => null);
        await wait(700);
        if ((await app.run(WORD)) === "Any place") {
          thread = t;
          break;
        }
      }
      if (!thread) throw new Error("no thread whose chip rests at Any place");
      // At rest: the demo's own first turn told, so each picture shows the same thread.
      const busy = () => ["running", "queued", "starting"].includes(rows(app.hub, "thread").find((t) => t.id === thread.id)?.state);
      for (let i = 0; i < 120 && busy(); i++) await wait(1000);
      if (busy()) notes.push(`${tag}: its thread still works`);

      // The hub sees a provider paused, or not any more, as a job of its own is refused there; a sighting is kept two minutes.
      const seenPaused = async (paused, name = "Home Sandbox") => {
        const id = chain.ids[name];
        const told = () => (rows(app.hub, "workspace")[0].sandbox_paused ?? []).includes(id);
        const said = cmd(app.hub, "job.start", { thread: threads.at(-1).id, command: "true", sandbox: { provider: id, upload: false } });
        for (let i = 0; i < 80 && told() !== paused; i++) await wait(250);
        if (told() !== paused) throw new Error(`the pause of ${name} was ${paused ? "not seen" : "not let go"}: ${J(said)}`);
      };
      // One target left that takes work, a machine itself: each provider paused, each other machine too, its Isolated VM off.
      const rested = [];
      let vmOff = null;
      const oneLeft = async () => {
        for (const name of Object.keys(chain.ids)) {
          chain.pause(name);
          await seenPaused(true, name);
        }
        const machines = rows(app.hub, "node").filter((n) => !n.sandbox && !n.revoked && (n.state ?? "running") === "running");
        const kept = machines.find((n) => n.id === mac.node) ?? machines[0];
        for (const n of machines.filter((n) => n !== kept)) {
          must(app.hub, "node.pause", { node: n.id });
          rested.push(n.id);
        }
        if (kept.vm?.enabled !== false) {
          must(app.hub, "node.vm_configure", { node: kept.id, enabled: false });
          vmOff = kept.id;
        }
        must(app.hub, "workspace.set_target", { target: `sandbox:${chain.ids["Home Sandbox"]}` });
      };
      const allBack = async () => {
        must(app.hub, "workspace.set_target", { target: null });
        if (vmOff) must(app.hub, "node.vm_configure", { node: vmOff, enabled: true });
        vmOff = null;
        for (const node of rested.splice(0)) must(app.hub, "node.resume", { node });
        for (const name of Object.keys(chain.ids)) {
          chain.unpause(name);
          await seenPaused(false, name);
        }
      };
      const machine = rows(app.hub, "node").find((n) => n.name === "Studio server");
      for (const [more, rests, target] of [["", "Any place", null], ["-machine", machine.name, `node:${machine.id}`], ["-chain", "Home Sandbox+3 failovers", "sandbox:auto"], ["-paused", "Home Sandbox+3 failovers", "sandbox:auto"], ["-paused-start", "Home Sandbox", null]]) try {
        const at = more === "-paused-start" ? (unrun ??= neverRan()) : thread;
        if (more) {
          if (more === "-chain") chain ??= addChain(app.hub);
          if (more === "-paused") {
            chain.pause("Home Sandbox");
            await seenPaused(true);
          }
          if (more === "-paused-start") await oneLeft();
          must(app.hub, "thread.set_target", { thread: at.id, target });
          if (more === "-paused-start") {
            const offered = JSON.parse(execFileSync(HUB, ["read", "places.targets", J({ thread: at.id }), "--data", app.hub], { timeout: 30_000 }).toString()).result.groups.flatMap((g) => g.targets);
            const takes = offered.filter((x) => x.available).map((x) => x.label);
            notes.push(`${tag}${more}: what can take its work, as the hub says: ${J(takes)}`);
            if (takes.length !== 1) bad.push(`${tag}${more}: more than one thing, or none, can take its work: ${J(takes)}`);
          }
          if (at !== thread) await open(at);
          await app.until(`${WORD} === ${J(rests)}`, 15_000).catch(async () => {
            throw new Error(`its chip says ${J(await app.run(WORD))}, not ${J(rests)}`);
          });
        }
        // Left and opened again, the hub live: what a person sees.
        await leave(at);
        await app.run(`__pill.go({ project: ${J(at.project ?? null)}, screen: { kind: "thread", id: ${J(at.id)} } }); ${WATCH}`);
        await wait(1200);
        const seen = await app.run(`(window.__chipStop = true, window.__chip)`);
        const bare = await app.run(`window.__chipBare`);
        await anew(`${tag}${more}: live`);
        if (device === "phone") {
          await written();
          await app.run(WATCH);
          await wait(1200);
          const shown = await app.run(`(window.__chipStop = true, window.__chip)`);
          notes.push(`${tag}${more}: opened under a finger, live: ${shown.map(([w, n, at]) => `${w} (${n} frames, ${at})`).join(" -> ")}`);
          if (shown.length !== 1 || shown[0][0] !== rests || shown[0][2].startsWith("0 wide")) bad.push(`${tag}${more}: opened under a finger ${J(shown)}`);
        }
        notes.push(`${tag}${more}: opened again, live: ${seen.map(([w, n, at]) => `${w} (${n} frames${at ? `, ${at}` : ""})`).join(" -> ")}; painted without: ${bare}`);
        if (seen.length !== 1 || seen[0][0] !== rests || bare) bad.push(`${tag}${more}: live ${J(seen)}, painted without its chip ${bare}`);

        // Opened again with the hub stopped: the pictures are of the moment before its answer.
        await leave(at);
        paused = Number(execFileSync("pgrep", ["-f", `${HUB} run`]).toString().trim().split("\n")[0]);
        process.kill(paused, "SIGSTOP");
        await open(at);
        await app.until(`!!${CHIP}`, 10_000);
        await wait(600);
        await anew(`${tag}${more}: the hub stopped`);
        await written();
        await wait(400);
        const reading = await app.run(`({ word: ${WORD}, name: ${CHIP}.getAttribute('aria-label') })`);
        await shot(app, `${tag}${more}-1-reading`, COMP);
        await app.run(`(${CHIP}.click(), true)`);
        await app.until(`!!${LIST}?.querySelector('[role=option]')`, 10_000);
        await wait(500);
        const list = await app.run(LISTED);
        await shot(app, `${tag}${more}-2-open-reading`, LIST);
        process.kill(paused, "SIGCONT");
        paused = 0;
        await wait(1500);
        const after = await app.run(LISTED);
        await shot(app, `${tag}${more}-3-open-answered`, LIST);
        if (after) await app.run(`(${CHIP}.click(), true)`);
        await app.until(`!${LIST}`, 5_000);
        await wait(300);
        const answered = await app.run(`({ word: ${WORD}, name: ${CHIP}.getAttribute('aria-label') })`);
        await shot(app, `${tag}${more}-4-answered`, COMP);
        notes.push(`${tag}${more}: before the answer ${J(reading)}, after it ${J(answered)}`);
        notes.push(`${tag}${more}: its list before the answer ${J(list)}, after it ${J(after)}`);
        if (J(reading) !== J(answered)) bad.push(`${tag}${more}: before the answer ${J(reading)}, after it ${J(answered)}`);
        if (J(list) !== J(after)) bad.push(`${tag}${more}: its list before the answer ${J(list)}, after it ${J(after)}`);
      } catch (e) {
        // One that cannot be recorded is said, and the rest are all the same.
        bad.push(`${tag}${more}: ${String(e?.message ?? e).slice(0, 400)}`);
        if (paused) process.kill(paused, "SIGCONT");
        paused = 0;
      }
      await allBack();
      must(app.hub, "thread.set_target", { thread: thread.id, target: null });
      await wait(700);
      // The page anew, so no pane is kept that would hold the shared watches (thread/sharedRows.ts, 10 s).
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}&cold` });
      await app.until(`location.search.endsWith('cold') && typeof __pill !== 'undefined' && __pill.the().status.caughtUp`, 30_000);
      await app.run(`__pill.go({ project: null, screen: { kind: "needs", home: true } })`);
      await wait(12_000);
      await app.run(`__pill.go({ project: ${J(thread.project ?? null)}, screen: { kind: "thread", id: ${J(thread.id)} } }); ${WATCH}`);
      await wait(1200);
      const cold = await app.run(`(window.__chipStop = true, { seen: window.__chip, bare: window.__chipBare })`);
      notes.push(`${tag}-cold: ${cold.seen.map(([w, n]) => `${w} (${n} frames)`).join(" -> ")}; painted without: ${cold.bare}`);
    }
  } catch (e) {
    bad.push(`${device}: ${String(e?.message ?? e).slice(0, 400)}`);
  } finally {
    if (paused) process.kill(paused, "SIGCONT");
    chain?.done();
    await app.close();
  }
}
writeFileSync(join(out, "notes.txt"), [...notes, ...bad.map((b) => `BAD ${b}`)].join("\n") + "\n");
console.log(notes.join("\n"));
if (bad.length) {
  console.error(`\nNot steady:\n${bad.join("\n")}`);
  process.exit(1);
}
