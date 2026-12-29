// When each device was last active, on the real app over the demo's hub: Settings' Devices, a device's page in each of
// its states and Notifications' Devices, on the desktop (1440x900, a mouse), a tablet (834x1194) and a phone (390x844,
// a finger), Dark and Light. What each page says is checked as it is taken, and that a device which leaves, and one
// which comes back, is told on the open page. The confirm that signs a device out, from its page and (on the phone) from
// its row's More, whose own name says it too, says which of two of one name it is on a line of its own; its scrim covers
// the window and it stands in the middle. A device linked to a machine is told by both: one away on a machine that is
// connected is active, and one older than its machine says when the machine was last seen. Its page's Machine row opens
// the sheet that links it, or lets it go: the sheet closes on the press and the row says the pick from then on, never the
// one before it again. A phone has no such row; another member's device has one that is only read; and on the phone a
// long machine name is cut in the row and whole in the sheet. The desktop app's own screen is linked once.
//   node test/device-last-active-shots.mjs [out dir]     (a release pill-hub built, CHROME set)
// SHOTS=desktop,tablet,phone picks the frames.
//
// The devices are paired with the hub as any is, and the one active beside this page holds a line of its own open.
// Only what days of use would leave is written straight to the demo's record, before the hub is started again on it:
// what each said of itself as it paired by a link (`os`, `client`), and when three of them left.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { cmd, openApp, rows } from "./browser.mjs";

const J = JSON.stringify;
// The demo's hub is on the Redpill track (`feat:device_last_active` is said on either).
process.env.PILL_DEMO_HUB_ENV ??= J({ PILL_HUB_REDPILL: "1" });
const out = process.argv[2] ?? "/tmp/device-last-active-shots";
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const only = (process.env.SHOTS ?? "desktop,tablet,phone").split(",");
const FRAMES = { desktop: [1440, 900, false], tablet: [834, 1194, true], phone: [390, 844, true] };
const FINGER = [["pointer", "coarse"], ["hover", "none"], ["any-pointer", "coarse"], ["any-hover", "none"]].map(([name, value]) => ({ name, value }));
const MIN = 60_000;
const DAY = 24 * 60 * MIN;
/** The date `at` is on, as a time a week old or more is said: `13 Dec`, and `13 Dec 2025` in another year. */
const dateOf = (at) => {
  const d = new Date(at);
  return `${d.getDate()} ${d.toLocaleString("en-US", { month: "short" })}${d.getFullYear() === new Date().getFullYear() ? "" : ` ${d.getFullYear()}`}`;
};
/** The whole minutes since `at`, never rounded up; the count of a few seconds back too, for the page says it first. */
const minsOf = (at) => {
  const now = Date.now();
  return `(?:${[...new Set([now - 5_000, now].map((t) => Math.floor((t - at) / MIN)))].join("|")}) min ago`;
};
const UNDO = "It has to be paired again to sign in.";

/** A line of a device's own to the hub, open until `close`: a hello with its token, as any screen says it. */
function line(hub, token) {
  return new Promise((done, no) => {
    const ws = new WebSocket(`ws://${readFileSync(join(hub, "clients.addr"), "utf8").trim()}`);
    ws.binaryType = "arraybuffer";
    ws.onerror = () => no(new Error("the second device's line failed"));
    ws.onopen = () => ws.send(Buffer.concat([Buffer.from([1, 0]), Buffer.from(J({ t: "hello", token }))]));
    ws.onmessage = () => done(ws);
  });
}

