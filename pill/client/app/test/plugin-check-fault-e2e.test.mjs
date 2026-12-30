// Add custom plugin, From a file, on the real app against a real hub that reads the file (itm_01MB1CZJPS6NNGC792QQAQ36F2):
// a manifest whose `triggers_none_reason` is free text is refused under the path, naming the field, the value and what may
// stand there, with the form still there; never "Update Pill" on a hub that has the command. So is each other kind of
// fault, in its own words. Put right, the same form checks it. Check file is pressed once each time, just after a load
// too. `SHOTS_OUT=<folder>` also takes each frame's pictures, dark and light.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { openApp } from "./browser.mjs";
import { MANIFESTS } from "./plugin-ask-world.mjs";

const J = JSON.stringify;
const OUT = process.env.SHOTS_OUT ?? "";
const FORM = ".um-int-add";
const SAID =
  'triggers_none_reason cannot be "It is a local tool with nothing to watch". Use one of: stateless_local_tool, reference_lookup, write_only_action, no_upstream_read_api, sensitive_or_owner_opt_out.';

const { triggers: _, ...askdesk } = MANIFESTS.askdesk;
const wrong = { ...askdesk, triggers_policy: "none", triggers_none_reason: "It is a local tool with nothing to watch" };
const right = { ...wrong, triggers_none_reason: "stateless_local_tool" };
const { id: _id, ...noId } = right;

/** Each other kind of fault: the file's text, and what is said of it. The machine finds the last two, the hub the rest. */
const FAULTS = [
  {
    name: "rules",
    // Rules a file is held to once it reads, so all of them are found together.
    text: J({ ...right, id: "askdesk", version: "1", publisher: " ", summary: " ", setup_note: " ", tier: "open_source_mcp", binary_name: "bash" }),
    // One a line, five of them, then how many more.
    said: (s) => s.split("\n").length === 6 && s.includes("publisher is empty.\n") && /\n\+\d+ more$/.test(s),
  },
  { name: "type", text: J({ ...right, runtime: "npx askdesk-mcp" }), said: (s) => s === "runtime must be an object." },
  { name: "json", text: J(right, null, 2).replace(/,\n {2}"name"/, '\n  "name"'), said: (s) => /^Not valid JSON at line \d+, column \d+: expected "," or "}"\.$/.test(s) },
  { name: "id", text: J(noId), said: (s) => s === "id is missing." },
];
/** A name and a value with no space to break at, on the narrowest phone. */
const LONG = [
  { name: "long-name", text: J({ ...right, auth: { ...right.auth, secrets: [{ ...right.auth.secrets[0], environment_variable_name_for_the_key: "X" }] } }), said: (s) => s === "auth.secrets[0].environment_variable_name_for_the_key is not a known field." },
  { name: "long-value", text: J({ ...right, triggers_none_reason: "x".repeat(80) }), said: (s) => s.startsWith(`triggers_none_reason cannot be "${"x".repeat(59)}…". Use one of: `) },
];

const press = (app, words) =>
  app.run(`(() => { const b = [...document.querySelectorAll('${FORM} button')].find((b) => b.textContent.trim() === ${J(words)}); b?.click(); return !!b; })()`);

