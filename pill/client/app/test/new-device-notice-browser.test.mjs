// The hub's notice of a new device, in the real app against a real hub, on a desktop, a tablet and a phone: the device
// is drawn on it as it stands, and signed out from it; signed out by itself, it is still told of, and dismissed; and on
// the new device itself it is read, never dismissed, nor cleared with the others. Each device is paired as a person pairs
// one, by a link and let in, so what its card says of it is what the hub was told.
// With NEW_DEVICE_SHOTS=<folder> each is gone through in Dark and Light, and each step's picture is kept there.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createECDH, createHash } from "node:crypto";
import { mkdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { inflateRawSync } from "node:zlib";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const SHOTS = process.env.NEW_DEVICE_SHOTS ? resolve(process.env.NEW_DEVICE_SHOTS) : null;
const MODES = SHOTS ? ["ink", "paper"] : ["ink"];
const SIZES = [
  { name: "desktop", width: 1440, height: 900 },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true, phone: true },
];
// The notice open: beside the list where there is room, else in its sheet.
const OPEN = ":is(.u-sheet.mbi-sheet, .main.akv[data-notice])";
const CONFIRM = ".u-sheet.u-confirm";
const EARLIER = "Only a device paired earlier can dismiss this.";
const ANOTHER = "Only another device paired before this notice can dismiss it.";
const digest = (token) => `sha256:${createHash("sha256").update(token).digest("hex")}`;

// Under why there is no Dismiss, or what to do about a device that is not known.
const NOTE = ".ndv-note";
const KEPT = ".ndv-kept";
const UNKNOWN = "If you don't know this device, sign it out.";
const LOOKS = {
  desktop: { name: "Pixel 10", os: "Android 17", client: "Chrome", icon: "#i-phone" },
  tablet: { name: "MacBook Air", os: "macOS 26", client: "Safari", icon: "#i-laptop" },
  phone: { name: "iPhone", os: "iOS 26", client: "pill.dev app", icon: "#i-phone" },
};

const noticeOf = (hub, device) => {
  const notice = rows(hub, "notice").find((x) => x.key === `new-device:${device}`);
  assert.ok(notice, `${device} is told of`);
  return notice.id;
};

/** A device paired by hand: it says nothing of itself but a name. */
function pair(hub, name, token) {
  const had = new Set(rows(hub, "device").map((d) => d.id));
  cmd(hub, "device.pair", { name, public_key: digest(token) });
  const device = rows(hub, "device").find((d) => !had.has(d.id)).id;
  return { device, notice: noticeOf(hub, device) };
}

/** A line to the hub: what it says, and what it is told, until `close`. */
async function line(hub, first) {
  const ws = new WebSocket(`ws://${readFileSync(join(hub, "clients.addr"), "utf8").trim()}`);
  ws.binaryType = "arraybuffer";
  const heard = [];
  let failed = null;
  const say = (frame) => ws.send(Buffer.concat([Buffer.from([1, 0]), Buffer.from(J(frame))]));
  ws.onmessage = ({ data }) => {
    const bytes = Buffer.from(data);
    if ((bytes[1] & ~1) === 0) heard.push(JSON.parse((bytes[1] & 1 ? inflateRawSync(bytes.subarray(2)) : bytes.subarray(2)).toString()));
  };
  ws.onclose = () => (failed ??= new Error(`the hub ended the line: ${J(heard.at(-1) ?? null).slice(0, 300)}`));
  await new Promise((done, no) => {
    ws.onopen = done;
    ws.onerror = () => no(new Error("no line to the hub"));
  });
  say(first);
  const told = async (what) => {
    for (let i = 0; i < 200; i++) {
      const got = heard.find((f) => f.t === what);
      if (got) return got;
      if (failed) throw failed;
      await new Promise((r) => setTimeout(r, 50));
    }
    throw new Error(`never told ${what}: ${J(heard).slice(0, 300)}`);
  };
  return { say, told, close: () => ws.close() };
}

