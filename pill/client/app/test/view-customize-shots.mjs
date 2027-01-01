// Pictures of Customize in the running app on a real hub, for a review: the way in, the panel with nothing changed and
// with several settings changed, a list opened, a View with no settings, options that are not to be had, the menus, and
// what has it not (New view, Data sources, Approval, Rename, a pinned Deliverable and Wiki doc). Desktop 1440x900 with a
// mouse; tablet 834x1194 and 1194x834 and phone 390x844 with a finger; Dark and Light. Then once each: Chinese, a
// right-to-left page, forced colours, Tokyo Night, the largest text, and a 200% browser zoom. Not a test: a state that
// does not open is still kept, and named in manifest.json.
//
//   CHROME=… node test/view-customize-shots.mjs --out <folder> [--devices desktop,phone] [--modes dark] [--part devices|once|held|line] [--off]
//
// `--part`: the devices alone, what is taken once alone, or a change refused, made with the line down and made elsewhere
// with a pinned Wiki doc, or a phone's bar with the line down (a View in the sidebar, a hidden one): several runs side by
// side make the whole set.
// `--off`: the same screens on a hub that does not offer it, to lay beside those of a build from before (`--dist <its
// dist>`): the two are the same to the pixel but for what tells the time.

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { hubPid } from "./hub-pid.mjs";
import { addMember, seedCustomize } from "./view-customize-seed.mjs";
import { seedViews } from "./views-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const arg = (name, or = "") => (process.argv.includes(`--${name}`) ? (process.argv[process.argv.indexOf(`--${name}`) + 1] ?? or) : or);
const list = (name) => arg(name).split(",").filter(Boolean);
const OFF = process.argv.includes("--off");
const PART = arg("part");
const out = resolve(arg("out", "view-customize-shots"));
mkdirSync(out, { recursive: true });
const pick = (all, names) => (names.length ? all.filter((x) => names.includes(x.name)) : all);
const DEVICES = pick(
  [
    { name: "desktop", width: 1440, height: 900 },
    { name: "tablet", width: 834, height: 1194, touch: true },
    { name: "tablet-wide", width: 1194, height: 834, touch: true },
    { name: "phone", width: 390, height: 844, touch: true, mobile: true },
  ],
  list("devices"),
);
const MODES = pick([{ name: "dark" }, { name: "light" }], list("modes"));

const had = process.env.PILL_DEMO_HUB_ENV;
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: `${OFF ? "-" : ""}view_customize,view_data_contracts,views_ux_v2,view_references,i18n_chinese,views_kit_3` });
const app = await openApp({ width: 1440, height: 900, realistic: true, restartable: true, hover: true, ...(arg("dist") ? { dist: resolve(arg("dist")) } : {}) });
if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
else process.env.PILL_DEMO_HUB_ENV = had;

const manifest = [];
const project = rows(app.hub, "project").find((p) => p.name === "Cobalt")?.id ?? rows(app.hub, "project")[0].id;
const settled = () => app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp === true", 60_000);
const seeded = seedViews(app.hub);
const row = seedCustomize(app.hub, project);
// The demo's away machine is let go of: the sidebar's health mark is a well one.
for (const n of rows(app.hub, "node").filter((n) => n.name === "Home server" && !n.revoked)) cmd(app.hub, "node.revoke", { node: n.id });
await addMember(app);
await app.send("Page.reload", { ignoreCache: false });
await sleep(800);
await settled();
const id = (slug) => row(slug).id;
const customize = (slug, change) => !OFF && cmd(app.hub, "sidebar_page.customize", { page: id(slug), ...change });

