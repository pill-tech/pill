// Screenshots of Settings' Appearance and its theme builder on the real app over the demo's hub, for the Step 3 visual
// audit: desktop (1440x900, a mouse), tablet (834x1194) and phone (390x844, a finger), Dark and Light.
//   node test/appearance-settings-shots.mjs [out dir]     (a release pill-hub built, CHROME set)
// APPEARANCE_SHOTS=desk,tablet,phone picks the frames.
import { mkdirSync } from "node:fs";
import { openApp } from "./browser.mjs";

process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "appearance_customization" });
const J = JSON.stringify;
const out = process.argv[2] ?? "/tmp/appearance-shots";
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const only = (process.env.APPEARANCE_SHOTS ?? "desk,tablet,phone").split(",");
const NONE = { theme: null, accent: null, ui_font: null, reading_font: null, code_font: null, code_wrap: null, terminal_sync: null, custom_themes: null };
const DEVICE = { fontScale: 100, readingScale: null, codeScale: null, density: "default", readingWidth: "default", motion: "system" };
const VSCODE = J({ name: "Harbor Night", type: "dark", colors: { "editor.background": "#10202B", "editor.foreground": "#D5E3EA", descriptionForeground: "#3E5563", "editorWidget.background": "#182C39", "gitDecoration.addedResourceForeground": "#4C8F5B", "gitDecoration.deletedResourceForeground": "#E0707C" }, tokenColors: [{ scope: "keyword", settings: { foreground: "#E59BD0" } }, { scope: "string", settings: { foreground: "#9AD6A0" } }, { scope: "constant.numeric", settings: { foreground: "#F0B37E" } }, { scope: "entity.name.function", settings: { foreground: "#7FC4F5" } }] });
const missed = [];
const FRAMES = { desk: [1440, 900, false], tablet: [834, 1194, true], phone: [390, 844, true] };
/** The builder alone, at its top and on its longest row, a phone and an iPad with their status bar's inset; stacked, also
 *  a row half under the preview with the pointer on it (a mouse) or a field Shift+Tab came back up to (an iPad):
 *  `APPEARANCE_SHOTS=builder`. */
const BUILDER = [[1440, 900, false], [1100, 900, false], [1194, 834, true, 24], [1280, 800, false], [834, 1194, true, 24], [744, 1133, true, 24], [390, 844, true, 59]];

