// A project's page says its name once (itm_01MB099TJKB6QM3NTJCEPB14C7): under the project's own crumb its title is
// "Overview" (`#/p/<project>/overview` on a phone, and with the sidebar folded on a tablet or a computer), and with no
// crumb drawn the title is the project's name: beside its sidebar, at `#/p/<project>/`, as a pop-out's first screen.
// Ink and Paper, a long name too (the crumb is cut, "Overview" never), and in Chinese.
// The bars beside it with a crumb before a word of the app's own hold to the same: Home's Overview in a pop-out, a
// project's "Other", and a Queue, the project's or Home's, which says whose it is under its title only with no crumb of it drawn.
//
//   CHROME=… node --test test/project-overview-title.test.mjs      (needs target/release/pill-hub and stand_in_node)
//
// PROJECT_TITLE_SHOTS=<folder> keeps a picture of each screen.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { cmd, openApp, rows } from "./browser.mjs";

const J = JSON.stringify;
const LIVE = { skip: !process.env.CHROME && "CHROME is not set", timeout: 600_000 };
const SHOTS = process.env.PROJECT_TITLE_SHOTS ? resolve(process.env.PROJECT_TITLE_SHOTS) : "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const LONG = "Northfield wholesale storefront, returns portal and partner reporting";
const FOLD = `(window.dispatchEvent(new KeyboardEvent("keydown", { key: "\\\\", code: "Backslash", metaKey: true, bubbles: true })), true)`;

/** The page's head: its trail root first, its title and the line under it, what is said to be the current page, and how they are drawn. */
const HEAD = `(() => {
  const h = [...document.querySelectorAll("#pj-t, #ho-t, .main > .pgh h1")].find((e) => e.checkVisibility());
  const bar = h?.closest(".pgh, .mh");
  if (!bar) return null;
  const navs = [...bar.querySelectorAll("nav.u-cr")].filter((e) => e.checkVisibility());
  const cut = (e) => e.scrollWidth > e.clientWidth + 1;
  const wordsOf = (e) => { const r = document.createRange(); r.selectNodeContents(e); return [...r.getClientRects()]; };
  const middle = (e) => { const b = wordsOf(e)[0]; return (b.top + b.bottom) / 2; };
  const px = (n) => Math.round(n * 10) / 10;
  const rtl = getComputedStyle(bar).direction === "rtl";
  // Cut by less than a pixel is cut all the same: the last letters go for an ellipsis.
  const clipped = (e) => { const g = document.createRange(); g.selectNodeContents(e); return g.getBoundingClientRect().width > e.getBoundingClientRect().width + 0.05; };
  /** Something after the title: how far it stands from the title's words (under 0: over them) and from the page's edge, by the way the page reads. */
  const endOf = (e, words = e) => {
    if (!e) return null;
    const b = e.getBoundingClientRect(), w = wordsOf(h);
    const gap = rtl ? Math.min(...w.map((x) => x.left)) - b.right : b.left - Math.max(...w.map((x) => x.right));
    return { says: e.textContent.trim(), cut: clipped(words), wide: px(b.width), gap: px(gap), edge: px(rtl ? b.left : innerWidth - b.right) };
  };
  const lines = new Set(wordsOf(h).map((b) => Math.round(b.top))).size;
  const n = navs[0]?.getBoundingClientRect(), r = h.getBoundingClientRect(), l = navs[0]?.querySelector(".u-cr-l");
  const held = [...bar.children].filter((e) => e.checkVisibility()).map((e) => e.getBoundingClientRect()).filter((b) => b.width);
  return {
    trail: navs.flatMap((e) => [...e.querySelectorAll(".u-cr-it")].map((li) => li.querySelector(".u-cr-l")?.textContent ?? "…")),
    title: h.textContent.trim(),
    under: bar.querySelector(".who > .sub")?.textContent.trim() ?? "",
    current: [...bar.querySelectorAll("[aria-current=page]")].map((e) => (e === h ? "title" : e.tagName)).join(" "),
    drawn: {
      over: Math.max(0, document.documentElement.scrollWidth - innerWidth),
      titleCut: cut(h) || clipped(h),
      lines,
      crumbCut: !!l && cut(l),
      clear: !n || n.right <= r.left + 0.5,
      inside: held.every((b) => b.left >= -0.5 && b.right <= innerWidth + 0.5),
      end: Math.round(innerWidth - r.right),
      // At the bar's end: the sync word (null out of sight: a 1px box), and All projects, which Home's Queue alone has.
      sync: endOf([...bar.querySelectorAll(".sy-st")].find((e) => e.checkVisibility() && e.getBoundingClientRect().width > 1)),
      // Its words are what could be cut: the switch keeps an unseen input past its own end.
      all: endOf(bar.querySelector(".pgh-end > .mhs"), bar.querySelector("#q-all-l")),
      level: l ? Math.round(Math.abs(middle(h) - middle(l)) * 10) / 10 : 0,
    },
  };
})()`;
/** Whether the hub offers the redesigned Overview: a phone's outcomes, "Other" among them, then stand under it. */
const V2 = /\bproject_overview_v2\b/.test(process.env.PILL_DEMO_HUB_ENV ?? "");
const UNDER = (name, title = "Overview") => ({ trail: [name], title, under: "", current: "title" });
const ALONE = (title, under = "") => ({ trail: [], title, under, current: "" });

