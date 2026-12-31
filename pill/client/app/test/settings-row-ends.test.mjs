// Settings ends every row one way (settings2.css, "where a row ends"), read off what a real hub's pages draw:
//
//  - the edge: whatever a row ends with ends on its column's own end edge: a chevron's ink, a ⋯'s, an arrow out's, as a
//    pill, a switch, a count and a button do;
//  - the words: in a group that has a chevron, every value ends on one line, a chevron after it or none, and that line is
//    the same on every page. A list whose rows end in a ⋯ has a line of its own, a little further in, for all its rows;
//  - a press of its own: a ⋯'s starts where the value before it ends, never over its last letters;
//  - one tone: the chevrons of a page are one colour;
//  - and nothing drawn past the edge (a ⋯'s circle) makes a page scroll sideways.
//
// Before, on the desktop and a tablet, a chevron stood 11px short of the edge its pill, switch and plain-value neighbours
// ended on, so a machine's page stepped in and out row by row.
//
// The desktop (1440x900, a mouse), a tablet (834x1194) and a phone (390x844, a finger), left to right and right to left.
// ROW_ENDS_SHOTS=<dir> also takes each page in Dark (ink) and Light (paper).

import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { cmd, openApp, rows } from "./browser.mjs";
import { ENDS, FIELD_ARROWS, SIDEWAYS, strays } from "./row-ends.mjs";

const J = JSON.stringify;
const SHOTS = process.env.ROW_ENDS_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const skip = !process.env.CHROME && "CHROME is not set";

const FRAMES = [
  { name: "desktop", width: 1440, height: 900, coarse: false, mode: "ink" },
  { name: "tablet", width: 834, height: 1194, coarse: true, mode: "ink" },
  // As narrow as a tablet's column gets beside the sidebar: the machines' list says its State alone, before its ⋯.
  { name: "narrow tablet", width: 700, height: 1000, coarse: true, mode: "ink" },
  { name: "phone", width: 390, height: 844, coarse: true, mode: "paper" },
];
async function pointer(app, coarse) {
  const [hover, kind] = coarse ? ["none", "coarse"] : ["hover", "fine"];
  if (coarse) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: hover }, { name: "pointer", value: kind }, { name: "any-hover", value: hover }, { name: "any-pointer", value: kind }] });
}

async function load(app, mode) {
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.sft .hm, .u-dock-b[data-tab=more]')`, 30_000);
}

/** The page's rows once two reads 250 ms apart say the same, its own rows among them (`has`). */
async function settled(app, at, has) {
  let last = "";
  for (const until = Date.now() + 20_000; ; await new Promise((r) => setTimeout(r, 250))) {
    const got = await app.run(ENDS).catch(() => null);
    if (got && has.every((n) => got.some((r) => r.name.startsWith(n))) && J(got) === last) return got;
    last = J(got);
    if (Date.now() > until) throw new Error(`${at}: its rows never stood still with ${J(has)}: ${last}`);
  }
}