const at = (sel, name) => `[...document.querySelectorAll(${J(sel)})].find((e) => e.getClientRects().length && ((e.getAttribute("aria-label") ?? "") === ${J(name)} || e.textContent.replace(/\\s+/g, " ").trim() === ${J(name)}))`;
const press = async (sel, name) => {
  await app.until(`!!${at(sel, name)}`, 8000);
  await app.run(`(${at(sel, name)}.click(), true)`);
  await sleep(500);
};
const key = async (k) => {
  for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: k, code: k, windowsVirtualKeyCode: { Escape: 27 }[k] });
  await sleep(500);
};
const go = async (screen, where = project) => {
  await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
  await sleep(250);
  await app.run(`(__pill.go({ project: ${J(where)}, screen: ${J(screen)} }), true)`);
  if (screen.kind === "view") await app.until(`!!document.querySelector('.vw-stage[data-state="ready"] iframe, .dlv')`, 20_000);
  await sleep(900);
};
const view = (slug, open = !OFF) => go({ kind: "view", slug, ...(open ? { customize: true } : {}) });
const shot = async (name, fn, keep = false) => {
  let why = null;
  try {
    // None left over from the picture before: a toast in one is its own.
    if (!keep) await app.run("(__pill.toasts.dismissAll(), true)").then(() => sleep(250));
    await fn?.();
  } catch (e) {
    why = String(e?.message ?? e).slice(0, 300);
  }
  await app.shot(join(out, `${name}.png`));
  const facts = await app.run(`(() => { const p = document.querySelector('.vwc'); const b = p?.getBoundingClientRect(); return { panel: b ? [b.x, b.y, b.width, b.height].map(Math.round) : null, detent: p?.dataset.detent ?? null, over: document.documentElement.scrollWidth - innerWidth, spill: p ? p.scrollWidth - p.clientWidth : 0, small: [...document.querySelectorAll('.vwc :is(button, input)')].filter((e) => e.getBoundingClientRect().height > 2 && matchMedia('(pointer: coarse)').matches && !e.matches('.u-switch, .vwc-grab, .vwc-num-i') && e.getBoundingClientRect().height < 44).map((e) => (e.getAttribute('aria-label') ?? e.textContent) + ' ' + Math.round(e.getBoundingClientRect().height)) }; })()`).catch(() => null);
  manifest.push({ name, why, ...facts });
  if (why) console.error(`${name}: ${why}`);
};
const dress = async (device, mode) => {
  await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 0, mobile: !!device.mobile });
  await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
  await app.send("Page.reload", { ignoreCache: false });
  await sleep(700);
  await settled();
  // The sidebar's health mark once the demo's own machine is back.
  await app.until("!document.querySelector('.sft .ic.fi')", 30_000).catch(() => console.error(`${device.name} ${mode}: a part of the demo hub is not well`));
};
const SEVERAL = { start: "stale", stale_days: 5, sort: "age", columns: ["checks", "owner", "version"], compact: true };

