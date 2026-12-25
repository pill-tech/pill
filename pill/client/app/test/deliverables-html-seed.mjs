// An HTML deliverable as an agent makes one to be looked over (a grid of screenshots five across, notes under it), in
// the demo hub: kept as a thread's deliverable, pinned in an ask and in a notice, and on the Studio machine's disk for
// Files. For the browser runs that Expand it and zoom it (deliverables-expand-keeps-browser.test.mjs,
// deliverables-html-zoom-shots.mjs). No picture is fetched: each is an inline SVG, as the preview's policy asks.

import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { cmd, hubRead, registerKept, rows, uploadKept } from "./deliverables-seed.mjs";

const SCREENS = [
  { name: "Home", accent: "#2F6F5E", rows: 5 },
  { name: "Pricing", accent: "#345C9C", rows: 3 },
  { name: "Docs", accent: "#7A4E8A", rows: 7 },
  { name: "Changelog", accent: "#8A6A2F", rows: 6 },
  { name: "Sign in", accent: "#9C3F4E", rows: 2 },
];

/** One page's screenshot, drawn: a browser's bar, a heading, lines of words, cards. */
function screenshot({ name, accent, rows: lines }) {
  const bars = Array.from({ length: lines }, (_, i) => `<rect x="24" y="${142 + i * 16}" width="${200 - ((i * 37) % 90)}" height="6" rx="3" fill="#C9CBC4"/>`).join("");
  const cards = [0, 1, 2].map((i) => `<rect x="${24 + i * 92}" y="280" width="80" height="96" rx="8" fill="#ECEDE8"/><rect x="${34 + i * 92}" y="292" width="40" height="6" rx="3" fill="${accent}"/><rect x="${34 + i * 92}" y="306" width="56" height="5" rx="2.5" fill="#C9CBC4"/>`).join("");
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="320" height="420" viewBox="0 0 320 420" font-family="system-ui,sans-serif"><rect width="320" height="420" fill="#FAFAF7"/><rect width="320" height="36" fill="#E4E5DF"/><rect x="60" y="10" width="200" height="16" rx="8" fill="#FAFAF7"/><text x="72" y="21" font-size="9" fill="#5B5D56">pill.example/${name.toLowerCase().replace(/ /g, "-")}</text><rect x="24" y="56" width="26" height="8" rx="4" fill="${accent}"/><text x="24" y="100" font-size="26" font-weight="650" fill="#121311">${name}</text><text x="24" y="122" font-size="11" fill="#5B5D56">The page as it stood on Tuesday</text>${bars}${cards}<rect x="24" y="392" width="84" height="18" rx="9" fill="${accent}"/><text x="38" y="404.5" font-size="9" fill="#fff">Get started</text></svg>`;
  return `data:image/svg+xml;base64,${Buffer.from(svg).toString("base64")}`;
}

const J = JSON.stringify;
export const HTML_NAME = "hosted-five-screenshots.html";

export function gridHtml() {
  const grid = (when) => `<section><h2>${when}</h2><div class="g">${SCREENS.map((s) => `<figure><img alt="${s.name}" src="${screenshot(s)}"><figcaption><b>${s.name}</b><span>1440 × 900</span></figcaption></figure>`).join("")}</div></section>`;
  return `<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Hosted pages</title><style>
body{margin:0;padding:24px;font:14px/1.5 system-ui,sans-serif;color:#121311;background:#fff}
h1{margin:0 0 4px;font-size:24px;letter-spacing:-.01em}p{margin:0 0 16px;color:#5B5D56}h2{margin:24px 0 12px;font-size:16px}
.g{display:grid;grid-template-columns:repeat(5,minmax(0,1fr));gap:12px}
figure{margin:0}img{display:block;width:100%;border-radius:8px;outline:1px solid #E4E5DF}
figcaption{display:flex;flex-wrap:wrap;justify-content:space-between;gap:0 8px;margin-top:6px;font-size:12px}figcaption span{color:#5B5D56;font-size:11px;white-space:nowrap}figure{min-width:0}@media(max-width:600px){figcaption span{display:none}figcaption{font-size:9px}}
</style></head><body><h1>Hosted pages, five across</h1><p>Every page of the site as it is served, before and after the new header.</p>${grid("After")}${grid("Before")}${grid("Phone")}${grid("Tablet")}</body></html>`;
}

/** A one-page note, for a notice's second and later files: far enough down that its slot is not near the screen. */
const note = (n) => `<html><head><title>Note ${n}</title></head><body style="margin:0;padding:24px;font:14px system-ui"><h1>Note ${n}</h1>${"<p>A line of the note.</p>".repeat(60)}</body></html>`;

/** Words enough over the file that the ask's page and the notice's scroll on any screen. */
const WORDS = Array.from({ length: 12 }, (_, i) => `Point ${i + 1}: the header, the menu and the foot were each gone over on a desktop, a tablet and a phone before these were taken.`).join("\n\n");

/** Seeds it all; says every id. `files`: how many files the notice delivers (the grid first). `long`: `WORDS` over them. */
export function seedHtml(hub, { files = 1, long = false } = {}) {
  const stamp = Date.now().toString(36);
  const project = rows(hub, "project")[0]?.id ?? null;
  const at = project ? { project } : {};
  const title = `Hosted pages ${long ? "at length " : ""}${stamp}`;
  cmd(hub, "thread.create", { project, title, harness: "claude-code" });
  const thread = rows(hub, "thread").find((t) => t.title === title)?.id;
  if (!thread) throw new Error("the thread was not made");
  const keep = (name, html) => {
    const id = registerKept(hub, { project, thread, name, mime: "text/html", bytes: Buffer.from(html, "utf8") });
    return { id, head: hubRead(hub, "deliverables.get", { deliverable: id }).deliverable.head_revision };
  };
  const grid = keep(HTML_NAME, gridHtml());
  const pin = (d) => ({ deliverable: d.id, revision: d.head });

  const askTitle = `Sign off the hosted pages ${long ? "at length " : ""}${stamp}`;
  const parts = [{ id: "ok", kind: "approve", action: "Approve the hosted pages", does: "Publishes the new header.", where: "The site", undo: "Put the old header back." }];
  cmd(hub, "ask.raise", { thread, title: askTitle, context: `The five pages are ready to look over before they go live.${long ? `\n\n${WORDS}` : ""}`, parts }, thread);
  const ask = rows(hub, "ask").find((a) => a.title === askTitle)?.id;
  if (!ask) throw new Error("the ask was not raised");
  cmd(hub, "deliverable.pin", { ask, deliverables: [pin(grid)] });

  const key = `html-${long ? "long-" : ""}${stamp}`;
  const all = [grid, ...Array.from({ length: files - 1 }, (_, i) => keep(`note-${i + 2}.html`, note(i + 2)))];
  const said = `The hosted pages are ready.${long ? `\n\n${WORDS}` : ""}`;
  cmd(hub, "notice.post", { text: said, key, ...at, thread }, thread);
  const notice = rows(hub, "notice").find((n) => n.key === key || n.text === said)?.id;
  if (!notice) throw new Error("the notice was not posted");
  cmd(hub, "deliverable.pin", { notice, deliverables: all.map(pin) });

  const dir = join(dirname(hub), "files", "Film");
  mkdirSync(dir, { recursive: true });
  const filePath = join(dir, "hosted-pages.html");
  writeFileSync(filePath, gridHtml());
  const nodes = rows(hub, "node");
  const node = (nodes.find((n) => /studio/i.test(String(n.name ?? ""))) ?? nodes[0])?.id ?? null;
  return { project, thread, ask, notice, node, filePath, deliverable: grid.id, all: all.map((d) => d.id) };
}

/** A text file's two committed revisions, the second its head. */
export const NOTES_TEXT = ["Launch day\n\nDoors at nine.\n", "Launch day\n\nDoors at ten.\nThe film runs at noon.\n"];

/**
 * A text file on the Studio machine that is `w.thread`'s deliverable (`seedHtml`), two revisions committed: for Files.
 * `ask`: pinned in an ask of its own too, and delivered by two notices: `notice` at its head, `moved` at its first
 * revision, which the head has moved past (its cue offers Compare).
 */
export function seedNotes(hub, w, { ask = false } = {}) {
  const path = join(dirname(w.filePath), "launch-notes.txt");
  const name = "launch-notes.txt";
  writeFileSync(path, NOTES_TEXT[1]);
  const reg = cmd(hub, "deliverable.register", { ...(w.project ? { project: w.project } : {}), thread: w.thread, name, media_type: "text/plain", source: { kind: "node", node: w.node, path } }, w.thread);
  const id = J(reg).match(/"(del_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
  if (!id) throw new Error(`deliverable.register gave no id: ${J(reg).slice(0, 600)}`);
  const head = () => hubRead(hub, "deliverables.get", { deliverable: id }).deliverable.head_revision ?? null;
  const revs = [];
  for (const [i, text] of NOTES_TEXT.entries()) {
    const bytes = Buffer.from(text, "utf8");
    const was = head();
    cmd(hub, "deliverable.commit_revision", { deliverable: id, content_ref: { kind: "attachment", attachment: uploadKept(hub, name, "text/plain", bytes) }, sha256: createHash("sha256").update(bytes).digest("hex"), byte_size: bytes.length, summary: ["First cut", "Doors moved"][i], ...(was ? { expect_head: was } : {}) }, w.thread);
    revs.push(head());
  }
  if (!ask) return { id, path };
  const title = "Sign off the launch notes";
  cmd(hub, "ask.raise", { thread: w.thread, title, context: "The notes are ready to look over.", parts: [{ id: "ok", kind: "approve", action: "Approve the launch notes", does: "Sends them out.", where: "The site", undo: "Send a correction." }] }, w.thread);
  const raised = rows(hub, "ask").find((a) => a.title === title)?.id;
  if (!raised) throw new Error("the ask was not raised");
  cmd(hub, "deliverable.pin", { ask: raised, deliverables: [{ deliverable: id, revision: head() }] });
  const deliver = (key, text, revision) => {
    cmd(hub, "notice.post", { text, key, ...(w.project ? { project: w.project } : {}), thread: w.thread }, w.thread);
    const notice = rows(hub, "notice").find((n) => n.key === key || n.text === text)?.id;
    if (!notice) throw new Error("the notice was not posted");
    cmd(hub, "deliverable.pin", { notice, deliverables: [{ deliverable: id, revision }] });
    return notice;
  };
  return { id, path, ask: raised, notice: deliver("launch-notes", "The launch notes are ready.", revs[1]), moved: deliver("launch-notes-first", "The first launch notes are ready.", revs[0]) };
}