/** A device paired by a link and let in, as a person does it: its name, its system and what it runs in are what it said. */
async function pairByLink(hub, { name, os, client }) {
  const link = J(cmd(hub, "device.pair_link", { via: "local" })).match(/#k=[^"\\]+/)[0];
  const token = new URLSearchParams(link.slice(1)).get("t");
  const asks = await line(hub, { t: "pair", token, name, os, client });
  try {
    let waits;
    for (let i = 0; i < 100 && !waits; i++) {
      await new Promise((r) => setTimeout(r, 100));
      waits = (rows(hub, "workspace")[0].pairing_requests ?? []).find((r) => r.state === "waiting");
    }
    assert.ok(waits, `${name} asks to be let in`);
    cmd(hub, "device.approve_pairing", { request: waits.id });
    const paired = await asks.told("paired");
    return { device: paired.device, token: paired.token, notice: noticeOf(hub, paired.device) };
  } finally {
    asks.close();
  }
}

/** The device on its own line, open until `close`: on the line now, as any screen of it is. */
async function online(hub, token) {
  const on = await line(hub, { t: "hello", token });
  await on.told("welcome");
  return on;
}

/**
 * The device signs itself out, on a line of its own with its own token: one command, as any screen sends it. Never the
 * hub's command line, which in a demo is no local key (`PILL_HUB_DEMO_SEATS`): its word there is the member's own.
 */
async function signsItselfOut(hub, device, token) {
  const on = await online(hub, token);
  try {
    on.say({ t: "cmd", id: `out-${device}`, name: "device.revoke", args: { device } });
    const out = () => rows(hub, "device").find((d) => d.id === device).revoked;
    for (let i = 0; i < 50 && !out(); i++) await new Promise((r) => setTimeout(r, 100));
    assert.equal(out(), true, "it signed itself out");
  } finally {
    on.close();
  }
}

/** The card as it is drawn: the device's name, what it runs, how it stands, its facts by name, its mark and its way to Settings. */
const CARD = `(() => {
  const c = document.querySelector(${J(`${OPEN} .ndv`)});
  const said = (sel) => c?.querySelector(sel)?.textContent.trim() ?? null;
  return c && {
    name: said(".ndv-n"), runs: said(".ndv-s"), state: said(".ndv-st"), devices: said(".ndv-all"),
    icon: c.querySelector(".ndv-i use").getAttribute("href"),
    facts: Object.fromEntries([...c.querySelectorAll(".u-facts > div")].map((f) => [f.querySelector("dt").textContent, f.querySelector("dd").textContent])),
  };
})()`;
/**
 * The card's look: a surface of its own, soft, with no outline and no shadow, and its state a capsule that can be told from
 * it in Dark and in Light alike, its words read on it: each is put on, read and taken off again before the page is next
 * drawn. In Light it is the darker of the two: the page's own tone there would be a hole through the card.
 */
const LOOK = `(() => {
  const c = document.querySelector(${J(`${OPEN} .ndv`)}), s = getComputedStyle(c), st = getComputedStyle(c.querySelector(".ndv-st"));
  // A mixed colour is said in shares of one, any other in 255ths.
  const lum = (said) => said.match(/[\\d.]+/g).slice(0, 3).map((v) => (v /= said.startsWith("color(") ? 1 : 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4).reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
  const wears = [...document.querySelectorAll("html, .pd[data-mode]")].map((el) => [el, el.dataset.mode]);
  const told = ["ink", "paper"].filter((mode) => {
    for (const [el] of wears) el.dataset.mode = mode;
    const card = lum(s.backgroundColor), mark = lum(st.backgroundColor), words = lum(st.color);
    const apart = (x, y) => (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
    return apart(card, mark) >= 1.12 && apart(words, mark) >= 4.5 && (mode === "ink" || mark < card);
  });
  for (const [el, mode] of wears) mode === undefined ? delete el.dataset.mode : (el.dataset.mode = mode);
  return { radius: s.borderTopLeftRadius, border: s.borderTopWidth, shadow: s.boxShadow, stands: s.backgroundColor !== "rgba(0, 0, 0, 0)", capsule: parseFloat(st.borderTopLeftRadius) >= 12, told };
})()`;
/**
 * The card's two lines and its one step: how far each row's name starts from the device's name (on a phone, whose rows take
 * the whole width, from its mark), how far each value ends from its state's capsule, and how tall each row is. The last
 * row's value ends with an arrow, whose own ink ends there: its box is 4px past it.
 */
const lines = (size) => `(() => {
  const c = document.querySelector(${J(`${OPEN} .ndv`)}), box = (el) => el.getBoundingClientRect();
  const words = (el) => { const r = document.createRange(); r.selectNodeContents(el); return r.getBoundingClientRect(); };
  const start = box(c.querySelector(${J(size.phone ? ".ndv-i" : ".ndv-n")})).left, end = box(c.querySelector(".ndv-st")).right;
  const rows = [...c.querySelectorAll(".u-facts > div")], all = c.querySelector(".ndv-all");
  return {
    starts: [...rows.map((r) => r.querySelector("dt")), all.querySelector(".u-row-n")].map((el) => Math.round(words(el).left - start)),
    ends: [...rows.map((r) => words(r.querySelector("dd")).right), box(all.querySelector(".u-row-c")).right - 4].map((x) => Math.round(x - end)),
    tall: [...new Set([...rows, all].map((el) => Math.round(box(el).height)))],
  };
})()`;
/** The notice at rest: a sheet opens a little small (unified.css, `u-in-c`), and all on it measures so until it is in. */
const STILL = `document.querySelector(${J(OPEN)})?.getAnimations().every((a) => a.playState !== "running")`;
const inLine = (size, rows) => ({ starts: Array(rows).fill(0), ends: Array(rows).fill(0), tall: [size.finger ? 44 : 36] });
const WHEN = /^\d{1,2} \w{3} \d{4}, \d\d:\d\d$/;

const button = (within, word) => `[...document.querySelectorAll(${J(`${within} button`)})].find((b) => b.textContent.trim() === ${J(word)} && b.getClientRects().length > 0)`;
/** What a row says of its device, on the one line a notice's file has; never with a file's arrow, for it opens nothing of its own. */
const rowLine = (notice) => `(() => { const a = document.querySelector(${J(`[data-notice-id="${notice}"] :is(.akno-att, .mbi-att)[data-device]`)}); return a && [a.querySelector(".akno-att-n, .mbi-att-n").textContent, a.querySelector(".akno-att-s, .mbi-att-s")?.textContent ?? "", ...(a.querySelector(".akno-att-c, .mbi-att-c") ? ["an arrow"] : [])]; })()`;
const faceOf = (size, notice) => `document.querySelector(${J(size.phone ? `li.mbi-no[data-notice-id="${notice}"] > .mbi-face` : `li.akno[data-notice-id="${notice}"] > .akno-face`)})`;
const crossOf = (notice) => `document.querySelector(${J(`[data-k="x-${notice}"]`)})`;

async function at(app, size, mode) {
  await app.send("Emulation.setDeviceMetricsOverride", { width: size.width, height: size.height, deviceScaleFactor: 0, mobile: !!size.phone });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: !!size.finger, ...(size.finger ? { maxTouchPoints: 5 } : {}) });
  await inbox(app, size, mode);
}