for (const [frame, width, height, finger] of [["desktop", 1440, 900, false], ["tablet", 834, 1194, true], ["phone", 390, 844, true]]) {
  test(`a plugin file's faults, ${frame}: each said under its path, then put right and checked`, { timeout: 240_000 }, async (t) => {
    process.env.PILL_STAND_IN_PLUGINS = "1";
    const dir = mkdtempSync(join(tmpdir(), "pill-plugin-fault-"));
    const file = join(dir, "pill-plugin.json");
    const app = await openApp({ width, height, signal: t.signal });
    try {
      if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const open = async () => {
        await app.run(`__pill.go(${J({ project: null, screen: { kind: "settings-page", area: "integrations", path: ["plugins", "add"] } })})`);
        await app.until(`!!document.querySelector('${FORM} input, ${FORM} textarea')`, 20_000);
        await app.run(`(() => { const i = document.querySelector('${FORM} input, ${FORM} textarea'); i.focus(); i.value = ${J(file)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
      };
      /** The field as it is read: its error, whether it is marked, and whether anything runs past the field or the screen. */
      const seen = () =>
        app.run(`(() => {
          const f = document.querySelector('${FORM}'), i = f?.querySelector('input, textarea');
          if (!i) return { said: '(no form) ' + document.body.innerText.slice(0, 400), page: document.body.innerText };
          const bdi = f.querySelector('.u-field[data-state="error"] > .u-field-h > bdi');
          return { said: bdi?.textContent ?? '', lines: bdi?.innerText.split('\\n').length ?? 0, read: !!bdi && (i.getAttribute('aria-describedby') ?? '').split(/\\s+/).includes(bdi.parentElement.id), invalid: i.getAttribute('aria-invalid'),
            focus: document.activeElement === i, page: document.body.innerText, past: document.documentElement.scrollWidth - innerWidth,
            over: bdi ? bdi.getBoundingClientRect().right - i.getBoundingClientRect().right : 0, wide: [...f.querySelectorAll('*')].filter((e) => e.getClientRects().length && e.getBoundingClientRect().right > innerWidth + 0.5).length };
        })()`);
      /** One press of Check file, and its refusal: `said` holds of it, and nothing else was said on the way. */
      const refused = async (said, what) => {
        assert.ok(await press(app, "Check file"), `${what}: no Check file: ${(await seen()).said}`);
        await app.until(`!!document.querySelector('${FORM} .u-field[data-state="error"] > .u-field-h > bdi')`, 20_000).catch(async (e) => {
          throw new Error(`${what}: ${e.message}\nthe form says: ${(await seen()).said}`);
        });
        const s = await seen();
        assert.ok(said(s.said), `${what}: ${J(s.said)}`);
        assert.deepEqual([s.read, s.invalid, s.focus, s.lines], [true, "true", true, s.said.split("\n").length], what);
        assert.doesNotMatch(s.page, /cannot add your own plugins|Update Pill on it/, what);
        assert.ok(s.past <= 0 && s.wide === 0 && s.over <= 0.5, `${what} runs past its field: ${s.past}, ${s.wide}, ${s.over}`);
      };
      const reported = async () => {
        writeFileSync(file, J(wrong));
        await open();
        await refused((s) => s === SAID, "a bad value");
      };
      /** The other faults, on the form as it stands; `shot` takes each one's picture. */
      const others = async (faults, shot = async () => {}) => {
        for (const f of faults) {
          writeFileSync(file, f.text);
          await refused(f.said, f.name);
          await shot(f.name);
        }
      };

      await reported();
      await others(FAULTS);
      if (frame === "phone") {
        const at = (w) => app.send("Emulation.setDeviceMetricsOverride", { width: w, height, deviceScaleFactor: 2, mobile: true });
        await at(360);
        await app.until("innerWidth === 360", 5_000);
        await others(LONG, async (name) => OUT && (mkdirSync(OUT, { recursive: true }), await app.shot(join(OUT, `plugin-fault-${name}-360.png`))));
        await at(width);
        await app.until(`innerWidth === ${width}`, 5_000);
      }
      if (OUT) {
        mkdirSync(OUT, { recursive: true });
        // Light first, so the page is left as the rest of the test met it.
        for (const [mode, look] of [["paper", "light"], ["ink", "dark"]]) {
          await app.send("Page.navigate", { url: "about:blank" });
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
          await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
          const shot = async (name) => {
            await new Promise((r) => setTimeout(r, 400));
            await app.shot(join(OUT, `plugin-fault-${name}-${frame}-${look}.png`));
          };
          await reported();
          await shot("value");
          if (frame !== "tablet") await others(FAULTS, shot);
        }
      }

      // The same form, the file put right: it passes, on the hub as it is.
      writeFileSync(file, J(right));
      assert.ok(await press(app, "Check file"));
      await app.until(`!!document.querySelector('.um-int-add-out .u-facts') && !document.querySelector('${FORM} .u-field[data-state="error"]')`, 20_000);
      if (OUT) await app.shot(join(OUT, `plugin-fault-fixed-${frame}.png`));
    } finally {
      await app.close();
      rmSync(dir, { recursive: true, force: true });
    }
  });
}
