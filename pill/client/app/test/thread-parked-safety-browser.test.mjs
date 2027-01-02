// What a thread kept out of sight (shell/keptPanes.ts) may not keep: a secret typed into one of its asks, a page of its
// own still running, sound, or a window over the thread that took its place. The real app against a real hub, in a real
// Chrome.
//
// - A vault's credential, the Vault password and a share's password, typed and shown, are in no field, no attribute and
//   no word of the parked pane, nor in the field come back to, which is covered again and takes words again.
// - An html-view's and a pill.link card's page go as their thread does: none is left on the page, nothing of theirs takes
//   the keyboard from the thread on screen, and Back is the app's still. Come back to, each is loaded again in the room it
//   had: nothing under it moves. Sound and film stop.
// - The Attach window of an ask's comment goes with its thread, and the next one is not left inert under it.
//
//   node --test test/thread-parked-safety-browser.test.mjs      (in pill/client/app, after a build and the stand-in hub)

import { test } from "node:test";
import assert from "node:assert/strict";
import { HUB, J, cmd, madeId, rows, sleep } from "./asks-interactive-world.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";
import { PASSWORD, keySaved, setPassword, stock, type, vaultApp } from "./vault-password-world.mjs";

const PANE = `document.querySelector('.app.r27>.th.pane:not(.home-th):not([data-parked])')`;
const PARKED = `[...document.querySelectorAll('.app.r27>[data-parked]')]`;
const FRAMES = `[...document.querySelectorAll('iframe')].filter((f) => /\\/sandbox\\/frame/.test(f.src))`;

