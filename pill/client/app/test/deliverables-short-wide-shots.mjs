// Pictures of a short, wide surface (waves/active #58701) in the real app on the demo hub, for the visual audit and the
// owner's sign-off, in Dark and in Light:
//
//   - 932×430 under a finger: a deck at rest, with Find open and with a note waiting to send; a document and a workbook
//     with Find open, and with their strips pulled to the end; Markdown with its tools in the bar, and with Find open; a PDF, read and edited;
//   - an older revision (a workbook's and a deck's with a proposal waiting) and a proposal in view, where the bar holds the most: at
//     932×430 with a notch's insets and without, 844×390 with them and 667×375;
//   - 667×375: a document with Find open, its Replace folded, unfolded, and unfolded right to left, and a PDF edited; 1280×380 with a mouse: a
//     document with Find open;
//   - 667×375 and 640×360: a workbook whose save failed, with its Undo and Redo, a proposal and a long name, the same with
//     a name that has no space in it, and one with a single revision; a signed deck,
//     View only; and Slides' tools, more than fit, at rest, pulled to their end and right to left. 932×430: the signed deck;
//   - 390×844, upright: a deck, a document and Markdown with Find open; 1194×834: a deck, whose tools share a phone's rules;
//     1440×900: a deck right to left, New slide's words and its chevron drawn whole.
//
// `facts.json` has one row for each picture, taken or not: its `file` (the PNG's name), the `shot` asked for, what it
// measures (`paper`: the file's own part) and `missing`, why there is none (null when there is). `--only` takes one
// screen, `--match <regex>` only the pictures whose name it finds, `--set` one set (any other name is refused):
// `residuals`, a phone on its side's last states and the same files on a desktop, a tablet and a phone; `names`, a failed
// save on a name with no space in it (a workbook, Markdown and a PDF) and Back right to left, on those three.
// `--dist <folder>` draws another build of the app (main's, for a before). A flag with no value after it, one given
// twice, `--flag=value` and any other flag are refused.
//
//   CHROME=… node test/deliverables-short-wide-shots.mjs <folder> [--dist <folder>] [--only 932] [--set names] [--match sheet-failed] [--mode dark]

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { DEVICES, FAILED_WORDS, QUERY, openShowcase } from "./deliverables-short-wide-probe.mjs";

const args = process.argv.slice(2);
/** The value after `name`, "" where `name` is not asked for. One left off, or another flag in its place, stops here: taken as nothing, `--match` alone took every picture. */
const flag = (name) => {
  const at = args.indexOf(name);
  if (at < 0) return "";
  const [, value] = args.splice(at, 2);
  if (value && !value.startsWith("--")) return value;
  console.error(`${name} needs a value${value ? `, not ${value}` : ""}. Leave ${name} out for its default.`);
  process.exit(2);
};
const dist = flag("--dist"), only = flag("--only"), set = flag("--set"), match = flag("--match"), modes = [flag("--mode") || ["dark", "light"]].flat();
// What is left is the folder. A flag still here was passed over, and every picture taken: `--match=…`, or a second `--match`.
const over = args.find((a) => a.startsWith("--"));
if (over) {
  console.error(`${over}: no such flag, or given twice. A flag's value comes after a space: --match sheet-failed.`);
  process.exit(2);
}
const out = resolve(args[0] ?? "deliverables-short-wide-shots");
mkdirSync(out, { recursive: true });
/** A phone's screen, and a notch's insets on it (px, both sides). */
const ON = {
  ...DEVICES,
  notch: { ...DEVICES.side, name: "932×430-notch", inset: 59 },
  slim: { name: "844×390-notch", width: 844, height: 390, touch: true, mobile: true, inset: 47 },
};
const RESIDUALS = [
  ...["low", "small"].flatMap((d) => [[d, "sheet", "failed"], [d, "signed", "rest"], [d, "pptx", "rest"], [d, "pptx", "tools-end"], [d, "pptx", "tools-rtl"]]),
  ["low", "sheet", "failed-one"], ["small", "sheet", "failed-one"], ["low", "sheet", "failed-long"], ["small", "sheet", "failed-long"], ["desk", "pptx", "tools-rtl"],
  ["notch", "sheet", "failed"], ["side", "pptx", "rest"], ["side", "signed", "rest"], ["side", "signed", "why"],
  ...["desk", "upright", "phone"].flatMap((d) => [[d, "pptx", "rest"], [d, "xlsx", "rest"]]),
];
const NAMES = [
  ...["phone", "upright", "desk"].flatMap((d) => [...["sheet", "md", "pdf"].map((kind) => [d, kind, "failed-long"]), [d, "md", "rest-rtl"]]),
  ["phone", "sheet", "failed-long-rtl"], ["low", "sheet", "failed-long"],
];
const SETS = { residuals: RESIDUALS, names: NAMES };
if (set && !Object.hasOwn(SETS, set)) {
  console.error(`--set ${set}: no such set. There is: ${Object.keys(SETS).join(", ")}. Leave --set out for every picture.`);
  process.exit(2);
}
const named = (d, kind, what) => `${ON[d].name.replace("×", "x")}-${kind}-${what}`;
const SHOTS = (SETS[set] ?? [
  ["side", "pptx", "rest"], ["side", "pptx", "find"], ["side", "pptx", "waiting"], ["side", "docx", "rest"], ["side", "docx", "find"], ["side", "xlsx", "rest"], ["side", "xlsx", "find"],
  ["side", "docx", "end"], ["side", "xlsx", "end"], ["side", "md", "rest"], ["side", "md", "find"], ["side", "pdf", "rest"], ["side", "pdf", "edit"],
  ["side", "docx", "older"], ["side", "xlsx", "older"], ["notch", "docx", "older"], ["notch", "xlsx", "older"], ["notch", "xlsx", "proposal"], ["slim", "docx", "older"], ["slim", "xlsx", "older"],
  ["side", "deckProposed", "older"], ["notch", "deckProposed", "older"], ["notch", "deckProposed", "proposal"], ["slim", "deckProposed", "older"], ["low", "deckProposed", "older"], ["low", "deckProposed", "rest"], ["low", "pptx", "rest"],
  ["low", "docx", "older"], ["low", "xlsx", "older"], ["low", "xlsx", "proposal"], ["low", "docx", "find"], ["low", "docx", "replace"], ["low", "docx", "rtl"], ["low", "pdf", "edit"], ["split", "docx", "find"],
  ["phone", "pptx", "find"], ["phone", "docx", "find"], ["phone", "md", "find"], ["tablet", "pptx", "rest"],
  ...RESIDUALS.filter(([d, kind, what]) => !(["side", "low"].includes(d) && kind === "pptx" && what === "rest")),
]).filter(([d, kind, what]) => (!only || ON[d].name.startsWith(only)) && (!match || new RegExp(match).test(named(d, kind, what))));
if (!SHOTS.length) {
  console.error("no picture is both in that set and asked for by --only and --match");
  process.exit(2);
}