/** The app open at a size, with a project of a long name, for `run`; closed after it, or after a set-up that failed. */
async function opened(t, { width, height, finger = false }, run) {
  const app = await openApp({ width, height, hover: !finger, signal: t.signal });
  try {
    if (finger) {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [["hover", "none"], ["any-hover", "none"], ["pointer", "coarse"], ["any-pointer", "coarse"]].map(([name, value]) => ({ name, value })) });
    }
    cmd(app.hub, "project.create", { name: LONG });
    const all = rows(app.hub, "project");
    const short = { id: app.world.projects[0], name: all.find((p) => p.id === app.world.projects[0]).name };
    const long = { id: all.find((p) => p.name === LONG).id, name: LONG };
    const load = async (hash, { mode = "ink", popout = false } = {}) => {
      await app.send("Page.navigate", { url: "about:blank" });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}${popout ? "&popout=1" : ""}${hash}` });
      await app.until(`typeof __pill !== "undefined" && __pill.the().status.caughtUp && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector(".app.r27")`, 60_000);
    };
    /** On to a screen of `p`'s, or of Home's for null. */
    const go = (p, kind) => app.run(`(__pill.go(${J({ project: p?.id ?? null, screen: { kind } })}), true)`);
    /** The head reads `want`, nothing cut but a long name's crumb and nothing past the window; then its picture as `shot`. */
    const reads = async (want, what, shot = "") => {
      const same = `(() => { const h = ${HEAD}; return !!h && JSON.stringify([h.trail, h.title, h.under, h.current]) === ${J(J([want.trail, want.title, want.under, want.current]))}; })()`;
      await app.until(same, 15_000).catch(async () => assert.fail(`${what}: ${J(await app.run(HEAD))} at ${await app.run("location.hash")}, not ${J(want)}`));
      await app.run(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`);
      const { drawn } = await app.run(HEAD);
      if (SHOTS && shot) {
        // The pointer rests where the folded sidebar's strip comes, whose tip would lie over the head: a resize closes it.
        await new Promise((r) => setTimeout(r, 1500));
        const tip = await app.run(`(dispatchEvent(new Event("resize")), new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(!!document.querySelector(".u-tip:popover-open"))))))`);
        assert.equal(tip, false, `${what}: no tip over the picture`);
        await app.shot(join(SHOTS, `${shot}.png`));
      }
      assert.deepEqual([drawn.over, drawn.clear, drawn.inside], [0, true, true], `${what}: ${J(drawn)}`);
      if (want.trail.length) assert.deepEqual([drawn.titleCut, drawn.lines], [false, 1], `${what}: the title whole, on one line: ${J(drawn)}`);
      return drawn;
    };
    await run({ app, short, long, load, go, reads });
  } finally {
    await app.close();
  }
}
const MODES = [["ink", "dark"], ["paper", "light"]];
const at = (p, overview = true) => `#/p/${p.id}/${overview ? "overview" : ""}`;

