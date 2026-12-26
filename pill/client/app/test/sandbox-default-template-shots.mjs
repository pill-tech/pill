// Pictures and measures of a cloud sandbox provider's "Default template" row (Settings, Places, Cloud sandboxes, a
// provider's page, "Provider") for the UI Quality Gate's Step 3: at the desktop (1440x900, a mouse), a tablet (834x1194,
// a finger) and a phone (390x844, a finger), each in Ink (dark) and Paper (light), at 2x. Against a real hub and a stand-in
// plugin that says instabox.sh's sizes and templates. The row is chosen from on the page, and what the hub then keeps
// is read back; a provider that offers no template has no such row. It exits 1 when any check is wrong.
// CHROME=… node test/sandbox-default-template-shots.mjs <folder>

import { chmodSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { cmd, openApp, rows } from "./browser.mjs";

const out = resolve(process.argv[2] ?? "shots");
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;
const TEMPLATES = ["t3os", "agent-browser", "universal", "omarchy", "minimal", "android", "t3"];
const SIZES = [["small", 2, 4], ["default", 4, 8], ["large", 8, 16], ["xlarge", 16, 32]].map(([name, vcpu, ram_gb]) => ({ name, vcpu, ram_gb }));
const described = (name, templates) => ({ api: 1, name, secrets: [], create: ["project", "size"], fields: { active_count: true, image: true }, capabilities: { endpoint: true, resume: true }, resources: { sizes: SIZES, default_vcpu: 4, default_ram_gb: 8, ...(templates.length ? { templates } : {}) } });
const dir = mkdtempSync(join(tmpdir(), "pill-sbx-template-"));
const plugin = (name, templates) => {
  const path = join(dir, name);
  writeFileSync(path, `#!/bin/sh\ncase "$1" in describe) echo '${J(described(name, templates))}' ;; count) echo '{"active":0}' ;; *) echo '{"error":{"code":"unsupported"}}'; exit 3 ;; esac\n`);
  chmodSync(path, 0o755);
  return path;
};
const PLUGINS = [["InstaBox", plugin("instabox", TEMPLATES)], ["Plain Pool", plugin("plain", [])]];

let failed = 0;
const check = (what, ok, got) => {
  console.log(`${ok ? "ok" : "FAIL"} ${what}${got === undefined ? "" : `: ${J(got)}`}`);
  if (!ok) failed++;
};
const row = `[...document.querySelectorAll('.us-page .us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === 'Default template')`;
const MEASURE = `(() => {
  const li = ${row};
  const select = li?.querySelector('select');
  if (!select) return null;
  const names = [...li.parentElement.children].map((x) => x.querySelector('.us-row-n')?.textContent.trim());
  const b = li.getBoundingClientRect();
  const at = names.indexOf('Default template');
  return { options: [...select.options].map((o) => o.textContent.trim()), value: select.value, before: names[at - 1], after: names[at + 1], section: li.closest('section')?.dataset.secName, h: Math.round(b.height), inside: b.left >= 0 && b.right <= innerWidth + 1, over: document.documentElement.scrollWidth - innerWidth };
})()`;

for (const [view, width, height, finger] of [["desktop", 1440, 900, false], ["tablet", 834, 1194, true], ["phone", 390, 844, true]]) {
  const app = await openApp({ width, height, hover: !finger, scale: 2 });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: finger });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const [name, path] of PLUGINS) {
      const added = cmd(app.hub, "sandbox_provider.add", { kind: "custom", name, plugin: path });
      if (added.ok !== true) throw new Error(`${name} not added: ${J(added)}`);
    }
    const provider = (name) => rows(app.hub, "workspace")[0].sandbox_providers.find((p) => p.name === name);
    // What a plugin says of its templates is read by the hub's next look at it, within a minute or so.
    for (let n = 0; !provider("InstaBox").resources?.templates; n++) {
      if (n > 90) throw new Error("the hub never read the plugin's templates");
      await wait(1_000);
    }
    const open = async (name) => {
      await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "places", path: ${J(["sandboxes", provider(name).id])} } })`);
      await app.until(`document.querySelector('.us-page #us-t')?.textContent === ${J(name)}`, 20_000);
    };
    await open("Plain Pool");
    await app.until(`[...document.querySelectorAll('.us-page .us-row-n')].some((n) => n.textContent.trim() === 'Max job size')`, 20_000);
    check(`${view} no row where no template is offered`, !(await app.run(`!!(${row})`)));
    await open("InstaBox");
    await app.until(`!!(${row})`, 20_000);
    const at = await app.run(MEASURE);
    check(`${view} Provider default, then each template in order`, J(at.options) === J(["Provider default", ...TEMPLATES]) && at.value === "", at);
    check(`${view} under Provider, after Priority and before Used by`, at.section === "Provider" && at.before === "Priority" && at.after === "Used by", [at.section, at.before, at.after]);
    check(`${view} within the screen${finger ? ", 44px or more" : ""}`, at.inside && at.over <= 1 && (!finger || at.h >= 44), [at.h, at.over]);
    await app.run(`(() => { const s = (${row}).querySelector('select'); s.value = 't3os'; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    for (let n = 0; n < 40 && provider("InstaBox").default_image !== "t3os"; n++) await wait(250);
    check(`${view} the hub keeps the one chosen`, provider("InstaBox").default_image === "t3os", provider("InstaBox").default_image);
    await app.until(`(${row})?.querySelector('select')?.value === 't3os'`, 10_000);
    for (const mode of ["ink", "paper"]) {
      await app.run(`(() => { document.documentElement.dataset.mode = ${J(mode)}; document.querySelectorAll('.scr').forEach((s) => (s.dataset.mode = ${J(mode)})); (${row}).scrollIntoView({ block: 'center' }); return true; })()`);
      await wait(500);
      const { data } = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
      writeFileSync(join(out, `${view}-${mode}-default-template.png`), Buffer.from(data, "base64"));
    }
  } finally {
    await app.close();
  }
}
console.log(failed ? `${failed} wrong` : "all right");
process.exit(failed ? 1 : 0);