try {
  for (const device of PART && PART !== "devices" ? [] : DEVICES)
    for (const mode of MODES) {
      const n = (what) => `${what}-${device.name}-${mode.name}`;
      const phone = !!device.mobile;
      await dress(device, mode.name);
      customize("release-tracker", { clear: true });
      await shot(n("01-bar"), () => view("release-tracker", false));
      await shot(n("01-bar-refresh"), () => view("with-refresh", false));
      await shot(n("01-bar-long-title"), () => view("odd-settings", false));
      await shot(n("02-menu"), async () => (await view("with-refresh", false), press(".vw-more", "View actions")));
      await key("Escape");
      await shot(n("02-menu-all-views"), async () => (await go({ kind: "views" }), press(".vw-index button", "Actions for Open bugs")));
      await key("Escape");
      if (OFF) continue;
      if (!phone)
        await shot(n("02-menu-sidebar"), async () => {
          await view("weekly-digest", false);
          const b = await app.run("(() => { const e = document.querySelector('.col [data-view-menu][aria-current]') ?? document.querySelector('.col [data-view-menu]'); e.scrollIntoView({ block: 'center' }); const r = e.getBoundingClientRect(); return { x: r.x + 60, y: r.y + r.height / 2 }; })()");
          for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...b, button: "right", buttons: type === "mousePressed" ? 2 : 0, clickCount: 1 });
          await sleep(600);
        });
      await key("Escape");
      await shot(n("03-panel"), () => view("release-tracker"));
      customize("release-tracker", { set: SEVERAL });
      await sleep(700);
      await shot(n("04-changed"), () => app.run("(document.querySelector('.vwc-end')?.scrollIntoView({ block: 'end' }), true)"));
      await shot(n("04-changed-top"), () => app.run("(document.querySelector('.vwc-b').scrollTo(0, 0), true)"));
      await shot(n("06-list-ordered"), async () => (await press(".vwc-open", "Columns, Checks, Owner, Version"), await app.run("(document.querySelector('.vwc-set').scrollIntoView({ block: 'center' }), true)"), sleep(300)));
      await shot(n("04-reset-toast"), async () => (await press(".vwc button", "Reset settings"), sleep(500)));
      await shot(n("05-no-settings"), () => view("plain-view"));
      if (phone || device.name === "tablet") await shot(n("05-no-settings-half"), async () => (await app.run("(document.querySelector('.vwc-grab').click(), true)"), sleep(600)));
      await shot(n("06-list-from-data"), async () => (await view("odd-settings"), press(".vwc-open", "Customers, All")));
      if (!phone && device.name !== "tablet") {
        const width = (px) => app.run(`(localStorage.setItem("pill.view.customize.width.v1", ${J(String(px))}), true)`);
        await width(360);
        await app.send("Page.reload", {});
        await sleep(700);
        await settled();
        await shot(n("13-narrowest"), () => view("release-tracker"));
        await width(4000);
        await app.send("Page.reload", {});
        await sleep(700);
        await settled();
        await shot(n("13-widest"), () => view("release-tracker"));
        await app.run('(localStorage.removeItem("pill.view.customize.width.v1"), true)');
        await app.send("Page.reload", {});
        await sleep(700);
        await settled();
      }
      await shot(n("19-new-view"), async () => (await go({ kind: "views" }), press(".vw-index button", "New view")));
      await key("Escape");
      await shot(n("19-data-sources"), async () => (await view("odd-settings", false), await press(".vw-more", "View actions"), press("[role=menuitem]", "Data sources")));
      await key("Escape");
      await shot(n("19-rename"), async () => (await view("release-tracker", false), await press(".vw-more", "View actions"), press("[role=menuitem]", "Rename")));
      await key("Escape");
      await shot(n("19-move"), async () => (await press(".vw-more", "View actions"), press("[role=menuitem]", "Move to…")));
      await key("Escape");
      if (seeded.pin) await shot(n("19-pinned-deliverable"), () => view(seeded.pin, false));
    }

  if (!OFF && (!PART || PART === "held")) {
    const doc = rows(app.hub, "wiki_page").find((p) => p.project === project);
    cmd(app.hub, "sidebar_page.upsert", { project, wiki_page: doc.id, title: "Pinned doc" });
    const pin = rows(app.hub, "sidebar_page").find((p) => p.wiki_page === doc.id);
    const flip = () => app.run("(document.querySelector('.vwc-tog [role=switch]').click(), true)");
    for (const device of DEVICES)
      for (const mode of MODES) {
        const n = (what) => `${what}-${device.name}-${mode.name}`;
        await dress(device, mode.name);
        await shot(n("19-pinned-wiki"), async () => {
          await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "view", slug: ${J(pin.slug)} } }), true)`);
          await sleep(2500);
        });
        // Changed once before, so there is an earlier revision for a change to have been made over.
        customize("release-tracker", { set: { compact: true } });
        customize("release-tracker", { clear: true });
        await shot(n("07-refused"), async () => {
          await view("release-tracker");
          await app.run(`(() => { const p = __pill.the(); const send = p.send; p.send = (name, args, ...rest) => { p.send = send; return send.call(p, name, { ...args, expected_rev: args.expected_rev - 1 }, ...rest); }; return true; })()`);
          await flip();
          await app.until("document.body.textContent.includes('Changed elsewhere')", 8000);
          await sleep(500);
        });
        if (device.name.startsWith("tablet")) continue;
        await shot(n("07-changed-elsewhere"), async () => (customize("release-tracker", { set: SEVERAL }), sleep(1500)));
        customize("release-tracker", { clear: true });
        await sleep(800);
        const pid = hubPid(app.hub);
        process.kill(pid, "SIGSTOP");
        try {
          await shot(n("07-offline"), async () => {
            await flip();
            await app.until("__pill.the().status.line === 'offline'", 90_000);
            await sleep(800);
          });
          // And with the panel closed: a phone's bar has the line's word beside the View's name.
          await shot(n("07-offline-closed"), async () => (await app.run(`(document.querySelector('.vwc-x').click(), true)`), sleep(700)));
        } finally {
          process.kill(pid, "SIGCONT");
        }
        await app.until("__pill.the().status.line === 'open' && __pill.the().status.caughtUp === true", 60_000);
        await sleep(1500);
      }
  }

  if (!PART || PART === "line")
    for (const device of DEVICES.filter((d) => d.mobile))
      for (const mode of MODES)
        for (const [name, slug] of [["07-line-down", "release-tracker"], ["07-line-down-hidden", seeded.hidden]]) {
          await dress(device, mode.name);
          await view(slug, false);
          const pid = hubPid(app.hub);
          process.kill(pid, "SIGSTOP");
          try {
            await shot(`${name}-${device.name}-${mode.name}`, async () => (await app.until("!!document.querySelector('.vw-screen .u-bar .sy-st:not([hidden])')", 90_000), sleep(800)));
          } finally {
            process.kill(pid, "SIGCONT");
          }
          await app.until("__pill.the().status.line === 'open' && __pill.the().status.caughtUp === true", 60_000);
        }

  if (!OFF && (!PART || PART === "once") && DEVICES.length > 1) {
    const [desk, phone] = [DEVICES[0], DEVICES.at(-1)];
    customize("release-tracker", { clear: true });
    customize("release-tracker", { set: SEVERAL });
    for (const locale of ["zh-CN", "zh-TW"]) {
      cmd(app.hub, "member.set_ui_prefs", { locale });
      for (const d of [desk, phone]) {
        await dress(d, "dark");
        await app.until("document.documentElement.lang.startsWith('zh')", 20_000).catch(() => {});
        await shot(`20-${locale}-${d.name}`, () => view("release-tracker"));
        await shot(`20-${locale}-end-${d.name}`, () => app.run("(document.querySelector('.vwc-end').scrollIntoView({ block: 'end' }), true)"));
      }
    }
    cmd(app.hub, "member.set_ui_prefs", { locale: "en" });
    for (const d of [desk, phone]) {
      await dress(d, "dark");
      await view("release-tracker");
      await app.run("(document.documentElement.setAttribute('dir', 'rtl'), true)");
      await sleep(500);
      await shot(`21-rtl-${d.name}`);
      // Its last versions, a name beside its number: three of them.
      await view("plain-view");
      await app.run("(document.documentElement.setAttribute('dir', 'rtl'), true)");
      if (d === phone) await app.run("(document.querySelector('.vwc[data-detent=compact] .vwc-grab')?.click(), true)");
      await sleep(600);
      await shot(`21-rtl-versions-${d.name}`);
      await dress(d, "dark");
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "forced-colors", value: "active" }, { name: "prefers-color-scheme", value: "dark" }] });
      await shot(`22-forced-colors-${d.name}`, async () => (await view("release-tracker"), press(".vwc-open", "Columns, Checks, Owner, Version")));
      await app.send("Emulation.setEmulatedMedia", { features: [] });
    }
    await dress(desk, "dark");
    await app.run('__pillAppearance.changeAppearance({ theme: "tokyo-night" }).then(() => true)');
    await shot("22-tokyo-night-desktop", async () => (await view("release-tracker"), press(".vwc-open", "Columns, Checks, Owner, Version")));
    await app.run('__pillAppearance.changeAppearance({ theme: null }).then(() => true)');
    // Two settings chosen from a menu, one under the other, under a finger.
    for (const d of [DEVICES[2] ?? phone, phone]) {
      await dress(d, "dark");
      await shot(`24-two-menus-${d.name}`, async () => (await view("two-menus"), sleep(300)));
    }
    // The app's largest text, and a desktop's browser zoomed to 200%: half the window in the page's own pixels.
    await app.run(`(localStorage.setItem("pill.appearance.device", ${J(J({ fontScale: 125 }))}), true)`);
    await dress(phone, "light");
    await shot("23-text-largest-phone", () => view("release-tracker"));
    await app.run('(localStorage.removeItem("pill.appearance.device"), true)');
    await dress({ width: 720, height: 450 }, "light");
    await shot("23-zoom-200-desktop", () => view("release-tracker"));
  }
} finally {
  writeFileSync(join(out, "manifest.json"), JSON.stringify(manifest, null, 1));
  console.log(JSON.stringify(manifest.filter((m) => m.why || m.over > 0 || m.spill > 0 || m.small?.length), null, 1));
  await app.close();
}