const PHONE = { width: 390, height: 844, finger: true };
const narrowest = (app) => app.send("Emulation.setDeviceMetricsOverride", { width: 320, height: 568, deviceScaleFactor: 0, mobile: true });

test("a phone: a project's Overview under its project, a long name cut and never the title", LIVE, (t) =>
  opened(t, PHONE, async ({ app, short, long, load, reads }) => {
    for (const [mode, says] of MODES) {
      await load(at(short), { mode });
      assert.equal((await reads(UNDER(short.name), `${says}, a short name`, `phone-${says}-overview`)).crumbCut, false);
      await load(at(long), { mode });
      const full = await reads(UNDER(LONG), `${says}, a long name`, `phone-${says}-overview-long-name`);
      assert.equal(full.crumbCut, true, "the long name is what gives way");
      assert.ok(full.end >= 16, `the title ends on the page's gutter: ${J(full)}`);
    }
    await narrowest(app);
    assert.equal((await reads(UNDER(LONG), "a long name on the narrowest phone")).crumbCut, true);
  }));

for (const d of [{ name: "desktop", width: 1440, height: 900 }, { name: "tablet", width: 834, height: 1194, finger: true }])
  test(`a ${d.name}: the project's name beside its sidebar, its Overview under it with the sidebar folded, as it folds`, LIVE, (t) =>
    opened(t, d, async ({ app, short, long, load, go, reads }) => {
      for (const [mode, says] of MODES) {
        const shot = (s) => `${d.name}-${says}-${s}`;
        await load(at(short, false), { mode });
        await reads(ALONE(short.name), `${says}, the project beside its sidebar`, shot("sidebar-open-project"));
        await go(short, "overview");
        await reads(ALONE(short.name), `${says}, its overview beside its sidebar`, shot("sidebar-open-overview"));
        // Folded and back with the page as it is: the title follows the trail.
        await app.run(FOLD);
        await reads(UNDER(short.name), `${says}, its overview, folded`, shot("sidebar-folded-overview"));
        await go(long, "overview");
        await reads(UNDER(LONG), `${says}, a long name, folded`, shot("sidebar-folded-overview-long-name"));
        await go(short, "none");
        await reads(ALONE(short.name), `${says}, the project, folded`, shot("sidebar-folded-project"));
        await go(short, "overview");
        await reads(UNDER(short.name), `${says}, its overview again`);
        await app.run(FOLD);
        await reads(ALONE(short.name), `${says}, unfolded`);
      }
    }));

for (const d of [{ name: "wide", width: 1100, height: 800 }, { name: "narrow", width: 480, height: 800 }])
  test(`a ${d.name} pop-out: its first screen names the project once, the Overview gone on to stands under it`, LIVE, (t) =>
    opened(t, d, async ({ short, load, go, reads }) => {
      await load(at(short), { popout: true });
      await reads(ALONE(short.name), "opened on the overview");
      await load(at(short, false), { popout: true });
      await reads(ALONE(short.name), "opened on the project");
      await go(short, "overview");
      await reads(UNDER(short.name), "gone on to the overview", `popout-${d.name}-dark-overview`);
    }));

for (const width of [360, 480])
  test(`Home's Overview in a ${width}px pop-out opened on a long-named project: whole, on the page's gutter`, LIVE, (t) =>
    opened(t, { width, height: 800 }, async ({ long, load, go, reads }) => {
      await load(at(long, false), { popout: true });
      await reads(ALONE(LONG), "opened on the project");
      await go(null, "overview");
      const full = await reads(UNDER(LONG), "gone on to Home's overview", `popout-${width}-dark-home-overview-long-name`);
      assert.deepEqual([full.crumbCut, full.end], [true, 16], J(full));
    }));

test("a phone: a project's Other under its project, a long name cut and never the title, its buttons beside it", LIVE, (t) =>
  opened(t, PHONE, async ({ app, short, long, load, reads }) => {
    const other = (p) => `#/p/${p.id}/o/other`;
    const want = (name) => (V2 ? { ...UNDER("Overview", "Other"), trail: ["…", "Overview"] } : UNDER(name, "Other"));
    await load(other(short));
    await reads(want(short.name), "a short name");
    await load(other(long));
    assert.equal((await reads(want(LONG), "a long name", "phone-dark-other-long-name")).crumbCut, !V2);
    await narrowest(app);
    await reads(want(LONG), "a long name on the narrowest phone");
  }));