const s = await openShowcase({ dist: dist ? resolve(dist) : "" });
await s.decks();
const facts = [];
try {
  for (const mode of modes) {
    let on = null;
    for (const [d, kind, what] of SHOTS) {
      const shot = { screen: ON[d].name, kind, what, mode };
      if (on !== d) {
        const v = ON[d].inset ?? 0;
        await s.app.send("Emulation.setSafeAreaInsetsOverride", { insets: { left: v, leftMax: v, right: v, rightMax: v } });
        await s.device(ON[d], mode);
      }
      on = d;
      const file = `${named(d, kind, what)}-${mode}.png`;
      try {
        if (what.startsWith("failed")) await s.saveFailed({ kind, one: what === "failed-one", long: what.startsWith("failed-long") });
        else await s.open(kind);
        if (what === "older" || what === "proposal") {
          const f = s.w.files[kind], rev = what === "older" ? f.revs[0] : f.proposal;
          await s.app.run(`(__pill.go({ project: ${JSON.stringify(s.w.project)}, screen: { kind: "deliverable", id: ${JSON.stringify(f.deliverable)}, rev: ${JSON.stringify(rev)} } }), true)`);
          await s.app.until(`/${what === "older" ? "Rev 1 of" : "Proposed"}/.test(document.querySelector(".dlv-rev")?.textContent ?? "")`, 20_000);
          await new Promise((r) => setTimeout(r, 1500));
        }
        const done = what === "waiting" ? await s.waiting(kind) : null;
        const rtl = what === "rtl" || what.endsWith("-rtl");
        if (rtl) await s.app.run(`(document.documentElement.dir = "rtl", true)`);
        if (what === "tools-rtl") await s.slideTools(0);
        if (what === "tools-end") await s.slideTools(1);
        if (what === "why") await s.press(`document.querySelector(".dlv-bar .dlv-cap-pill")`), await new Promise((r) => setTimeout(r, 500));
        const finds = ["find", "replace", "rtl"].includes(what);
        if (finds) await s.find(QUERY[kind]);
        if (what === "replace" || what === "rtl") await s.press(`document.querySelector(".dlv-mfind-more")`);
        if (what === "end") await s.pull();
        if (what === "edit") await s.editPdf();
        const m = { ...(await s.measure(kind)), lines: await s.lines() };
        const { data } = await s.app.send("Page.captureScreenshot", { format: "png" });
        writeFileSync(join(out, file), Buffer.from(data, "base64"));
        facts.push({ ...m, ...(kind === "pptx" || kind === "signed" ? { fade: await s.fade() } : {}), ...(what.startsWith("failed") ? { failed: await s.app.run(FAILED_WORDS) } : {}), paper: m.file, file, shot, missing: null });
        console.log(`SHOT ${file} slide ${m.slide?.h ?? "-"} body ${m.body.h} bar ${m.bar.h} foot ${m.foot?.h ?? "-"} bottom ${m.bottom?.h ?? "-"} find over the file ${m.onFile}`);
        if (finds) await s.closeFind();
        if (rtl) await s.app.run(`(document.documentElement.removeAttribute("dir"), true)`);
        // Loaded afresh: the page takes saves once more, and nothing of the edit is put back. A signed deck's list is put
        // away with it.
        if (what.startsWith("failed") || what === "why") await s.letGo(ON[d], mode);
        if (done) await done();
      } catch (e) {
        facts.push({ paper: null, file, shot, missing: String(e?.message ?? e).slice(0, 300) });
        console.log(`MISSING ${file}: ${String(e?.message ?? e).slice(0, 300)}`);
        await s.letGo(ON[d], mode);
      }
    }
  }
} finally {
  writeFileSync(join(out, "facts.json"), JSON.stringify(facts, null, 1));
  await s.close();
}
const missing = facts.filter((f) => f.missing).length;
console.log(`${facts.length} pictures, ${missing} missing`);
if (missing) process.exitCode = 1;