async function inbox(app, size, mode) {
  await app.send("Page.navigate", { url: "about:blank" });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp`, 30_000);
  await app.run(`(window.__pill.go({ project: null, screen: { kind: "needs" } }), true)`);
  if (!size.phone) return;
  await app.until(`!!document.querySelector('.main.mbi #mbi-tab-notices')`, 20_000);
  await app.run(`(document.querySelector('.main.mbi #mbi-tab-notices').click(), true)`);
}

function hands(app) {
  return {
    press: async (within, word) => {
      await app.until(`!!${button(within, word)}`, 10_000);
      await app.run(`(${button(within, word)}.click(), true)`);
    },
    shot: async (name) => {
      if (!SHOTS) return;
      await new Promise((r) => setTimeout(r, 700));
      await app.shot(join(SHOTS, `${name}.png`));
    },
    drawn: async (size) => {
      await app.until(STILL, 5_000);
      return app.run(lines(size));
    },
    // Whole on the screen, its sheet come to rest: nothing the notice draws is cut or runs the page sideways.
    fits: async (what) => {
      const spilt = () => app.run(`(() => {
        const out = [...document.querySelectorAll(${J(`${OPEN} :is(button, .ndv-note, .ndv-n, .ndv-s, .ndv-st, .ndv dd)`)})].filter((b) => b.getClientRects().length > 0).map((b) => [b.textContent.trim(), b.getBoundingClientRect()]).filter(([, r]) => r.left < 0 || r.right > innerWidth || r.top < 0 || r.bottom > innerHeight).map(([w, r]) => [w, r.left, r.top, r.right, r.bottom].join(" "));
        return { out, over: document.scrollingElement.scrollWidth - innerWidth };
      })()`);
      let spill = await spilt();
      for (let i = 0; i < 30 && (spill.out.length || spill.over); i++) {
        await new Promise((r) => setTimeout(r, 100));
        spill = await spilt();
      }
      assert.deepEqual(spill, { out: [], over: 0 }, what);
    },
  };
}

test("a new device is signed out from its notice, at every size", { timeout: 480_000 }, async (t) => {
  if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  const { press, shot, fits, drawn } = hands(app);
  try {
    for (const size of SIZES) {
      for (const mode of MODES) {
        const { icon, ...said } = LOOKS[size.name];
        const { name } = said;
        const as = `${size.name}-${mode === "paper" ? "light" : "dark"}`;
        const { device, token, notice } = await pairByLink(app.hub, said);
        const on = await online(app.hub, token);
        await at(app, size, mode);
        const face = faceOf(size, notice);
        await app.until(`!!${face} && !!${crossOf(notice)}`, 20_000);
        assert.deepEqual(await app.run(rowLine(notice)), [name, `${said.os}, ${said.client}`], `${as}: its row says the device, not a sentence`);
        await shot(`${as}-1-list`);
        if (size.phone) assert.equal(await app.run(`document.querySelector(${J(`[data-notice-id="${notice}"] .mbi-att`)}).getAttribute("aria-label")`), `Open ${name}, ${said.os}, ${said.client}`, `${as}: read out whole`);
        await app.run(`(${face}.click(), true)`);
        await app.until(`!!${button(OPEN, "Sign out device")} && !!${button(OPEN, "Dismiss")}`, 10_000);
        await app.until(`${CARD}?.state === "Active now" && /signed in/.test(${CARD}.devices)`, 10_000);
        const { facts, devices, ...card } = await app.run(CARD);
        assert.deepEqual(card, { name, runs: `${said.os}, ${said.client}`, state: "Active now", icon }, `${as}: the device`);
        assert.deepEqual(Object.keys(facts), ["Signed in as", "First signed in"], `${as}: on the line now, so not when it last was`);
        assert.match(facts["Signed in as"], /^SSam$/, "its member, with their letter");
        assert.match(facts["First signed in"], WHEN);
        assert.equal(devices, `Devices${rows(app.hub, "device").filter((d) => !d.revoked).length} signed in`);
        assert.deepEqual(await drawn(size), inLine(size, 3), `${as}: one line down its start, one down its end`);
        assert.deepEqual(await app.run(LOOK), { radius: "16px", border: "0px", shadow: "none", stands: true, capsule: true, told: ["ink", "paper"] }, `${as}: a soft card, its state told from it`);
        const text = await app.run(`document.querySelector(${J(OPEN)}).textContent`);
        assert.match(text, /A new device signed in/);
        assert.ok(text.includes(UNKNOWN) && !text.includes("is signed in as"), `${as}: the card in place of the sentence`);
        const look = await app.run(`(() => { const s = getComputedStyle(${button(OPEN, "Sign out device")}); return { radius: parseFloat(s.borderTopLeftRadius), border: s.borderTopWidth, ink: s.borderTopColor, ring: s.boxShadow }; })()`);
        // Under a finger the kit's button has a clear border: its 44px target, never drawn.
        assert.ok(look.radius >= 16 && (look.border === "0px" || look.ink === "rgba(0, 0, 0, 0)") && look.ring === "none", `a capsule with no outline: ${J(look)}`);
        await fits(`${as}: the notice`);
        await shot(`${as}-2-notice`);
        if (mode === "ink") {
          // Its way to Settings' Devices, and Back to the Inbox.
          await app.run(`(document.querySelector(${J(`${OPEN} .ndv-all`)}).click(), true)`);
          await app.until(`location.hash.startsWith('#/settings/devices') && !document.querySelector(${J(OPEN)}) && !!document.querySelector('[data-device="${device}"]')`, 15_000);
          await inbox(app, size, mode);
          await app.until(`!!${face}`, 20_000);
          await app.run(`(${face}.click(), true)`);
          await app.until(`${CARD}?.state === "Active now"`, 10_000);
        }
        await press(OPEN, "Sign out device");
        await app.until(`document.querySelector('${CONFIRM}')?.textContent.includes(${J(`Sign out ${name}?`)})`, 10_000);
        assert.ok((await app.run(`document.querySelector('${CONFIRM}').textContent`)).includes(`${said.os}, ${said.client}, active now`), `${as}: which one is asked about`);
        assert.equal(rows(app.hub, "device").find((d) => d.id === device).revoked, false, "asked first");
        // The question at the kit's own width, from the wide sheet too; a phone's is the screen's. Its laid-out width: the
        // one drawn is a little less while it opens.
        const wide = await app.run(`document.querySelector('${CONFIRM}').offsetWidth`);
        assert.equal(wide, size.phone ? size.width : 480, `${as}: the question's width`);
        await shot(`${as}-3-confirm`);
        await press(CONFIRM, "Sign out");
        await app.until(`!document.querySelector(${J(OPEN)}) && !document.querySelector('${CONFIRM}') && !${face}`, 15_000);
        await shot(`${as}-4-after`);
        assert.equal(rows(app.hub, "device").find((d) => d.id === device).revoked, true, "signed out");
        assert.equal(rows(app.hub, "notice").find((x) => x.id === notice).past, true, "and its notice is put away");
        on.close();
      }
    }
  } finally {
    await app.close();
  }
});