test("a phone: a Queue names whose it is once, on its crumb's line, a project's and Home's", LIVE, (t) =>
  opened(t, PHONE, async ({ app, short, long, load, reads }) => {
    for (const [mode, says] of MODES) {
      for (const [p, end] of [[short, ""], [long, "-long-name"]]) {
        await load(`#/p/${p.id}/queue`, { mode });
        const bar = await reads(UNDER(p.name, "Queue"), `${says}, ${p.name}`, `phone-${says}-queue${end}`);
        assert.equal(bar.crumbCut, p === long);
        assert.ok(bar.level <= 1.5, `the title is level with its crumb: ${J(bar)}`);
        assert.ok(bar.end >= 16, `the title ends on the page's gutter: ${J(bar)}`);
      }
    }
    /** Home's: one name, level with its crumb, All projects whole beside it. */
    const home = async (what, shot) => {
      const bar = await reads(UNDER("Home", "Queue"), what, shot);
      assert.ok(bar.level <= 1.5, `${what}: the title is level with its crumb: ${J(bar)}`);
      assert.ok(bar.all.gap >= 8, `${what}: the title clear of All projects: ${J(bar)}`);
    };
    await load("#/queue");
    await home("Home's", "phone-dark-queue-home");
    await narrowest(app);
    await home("Home's on the narrowest phone");
    await load(`#/p/${long.id}/queue`);
    await reads(UNDER(LONG, "Queue"), "a long name on the narrowest phone");
  }));

const SYNCS = [["syncing", "Syncing 34%", { phase: "history", initial: false, rows: 3460, totalRows: 10175 }], ["reconnecting", "Reconnecting", { phase: "reconnecting" }]];
/** The sync's state put up by hand, once the bar has the word: on screen, or out of sight and still read out. */
const syncs = async (app, says, state) => {
  await app.run(`__pill.showSync(${J(state)}).then(() => true)`);
  await app.until(`[...document.querySelectorAll(".main > .pgh .sy-st:not([hidden])")].some((e) => e.textContent.trim() === ${J(says)})`, 15_000).catch(async () => assert.fail(`${says}, not in the bar at ${await app.run("innerWidth")}px: ${await app.run(`[...document.querySelectorAll(".main > .pgh .sy-st")].map((e) => e.outerHTML).join(" ") || "no sync word"`)}`));
};
const wide = (app, width, height) => app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
const near = (a, b) => Math.abs(a - b) <= 0.5;

test("a phone: Home's Queue while it syncs: its title whole, the sync word clear of it and what gives way, All projects on the gutter", LIVE, (t) =>
  opened(t, PHONE, async ({ app, load, reads }) => {
    await load("#/queue");
    for (const [width, height] of [[390, 844], [360, 780], [320, 568]]) {
      await wide(app, width, height);
      for (const [key, says, state] of SYNCS) {
        await syncs(app, says, state);
        const what = `${width}px, ${key}`;
        const holds = ({ sync, all, over, inside }, way) => {
          const said = `${what}${way}: ${J({ sync, all, over, inside })}`;
          assert.deepEqual([over, inside, all.cut], [0, true, false], said);
          assert.ok(all.gap >= 7.9 && near(all.edge, 16), `All projects clear of the title and on the gutter, ${said}`);
          // The narrowest has room for a letter or two of it: out of sight.
          if (width === 320) return assert.equal(sync, null, said);
          assert.equal(sync?.says, says, said);
          assert.ok(sync.gap >= 7.9 && all.gap - sync.gap - sync.wide >= 7.9, `the word clear of the title and of All projects, ${said}`);
          assert.ok(width === 390 ? !sync.cut : sync.wide >= 48, `the word whole, or enough of it to read, ${said}`);
        };
        holds(await reads(UNDER("Home", "Queue"), what, `phone-${width}-dark-queue-home-${key}`), "");
        await app.run(`(document.documentElement.dir = "rtl", new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`);
        holds((await app.run(HEAD)).drawn, ", right to left");
        await app.run(`(document.documentElement.removeAttribute("dir"), true)`);
      }
    }
    // The narrowest turned on its side, on the same screen: there is room again, and the word is back.
    await wide(app, 568, 320);
    const [, says] = SYNCS.at(-1);
    await app.until(`((h) => h?.drawn.sync?.says === ${J(says)})(${HEAD})`, 15_000).catch(async () => assert.fail(`turned on its side, no sync word: ${J(await app.run(HEAD))}`));
    const { sync, all } = (await app.run(HEAD)).drawn;
    assert.ok(!sync.cut && sync.gap >= 7.9 && all.gap - sync.gap - sync.wide >= 7.9 && near(all.edge, 16), `turned on its side: ${J({ sync, all })}`);
  }));