/** A color typed into the builder's field. */
const typed = (token, v) => `(() => { const i = document.querySelector('.ap-color[data-token="${token}"] .ap-hex'); i.value = ${J(v)}; i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`;
const FINGER = [["pointer", "coarse"], ["hover", "none"], ["any-pointer", "coarse"], ["any-hover", "none"]].map(([name, value]) => ({ name, value }));
if (only.includes("builder"))
  for (const [width, height, touch, top = 0] of BUILDER) {
    const app = await openApp({ width, height, hover: !touch });
    try {
      if (touch) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: FINGER });
        await app.send("Emulation.setSafeAreaInsetsOverride", { insets: { top, topMax: top, left: 0, leftMax: 0, right: 0, rightMax: 0, bottom: 20, bottomMax: 20 } });
      }
      await app.until("typeof __pillAppearance !== 'undefined' && __pillAppearance.offered() === true", 30_000);
      for (const theme of ["dark", "light"]) {
        await app.run(`(localStorage.removeItem('pill.appearance.drafts'), dispatchEvent(new StorageEvent('storage', { key: 'pill.appearance.drafts', storageArea: localStorage })), localStorage.setItem('pill.theme', ${J(theme)}), dispatchEvent(new StorageEvent('storage', { key: 'pill.theme', newValue: ${J(theme)}, storageArea: localStorage })), location.hash = '#/settings', true)`);
        await app.run(`__pillAppearance.changeAppearance(${J({ ...NONE, theme: "nord" })}).then(() => (location.hash = '#/settings/appearance/builder', true))`);
        await app.until("!!document.querySelector('.ap-build .ap-color') && [...document.querySelectorAll('.ap-pv-code')].every((e) => !!e.firstElementChild?.shadowRoot?.querySelector('[data-line] span'))", 20_000);
        for (const [k, v] of [["button", "#5E81AC"], ["on_button", "#7F93AE"], ["text_muted", "#7F889B"]]) await app.run(typed(k, v));
        for (const fontScale of [100, 125]) {
          await app.run(`(__pillAppearance.changeDevice({ fontScale: ${fontScale} }), window.__pill.toasts.dismissAll(), true)`);
          for (const [part, sel] of [["top", null], ["row", ".ap-color[data-token=on_button]"]]) {
            await app.run(sel ? `(document.querySelector(${J(sel)}).scrollIntoView({ block: 'center' }), true)` : `(document.querySelector('.us-main').scrollTo(0, 0), true)`);
            await wait(450);
            await app.shot(`${out}/builder-${width}x${height}-${theme}-${fontScale}-${part}.png`);
          }
          if (width > 600 && (await app.run("!document.querySelector('.us-page[data-ap-wide]')"))) {
            const part = touch ? "focus" : "hover";
            if (touch) {
              await app.run("(async () => { const m = document.querySelector('.us-main'); document.querySelector('.ap-color[data-token=on_button] input[type=color]').focus({ preventScroll: true }); m.scrollTo(0, m.scrollHeight); await new Promise((r) => setTimeout(r, 100)); return true; })()");
              for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Tab", code: "Tab", windowsVirtualKeyCode: 9, modifiers: 8 });
              if (!(await app.run("document.activeElement === document.querySelector('.ap-color[data-token=on_button] .ap-hex')"))) missed.push(`builder ${width}x${height} ${theme} ${fontScale}: Shift+Tab did not go to Button text`);
            } else {
              const [x, y] = await app.run(`(async () => { const r = (e) => e.getBoundingClientRect(); const m = document.querySelector('.us-main'), e = document.querySelector('.ap-color[data-token=text]'); m.scrollTo(0, 0); const foot = r(document.querySelector('.ap-build-pv')).bottom; m.scrollBy(0, r(e).top + r(e).height / 2 - foot); await new Promise((ok) => setTimeout(ok, 100)); return [r(e).left + 4, r(e).bottom - 6]; })()`);
              await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
              if (!(await app.run("(() => { const e = document.querySelector('.ap-color[data-token=text]'), r = e.getBoundingClientRect(), foot = document.querySelector('.ap-build-pv').getBoundingClientRect().bottom; return e.matches(':hover') && r.top < foot && r.bottom > foot; })()"))) missed.push(`builder ${width}x${height} ${theme} ${fontScale}: no row under the pointer`);
            }
            await wait(450);
            await app.shot(`${out}/builder-${width}x${height}-${theme}-${fontScale}-${part}.png`);
            if (touch) await app.run("(document.activeElement.blur(), true)");
            else await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 2, y: 2 });
          }
        }
      }
    } finally {
      await app.close();
    }
  }