test("a new device that signed itself out is still told of, with nothing left but Dismiss, at every size", { timeout: 480_000 }, async (t) => {
  if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  const { press, shot, fits, drawn } = hands(app);
  try {
    for (const size of SIZES) {
      for (const mode of MODES) {
        const { icon, ...said } = LOOKS[size.name];
        const { name } = said;
        const as = `${size.name}-${mode === "paper" ? "light" : "dark"}`;
        const { device, token, notice } = await pairByLink(app.hub, said);
        await signsItselfOut(app.hub, device, token);
        assert.equal(rows(app.hub, "notice").find((x) => x.id === notice).past, false, "its notice stands");
        await at(app, size, mode);
        const face = faceOf(size, notice);
        await app.until(`!!${face} && !!${crossOf(notice)}`, 20_000);
        assert.deepEqual(await app.run(rowLine(notice)), [name, "Signed out"], `${as}: its row says so`);
        await shot(`${as}-8-signed-out-list`);
        await app.run(`(${face}.click(), true)`);
        await app.until(`!!${button(OPEN, "Dismiss")}`, 10_000);
        await app.until(`${CARD}?.state === "Signed out"`, 10_000);
        const { facts, devices: _, ...card } = await app.run(CARD);
        assert.deepEqual(card, { name, runs: `${said.os}, ${said.client}`, state: "Signed out", icon }, `${as}: the device`);
        assert.deepEqual(Object.keys(facts), ["Signed in as", "First signed in", "Last active"], `${as}: when it was last on the line`);
        assert.deepEqual(await drawn(size), inLine(size, 4), `${as}: its state's bare words end where the values do`);
        assert.equal(await app.run(`!!${button(OPEN, "Sign out device")} || !!document.querySelector(${J(`${OPEN} ${NOTE}`)})`), false, "nothing left to sign out, and no reason it cannot be dismissed");
        await fits(`${as}: the notice of a device signed out`);
        await shot(`${as}-9-signed-out-notice`);
        await press(OPEN, "Dismiss");
        await app.until(`!document.querySelector(${J(OPEN)}) && !${face}`, 15_000);
        // Sent once the toast with its Undo has gone.
        for (let i = 0; i < 100 && !rows(app.hub, "notice").find((x) => x.id === notice).past; i++) await new Promise((r) => setTimeout(r, 200));
        assert.equal(rows(app.hub, "notice").find((x) => x.id === notice).past, true, "dismissed");
      }
    }
  } finally {
    await app.close();
  }
});