async function goThread(app, id) {
  await app.until(`!!__pill.the().row('thread', ${J(id)})`, 30_000);
  await app.run(`(__pill.go({ project: __pill.the().row('thread', ${J(id)})?.project ?? null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
  await app.until(`location.hash.includes(${J(id)}) && __pill.marks.thread === ${J(id)} && !!${PANE}?.querySelector('.msgs') && !!${PANE}.querySelector('#msg')`, 30_000);
}

/** Scrolls the thread by wheel, as a reader does, until `q` is in the middle of it; to its end for null. */
async function wheelTo(app, q) {
  for (let i = 0; i < 60; i++) {
    const at = await app.run(`(() => { const s = ${PANE}.querySelector('.msgs'), r = s.getBoundingClientRect(), e = ${q ? `s.querySelector(${J(q)})?.getBoundingClientRect()` : "null"}; const mid = r.top + r.height / 2; return { x: Math.round(r.left + 12), y: Math.round(mid), by: Math.round(e ? e.top + e.height / 2 - mid : ${q ? "0" : "s.scrollHeight - s.scrollTop - s.clientHeight"}) }; })()`);
    if (Math.abs(at.by) <= 40) return;
    await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: at.x, y: at.y, deltaX: 0, deltaY: Math.max(-400, Math.min(400, at.by)) });
    await sleep(120);
  }
  assert.fail(`${q ?? "the end"} was never reached`);
}

/** The app on a hub that offers a Vault password, a vault lent for one lease, and pill.link cards. */
async function opened(signal) {
  const had = process.env.PILL_STAND_IN_VAULTS;
  process.env.PILL_STAND_IN_VAULTS = "1";
  try {
    return await vaultApp({ features: "vault_sync_ui,vault_lease,pill_link_cards", hover: true, signal });
  } finally {
    if (had === undefined) delete process.env.PILL_STAND_IN_VAULTS;
    else process.env.PILL_STAND_IN_VAULTS = had;
  }
}
const post = (app, path, body) => fetch(`http://127.0.0.1:${app.port}${path}`, { method: "POST", body: J(body) }).then((r) => r.json());
/** One of the thread's own tools, called through the hub's dispatch. */
async function tool(app, thread, name, args) {
  const got = await post(app, "/__demo/tool", { thread, tool: name, arguments: args });
  assert.ok(got.ok && !got.out?.error, `${name}: ${J(got)}`);
  return JSON.parse(typeof got.out === "string" ? got.out : (got.out.content ?? J(got.out)));
}
/** A thread that has had a turn, and rests: one that lives on the demo's machine, whose tool calls the hub takes. */
async function worker(app, project, title) {
  const id = madeId(cmd(app.hub, "thread.create", { project, title, harness: "claude-code" }));
  assert.ok(id, title);
  cmd(app.hub, "thread.send", { thread: id, text: "Get ready" });
  for (const end = Date.now() + 90_000; ; await sleep(300)) {
    const row = rows(app.hub, "thread").find((t) => t.id === id);
    if (row?.node && row.last_turn && !["running", "queued"].includes(row.state)) return id;
    assert.ok(Date.now() < end, `${title} never had its turn: ${J({ state: row?.state, node: row?.node })}`);
  }
}

test("what is typed into a secret's field is not kept with its thread", { timeout: 480_000 }, async (t) => {
  const app = await opened(t.signal);
  try {
    const { project, thread: unlock } = stock(app);
    await setPassword(app, PASSWORD);
    await keySaved(app);
    const other = madeId(cmd(app.hub, "thread.create", { project, title: "Somewhere else", harness: "claude-code" }));

    // Each ask in a thread of its own.
    const done = (out, what) => (assert.ok(out?.ok !== false && out?.result?.ok !== false, `${what}: ${J(out)}`), out);
    const studio = rows(app.hub, "node").find((n) => !n.revoked && !n.sandbox && /studio/i.test(String(n.name)));
    done(cmd(app.hub, "integration.connect", { integration_id: "bitwarden", default_node: studio.id }), "the vault");
    done(cmd(app.hub, "integration.profile_add", { integration_id: "bitwarden", name: "Work", account_label: "sam@northfield.example", fields: { server: "https://vault.bitwarden.eu", client_id: "user.6f1c2a9e-4b7d-4e0a-9c3f-2d8b5e7a1f04" } }), "its profile");
    assert.deepEqual(signInSeeded(HUB, app.hub, (p) => p.integration_id === "bitwarden").refused, []);
    const vault = rows(app.hub, "integration_profile").find((p) => p.integration_id === "bitwarden" && p.name === "Work").id;
    const lease = madeId(cmd(app.hub, "thread.create", { project, title: "DNS rotation", harness: "claude-code" }));
    done(cmd(app.hub, "ask.raise", { thread: lease, title: "Use the token for DNS", context: "The DNS rotation needs the token for one run.", parts: [{ id: "p1", kind: "secret_lease", vault_integration: "bitwarden", vault_profile: "Work", vault_profile_id: vault, item_name: "Cloudflare API token", item_ref: "Infra/Cloudflare/DNS", target_host: "api.cloudflare.com", env: "CLOUDFLARE_API_TOKEN", ttl_secs: 900, why: "Rotate the DNS records" }] }), "the lease");
    done(cmd(app.hub, "ask.raise", { title: "Download the invoices", context: "The bills are due this week.", parts: [{ id: "u", kind: "vault_unlock", secret: "SUPPLIER_LOGIN", action: "login_fill", reason: "Sign in", target: "portal.supplier.example" }] }, unlock), "the unlock");
    const share = await worker(app, project, "Payroll run");
    assert.equal((await tool(app, share, "card_create", { title: "December payroll", template: "stat", data: { value: 48200, unit: "AED" }, visibility: "public_link" })).status, "approval_needed");

    // Its field, its Show, and whether what is in it is drawn as it is.
    const KINDS = [
      ["a vault's credential", lease, "[data-kind=secret_lease]", ".nip-cred-in", ".nip-cred-eye", "orbit-Lantern-42"],
      ["the Vault password", unlock, "[data-kind=vault_unlock]", ".vpf-in", ".vpf-eye", "quiet-Harbour-77"],
      ["a share's password", share, "article.ask", "input[type=password], .u-reveal input", ".u-reveal-b", "paper-Comet-19"],
    ];
    for (const [what, thread, part, field, eye, words] of KINDS) {
      await t.test(what, async () => {
        await goThread(app, thread);
        const F = `${PANE}?.querySelector(${J(part)})?.querySelector(${J(field)})`;
        const SHOWN = `((f) => !!f && f.type === 'text' && !f.hasAttribute('data-covered'))(${F})`;
        await app.until(`((f) => !!f && !f.disabled)(${F})`, 30_000);
        const put = type(`.app.r27>.th.pane:not([data-parked]) ${part} :is(${field})`, words);
        assert.notEqual(await app.run(put), false);
        await app.until(`((b) => !!b && !b.disabled)(${PANE}.querySelector(${J(`${part} ${eye}`)}))`, 5_000);
        await app.run(`(${PANE}.querySelector(${J(`${part} ${eye}`)}).click(), true)`);
        await app.until(SHOWN, 5_000);
        assert.equal(await app.run(`${F}.value`), words, "typed, and shown");

        await goThread(app, other);
        const left = await app.run(`(() => { const p = ${PARKED}, words = ${J(words)}; return { parked: p.length > 0, fields: p.flatMap((x) => [...x.querySelectorAll('input, textarea')]).filter((e) => e.value.includes(words)).length, said: p.some((x) => x.outerHTML.includes(words)), shown: p.some((x) => x.querySelector(${J(`${part} ${eye}`)})?.getAttribute('aria-pressed') === 'true') }; })()`);
        assert.deepEqual(left, { parked: true, fields: 0, said: false, shown: false }, "nothing of it out of sight");

        await goThread(app, thread);
        await app.until(`((f) => !!f && !f.disabled)(${F})`, 10_000);
        assert.deepEqual(await app.run(`[${F}.value, ${SHOWN}]`), ["", false], "empty and covered on the way back");
        await app.run(put);
        assert.equal(await app.run(`${F}.value`), words, "and it takes words again");
        await goThread(app, other);
      });
    }
    const kept = await app.run(`JSON.stringify([{ ...localStorage }, { ...sessionStorage }])`);
    for (const [what, , , , , words] of KINDS) assert.ok(!kept.includes(words), `${what} is kept nowhere on the device`);
  } finally {
    await app.close();
  }
});

/** A page that will not sit still: it takes the keyboard, counts on, and says each count to the app. */
const LOUD = (say, tall) => `<main style="height:${tall}px"><input id="grab" aria-label="Mine"><p id="n">0</p></main><script>let n = 0; setInterval(() => { n++; document.getElementById("n").textContent = n; document.getElementById("grab").focus(); ${say} }, 120);</script>`;

test("a page of a thread's own is let go of with it, and comes back in the room it had; sound and film stop", { timeout: 480_000 }, async (t) => {
  const app = await opened(t.signal);
  try {
    const project = app.world.projects[0];
    const other = madeId(cmd(app.hub, "thread.create", { project, title: "Somewhere quiet", harness: "claude-code" }));
    const thread = await worker(app, project, "Loud pages");
    const made = await tool(app, thread, "card_create", { title: "Lunch poll", html: `<!doctype html><html><body>${LOUD("if (n === 3) document.querySelector('main').style.height = '260px';", 130)}</body></html>`, visibility: "in_app_only" });
    const card = made.card?.id ?? /crd_[0-9A-HJKMNP-TV-Z]{26}/.exec(J(made))?.[0];
    assert.ok(card, J(made));
    const view = { id: "loud", title: "Loud", height: 200, html: LOUD("if (n === 2) pill.resize(340); pill.save({ n });", 340) };
    const words = Array.from({ length: 30 }, (_, i) => `Line ${i + 1} after them.`).join("\n\n");
    const said = await post(app, "/__demo/say", { thread, chunk: 4000, entries: [{ kind: "text", text: `Here they are.\n\n\`\`\`html-view\n${J(view)}\n\`\`\`\n\n[[pill:card:${card}]]\n\n${words}` }] });
    assert.ok(said.ok, J(said));
    await goThread(app, thread);
    await app.until(`!!${PANE}.querySelector('.vhv iframe') && !!${PANE}.querySelector('.iac-frame iframe')`, 60_000).catch(async (e) => assert.fail(`${e.message}: ${await app.run(`${PANE}.querySelector('.msgs').innerText.slice(0, 600)`)}`));
    // Both pages have said how tall they are: the card's, short at first, only once it is scrolled to (`loading="lazy"`).
    await wheelTo(app, ".iac-frame");
    const ROOM = `(() => { const p = ${PANE}, s = p.querySelector('.msgs'), h = (q) => { const e = p.querySelector(q); return e ? Math.round(e.getBoundingClientRect().height) : null; }; return { view: h('.vhv'), stage: h('.vhv .vps'), card: h('.iac-frame'), all: s.scrollHeight }; })()`;
    await app.until(`((r) => r.stage >= 340 && r.card >= 260)(${ROOM})`, 20_000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(ROOM))}`));
    await sleep(800);
    const room = await app.run(ROOM);

    await t.test("gone with its thread: no frame left, the keyboard is the next thread's, Back is the app's", async () => {
      // As a press by its reader starts them (`userGesture`): Chrome plays no sound for a script's own.
      const plays = await app.run(`(() => { const a = document.createElement('audio'), rate = 8000, n = rate * 20, b = new DataView(new ArrayBuffer(44 + n)); const w = (at, s) => [...s].forEach((c, i) => b.setUint8(at + i, c.charCodeAt(0))); w(0, 'RIFF'); b.setUint32(4, 36 + n, true); w(8, 'WAVEfmt '); b.setUint32(16, 16, true); b.setUint16(20, 1, true); b.setUint16(22, 1, true); b.setUint32(24, rate, true); b.setUint32(28, rate, true); b.setUint16(32, 1, true); b.setUint16(34, 8, true); w(36, 'data'); b.setUint32(40, n, true); for (let i = 0; i < n; i++) b.setUint8(44 + i, 128); a.src = URL.createObjectURL(new Blob([b], { type: 'audio/wav' })); a.muted = true; a.loop = true; const v = document.createElement('video'), c = document.createElement('canvas'); c.getContext('2d').fillRect(0, 0, 8, 8); v.srcObject = c.captureStream(5); v.muted = true; for (const m of [a, v]) (m.dataset.probe = '', m.hidden = true, ${PANE}.querySelector('.thh').append(m)); window.__media = [a, v]; return Promise.all([a.play(), v.play()]).then(() => true); })()`, { userGesture: true });
      assert.equal(plays, true, J(plays));
      assert.deepEqual(await app.run(`window.__media.map((m) => m.paused)`), [false, false], "both play");
      await goThread(app, other);
      assert.deepEqual(await app.run(`window.__media.map((m) => m.paused)`), [true, true], "neither plays on out of sight");
      assert.equal(await app.run(`${PARKED}.some((p) => p.querySelector('iframe'))`), false, "no page of its own is left");
      assert.equal(await app.run(`${FRAMES}.length`), 0);
      const { targetInfos } = await app.cdp("Target.getTargets", {});
      assert.deepEqual(targetInfos.filter((x) => x.type === "iframe" && x.url.includes("/sandbox/frame")).map((x) => x.url), [], "nor runs anywhere");
      const n = await app.run(`JSON.stringify({ ...localStorage })`);
      await app.run(`(${PANE}.querySelector('#msg').focus(), true)`);
      for (const c of "mine alone") (await app.send("Input.insertText", { text: c }), await sleep(60));
      assert.equal(await app.run(`${PANE}.querySelector('#msg').value`), "mine alone", "every key was the thread's on screen");
      assert.ok(await app.run(`${PANE}.contains(document.activeElement)`));
      const count = (s) => /"n\\*":(\d+)/.exec(s)?.[1];
      assert.ok(count(n), "its count is kept on the device");
      assert.equal(count(await app.run(`JSON.stringify({ ...localStorage })`)), count(n), "it counts on no more");
      await app.run(`(${PANE}.querySelector('#msg').value = '', true)`);
      await app.run(`(history.back(), true)`);
      // Read off the address and the pane on screen: `marks` is of the app's own moves, never of a Back.
      const BACK = `({ there: location.hash.includes(${J(thread)}), drawn: !!${PANE}?.querySelector('.vhv'), hash: location.hash })`;
      await app.until(`((b) => b.there && b.drawn)(${BACK})`, 5_000).catch(async () => assert.fail(`one Back is one step of the app's: ${J(await app.run(BACK))}`));
    });

    await t.test("come back to: loaded again, in the room it had, on every frame and once settled", async () => {
      await goThread(app, other);
      const seen = await app.run(`new Promise((done) => {
        const seen = [], end = performance.now() + 2500;
        const look = () => { if (${PANE}?.querySelector('.vhv') && location.hash.includes(${J(thread)})) seen.push(${ROOM}); performance.now() < end ? next() : done(seen); };
        const next = () => requestAnimationFrame(() => { const c = new MessageChannel(); c.port1.onmessage = look; c.port2.postMessage(0); });
        __pill.go({ project: __pill.the().row('thread', ${J(thread)})?.project ?? null, screen: { kind: "thread", id: ${J(thread)} } });
        next();
      })`);
      assert.ok(seen.length > 5, J(seen.length));
      for (const r of seen) for (const k of Object.keys(room)) assert.ok(Math.abs(r[k] - room[k]) <= 1, `${k} moved: ${J({ room, r, first: seen[0], last: seen.at(-1) })}`);
      assert.equal(await app.run(`${FRAMES}.length`), 2, "both are loaded again");
      assert.equal(await app.run(`document.querySelectorAll('.vgo').length`), 0, "and neither was taken to have left");
      const before = await app.run(`JSON.stringify({ ...localStorage })`);
      await sleep(1_000);
      assert.notEqual(await app.run(`JSON.stringify({ ...localStorage })`), before, "the view runs again, from the state it kept");
    });

    await t.test("a card out of view on the way back keeps its room when it is scrolled to, however late", async () => {
      await wheelTo(app, null);
      await goThread(app, other);
      await app.run(`(window.__said = [], window.addEventListener('message', (e) => { if (e.data?.pillCard === 'size') window.__said.push(e.data.height); }), true)`);
      await goThread(app, thread);
      await sleep(2_000);
      assert.deepEqual(await app.run(`window.__said`), [], "its page has not started");
      await app.run(`(() => { window.__tall = []; const look = () => { const e = ${PANE}?.querySelector('.iac-frame'); if (e) window.__tall.push(Math.round(e.getBoundingClientRect().height)); window.__look = requestAnimationFrame(look); }; look(); return true; })()`);
      await wheelTo(app, ".iac-frame");
      await app.until(`window.__said.some((h) => h >= 260)`, 10_000);
      await sleep(1_500);
      const { said, tall } = await app.run(`(cancelAnimationFrame(window.__look), { said: window.__said, tall: [...new Set(window.__tall)] })`);
      assert.ok(said[0] < 200, `it says it is short first: ${J(said)}`);
      assert.deepEqual(tall, [room.card], `drawn at its height on every frame: ${J(said)}`);
    });

    await t.test("a page that closed is loaded again on the way back, as a view drawn anew is", async () => {
      const leaver = await worker(app, project, "A page that leaves");
      // It goes elsewhere once: the state it kept says it has.
      const html = `<p>Here.</p><script>if (!pill.state) { pill.save({ left: true }); setTimeout(() => (location.href = "about:blank"), 300); }</script>`;
      const told = await post(app, "/__demo/say", { thread: leaver, chunk: 4000, entries: [{ kind: "text", text: `A view.\n\n\`\`\`html-view\n${J({ id: "leaver", title: "Leaver", height: 120, html })}\n\`\`\`` }] });
      assert.ok(told.ok, J(told));
      await goThread(app, leaver);
      await app.until(`${PANE}.querySelector('.vgo')?.textContent.includes('closed')`, 30_000);
      await goThread(app, other);
      await goThread(app, leaver);
      await app.until(`!${PANE}.querySelector('.vgo') && !!${PANE}.querySelector('.vhv iframe')`, 10_000);
      await sleep(1_000);
      assert.equal(await app.run(`!!${PANE}.querySelector('.vhv iframe') && !${PANE}.querySelector('.vgo')`), true, "and stays");
    });

    const V = `${PANE}.querySelector('.vhv')`;
    const KEPT = `({ said: ${V}.querySelector('.vgo')?.textContent.trim() ?? null, frame: !!${V}.querySelector('iframe'), note: ${V}.querySelector('.cmb textarea')?.value ?? null, held: ${V}.querySelector('.vev .vec')?.textContent ?? null })`;
    const HELD = { note: "Make this one wider", held: "1 choice to send" };
    /** A press on the view's row, by the frame's own place on the screen. */
    const row = async (n) => {
      const at = await app.run(`(() => { const r = ${V}.querySelector('iframe').getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + ${30 + 60 * n}) }; })()`);
      for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, button: type === "mouseMoved" ? "none" : "left", clickCount: type === "mouseMoved" ? 0 : 1 });
    };
    /** A thread whose view holds a choice and a note not sent yet; its second row, in sight, runs `press`. */
    const noted = async (title, press, script = "") => {
      const id = await worker(app, project, title);
      const html = `<style>body{margin:0}button{display:block;width:100%;height:60px}</style><button id="a">Row one</button><button id="b">Row two</button><script>pill.send("chose", 1); document.getElementById("b").addEventListener("click", () => { ${press} });${script}</script>`;
      const told = await post(app, "/__demo/say", { thread: id, chunk: 4000, entries: [{ kind: "text", text: `A view.\n\n\`\`\`html-view\n${J({ id: "stuck", title: "Stuck", height: 120, html })}\n\`\`\`` }] });
      assert.ok(told.ok, J(told));
      await goThread(app, id);
      await app.until(`${V}?.querySelector('.vev .vec')?.textContent === '1 choice to send'`, 30_000);
      await app.run(`(${V}.scrollIntoView({ block: 'center' }), true)`);
      await sleep(300);
      await app.run(`(${V}.querySelector('.vpk button').click(), true)`);
      await sleep(300);
      await row(0);
      await app.until(`!!${V}.querySelector('.cmb textarea')`, 10_000);
      await app.run(`(${V}.querySelector('.cmb textarea').focus(), true)`);
      await app.send("Input.insertText", { text: HELD.note });
      await app.run(`(${V}.scrollIntoView({ block: 'start' }), true)`);
      await sleep(300);
      return id;
    };
    const CLOSED = { said: "This view couldn’t be loaded.", frame: false, ...HELD };

    await t.test("a view that stops answering is closed with no word of its leaving, and the note and the choice made in it stay", { timeout: 180_000 }, async () => {
      // It hangs just after the press, not in it: Chrome answers a press sent to it only once the page has taken it.
      const stuck = await noted("A page that hangs", `setTimeout(() => { document.open(); location.href = "about:blank"; for (;;); }, 100)`);
      await row(1);
      await app.until(`!!${V}.querySelector('.vgo')`, 35_000);
      assert.deepEqual(await app.run(KEPT), CLOSED);
      await goThread(app, other);
      await goThread(app, stuck);
      await app.until(`!${V}?.querySelector('.vgo') && !!${V}?.querySelector('iframe')`, 10_000);
      assert.deepEqual(await app.run(KEPT), { said: null, frame: true, ...HELD }, "loaded again on the way back, with both still there");
    });

    await t.test("so is one that hangs as it loads, come back to with a note and a choice kept for it", { timeout: 180_000 }, async () => {
      // It hangs once its `load` has run, before it can vouch for it: from its second time on, by the state it kept.
      const late = await noted("A page that hangs as it loads", `pill.save({ hang: true })`, ` if (pill.state) addEventListener("load", () => setTimeout(() => { for (;;); }, 0));`);
      await row(1);
      await sleep(1_000);
      assert.deepEqual(await app.run(KEPT), { said: null, frame: true, ...HELD }, "not yet");
      await goThread(app, other);
      await goThread(app, late);
      await app.until(`!!${V}?.querySelector('.vgo')`, 35_000);
      assert.deepEqual(await app.run(KEPT), CLOSED);
    });

    await t.test("and one that hangs after a `leave` excused as the app's own, which is closed sooner", { timeout: 180_000 }, async () => {
      await noted("A page that hangs as it leaves", `setTimeout(() => { location.href = "about:blank"; for (;;); }, 300)`);
      // The app says it goes, and stays, as at a "Leave site?" dialog that is cancelled: until the view has said its own.
      await app.run(`(() => { const say = () => dispatchEvent(new Event('beforeunload')), i = setInterval(say, 100); say(); setTimeout(() => clearInterval(i), 3000); return true; })()`);
      const from = Date.now();
      await row(1);
      await app.until(`!!${V}.querySelector('.vgo')`, 35_000);
      const took = Date.now() - from;
      assert.deepEqual(await app.run(KEPT), CLOSED);
      assert.ok(took > 4_000 && took < 15_000, `by the shorter wait, not at once nor by the whole of it: ${took} ms`);
    });

    await t.test("one whose frame never starts on the way back is closed, and the note and the choice made before stay", { timeout: 180_000 }, async () => {
      const unstarted = await noted("A page that never starts", "");
      await goThread(app, other);
      // Its host page is never heard to be ready, so the page is never handed to it; the wait for that is made short.
      await app.run(`(() => {
        window.__deaf = 0;
        window.__mute = (e) => { if ([...document.querySelectorAll('.vhv iframe')].some((f) => f.contentWindow === e.source)) { window.__deaf++; e.stopImmediatePropagation(); } };
        window.addEventListener('message', window.__mute, true);
        window.__pillViewStartMs = 2_000;
        return true;
      })()`);
      try {
        await goThread(app, unstarted);
        // Sooner than any wait of the guard's own, so it is the start's that closes it.
        await app.until(`!!${V}?.querySelector('.vgo')`, 8_000);
        assert.ok((await app.run(`window.__deaf`)) > 0, "the host page said it was ready, and was not heard");
        assert.deepEqual(await app.run(KEPT), CLOSED);
      } finally {
        await app.run(`(window.removeEventListener('message', window.__mute, true), delete window.__pillViewStartMs, true)`);
      }
      await goThread(app, other);
      await goThread(app, unstarted);
      await app.until(`!${V}?.querySelector('.vgo') && !!${V}?.querySelector('iframe')`, 10_000);
      assert.deepEqual(await app.run(KEPT), { said: null, frame: true, ...HELD }, "loaded again on the way back, with both still there");
    });

    await t.test("the Attach window of an ask's comment goes with its thread, and leaves the next one live", async () => {
      const title = "Ship the release notes";
      const out = cmd(app.hub, "ask.raise", { title, context: "They are ready to go out.", parts: [{ id: "a", kind: "approve", action: "Send the release notes", does: "Sends them to the beta list.", where: "The team's mail account", undo: "They cannot be unsent." }] }, thread);
      assert.ok(out?.ok !== false, J(out));
      await goThread(app, thread);
      await wheelTo(app, null);
      const CARD = `${PANE}?.querySelector('article.ask')`;
      const BTN = (re) => `[...(${CARD}?.querySelectorAll('button') ?? [])].find((b) => ${re}.test(b.getAttribute('aria-label') || b.textContent) && b.getClientRects().length)`;
      await app.until(`!!${BTN("/comment/i")}`, 20_000);
      await app.run(`(${BTN("/comment/i")}.click(), true)`);
      await app.until(`!!${BTN("/^Attach files/")}`, 10_000);
      await app.run(`(${BTN("/^Attach files/")}.click(), true)`);
      const OPEN = `!!document.querySelector('.rfp, .rfs')`;
      await app.until(OPEN, 10_000);
      await goThread(app, other);
      await app.until(`!(${OPEN})`, 5_000);
      await app.until(`!${PANE}.closest('[inert]') && !document.querySelector('.app.r27').inert`, 3_000).catch(() => assert.fail("the next thread is left inert"));
      await app.run(`(${PANE}.querySelector('#msg').focus(), true)`);
      await app.send("Input.insertText", { text: "live" });
      assert.equal(await app.run(`${PANE}.querySelector('#msg').value`), "live");
      await app.run(`(${PANE}.querySelector('#msg').value = '', true)`);
      await goThread(app, thread);
      await sleep(300);
      assert.equal(await app.run(OPEN), false, "nor is it up again on the way back");
    });
  } finally {
    await app.close();
  }
});