for (const frame of only) {
  const [width, height, touch] = FRAMES[frame];
  const app = await openApp({ width, height, hover: !touch, restartable: true, quiet: true, studioOs: "Ubuntu 24.04" });
  try {
    if (touch) {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: FINGER });
    }
    const self = JSON.parse(readFileSync(join(app.hub, "../device.json"), "utf8")).device;
    const others = {
      iphone: { name: "iPhone", os: "iOS 26", client: "pill.dev app" },
      mins: { name: "MacBook Air", os: "macOS 26", client: "Safari", at: Date.now() - 14.1 * MIN },
      days: { name: "Mac mini", os: "macOS 26", client: "Chrome", at: Date.now() - 3 * DAY },
      weeks: { name: "MacBook Air", os: "macOS 15", client: "Chrome", at: Date.now() - 14 * DAY },
      never: { name: "Studio iMac", os: "macOS 14", client: "Firefox" },
      // On machines of the workspace's: one connected, one last seen two hours ago; both screens away for longer.
      onup: { name: "Studio screen", os: "Ubuntu 24.04", client: "Firefox", at: Date.now() - 5 * DAY, node: "Studio server" },
      ondown: { name: "Home screen", os: "Ubuntu 24.04", client: "Chrome", at: Date.now() - 6 * DAY, node: "Home server" },
    };
    const machine = Object.fromEntries(rows(app.hub, "node").filter((n) => !n.revoked).map((n) => [n.name, n.id]));
    const HOME_AT = Date.now() - 2 * 60 * MIN - 30_000;
    for (const [key, d] of Object.entries(others)) {
      d.token = `demo-token-${key}-${frame}`;
      const made = cmd(app.hub, "device.pair", { name: `${d.name} (pairing)`, public_key: `sha256:${createHash("sha256").update(d.token).digest("hex")}`, ...(d.node ? { node: machine[d.node] } : {}) });
      d.id = made.result?.output?.id ?? rows(app.hub, "device").find((r) => r.name === `${d.name} (pairing)` && !Object.values(others).some((o) => o.id === r.id))?.id;
      assert.ok(d.id, `${key} paired: ${J(made).slice(0, 300)}`);
    }
    const db = new DatabaseSync(join(app.hub, "record.db"));
    db.exec("PRAGMA busy_timeout = 5000");
    const table = db.prepare("SELECT name FROM sqlite_master WHERE type = 'table'").all().map((t) => t.name).find((t) => /(^|_)devices?$/.test(t));
    const put = db.prepare(`UPDATE ${table} SET body = ? WHERE id = ?`);
    for (const d of [{ id: self, os: "macOS 26", client: "Chrome" }, ...Object.values(others)]) {
      const row = JSON.parse(db.prepare(`SELECT body FROM ${table} WHERE id = ?`).get(d.id).body);
      put.run(J({ ...row, os: d.os, client: d.client, ...(d.at ? { last_seen: d.at } : {}) }), d.id);
    }
    const home = JSON.parse(db.prepare("SELECT body FROM r_node WHERE id = ?").get(machine["Home server"]).body);
    assert.ok(home.last_seen > 0, "the hub kept when the Home server was last seen");
    db.prepare("UPDATE r_node SET body = ? WHERE id = ?").run(J({ ...home, last_seen: HOME_AT }), home.id);
    db.close();
    await app.restartHub();
    // Named last, so the open page is sent every one of them again.
    cmd(app.hub, "device.rename", { device: self, name: "MacBook Pro" });
    for (const d of Object.values(others)) cmd(app.hub, "device.rename", { device: d.id, name: d.name });
    let phone = await line(app.hub, others.iphone.token);

    const go = async (path, ready) => {
      await app.run(`(location.hash = '#/settings', true)`);
      await wait(150);
      await app.run(`(location.hash = ${J(`#/settings/${path}`)}, true)`);
      await app.until(ready, 20_000);
      await app.run("(window.__pill.toasts?.dismissAll?.(), true)");
      await wait(500);
    };
    /** Each device's row: its id, and what its end says. */
    const listed = () => app.run(`[...document.querySelectorAll('[data-device]')].map((li) => [li.dataset.device, li.querySelector('.u-set-v')?.textContent ?? ''])`);
    const rowOf = (name) => `[...document.querySelectorAll('.u-set-dev .u-row')].find((r) => r.querySelector('.u-row-n')?.textContent === '${name}')`;
    const value = rowOf("Last active");
    const chosen = `${rowOf("Machine")}?.querySelector('.u-set-v')?.textContent`;
    /** When each of those gone was last active, as it is said now: a regular expression's words. */
    const gone = { mins: () => minsOf(others.mins.at), days: () => "3 d ago", weeks: () => dateOf(others.weeks.at), ondown: () => "2 h ago" };
    const exactly = (key) => () => new RegExp(`^${gone[key]()}$`);
    const [NOW, NEVER] = [() => /^Active now$/, () => /^—Not recorded$/];
    const wanted = [[self, NOW], [others.iphone.id, NOW], [others.onup.id, NOW], [others.mins.id, exactly("mins")], [others.ondown.id, exactly("ondown")], [others.days.id, exactly("days")], [others.weeks.id, exactly("weeks")], [others.never.id, NEVER]];
    const LIST = `document.querySelectorAll('[data-device]').length === ${wanted.length} && [...document.querySelectorAll('[data-device]')].filter((li) => li.textContent.includes('Active now')).length === 3`;

    const LIST_ANY = `document.querySelectorAll('[data-device]').length >= ${wanted.length}`;

    const FULL = /^\d{1,2} \w{3} \d{4}, \d\d:\d\d$/;
    for (const theme of ["dark", "light"]) {
      await app.run(`(localStorage.setItem('pill.theme', ${J(theme)}), dispatchEvent(new StorageEvent('storage', { key: 'pill.theme', newValue: ${J(theme)}, storageArea: localStorage })), true)`);
      await go("devices", LIST);
      const said = await listed();
      assert.deepEqual(said.map(([id]) => id), wanted.map(([id]) => id), `${frame} ${theme}: the order: ${J(said)}`);
      said.forEach(([, text], i) => assert.match(text, wanted[i][1](), `${frame} ${theme}: ${J(said)}`));
      const wide = await app.run("document.documentElement.scrollWidth - document.documentElement.clientWidth");
      assert.ok(wide <= 0, `${frame}: the page scrolls sideways by ${wide}`);
      await app.shot(`${out}/${frame}-${theme}-1-devices.png`);
      // Every value ends on one edge, by what is seen of it: a range also counts the whole width of words clipped to a pixel (`.sr`).
      const ends = await app.run(`[...document.querySelectorAll('[data-device]')].map((li) => { const e = li.querySelector('.u-set-v'); const v = document.createRange(); v.selectNodeContents(e.querySelector('[aria-hidden]') ?? e); return Math.round(v.getBoundingClientRect().right * 10) / 10; })`);
      assert.ok(Math.max(...ends) - Math.min(...ends) <= 0.5, `${frame} ${theme}: the values end at ${J(ends)}`);

      for (const [n, key, text, second] of [[2, "mins", exactly("mins"), FULL], [3, "iphone", NOW, null], [4, "never", NEVER, null], [5, "self", NOW, null], [11, "weeks", () => new RegExp(`^${dateOf(others.weeks.at).replace(/ \d{4}$/, "")} \\d{4}, \\d\\d:\\d\\d$`), null], [13, "onup", NOW, null], [14, "ondown", exactly("ondown"), FULL]]) {
        await go(`devices/${key === "self" ? self : others[key].id}`, `!!${value}`);
        const row = await app.run(`(() => { const r = ${value}; return { text: r.querySelector('.u-set-v').textContent, second: r.querySelector('.u-row-s')?.textContent ?? null, title: r.querySelector('.u-set-v').title, over: Math.max(document.documentElement.scrollWidth - document.documentElement.clientWidth, ...[r, r.querySelector('.u-row-n'), r.querySelector('.u-set-v')].map((e) => e.scrollWidth - e.clientWidth)) }; })()`);
        assert.match(row.text, text(), `${frame} ${theme} ${key}: ${J(row)}`);
        // From a week on the moment in full is the value itself: no second line and no tooltip say the day again.
        second ? (assert.match(row.second, second), assert.equal(row.title, row.second)) : assert.deepEqual([row.second, row.title], [null, ""], J(row));
        assert.ok(row.over <= 0, `${frame} ${theme} ${key}: the row fits: ${J(row)}`);
        // A phone is no machine: no row to say one in.
        if (key === "iphone") assert.equal(await app.run(`!!${rowOf("Machine")}`), false, `${frame} ${theme}: a phone has no Machine row`);
        else {
          assert.equal(await app.run(chosen), others[key]?.node ?? "None", `${frame} ${theme} ${key}: its machine`);
          assert.ok(await app.run(`!!(${rowOf("Machine")}.compareDocumentPosition(${value}) & Node.DOCUMENT_POSITION_FOLLOWING)`), "Machine stands above Last active");
        }
        await app.shot(`${out}/${frame}-${theme}-${n}-device-${key}.png`);
      }

      // Its machine chosen from the sheet, and taken away again: the page says so at once, with nothing loaded again.
      const openMachines = async () => {
        await app.run(`(${rowOf("Machine")}.click(), true)`);
        await app.until("document.querySelectorAll('.u-sheet [role=radio]').length >= 3", 10_000);
        await wait(500);
        return app.run(`(() => { const s = document.querySelector('.u-sheet'); const b = s.getBoundingClientRect(); return { title: s.querySelector('h2').textContent, names: [...s.querySelectorAll('[role=radio] .us-row-n')].map((n) => n.textContent.trim()), on: [...s.querySelectorAll('[role=radio][aria-checked=true] .us-row-n')].map((n) => n.textContent.trim()), checks: [...s.querySelectorAll('[role=radio] .us-row-e > .ic')].filter((i) => getComputedStyle(i).visibility !== 'hidden').length, in: b.left >= 0 && b.top >= 0 && b.right <= innerWidth && b.bottom <= innerHeight, over: s.scrollWidth - s.clientWidth, taps: Math.min(...[...s.querySelectorAll('[role=radio]')].map((r) => r.getBoundingClientRect().height)), focus: document.activeElement?.getAttribute('role') }; })()`);
      };
      /** Presses one in the sheet: the row says it from the next frame on, and nothing else after, its row come or not. */
      const choose = async (id, name) => {
        await app.run(`(() => { const said = (window.__said = []); const look = () => { if (window.__said !== said) return; const now = ${chosen}; if (said.at(-1) !== now) said.push(now); requestAnimationFrame(look); }; document.querySelector('.u-sheet [data-machine="${id}"]').click(); requestAnimationFrame(look); return true; })()`);
        await app.until(`!document.querySelector('.u-sheet') && ${chosen} === ${J(name)}`, 10_000);
        await wait(1_000);
        assert.deepEqual(await app.run("(() => { const said = window.__said; window.__said = null; return said; })()"), [name], `${frame} ${theme}: the pick is said at once and stays`);
      };
      const active = `${value}?.querySelector('.u-set-v')?.textContent`;
      // The one on a server that is up: let go of, it is told by its own time; linked again, it is active.
      await go(`devices/${others.onup.id}`, `!!${value}`);
      assert.deepEqual((await openMachines()).on, ["Studio server"]);
      await choose("", "None");
      await app.until(`${active} === '5 d ago'`, 10_000);
      const sheet = await openMachines();
      assert.equal(sheet.title, "Machine", J(sheet));
      assert.deepEqual([sheet.names[0], sheet.names.slice(1)], ["None", [...sheet.names.slice(1)].sort((a, b) => a.localeCompare(b))], J(sheet));
      assert.ok(["Home server", "Studio server"].every((n) => sheet.names.includes(n)), J(sheet));
      assert.deepEqual([sheet.on, sheet.checks], [["None"], 1], J(sheet));
      assert.ok(sheet.in && sheet.over <= 0 && (!touch || sheet.taps >= 44), `${frame} ${theme}: the sheet fits: ${J(sheet)}`);
      await app.shot(`${out}/${frame}-${theme}-15-machine-sheet-none.png`);
      await choose(machine["Studio server"], "Studio server");
      await app.until(`${active} === 'Active now'`, 10_000);
      assert.deepEqual((await openMachines()).on, ["Studio server"]);
      await app.shot(`${out}/${frame}-${theme}-16-machine-sheet-linked.png`);
      // The same again closes it and changes nothing.
      await choose(machine["Studio server"], "Studio server");
      assert.equal(await app.run(active), "Active now");

      // A machine of a long name, on the phone: cut in the row, whole in the sheet, and the page no wider for it.
      if (frame === "phone") {
        const long = "Studio server in the rack by the window";
        cmd(app.hub, "node.rename", { node: machine["Studio server"], name: long });
        await app.until(`${chosen} === ${J(long)}`, 10_000);
        await wait(300);
        const cut = await app.run(`(() => { const v = ${rowOf("Machine")}.querySelector('.u-set-v'); return { over: v.scrollWidth - v.clientWidth, how: getComputedStyle(v).textOverflow, page: document.documentElement.scrollWidth - document.documentElement.clientWidth }; })()`);
        assert.ok(cut.over > 0 && cut.how === "ellipsis" && cut.page <= 0, `${theme}: the row's long name: ${J(cut)}`);
        await app.shot(`${out}/${frame}-${theme}-17-machine-long-row.png`);
        const full = await openMachines();
        assert.deepEqual([full.on, full.in, full.over <= 0], [[long], true, true], J(full));
        const name = await app.run("(() => { const n = document.querySelector('.u-sheet [aria-checked=true] .us-row-n'); return { over: n.scrollWidth - n.clientWidth, down: n.scrollHeight - n.clientHeight }; })()");
        assert.ok(name.over <= 0 && name.down <= 0, `${theme}: the sheet says all of it: ${J(name)}`);
        await app.shot(`${out}/${frame}-${theme}-18-machine-long-sheet.png`);
        await choose(machine["Studio server"], long);
        cmd(app.hub, "node.rename", { node: machine["Studio server"], name: "Studio server" });
        await app.until(`${chosen} === 'Studio server'`, 10_000);
      }

      // Signing one out asks first, saying which of the two MacBook Airs it is: from its page, and from its row on the phone.
      const confirm = async (which, shot) => {
        await app.until("!!document.querySelector('.u-confirm .u-sheet-d')", 10_000);
        await wait(500);
        const asked = await app.run(`(() => { const c = document.querySelector('.u-confirm'); const box = (e) => { const b = e.getBoundingClientRect(); return [b.left, b.top, b.right, b.bottom]; }; const [left, top, right, bottom] = box(c); return { title: c.querySelector('h2').textContent, lines: [...c.querySelectorAll('.u-sheet-d')].map((p) => p.textContent), by: (c.getAttribute('aria-describedby') ?? '').split(' ').map((id) => document.getElementById(id)?.textContent), scrims: [...document.querySelectorAll('.u-scrim')].map(box), window: [0, 0, innerWidth, innerHeight], off: [(left + right - innerWidth) / 2, (top + bottom - innerHeight) / 2], in: left >= 0 && top >= 0 && right <= innerWidth && bottom <= innerHeight, over: c.scrollWidth - c.clientWidth }; })()`);
        assert.equal(asked.title, "Sign out MacBook Air?", J(asked));
        assert.equal(asked.lines.length, 2, J(asked));
        assert.match(asked.lines[0], which(), `${frame} ${theme}: ${J(asked)}`);
        assert.equal(asked.lines[1], UNDO, J(asked));
        assert.deepEqual(asked.by, asked.lines, "a screen reader hears both");
        assert.deepEqual(asked.scrims, [asked.window], `${frame} ${theme}: the scrim covers the window: ${J(asked)}`);
        if (frame !== "phone") assert.ok(asked.off.every((d) => Math.abs(d) <= 1), `${frame} ${theme}: the confirm stands in the window's middle: ${J(asked)}`);
        assert.ok(asked.in && asked.over <= 0, `${frame} ${theme}: the confirm fits: ${J(asked)}`);
        await app.shot(`${out}/${frame}-${theme}-${shot}.png`);
        await app.run("([...document.querySelectorAll('.u-confirm button')].find((b) => b.textContent.trim() === 'Cancel').click(), true)");
        await app.until("!document.querySelector('.u-confirm')", 10_000);
      };
      const MINS = () => new RegExp(`^macOS 26, Safari, last active ${gone.mins()}$`);
      const WEEKS = () => new RegExp(`^macOS 15, Chrome, last active ${gone.weeks()}$`);
      for (const [key, which] of [["mins", MINS], ["weeks", WEEKS]]) {
        await go(`devices/${others[key].id}`, `!!${value}`);
        await app.run("([...document.querySelectorAll('.u-set-danger button')].find((b) => b.textContent.trim() === 'Sign out MacBook Air').click(), true)");
        await confirm(which, `9-sign-out-page-${key}`);
      }
      if (frame === "phone") {
        await go("devices", LIST);
        // Each of this member's other devices has a More of its own name, the two MacBook Airs' too.
        const mores = await app.run(`Object.fromEntries([...document.querySelectorAll('[data-device]')].map((li) => [li.dataset.device, li.querySelector('[aria-label^="More for"]')?.getAttribute('aria-label') ?? null]))`);
        assert.equal(mores[self], null, J(mores));
        assert.equal(mores[others.mins.id], "More for MacBook Air (macOS 26, Safari)", J(mores));
        assert.equal(mores[others.weeks.id], "More for MacBook Air (macOS 15, Chrome)", J(mores));
        assert.equal(new Set(Object.values(mores)).size, wanted.length, `no two alike: ${J(mores)}`);
        await app.run(`(document.querySelector('[aria-label="More for MacBook Air (macOS 15, Chrome)"]').click(), true)`);
        await app.until("[...document.querySelectorAll('[role=menuitem]')].some((i) => i.textContent.trim() === 'Sign out')", 10_000);
        await wait(300);
        await app.shot(`${out}/${frame}-${theme}-12-more-weeks.png`);
        await app.run("([...document.querySelectorAll('[role=menuitem]')].find((i) => i.textContent.trim() === 'Sign out').click(), true)");
        await confirm(WEEKS, "10-sign-out-row-weeks");
      }

      const NOTIFY = `[...document.querySelectorAll('.us-row')].filter((r) => r.dataset.detailKey?.startsWith('notify-device:'))`;
      await go("notifications", `${NOTIFY}.length === ${wanted.length}`);
      const lines = await app.run(`${NOTIFY}.map((r) => r.textContent)`);
      const expected = [/^MacBook PromacOS 26, Chrome, this device/, /^iPhoneiOS 26, pill\.dev app, active now/, /^Studio screenUbuntu 24\.04, Firefox, active now/, new RegExp(`^MacBook AirmacOS 26, Safari, last active ${gone.mins()}`), /^Home screenUbuntu 24\.04, Chrome, last active 2 h ago/, /^Mac minimacOS 26, Chrome, last active 3 d ago/, new RegExp(`^MacBook AirmacOS 15, Chrome, last active ${gone.weeks()}`), /^Studio iMacmacOS 14, Firefox(?!, )/];
      assert.equal(lines.length, expected.length);
      expected.forEach((line, i) => assert.match(lines[i], line, `${frame} ${theme}: ${J(lines)}`));
      await app.run(`(${NOTIFY}[0].closest('section, .us-sec')?.scrollIntoView({ block: 'center' }), true)`);
      await wait(300);
      await app.shot(`${out}/${frame}-${theme}-6-notifications.png`);
    }

    // The other device leaves, and comes back, while the list is open: said at once, with nothing loaded again.
    await go("devices", LIST);
    const other = `document.querySelector('[data-device="${others.iphone.id}"] .u-set-v').textContent`;
    phone.close();
    await app.until(`${other} === 'Just now'`, 10_000);
    const left = await listed();
    const [first, , up, ...rest] = wanted.map(([id]) => id);
    assert.deepEqual(left.map(([id]) => id), [first, up, others.iphone.id, ...rest], "the last to leave stands first of those gone");
    phone = await line(app.hub, others.iphone.token);
    await app.until(`${other} === 'Active now'`, 10_000);
    phone.close();

    // The demo has one member: another, as a second person signed in to the hub would be, whose `device` this is.
    const ROBIN = "mem_01KDEM0SEC0ND0MEMBER000000";
    const robins = async (device, role) => {
      const db = new DatabaseSync(join(app.hub, "record.db"));
      db.exec("PRAGMA busy_timeout = 5000");
      const row = JSON.parse(db.prepare(`SELECT body FROM ${table} WHERE id = ?`).get(device).body);
      const me = JSON.parse(db.prepare(`SELECT body FROM ${table} WHERE id = ?`).get(self).body).member;
      const mine = db.prepare("SELECT * FROM r_member WHERE id = ?").get(me);
      const theirs = { ...mine, id: ROBIN, body: J({ ...JSON.parse(mine.body), id: ROBIN, name: "Robin Example", role }) };
      const columns = Object.keys(theirs);
      db.prepare(`INSERT OR REPLACE INTO r_member (${columns.map((c) => `"${c}"`).join(", ")}) VALUES (${columns.map(() => "?").join(", ")})`).run(...Object.values(theirs));
      // The workspace is one's own: with it theirs, this page's member is no owner.
      if (role === "owner") db.prepare("UPDATE r_member SET body = ? WHERE id = ?").run(J({ ...JSON.parse(mine.body), role: "member" }), me);
      db.prepare(`UPDATE ${table} SET body = ? WHERE id = ?`).run(J({ ...row, member: ROBIN }), device);
      db.close();
      await app.restartHub();
      return { me, name: JSON.parse(mine.body).name };
    };

    // The desktop app says which machine it is on: its own screen is linked to it once, and taken away it stays away.
    if (frame === "desktop") {
      const mine = () => rows(app.hub, "device").find((r) => r.id === self).node ?? null;
      const until = async (what, ok) => {
        for (const end = Date.now() + 15_000; !ok(); await wait(200)) assert.ok(Date.now() < end, what);
      };
      assert.equal(mine(), null, "a browser is never linked by itself");
      const { identifier } = await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `globalThis.__pillHere = () => ${J(machine["Studio server"])};` });
      await app.send("Page.reload");
      await until("the desktop app's screen was never linked", () => mine() === machine["Studio server"]);
      await app.until("Object.keys(localStorage).some((k) => k.startsWith('pill.device-node.'))", 10_000);
      cmd(app.hub, "device.set_node", { device: self });
      assert.equal(mine(), null);
      await app.send("Page.reload");
      await go(`devices/${self}`, `!!${value}`);
      await wait(3_000);
      assert.equal(mine(), null, "taken away, it stays away");
      await app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier });
    }

    // On the phone: a long name and another member's device beside their values, and the list a new link's device joins.
    if (frame === "phone") {
      await go("devices", LIST_ANY);
      cmd(app.hub, "device.rename", { device: others.mins.id, name: "Studio MacBook Pro 16-inch by the window" });
      // The Mac mini runs what the first MacBook Air does: given its name too (below), nothing but time tells them apart.
      // Read again as the hub starts anew, in `robins`.
      const db = new DatabaseSync(join(app.hub, "record.db"));
      db.exec("PRAGMA busy_timeout = 5000");
      const mini = JSON.parse(db.prepare(`SELECT body FROM ${table} WHERE id = ?`).get(others.days.id).body);
      db.prepare(`UPDATE ${table} SET body = ? WHERE id = ?`).run(J({ ...mini, os: others.mins.os, client: others.mins.client }), others.days.id);
      db.close();
      await robins(others.weeks.id, "member");
      cmd(app.hub, "member.rename", { member: ROBIN, name: "Robin Example Smith" });
      cmd(app.hub, "device.rename", { device: others.weeks.id, name: "MacBook Air" });
      for (const theme of ["dark", "light"]) {
        await app.run(`(localStorage.setItem('pill.theme', ${J(theme)}), dispatchEvent(new StorageEvent('storage', { key: 'pill.theme', newValue: ${J(theme)}, storageArea: localStorage })), true)`);
        await go("devices", `${LIST_ANY} && document.body.textContent.includes('paired by') && document.body.textContent.includes('by the window')`);
        const wide = await app.run("document.documentElement.scrollWidth - document.documentElement.clientWidth");
        assert.ok(wide <= 0, `the long name scrolls the page sideways by ${wide}`);
        await app.shot(`${out}/${frame}-${theme}-7-wrapping.png`);
        await go("devices/pair", "document.body.textContent.includes('Pairing link')");
        const token = `demo-token-new-${theme}`;
        cmd(app.hub, "device.pair", { name: theme === "dark" ? "iPad" : "Pixel 10", public_key: `sha256:${createHash("sha256").update(token).digest("hex")}` });
        await app.until("document.querySelectorAll('[data-device]').length === 1", 10_000);
        const joined = await line(app.hub, token);
        await app.until("document.querySelector('[data-device] .u-set-v').textContent === 'Active now'", 10_000);
        await wait(500);
        await app.shot(`${out}/${frame}-${theme}-8-pair.png`);
        joined.close();
      }
      // Two that would be called the same: when each was last active is in its More's name as soon as it is, and an open
      // menu stands as the clock moves on.
      await go("devices", LIST_ANY);
      const moreOf = (key) => `document.querySelector('[data-device="${others[key].id}"] [aria-label^="More for"]')`;
      const LONG = "More for Studio MacBook Pro 16-inch by the window";
      assert.equal(await app.run(`${moreOf("mins")}.getAttribute('aria-label')`), `${LONG} (macOS 26, Safari)`, "no other of its name");
      cmd(app.hub, "device.rename", { device: others.days.id, name: "Studio MacBook Pro 16-inch by the window" });
      await app.until(`${moreOf("days")}?.getAttribute('aria-label') === ${J(`${LONG} (macOS 26, Safari, last active 3 d ago)`)}`, 10_000);
      assert.match(await app.run(`${moreOf("mins")}.getAttribute('aria-label')`), new RegExp(`^${LONG} \\(macOS 26, Safari, last active ${gone.mins()}\\)$`));
      await app.run(`(${moreOf("days")}.click(), true)`);
      const item = "[...document.querySelectorAll('[role=menuitem]')].find((i) => i.textContent.trim() === 'Sign out')";
      await app.until(`!!${item}`, 10_000);
      await app.run(`(window.__item = ${item}, true)`);
      await wait(2_500);
      assert.equal(await app.run(`window.__item.isConnected && window.__item === ${item}`), true, "the open menu is the same one two seconds on");
      await app.shot(`${out}/${frame}-light-13-more-same-name.png`);
      await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    }
    // Another member's device, to one who is no owner: the machine it runs on is read, and nothing opens.
    const { me, name: myName } = await robins(others.onup.id, "owner");
    cmd(app.hub, "member.rename", { member: ROBIN, name: "Robin Example" });
    cmd(app.hub, "member.rename", { member: me, name: myName });
    cmd(app.hub, "device.rename", { device: others.onup.id, name: others.onup.name });
    for (const theme of ["dark", "light"]) {
      await app.run(`(localStorage.setItem('pill.theme', ${J(theme)}), dispatchEvent(new StorageEvent('storage', { key: 'pill.theme', newValue: ${J(theme)}, storageArea: localStorage })), true)`);
      await go(`devices/${others.onup.id}`, `!!${rowOf("Paired by")} && ${chosen} === 'Studio server' && ${rowOf("Machine")}.tagName !== 'BUTTON'`);
      const read = await app.run(`(() => { const r = ${rowOf("Machine")}; r.click(); return { opens: r.matches('button, [role=button], a') || !!r.closest('button, a') || !!r.querySelector('button, a'), active: ${value}.querySelector('.u-set-v').textContent }; })()`);
      assert.deepEqual(read, { opens: false, active: "Active now" }, `${frame} ${theme}`);
      await wait(500);
      assert.equal(await app.run("!!document.querySelector('.u-sheet')"), false, "nothing opens");
      await app.shot(`${out}/${frame}-${theme}-19-machine-read-only.png`);
    }

    // The hub replaced by one that does not say it keeps this (an older one, say) while this page holds the other
    // device as connected: nothing is said of any but this one, as before.
    phone = await line(app.hub, others.iphone.token);
    await go("devices", LIST_ANY);
    await app.until(`${other} === 'Active now'`, 10_000);
    await app.restartHub(undefined, { PILL_HUB_FEATURES: "-device_last_active" });
    await app.until(`${other} === ''`, 20_000);
    const older = await listed();
    assert.deepEqual([older[0], ...new Set(older.slice(1).map(([, text]) => text))], [[self, "Now"], ""], J(older));
    await go(`devices/${others.mins.id}`, "[...document.querySelectorAll('.u-set-danger button')].some((b) => b.textContent.startsWith('Sign out'))");
    assert.equal(await app.run(`!!${rowOf("Machine")}`), false, "an older hub: no machine to say");
    await app.run("([...document.querySelectorAll('.u-set-danger button')].find((b) => b.textContent.startsWith('Sign out')).click(), true)");
    await app.until("!!document.querySelector('.u-confirm .u-sheet-d')", 10_000);
    assert.deepEqual(await app.run("[...document.querySelectorAll('.u-confirm .u-sheet-d')].map((p) => p.textContent)"), ["macOS 26, Safari", UNDO], "an older hub: what it runs alone");
    phone.close();
    console.log(`${frame}: every page says what it should; a device's leave and return were told on the open page`);
  } finally {
    await app.close();
  }
}