test("on the new device its notice has no Dismiss, and Clear all leaves it", { timeout: 480_000 }, async (t) => {
  if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  const { press, shot, fits } = hands(app);
  try {
    // This browser from now on: the new device, told its own token where a page is told the hub's.
    const { token, notice } = await pairByLink(app.hub, { name: "Studio Mac", os: "macOS 26", client: "Chrome" });
    const project = app.world.projects?.[0];
    const thread = rows(app.hub, "thread").find((x) => x.project === project)?.id;
    assert.ok(thread, "a thread to post as");
    const post = (key) => {
      cmd(app.hub, "notice.post", { project, thread, text: `Nightly build is green\n\nAll 412 tests passed (${key}).`, key }, thread);
      return rows(app.hub, "notice").find((x) => String(x.key).endsWith(key)).id;
    };
    app.on("Fetch.requestPaused", (p) => void app.send("Fetch.fulfillRequest", { requestId: p.requestId, responseCode: 200, responseHeaders: [{ name: "content-type", value: "application/json" }], body: Buffer.from(J({ url: "/feed", token })).toString("base64") }).catch(() => {}));
    await app.send("Page.navigate", { url: "about:blank" });
    await app.send("Storage.clearDataForOrigin", { origin: `http://127.0.0.1:${app.port}`, storageTypes: "all" });
    await app.send("Fetch.enable", { patterns: [{ urlPattern: "*/pill.json*" }] });

    // Where why there is no Dismiss stands from the card it is about, how many lines stand there, and whether a foot with
    // nothing in it is drawn.
    const why = () => app.run(`(() => {
      const at = document.querySelector(${J(OPEN)}), line = at.querySelector(${J(KEPT)}).getBoundingClientRect(), card = at.querySelector('.ndv').getBoundingClientRect(), foot = at.querySelector('.akn-foot');
      return { state: at.querySelector('.ndv-st').textContent, lines: at.querySelectorAll(${J(NOTE)}).length, under: Math.round(line.top - card.bottom), start: Math.round(line.left - card.left), wide: Math.round(line.width - card.width), foot: !!foot && foot.getClientRects().length > 0 };
    })()`);
    const WHY = { state: "This device", lines: 1, under: 8, start: 0, wide: 0, foot: false };
    for (const size of SIZES) {
      for (const mode of MODES) {
        const as = `${size.name}-${mode === "paper" ? "light" : "dark"}`;
        const other = post(`other-${as}`);
        await at(app, size, mode);
        const face = faceOf(size, notice);
        await app.until(`!!${face} && !!${crossOf(other)}`, 20_000);
        await app.until(`!${crossOf(notice)}`, 5_000);
        assert.deepEqual(await app.run(rowLine(notice)), ["Studio Mac", "This device"], `${as}: its row says which it is`);
        await shot(`${as}-5-new-device-list`);
        await app.run(`(${face}.click(), true)`);
        await app.until(`document.querySelector(${J(OPEN)})?.textContent.includes(${J(EARLIER)})`, 10_000);
        assert.equal(await app.run(`!!${button(OPEN, "Dismiss")} || !!${button(OPEN, "Sign out device")}`), false, "nor signed out from here");
        await fits(`${as}: the notice on the new device`);
        assert.deepEqual(await why(), WHY, `${as}: why, under its card`);
        await shot(`${as}-6-new-device-notice`);
        if (size.phone) {
          // By its address (a notification pressed) a phone has it as a page: said the same, no empty foot under it.
          await inbox(app, size, mode);
          await app.run(`(window.__pill.go({ project: null, screen: { kind: "needs", notice: ${J(notice)} } }), true)`);
          await app.until(`document.querySelector('.main.akv[data-notice]')?.textContent.includes(${J(EARLIER)})`, 10_000);
          await fits(`${as}: its page on the new device`);
          assert.deepEqual(await why(), WHY, `${as}: why, under its card on its page`);
          await shot(`${as}-7-new-device-page`);
        }
        await inbox(app, size, mode);
        await app.until(`!!${face} && !!${crossOf(other)}`, 20_000);
        await press(".main.akn", "Clear all");
        await app.until(`!${faceOf(size, other)} && !!${face}`, 5_000);
        // With nothing left it may clear, it is not offered.
        await app.until(`!${button(".main.akn", "Clear all")}`, 5_000);
        // Sent once the toast with its Undo has gone: the other is dismissed, and this one never was asked to be.
        for (let i = 0; i < 100 && !rows(app.hub, "notice").find((x) => x.id === other).past; i++) await new Promise((r) => setTimeout(r, 200));
        assert.equal(rows(app.hub, "notice").find((x) => x.id === other).past, true, "the other is dismissed");
        assert.equal(rows(app.hub, "notice").find((x) => x.id === notice).past, false, "the new device's stands");
      }
    }
  } finally {
    await app.close();
  }
});