test("a phone: a project's Queue and Roles while they sync: the word whole on the Queue's gutter, over no title", LIVE, (t) =>
  opened(t, PHONE, async ({ app, short, long, load, go, reads }) => {
    await load(`#/p/${short.id}/queue`);
    /** On to a screen of `p`'s, once its head is the one drawn. */
    const to = async (p, kind, title) => {
      await go(p, kind);
      await app.until(`((h) => h?.title === ${J(title)} && h.trail[0] === ${J(p.name)})(${HEAD})`, 15_000);
    };
    for (const [width, height] of [[390, 844], [360, 780], [320, 568]]) {
      await wide(app, width, height);
      for (const [key, says, state] of SYNCS)
        for (const p of [short, long]) {
          await to(p, "queue", "Queue");
          await syncs(app, says, state);
          const what = `${width}px, ${key}, ${p.name}`;
          const { sync } = await reads(UNDER(p.name, "Queue"), what, `phone-${width}-dark-queue-${p === long ? "long-name-" : ""}${key}`);
          assert.ok(sync?.says === says && !sync.cut && sync.gap >= 7.9 && near(sync.edge, 16), `${what}: ${J(sync)}`);
          await to(p, "roles", "Roles");
          await syncs(app, says, state);
          await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
          const roles = (await app.run(HEAD)).drawn;
          assert.ok(roles.over === 0 && roles.inside && roles.sync?.gap >= 0, `${what}, Roles: ${J(roles)}`);
        }
      // Caught up: the box at the bar's end is empty, and the name ends on the gutter.
      await app.run(`__pill.showSync(null).then(() => true)`);
      await go(long, "queue");
      await app.until(`!document.querySelector(".main > .pgh .sy-st:not([hidden])")`, 15_000);
      assert.equal((await reads(UNDER(LONG, "Queue"), `${width}px, caught up`)).end, 16);
    }
  }));

test("a narrow pop-out: opened on a Queue it says whose under the title, gone on to a project's stands under its crumb", LIVE, (t) =>
  opened(t, { width: 480, height: 800 }, async ({ short, load, go, reads }) => {
    await load(`#/p/${short.id}/queue`, { popout: true });
    await reads(ALONE("Queue", short.name), "opened on the queue", "popout-narrow-dark-queue");
    await load("#/queue", { popout: true });
    await reads(ALONE("Queue", "Home"), "opened on Home's queue");
    await load(at(short, false), { popout: true });
    await reads(ALONE(short.name), "opened on the project");
    await go(short, "queue");
    await reads(UNDER(short.name, "Queue"), "gone on to the queue");
  }));

test("in Chinese: the title is the app's own word, whole, the crumb the name somebody wrote", LIVE, async (t) => {
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "i18n_chinese" });
  await opened(t, PHONE, async ({ app, short, long, load, go, reads }) => {
    await load(at(short));
    for (const [locale, word, queue] of [["zh-CN", "概览", "队列"], ["zh-TW", "總覽", "佇列"], ["en", "Overview", "Queue"]]) {
      cmd(app.hub, "member.set_ui_prefs", { locale });
      await reads(UNDER(short.name, word), locale, locale === "en" ? "" : `phone-dark-overview-${locale}`);
      await go(long, "queue");
      await reads(UNDER(LONG, queue), `${locale}, a long name's queue`);
      await go(short, "overview");
    }
  });
});
