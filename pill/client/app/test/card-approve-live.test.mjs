// A card's share answered on its one-use form (PC-2 N3d), end to end and for real: the bundle that ships
// (`dist-secrets/`, vite.secrets.config.ts) under its own `_headers`, in Chrome, its tunnel carried straight to a real
// pill-hub's `/e2e`; the ask raised by a thread's own `card_create`, the link's placeholder given by `secret_intake_link`. What the form
// says is the hub's; what it answers is read back from the hub: the ask, the card, its link and its password, which no
// frame, no address and no word of the page ever holds in the clear.
//
// Desktop (1440x900, mouse), Tablet (834x1194, finger) and Phone (390x844, finger), Dark (ink) and Light (paper), each
// on shares of its own. Each state is measured: no sideways scroll, no answer or field under 48px on a finger, nothing
// typed under 16px, every control a pill, no border and no shadow at rest. SHOTS_OUT=<folder> keeps a picture of each.
//
//   CHROME=… node --test test/card-approve-live.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash, randomBytes, webcrypto } from "node:crypto";
import { existsSync, mkdirSync, readFileSync } from "node:fs";
import { createServer } from "node:http";
import { connect } from "node:net";
import { dirname, extname, join, normalize, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { DatabaseSync } from "node:sqlite";
import { openApp } from "./browser.mjs";
import { launchBrowser } from "./playwright-launch.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const DIST = join(APP, "dist-secrets");
const OUT = process.env.SHOTS_OUT ? resolve(process.env.SHOTS_OUT) : "";
const J = JSON.stringify;
const PASSWORD = "open sesame 42";
/** As long as a card's title may well be: past what the page draws whole. */
const LONG = "December payroll with overtime, end-of-service adjustments and bonuses for the Dubai, Lisbon and Tallinn teams";
const FRAMES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const TYPES = { ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".woff2": "font/woff2" };

/** A free port on this machine. */
const freePort = () => new Promise((done) => { const s = createServer().listen(0, "127.0.0.1", () => { const { port } = s.address(); s.close(() => done(port)); }); });

/** The bundle as Pages serves it, and every tunnel asked of this address carried, sealed as it is, to the hub's `/e2e`. */
async function formsAt(hubAt) {
  const policy = Object.fromEntries(readFileSync(join(DIST, "_headers"), "utf8").split(/^\/assets/m)[0].split("\n").filter((l) => /^  [\w-]+: /.test(l)).map((l) => [l.trim().split(": ")[0], l.trim().split(": ").slice(1).join(": ")]));
  assert.ok(policy["Content-Security-Policy"]?.includes("default-src 'none'"));
  const carried = [];
  /** Set, no tunnel is let through: the hub cannot be reached. */
  const line = { down: false };
  const server = createServer((req, res) => {
    const path = normalize(new URL(req.url, "http://x").pathname);
    const file = extname(path) && existsSync(join(DIST, path)) ? join(DIST, path) : join(DIST, "index.html");
    res.writeHead(200, { ...policy, "Content-Type": TYPES[extname(file)] ?? "application/octet-stream" });
    res.end(readFileSync(file));
  });
  server.on("upgrade", (req, socket, head) => {
    if (line.down) return void socket.destroy();
    const [host, port] = hubAt.split(":");
    const up = connect(Number(port), host, () => {
      const lines = ["GET /e2e HTTP/1.1"];
      for (let i = 0; i < req.rawHeaders.length; i += 2) lines.push(`${req.rawHeaders[i]}: ${req.rawHeaders[i].toLowerCase() === "host" ? hubAt : req.rawHeaders[i + 1]}`);
      up.write(`${lines.join("\r\n")}\r\n\r\n`);
      if (head?.length) up.write(head);
      up.pipe(socket);
      socket.pipe(up);
    });
    socket.on("data", (d) => carried.push(d));
    for (const s of [up, socket]) s.on("error", () => (up.destroy(), socket.destroy()));
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  return { origin: `http://127.0.0.1:${server.address().port}`, carried, line, close: () => (server.closeAllConnections(), server.close()) };
}

/** Read in the page: what it must never look like, in any state. */
const MEASURE = `(() => {
  const out = [];
  const shown = (el) => el.getClientRects().length && getComputedStyle(el).visibility !== "hidden";
  if (document.documentElement.scrollWidth > innerWidth + 1) out.push("sideways scroll");
  // The band and the card under it are one shape.
  const under = document.querySelector("[data-share] .vf-band + .vf-card");
  if (under && parseFloat(getComputedStyle(under).borderTopLeftRadius)) out.push("a corner opens under the band");
  const card = document.querySelector(".cs");
  if (!card) return out;
  const answers = [...card.querySelectorAll("[data-choice]")].filter((c) => c.matches("button")).map((c) => c.getBoundingClientRect());
  if (answers.some((b, i) => i && b.top - answers[i - 1].bottom < 7.5)) out.push("answers under 8px apart");
  const finger = matchMedia("(pointer: coarse)").matches;
  for (const c of card.querySelectorAll("button, input")) {
    if (!shown(c)) continue;
    const css = getComputedStyle(c), h = c.getBoundingClientRect().height;
    if (finger && h < 47.5) out.push("target under 48px: " + (c.id || c.textContent) + " " + h);
    if (c.matches("input") && parseFloat(css.fontSize) < 16) out.push("typed under 16px");
    if (parseFloat(css.borderTopLeftRadius) < h / 2 - 0.5) out.push("no pill: " + (c.id || c.textContent));
  }
  for (const el of [card, ...card.querySelectorAll("*")]) {
    if (!shown(el) || el.closest("svg")) continue;
    const css = getComputedStyle(el);
    if (["Top", "Right", "Bottom", "Left"].some((s) => parseFloat(css["border" + s + "Width"]) > 0)) out.push("a border: " + el.className);
    if (css.boxShadow !== "none") out.push("a shadow or ring: " + el.className);
    if (el.scrollWidth > el.clientWidth + 1 && el.clientWidth && css.overflowX !== "visible" && !el.matches("input")) out.push("cut: " + el.className + " " + el.textContent);
  }
  return out;
})()`;

const skip = !process.env.CHROME && "CHROME is not set";

test("a card's share is answered on the form that ships, over a real hub's /e2e", { skip, timeout: 900_000 }, async (t) => {
  if (!existsSync(join(DIST, "index.html"))) execFileSync(process.execPath, [join(APP, "node_modules/vite/bin/vite.js"), "build", "-c", "vite.secrets.config.ts", "--logLevel", "error"], { cwd: APP, stdio: "inherit" });
  if (OUT) mkdirSync(OUT, { recursive: true });
  const hubAt = `127.0.0.1:${await freePort()}`;
  const had = { env: process.env.PILL_DEMO_HUB_ENV, at: process.env.PILL_DEMO_HUB_CLIENTS };
  Object.assign(process.env, { PILL_DEMO_HUB_ENV: J({ PILL_HUB_FEATURES: "pill_link_cards" }), PILL_DEMO_HUB_CLIENTS: hubAt });
  let app, forms, browser;
  try {
    app = await openApp({ width: 1440, height: 900, quiet: true, signal: t.signal });
  } finally {
    for (const [name, was] of [["PILL_DEMO_HUB_ENV", had.env], ["PILL_DEMO_HUB_CLIENTS", had.at]]) was === undefined ? delete process.env[name] : (process.env[name] = was);
  }
  try {
    forms = await formsAt(hubAt);
    // Letters laid out unhinted, as a real screen at this scale draws them.
    browser = await launchBrowser({ flags: ["--font-render-hinting=none"] });
    await app.until("typeof __pill !== 'undefined' && __pill.the().status.caughtUp === true && !!__pill.the().status.e2eKey", 30_000);
    const hubKey = await app.run("__pill.the().status.e2eKey");
    const send = async (name, args) => {
      const out = await app.run(`__pill.the().send(${J(name)}, ${J(args)}).answer`);
      assert.ok(out?.output, `${name}: ${J(out)}`);
      return out.output;
    };
    const read = (name, args) => app.run(`__pill.the().read(${J(name)}, ${J(args)})`);
    await send("workspace.name_assistant", { name: "Atlas" });
    const project = (await send("project.create", { name: "Lisbon offsite" })).row.id;
    /** A row as the hub's record holds it now (the page's copy keeps open asks alone, and lists no thread it does not show). */
    const rowNow = (table, id) => {
      const db = new DatabaseSync(join(app.hub, "record.db"), { readOnly: true });
      try {
        db.exec("PRAGMA busy_timeout = 5000");
        return JSON.parse(db.prepare(`SELECT body FROM ${table} WHERE id = ?`).get(id).body);
      } finally {
        db.close();
      }
    };
    const askNow = (ask) => rowNow("r_ask", ask);
    /** A thread that has had a turn, and rests: one that lives on the demo's machine, whose tool calls the hub takes. */
    const worker = async (title) => {
      const id = (await send("thread.create", { project, title, harness: "claude-code" })).row.id;
      await send("thread.send", { thread: id, text: "Close December's payroll" });
      for (const end = Date.now() + 90_000; ; await new Promise((r) => setTimeout(r, 200))) {
        const row = rowNow("r_thread", id);
        if (row.node && row.last_turn && !["running", "queued"].includes(row.state)) return id;
        assert.ok(Date.now() < end, `the thread never had its turn: ${J({ state: row.state, node: row.node })}`);
      }
    };
    /** A thread's own tool call, through the hub's own dispatch. */
    const tool = async (thread, name, args) => {
      const got = await fetch(`http://127.0.0.1:${app.port}/__demo/tool`, { method: "POST", body: J({ thread, tool: name, arguments: args }) }).then((r) => r.json());
      assert.ok(got.ok, `${name}: ${J(got)}`);
      const content = typeof got.out === "string" ? got.out : got.out.content ?? J(got.out);
      assert.ok(!got.out.error, `${name}: ${J(got.out)}`);
      return JSON.parse(content);
    };
    const REPORT = { title: "December payroll", template: "stat", data: { value: 48200, unit: "AED" }, visibility: "public_link" };
    /** A thread that asks to share a card: the ask, and the call that takes its answer up. */
    const asks = async (name, args) => {
      const thread = await worker("Payroll run");
      const asked = await tool(thread, name, args);
      assert.equal(asked.status, "approval_needed", J(asked));
      assert.match(asked.next, /secret_intake_link/);
      return { thread, ask: asked.ask, take: () => tool(thread, name, { ...args, approval: asked.ask }) };
    };
    /** A share the member allowed in the app, its link out; then a change to it, asked. */
    const live = async () => {
      const first = await asks("card_create", REPORT);
      await send("ask.answer", { ask: first.ask, part: "share", value: { kind: "chosen", options: ["allow_once"] } });
      const card = (await first.take()).card.id;
      const asked = await tool(first.thread, "card_update", { card, no_expiry: true });
      assert.equal(asked.status, "approval_needed", J(asked));
      return { thread: first.thread, ask: asked.ask, card };
    };
    // The hub's id, as `hubIdFromKey` gives it: the page checks one against the other before it dials.
    const sum = new Uint8Array(await webcrypto.subtle.digest("SHA-256", Buffer.concat([Buffer.from("pill-link/v1/hub-id"), Buffer.from(hubKey, "base64url")])));
    const hub = [...sum.subarray(0, 20)].map((b) => b.toString(2).padStart(8, "0")).join("").match(/.{5}/g).map((b) => "abcdefghijklmnopqrstuvwxyz234567"[parseInt(b, 2)]).join("");
    /**
     * The link the owner is sent, opened at the bundle, its tunnel through this address. The thread that asks for it is
     * given a placeholder alone; its link's token is made here from the placeholder's row in `keys.db`, as the hub makes
     * one on the way to the owner's chat (crates/hub/tests/channels/card_approve_link.rs holds that way itself).
     */
    const linkTo = async ({ thread, ask }, mode) => {
      const made = await tool(thread, "secret_intake_link", { mode: "card_approve", ask });
      const said = J(made);
      const id = /\[\[pill:card-approve:([0-9a-f]{32})\]\]/.exec(said)?.[1];
      assert.ok(id && !/sit_|#k=|https?:/.test(said), said);
      const digest = (text) => `sha256:${createHash("sha256").update(text).digest("hex")}`;
      const token = `sit_${randomBytes(32).toString("hex")}`;
      const db = new DatabaseSync(join(app.hub, "keys.db"));
      try {
        db.exec("PRAGMA busy_timeout = 5000");
        const put = db.prepare("INSERT INTO secret_intake_token (digest, spec, made_at, expires_at, minter) SELECT ?, spec, made_at, expires_at, 'card-approve' FROM secret_intake_token WHERE digest = ?").run(digest(token), digest(`card-approve-placeholder:${id}`));
        assert.equal(Number(put.changes), 1, "the placeholder is kept");
      } finally {
        db.close();
      }
      return `${forms.origin}/${hub}?relay=${encodeURIComponent(forms.origin)}&mode=${mode}#k=${hubKey}&t=${token}`;
    };
    const cardNow = async (card) => (await read("cards.get", { card })).card;

    // The hub takes ten tries with a link that is no good a minute, from one address: waited out, never run into.
    const spent = [];
    const trySpent = async (at) => {
      const recent = () => spent.filter((t) => Date.now() - t < 61_000);
      while (recent().length > 7) await new Promise((r) => setTimeout(r, 1_000));
      spent.push(Date.now());
      return at();
    };

    for (const frame of FRAMES) {
      const context = await browser.newContext({ viewport: { width: frame.width, height: frame.height }, deviceScaleFactor: 2, hasTouch: frame.finger, isMobile: frame.finger });
      for (const mode of ["ink", "paper"]) {
        const at = `${frame.name}-${mode === "ink" ? "dark" : "light"}`;
        const open = async (url, { confirm = true } = {}) => {
          const page = await context.newPage();
          const errors = [];
          page.on("pageerror", (e) => errors.push(String(e)));
          page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
          await page.goto(url);
          const state = (name) => page.waitForSelector(`[data-state="${name}"]`, { timeout: 30_000 });
          // A relay that is not pill.link is shown and confirmed before anything is dialled.
          await state("confirm");
          assert.ok(!(await page.evaluate("location.href")).includes("#"), "the key and token left the address");
          const shot = async (name) => {
            await page.evaluate("document.fonts.ready.then(() => true)");
            await page.waitForTimeout(350);
            assert.deepEqual(await page.evaluate(MEASURE), [], `${at} ${name}`);
            assert.deepEqual(errors, [], `${at} ${name}: nothing refused by its policy, nothing thrown`);
            if (!OUT) return;
            // The page scrolls inside itself: drawn at its whole height, so nothing under the fold is left out.
            const whole = await page.evaluate(`Math.max(innerHeight, document.querySelector(".vf-page").scrollHeight)`);
            if (whole > frame.height) await page.setViewportSize({ width: frame.width, height: whole });
            await page.screenshot({ path: join(OUT, `${at}-${name}.png`) });
            if (whole > frame.height) await page.setViewportSize({ width: frame.width, height: frame.height });
          };
          if (confirm) await page.click(".vf-acts .u-btn.pri");
          const words = () => page.evaluate(`document.querySelector(".vf-main").innerText.replace(/\\s+/g, " ")`);
          const rows = () => page.evaluate(`Object.fromEntries([...document.querySelectorAll(".cs-kv:not([aria-hidden]) > div")].map((r) => [r.querySelector("dt").textContent, r.querySelector("dd").textContent]))`);
          const press = (choice) => page.click(`[data-choice="${choice}"]`);
          /** A press as a hand makes it, near an answer's top edge: down where it stands, and up there, wherever it went. */
          const pressAtEdge = async (choice) => {
            const answer = page.locator(`[data-choice="${choice}"]`);
            await answer.scrollIntoViewIfNeeded();
            const box = await answer.boundingBox();
            const [x, y] = [box.x + box.width / 2, box.y + 5];
            if (frame.finger) return page.touchscreen.tap(x, y);
            await page.mouse.move(x, y);
            await page.mouse.down();
            await page.waitForTimeout(80);
            await page.mouse.up();
          };
          /** The tunnels the test itself cut, as Chrome told of them: how many, told of no more. */
          const cutTold = () => {
            const kept = errors.filter((e) => !/^WebSocket connection to '[^']*\/v1\/tunnel\/[^']*' failed/.test(e));
            const told = errors.length - kept.length;
            errors.splice(0, errors.length, ...kept);
            return told;
          };
          return { page, state, shot, words, rows, press, pressAtEdge, cutTold };
        };

        // A new share: what it says, a password too short, then allowed with one of the member's own.
        const share = await asks("card_create", REPORT);
        const form = await open(await linkTo(share, mode), { confirm: false });
        await form.shot("confirm-relay");
        await form.page.click(".vf-acts .u-btn.pri");
        await form.state("form");
        assert.match(await form.words(), /Request from Atlas .*Share “December payroll” as a public link\?/);
        const said = await form.rows();
        assert.deepEqual([said.Type, said["Opens for"], said.Encryption, said.Expires, said.Password, said["Link preview"], said["Asked by"], said.Status], ["Stat", "Anyone with the link", "Not end-to-end", "In 7 days", "None", "Shown", "Payroll run", undefined]);
        assert.deepEqual(await form.page.evaluate(`[...document.querySelectorAll("[data-choice]")].map((b) => b.dataset.choice)`), ["allow_once", "always", "in_app_only", "decline"]);
        await form.shot("new");
        await form.page.fill("#cs-password", "short");
        await form.press("allow_once");
        assert.match(await form.words(), /At least 6 characters/);
        assert.equal((await form.rows()).Password, "None", "too short to be one yet");
        // Off the answer it pressed: drawn as it stands, not as it is hovered.
        if (!frame.finger) await form.page.mouse.move(4, 4);
        await form.shot("new-password-short");
        assert.equal(askNow(share.ask).state, "open", "nothing sent");
        await form.page.fill("#cs-password", PASSWORD);
        assert.deepEqual([(await form.rows()).Password, (await form.rows())["Link preview"]], ["Set by you", "Hidden"]);
        await form.page.click(".vpf-eye");
        await form.shot("new-password-shown");
        await form.page.click(".vpf-eye");
        await form.shot("new-password");
        await form.press("allow_once");
        await form.state("done");
        assert.match(await form.words(), /Allowed once Card December payroll Password Set by you/);
        await form.shot("done-allowed");
        assert.ok(!(await form.page.content()).includes(PASSWORD), "nothing of it left on the page");
        const given = askNow(share.ask).parts[0].answer;
        assert.deepEqual([given.value.options, given.through], [["allow_once"], "a secret form"]);
        const made = await share.take();
        assert.deepEqual([made.card.visibility, made.card.password], ["public_link", true]);
        assert.ok(!J(made).includes(PASSWORD) && !J(askNow(share.ask)).includes(PASSWORD));

        // A change to a link that is out: it says so, and Keep in-app takes it down.
        const change = await live();
        const again = await open(await linkTo(change, mode));
        await again.state("form");
        assert.match(await again.words(), /Change the public link of “December payroll”\? Status Already public/);
        assert.match(await again.words(), /Keep in-app ?Takes down the link ?Decline ?Leaves the link public/);
        assert.equal((await again.rows()).Expires, "Never");
        await again.shot("live");
        await again.press("in_app_only");
        await again.state("done");
        await again.shot("done-kept");
        for (let n = 0; (await cardNow(change.card)).visibility !== "in_app_only"; n++) {
          assert.ok(n < 100, "the link is still out");
          await new Promise((r) => setTimeout(r, 100));
        }

        // Declined: nothing changes.
        const no = await live();
        const declined = await open(await linkTo(no, mode));
        await declined.state("form");
        // With a password too short in its field: what is said of it comes as the press is made, and moves nothing.
        await declined.page.fill("#cs-password", "short");
        await declined.pressAtEdge("decline");
        await declined.state("done");
        assert.match(await declined.words(), /Declined Card December payroll Link Still public/);
        await declined.shot("done-declined");
        assert.equal((await cardNow(no.card)).visibility, "public_link");

        // A long title, an answer the hub never got, then *Always*: told with its reach.
        const long = await asks("card_create", { ...REPORT, title: LONG });
        const wide = await open(await linkTo(long, mode));
        await wide.state("form");
        const heading = await wide.page.evaluate(`document.querySelector("#vf-h").textContent`);
        assert.ok(heading.startsWith("Share “December payroll with overtime") && heading.endsWith("…” as a public link?"), heading);
        await wide.shot("long-title");
        if (frame.name === "phone") {
          await wide.page.setViewportSize({ width: 375, height: 667 });
          forms.line.down = true;
          try {
            await wide.press("allow_once");
            await wide.page.waitForSelector("#cs-password-h:not([hidden])", { timeout: 60_000 });
          } finally {
            forms.line.down = false;
          }
          assert.match(await wide.words(), /No answer from your hub/);
          assert.ok(wide.cutTold() > 0, "its tunnel was cut");
          await wide.page.waitForTimeout(500);
          const seen = await wide.page.evaluate(`(() => { const b = document.querySelector("#cs-password-h").getBoundingClientRect(); return b.top >= 0 && b.bottom <= innerHeight; })()`);
          assert.ok(seen, `${at}: what went wrong is in view`);
          // As the phone shows it, never at the page's whole height.
          if (OUT) await wide.page.screenshot({ path: join(OUT, `${at}-failed-answer.png`) });
          assert.equal(askNow(long.ask).state, "open", "nothing was answered");
          await wide.page.setViewportSize({ width: frame.width, height: frame.height });
        }
        await wide.press("always");
        await wide.state("done");
        assert.match(await wide.words(), /Always allowed in project Card December payroll with overtime/);
        await wide.shot("done-always");
        assert.deepEqual(askNow(long.ask).parts[0].answer.value.options, ["always"]);

        // Answered in the app while the form is open: the press says so, and the link opened again is no good.
        const elsewhere = await asks("card_create", REPORT);
        const url = await linkTo(elsewhere, mode);
        const late = await open(url);
        await late.state("form");
        await send("ask.answer", { ask: elsewhere.ask, part: "share", value: { kind: "chosen", options: ["decline"] } });
        await trySpent(async () => {
          await late.press("allow_once");
          await late.state("fault");
        });
        assert.match(await late.words(), /Request from Atlas .*Already handled/, "who asked stays who asked");
        await late.shot("handled");
        assert.deepEqual(askNow(elsewhere.ask).parts[0].answer.value.options, ["decline"], "his answer in the app stands");
        await trySpent(async () => {
          const over = await open(url);
          await over.state("fault");
          assert.match(await over.words(), /Link expired or used/);
          await over.shot("expired");
        });
        for (const page of context.pages()) await page.close();
      }
      await context.close();
    }
    // What was carried to the hub is sealed: neither a password nor a choice was ever in it.
    const wire = Buffer.concat(forms.carried).toString("latin1");
    for (const word of [PASSWORD, "allow_once", "secret_intake"]) assert.ok(wire.length > 10_000 && !wire.includes(word), `the wire says ${word}`);
  } finally {
    await browser?.close();
    forms?.close();
    await app.close();
  }
});