test("whatever a device says of itself, or nothing, its card holds it", { timeout: 480_000 }, async (t) => {
  if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  // Read as the demo's hub starts: it offers the two Chinese here, which it does not unasked.
  const hubEnv = process.env.PILL_DEMO_HUB_ENV;
  t.after(() => void (hubEnv === undefined ? delete process.env.PILL_DEMO_HUB_ENV : (process.env.PILL_DEMO_HUB_ENV = hubEnv)));
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "i18n_chinese" });
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  const { press, shot, fits, drawn } = hands(app);
  const open = async (size, mode, notice) => {
    await at(app, size, mode);
    const face = faceOf(size, notice);
    await app.until(`!!${face}`, 20_000);
    const over = await app.run(`document.scrollingElement.scrollWidth - innerWidth`);
    assert.equal(over, 0, `${size.name}: its row never runs the page sideways`);
    await app.run(`(${face}.click(), true)`);
    await app.until(`!!${CARD}`, 10_000);
  };
  try {
    const bare = pair(app.hub, "\u2060", "synthetic-bare");
    const long = await pairByLink(app.hub, { name: `${"Living room ".repeat(6)}\u202eWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW`, os: `Ubuntu${"W".repeat(50)}`, client: `Firefox ${"nightly ".repeat(6)}` });
    const renamed = await pairByLink(app.hub, { name: "Unknown phone", os: "Android 17", client: "Chrome" });
    cmd(app.hub, "device.rename", { device: renamed.device, name: "Sam's MacBook" });
    for (const size of SIZES) {
      await open(size, "ink", bare.notice);
      const said = await app.run(CARD);
      assert.deepEqual([said.name, said.runs, said.state], ["Unnamed device", null, "Signed in"], `${size.name}: a device that said nothing`);
      assert.deepEqual(await app.run(rowLine(bare.notice)), ["Unnamed device", ""]);
      await fits(`${size.name}: a device that said nothing`);
      await shot(`${size.name}-dark-10-bare-notice`);

      await open(size, "ink", long.notice);
      const { name } = await app.run(CARD);
      assert.ok([...name].length <= 80 && !name.includes("\u202e"), `${size.name}: ${J(name)}`);
      await fits(`${size.name}: a device with a long name`);
      await shot(`${size.name}-dark-11-long-notice`);

      // Renamed since: its card says what it is called now, and what it came in as.
      await open(size, "ink", renamed.notice);
      const card = await app.run(CARD);
      assert.equal(card.name, "Sam's MacBook");
      assert.deepEqual([Object.keys(card.facts)[0], card.facts["Original name"]], ["Original name", "Unknown phone"], `${size.name}: the name it came in by`);
      assert.equal(await app.run(`document.querySelector(${J(`${OPEN} ${NOTE}`)}).textContent.trim()`), UNKNOWN);
      assert.deepEqual(await drawn(size), inLine(size, 4), `${size.name}: a line of its own among the others`);
      await fits(`${size.name}: a device renamed since`);
      await shot(`${size.name}-dark-12-renamed-notice`);
    }
    // Signed out from here, its notice is put away: read again, it keeps both names and asks for nothing.
    const gone = await pairByLink(app.hub, { name: "Lost phone", os: "Android 17", client: "Chrome" });
    cmd(app.hub, "device.rename", { device: gone.device, name: "Sam's iPad" });
    await open(SIZES[0], "ink", gone.notice);
    await press(OPEN, "Sign out device");
    await press(CONFIRM, "Sign out");
    await app.until(`!document.querySelector(${J(OPEN)}) && !${faceOf(SIZES[0], gone.notice)}`, 15_000);
    await app.run(`(window.__pill.go({ project: null, screen: { kind: "needs", notice: ${J(gone.notice)} } }), true)`);
    await app.until(`${CARD}?.state === "Signed out"`, 15_000);
    const past = await app.run(CARD);
    assert.deepEqual([past.name, past.facts["Original name"]], ["Sam's iPad", "Lost phone"], "read again, by both its names");
    assert.equal(await app.run(`!!document.querySelector(${J(`${OPEN} ${NOTE}`)}) || document.querySelector(${J(OPEN)}).textContent.includes("sign it out")`), false, "nothing is asked of a device signed out");
    await shot("desktop-dark-14-past-renamed-notice");
    // In each Chinese, every word of the card is its own: only the device's name, its app and its member stay as they are.
    // The space after the number is the app's own, put between Chinese and a digit as a placeholder is filled (i18n/spacing.ts).
    for (const [locale, lang, want] of [
      ["zh-CN", "zh-Hans", { state: "已登录", facts: ["登录身份", "首次登录"], devices: "设备4 台已登录", note: "如果不认识此设备，请让它退出登录。" }],
      ["zh-TW", "zh-Hant", { state: "已登入", facts: ["登入身分", "首次登入"], devices: "裝置4 台已登入", note: "如果不認識此裝置，請將它登出。" }],
    ]) {
      cmd(app.hub, "member.set_ui_prefs", { locale });
      for (const size of SIZES) {
        await open(size, "ink", bare.notice);
        await app.until(`document.documentElement.lang === ${J(lang)} && ${CARD}?.state === ${J(want.state)}`, 20_000);
        const said = await app.run(CARD);
        const note = await app.run(`document.querySelector(${J(`${OPEN} ${NOTE}`)}).textContent.trim()`);
        assert.deepEqual({ state: said.state, facts: Object.keys(said.facts), devices: said.devices, note }, want, `${size.name} ${locale}`);
        await fits(`${size.name}: in ${locale}`);
        await shot(`${size.name}-dark-13-${locale}`);
      }
    }
  } finally {
    await app.close();
  }
});