test("the measure itself: a mark in from the edge, a value off its group's line, two tones, another size and a value set in for nothing are each said", () => {
  const row = (over) => ({ group: "Machine", name: "Name", what: "#i-chev", end: 0, value: 16, tone: "a", size: 14, ...over });
  const plain = (over) => row({ name: "State", what: "value", end: 16, tone: null, size: null, ...over });
  assert.deepEqual(strays([row(), plain(), row({ name: "At once", what: "control", value: null, tone: null })]), []);
  assert.match(strays([row({ end: 15.6, value: 32 })]).join("\n"), /its #i-chev ends 15\.6px from the edge[\s\S]*its value ends 32px from the edge, not 16/);
  assert.match(strays([row(), plain({ end: 0, value: 0 })]).join("\n"), /State: its value ends 0px from the edge, not 16/);
  assert.match(strays([row(), row({ name: "Idle timeout", tone: "b" })]).join("\n"), /chevrons in 2 tones/);
  assert.match(strays([row(), row({ name: "Idle timeout", size: 16 })]).join("\n"), /Idle timeout: its #i-chev is 16px, not 14/);
  assert.match(strays([plain()]).join("\n"), /a group with no mark, its value 16px from the edge/);
  const more = (over) => row({ name: "Studio", what: "#i-more", value: 28, press: 28, tone: null, ...over });
  assert.deepEqual(strays([row({ value: 28 }), more()]), []);
  assert.deepEqual(strays([row({ value: 34 }), more({ value: 34, press: 34 })]), [], "a press that starts further in takes the words with it");
  assert.match(strays([row({ value: 28 }), more({ press: 34 })]).join("\n"), /Studio: its ⋯'s press covers the last 6px of its value/);
});

for (const f of FRAMES) {
  test(`Settings at ${f.name} ${f.width}x${f.height}: every row ends on the column's edge, and a group's values on one line`, { skip, timeout: 600_000 }, async (t) => {
    const app = await openApp({ width: f.width, height: f.height, signal: t.signal });
    try {
      await pointer(app, f.coarse);
      const node = (name) => rows(app.hub, "node").find((n) => n.name === name)?.id;
      const place = (name) => rows(app.hub, "place").find((p) => p.node === node(name))?.id;
      // A second device, so Devices has both ends in one list on the phone: this one's arrow and the other's More.
      cmd(app.hub, "device.pair", { name: "Rowan's iPhone", public_key: `sha256:${createHash("sha256").update(`row-ends-${f.name}`).digest("hex")}` });
      const cobalt = rows(app.hub, "project").find((p) => p.name === "Cobalt")?.id;
      // A Git account, which the demo has none of: its page's facts with a way on among them.
      assert.equal(cmd(app.hub, "git_account.add", { forge: "github", host: "github.com", login: "octo", sign_in: { kind: "cli", node: node("Studio server"), program: "gh" } }).ok, true);
      const octo = rows(app.hub, "git_account").find((g) => g.login === "octo")?.id;
      assert.ok(octo, "the Git account");
      // An integration whose What runs has a value in code and a row with a way on.
      for (const [name, args] of [["integration.connect", { integration_id: "uber" }], ["integration.profile_add", { integration_id: "uber", name: "Personal" }]]) assert.equal(cmd(app.hub, name, args).ok, true, name);
      const area = (a, ...path) => `(__pill.go({ project: null, screen: { kind: 'settings-page', area: ${J(a)}, path: ${J(path)} } }), true)`;
      // Each page and rows it must have drawn before it is read: the machine's first, whose column this was found on.
      const PAGES = [
        ["machine-away", area("places", node("Home server")), ["Name", "State", "Threads", "Isolated VMs", "Idle timeout", "Except", "Computer use"]],
        ["machine-up", area("places", node("Studio server")), ["Name", "State", "Threads", "Idle timeout", "Remote commands"]],
        ["place", area("places", place("Home server")), ["Name", "State", "Threads", "Region", "Except"]],
        ["places", area("places"), ["Home server", "Studio server", "Computer use"]],
        ["general", area("general"), ["Your name", "Time zone", "Merge drafts"]],
        ["updates", area("updates"), ["Running", "Notifications"]],
        ["devices", area("devices"), ["Connections", "Rowan's iPhone"]],
        ["models", area("models"), ["Codex", "pill-router"]],
        ["voice", area("voice"), ["Transcription", "Names and terms"]],
        ["isolated-vms", area("isolated-vms"), ["Home server", "Studio server"]],
        ["harness", area("models", "codex"), ["Home server"]],
        ["agents", area("agents"), ["Approvals", "Auto-settle"]],
        ["integrations", area("integrations"), ["Better Stack"]],
        // Its Tool is said in code, beside values that are not (settings2.css).
        ["integration-code", area("integrations", "uber"), ["Tool", "Source", "Signs in with"]],
        ["git-account", area("integrations", "git", octo), ["Forge", "Host"]],
        ["project", `(location.hash = '#/settings/projects/${cobalt}', true)`, ["Name", "State", "Description"]],
      ];
      const bad = [];
      for (const mode of SHOTS ? ["ink", "paper"] : [f.mode]) {
        await load(app, mode);
        for (const [name, go, has] of PAGES) {
          await app.run(go);
          const at = `${f.name} ${name}`;
          const got = await settled(app, at, has);
          assert.ok(got.length > 1, `${at}: rows were read: ${J(got)}`);
          bad.push(...strays(got).map((b) => `${name}: ${b}`), ...(await app.run(SIDEWAYS)).map((b) => `${name}: scrolls sideways, ${b}`));
          if (SHOTS) {
            await app.run(`document.fonts.ready.then(() => true)`);
            // Uber's Tool is far down its page.
            if (name === "integration-code") await app.run(`([...document.querySelectorAll('.us-page .us-row')].find((r) => r.querySelector('code, .um-int-tool'))?.scrollIntoView({ block: 'center' }), true)`);
            const { data } = await app.send("Page.captureScreenshot", { format: "png" });
            writeFileSync(join(SHOTS, `${f.name}-${mode === "ink" ? "dark" : "light"}-${name}.png`), Buffer.from(data, "base64"));
          }
          const fields = async (way) => {
            if (name !== "git-account") return;
            const arrows = await app.run(FIELD_ARROWS), [choice] = arrows.filter((a) => !a.search), search = arrows.filter((a) => a.search);
            assert.ok(choice && search.length, `${at}${way}: Access's choices and Except: ${J(arrows)}`);
            for (const a of search) if (Math.abs(a.in - choice.in) > 0.5 || a.tone !== choice.tone) bad.push(`${name}${way}: Except's arrow is not the choices': ${J(arrows)}`);
            for (const a of search) if (!a.round) bad.push(`${name}${way}: Except is a box among pills: ${J(arrows)}`);
          };
          await fields("");
          // The same page read right to left: the same ends, on the other side.
          await app.run(`(document.documentElement.dir = 'rtl', true)`);
          const back = await settled(app, `${at} right to left`, has);
          await fields(", right to left");
          await app.run(`(document.documentElement.removeAttribute('dir'), true)`);
          bad.push(...strays(back).map((b) => `${name}, right to left: ${b}`));
        }
      }
      assert.deepEqual([...new Set(bad)], [], `${f.name}: rows off the edge or their line`);
    } finally {
      await app.close();
    }
  });
}