for (const frame of only) {
  if (!FRAMES[frame]) continue;
  const [width, height, touch] = FRAMES[frame];
  const app = await openApp({ width, height, hover: !touch });
  try {
    if (touch) {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [["pointer", "coarse"], ["hover", "none"], ["any-pointer", "coarse"], ["any-hover", "none"]].map(([name, value]) => ({ name, value })) });
    }
    await app.until("typeof __pillAppearance !== 'undefined' && __pillAppearance.offered() === true", 30_000);
    const set = (patch, device = {}) => app.run(`__pillAppearance.changeAppearance(${J({ ...NONE, ...patch })}).then(() => (__pillAppearance.changeDevice(${J({ ...DEVICE, ...device })}), true))`);
    const until = (e, what) => app.until(e, 12_000).catch(() => missed.push(`${frame}: ${what}`));
    const drawn = "[...document.querySelectorAll('.ap-pv-code')].every((e) => !!e.firstElementChild?.shadowRoot?.querySelector('[data-line] span'))";
    const page = async (path = "") => {
      await app.run(`(document.querySelector('dialog[open] .u-sheet-x')?.click(), location.hash = '#/settings', true)`);
      await wait(200);
      await app.run(`(location.hash = ${J(`#/settings/appearance${path}`)}, true)`);
      await until(`!!document.querySelector(${J(path ? ".ap-build .ap-color" : ".ap-grid")}) && ${drawn}`, `page ${path}`);
      await app.run("(window.__pill.toasts.dismissAll(), true)");
      await wait(500);
    };
    const shot = async (name) => {
      await wait(350);
      await app.shot(`${out}/${frame}-${name}.png`);
    };
    const scrollTo = (sec) => app.run(`(() => { const s = document.querySelector('.us-sec[data-sec-name=${J(sec)}]'); let p = s.parentElement; while (p && !(p.scrollHeight > p.clientHeight + 4 && /auto|scroll/.test(getComputedStyle(p).overflowY))) p = p.parentElement; const pin = document.querySelector('.ap-pin, .ap-build-pv'); const held = pin && getComputedStyle(pin).position === 'sticky' && !document.querySelector('.us-page[data-ap-wide]') ? pin.offsetHeight : 0; p?.scrollTo(0, p.scrollTop + s.getBoundingClientRect().top - p.getBoundingClientRect().top - held - 8); return true; })()`);
    const press = (sel) => app.run(`(() => { const e = ${sel}; if (!e) return false; e.click(); return true; })()`).then((ok) => ok || missed.push(`${frame}: no ${sel}`));
    const row = (name) => `[...document.querySelectorAll('.ap-page .us-row')].find((r) => r.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
    const button = (text) => `[...document.querySelectorAll('button')].find((b) => b.textContent.trim() === ${J(text)})`;
    for (const [m, theme] of [["dark", "dark"], ["light", "light"]]) {
      await app.run(`(localStorage.setItem('pill.theme', ${J(theme)}), dispatchEvent(new StorageEvent('storage', { key: 'pill.theme', newValue: ${J(theme)}, storageArea: localStorage })), true)`);
      await set({});
      await page();
      await shot(`${m}-01-default`);
      for (const [i, sec] of ["Fonts", "Code and Terminal"].entries()) (await scrollTo(sec), await shot(`${m}-0${i + 2}-${sec.toLowerCase().replaceAll(" ", "-")}`));
      await set({ theme: m === "dark" ? "catppuccin" : "solarized" });
      await page();
      await shot(`${m}-04-${m === "dark" ? "catppuccin" : "solarized"}`);
      await set({ theme: "dracula", accent: "teal", code_wrap: true });
      await page();
      await shot(`${m}-05-dracula-teal-wrap`);
      await set({});
      await page();
      await scrollTo("Fonts");
      await press(row("Reading"));
      await until("document.querySelectorAll('.ap-face').length === 6", "typefaces");
      await wait(700);
      await shot(`${m}-06-faces`);
      await page();
      await set({ accent: "#3A2F8F" });
      await scrollTo("Theme");
      await press(`document.querySelector('.ap-accs > .ap-acc, .ap-accs > * > .ap-acc[aria-haspopup]') ?? [...document.querySelectorAll('.ap-accs .ap-acc')].at(-1)`);
      await until("!!document.querySelector('.ap-cust')", "custom accent");
      await shot(`${m}-07-custom-accent`);
      await set({ theme: "nord" });
      await page("/builder");
      await app.run(`(() => { const i = document.querySelector('.ap-color[data-token="text_muted"] .ap-hex'); i.value = ${J(m === "dark" ? "#7F889B" : "#8A93A5")}; i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
      await shot(`${m}-08-builder`);
      await scrollTo("Text");
      await shot(`${m}-09-builder-text`);
      await press("document.querySelector('.ap-color[data-token=text_muted] button.ap-chip')");
      await shot(`${m}-10-builder-pairs`);
      await press(button("Fix all"));
      await wait(200);
      await app.run("(localStorage.removeItem('pill.appearance.drafts'), true)");
      await page();
      await press(button("Import"));
      await until("!!document.querySelector('.ap-paste')", "import");
      await shot(`${m}-11-import`);
      await app.run(`(() => { const a = document.querySelector('.ap-paste'); a.value = ${J(VSCODE)}; a.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
      await until(`!!document.querySelector('.ap-got') && ${drawn}`, "import read");
      await shot(`${m}-12-import-read`);
      await press(button("Add theme"));
      await wait(600);
      await page();
      await scrollTo("Theme");
      await shot(`${m}-13-own-theme`);
      for (const [name, device] of [["125-compact", { fontScale: 125, density: "compact" }], ["85-comfortable", { fontScale: 85, density: "comfortable" }]]) {
        await set({}, device);
        await page();
        await shot(`${m}-14-${name}`);
        await scrollTo("Size and layout");
        await shot(`${m}-15-${name}-sizes`);
      }
      await set({}, { fontScale: 125, density: "compact" });
      await page("/builder");
      await shot(`${m}-16-builder-125-compact`);
      await set({});
      await app.run(`(location.hash = '#/settings', true)`);
      await wait(400);
      if (frame === "phone") await shot(`${m}-17-list`);
      if (frame === "phone") {
        await set({ accent: "teal" });
        await page();
        await app.run("(document.querySelector('.ap-accs').scrollIntoView({ block: 'center' }), true)");
        await shot(`${m}-18-accents`);
        await set({});
      }
    }
  } finally {
    await app.close();
  }
}
if (missed.length) {
  console.error(`missed:\n${missed.join("\n")}`);
  process.exitCode = 1;
}