test("a replaced key's notice the hub will not let this device dismiss says which device can", { timeout: 480_000 }, async (t) => {
  if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  const hubEnv = process.env.PILL_DEMO_HUB_ENV;
  t.after(() => void (hubEnv === undefined ? delete process.env.PILL_DEMO_HUB_ENV : (process.env.PILL_DEMO_HUB_ENV = hubEnv)));
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "web_token_hardening" });
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  const { press } = hands(app);
  try {
    await pairByLink(app.hub, { name: "Trusted Mac", os: "macOS 26", client: "Chrome" });
    const { device, token } = await pairByLink(app.hub, { name: "Studio Mac", os: "macOS 26", client: "Chrome" });
    // Its key added, then another in its place: the hub tells the member.
    const on = await online(app.hub, token);
    const addKey = () => {
      const key = createECDH("prime256v1");
      key.generateKeys();
      on.say({ t: "device_key_add", public_key: key.getPublicKey().toString("base64url"), token });
    };
    const replaced = () => rows(app.hub, "notice").find((x) => x.key?.startsWith(`device-key:${device}:`))?.id;
    addKey();
    await on.told("device_key_kept");
    addKey();
    for (let i = 0; i < 100 && !replaced(); i++) await new Promise((r) => setTimeout(r, 100));
    on.close();
    const notice = replaced();
    assert.ok(notice, "the key replaced is told of");
    // Chrome is that device now.
    app.on("Fetch.requestPaused", (p) => void app.send("Fetch.fulfillRequest", { requestId: p.requestId, responseCode: 200, responseHeaders: [{ name: "content-type", value: "application/json" }], body: Buffer.from(J({ url: "/feed", token })).toString("base64") }).catch(() => {}));
    await app.send("Page.navigate", { url: "about:blank" });
    await app.send("Storage.clearDataForOrigin", { origin: `http://127.0.0.1:${app.port}`, storageTypes: "all" });
    await app.send("Fetch.enable", { patterns: [{ urlPattern: "*/pill.json*" }] });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=ink` });
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp`, 30_000);
    // A screen behind the hub, which has not heard of the others yet, still offers Dismiss: the hub alone refuses it.
    // Every toast is kept as it comes: a refusal stands for two seconds.
    await app.run(`(() => {
      const p = __pill.the(), list = p.list.bind(p), watchList = p.watchList.bind(p);
      const mine = (spec, keys) => (spec?.kind === "device" && keys ? keys.filter((k) => k === ${J(device)}) : keys);
      p.list = (spec) => mine(spec, list(spec));
      p.watchList = (spec, fn) => watchList(spec, (keys) => fn(mine(spec, keys)));
      window.__faults = [];
      new MutationObserver(() => {
        for (const c of document.querySelectorAll(".u-toast-card[data-tone=fault]")) {
          const said = c.innerText.trim();
          if (said && !__faults.includes(said)) __faults.push(said);
        }
      }).observe(document.body, { childList: true, subtree: true, characterData: true });
      __pill.go({ project: null, screen: { kind: "needs" } });
      return true;
    })()`);
    const face = faceOf(SIZES[0], notice);
    await app.until(`!!${face}`, 20_000);
    await app.run(`(${face}.click(), true)`);
    await press(OPEN, "Dismiss");
    await app.until(`!!document.querySelector(".u-toast-card") && !${face}`, 10_000);
    // Its Undo runs out, the dismissal is sent, and the hub refuses it.
    await app.until(`__faults.length > 0`, 30_000);
    if (SHOTS) {
      await new Promise((r) => setTimeout(r, 400));
      await app.shot(join(SHOTS, "desktop-dark-15-replaced-key-refused.png"));
    }
    assert.deepEqual(await app.run(`__faults`), [ANOTHER]);
    await app.until(`!!${face}`, 10_000);
    assert.equal(rows(app.hub, "notice").find((x) => x.id === notice).past, false, "the notice stands");
  } finally {
    await app.close();
  }
});
