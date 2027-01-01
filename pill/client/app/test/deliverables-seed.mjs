// Deliverables in the demo hub, for the browser runs that look at the Deliverable Surface (deliverables-layout.test.mjs,
// deliverables-shots.mjs): a small workbook kept by the hub, registered as a thread's deliverable with two committed
// revisions and a proposal waiting, a note on it, an ask that pins it and a notice that delivers it; and the same
// workbook as a file on the Studio machine, for the Files reader. Everything goes through the hub's own program
// (`pill-hub cmd … --data`), as the member or as the thread, the way the hub's agents would.

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { crc32 } from "node:zlib";

const here = dirname(fileURLToPath(import.meta.url));
export const HUB = resolve(here, "../../../target/release/pill-hub");
const J = JSON.stringify;

/** The kept files a command names that the hub holds a thread to its project for (`WayIn::named_unusable`). */
function filesNamed(name, args) {
  const drafts = (parts) => (parts ?? []).filter((p) => p.kind === "outward_draft").flatMap((p) => (p.attachments ?? []).map((a) => a.attachment));
  const named = {
    "deliverable.register": () => [args.source?.kind === "artifact" ? args.source.attachment : null],
    "deliverable.commit_revision": () => [args.content_ref?.kind === "attachment" ? args.content_ref.attachment : null],
    "ask.raise": () => drafts(args.parts),
    "ask.update": () => [...drafts(args.add_parts), ...drafts(args.replace_parts)],
  }[name];
  return (named?.() ?? []).filter(Boolean);
}

/**
 * Notes the files `thread` is about to name as carried into its project. Files here are uploaded as the member
 * (`attachment.upload` is the member's alone), and a thread in a project may use only a file carried there: in real
 * use the message that hands it over does that, and starts a turn. So the note is written as the hub writes it
 * (`attachments::carry`): an empty file named for the project. A thread in no project needs none.
 */
export function carryNamed(hub, name, args, thread) {
  const files = thread ? filesNamed(name, args) : [];
  if (!files.length) return;
  const project = JSON.parse(execFileSync(HUB, ["get", "row", J({ kind: "thread", id: thread }), "--data", hub], { timeout: 20_000 }).toString()).result?.row?.project;
  if (!project) return;
  for (const file of files) {
    const carried = join(hub, "uploads", ".index", `${file}.carried`);
    mkdirSync(carried, { recursive: true });
    writeFileSync(join(carried, project), "");
  }
}

/**
 * A command as the member, or as `thread` (`--as-thread-id`), whose files are carried into its project first
 * (`carryNamed`); throws with what the hub said when it is refused.
 */
export function cmd(hub, name, args, thread) {
  carryNamed(hub, name, args, thread);
  let out;
  try {
    out = execFileSync(HUB, ["cmd", name, J(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub], { stdio: ["ignore", "pipe", "pipe"], timeout: 20_000 }).toString();
  } catch (e) {
    throw new Error(`${name} refused: ${`${e.stdout ?? ""}${e.stderr ?? ""}`.slice(0, 1500)}`);
  }
  const v = JSON.parse(out);
  if (v && v.ok === false) throw new Error(`${name} refused: ${out.slice(0, 1500)}`);
  return v;
}
export function rows(hub, kind) {
  return JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub], { timeout: 20_000 }).toString()).result.map((r) => r.row);
}
/** The hub's harnesses as a new hub has them: none added, each one shipped available. */
export function shipped(hub) {
  for (const h of rows(hub, "harness").filter((x) => x.state !== "available")) cmd(hub, "harness.remove", { harness: h.name });
  const here = rows(hub, "harness").map((h) => h.name);
  for (const name of ["claude-code", "codex", "antigravity", "opencode", "pi"].filter((n) => !here.includes(n))) cmd(hub, "harness.add", { name, version: "latest", available: true });
}
export function hubRead(hub, name, args) {
  return JSON.parse(execFileSync(HUB, ["read", name, J(args), "--data", hub], { timeout: 20_000 }).toString()).result;
}

/** The first string that looks like `<prefix>_…` anywhere in a command's output. */
function idIn(v, prefix) {
  const m = J(v).match(new RegExp(`"(${prefix}_[0-9A-HJKMNP-TV-Z]{26})"`));
  return m ? m[1] : null;
}

// ------------------------------------------------------------------------------------------------ a workbook
/** A zip with its entries stored (no compression): enough for an .xlsx. */
function zip(files) {
  const locals = [];
  const centrals = [];
  let at = 0;
  for (const [name, text] of Object.entries(files)) {
    const data = Buffer.from(text, "utf8");
    const nameBytes = Buffer.from(name, "utf8");
    const crc = crc32(data) >>> 0;
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt16LE(0, 6);
    local.writeUInt16LE(0, 8);
    local.writeUInt16LE(0, 10);
    local.writeUInt16LE(0x21, 12);
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(data.length, 18);
    local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(nameBytes.length, 26);
    local.writeUInt16LE(0, 28);
    locals.push(local, nameBytes, data);
    const central = Buffer.alloc(46);
    central.writeUInt32LE(0x02014b50, 0);
    central.writeUInt16LE(20, 4);
    central.writeUInt16LE(20, 6);
    central.writeUInt16LE(0, 8);
    central.writeUInt16LE(0, 10);
    central.writeUInt16LE(0, 12);
    central.writeUInt16LE(0x21, 14);
    central.writeUInt32LE(crc, 16);
    central.writeUInt32LE(data.length, 20);
    central.writeUInt32LE(data.length, 24);
    central.writeUInt16LE(nameBytes.length, 28);
    central.writeUInt32LE(at, 42);
    centrals.push(central, nameBytes);
    at += 30 + nameBytes.length + data.length;
  }
  const dir = Buffer.concat(centrals);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(Object.keys(files).length, 8);
  end.writeUInt16LE(Object.keys(files).length, 10);
  end.writeUInt32LE(dir.length, 12);
  end.writeUInt32LE(at, 16);
  return Buffer.concat([...locals, dir, end]);
}

const esc = (s) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
const col = (i) => String.fromCharCode(65 + i);

/** A one-sheet workbook ("Summary") of `table` (rows of strings and numbers), as .xlsx bytes. */
export const workbook = (table) => workbookOf({ Summary: table });

/** A workbook of `sheets`, each a table by its sheet's name, as .xlsx bytes. */
export function workbookOf(sheets) {
  const names = Object.keys(sheets);
  const every = (f) => names.map((name, i) => f(name, i + 1)).join("");
  const rowsOf = (table) => table
    .map(
      (row, r) =>
        `<row r="${r + 1}">${row
          .map((v, c) => (typeof v === "number" ? `<c r="${col(c)}${r + 1}"><v>${v}</v></c>` : `<c r="${col(c)}${r + 1}" t="inlineStr"><is><t>${esc(v)}</t></is></c>`))
          .join("")}</row>`,
    )
    .join("");
  return zip({
    "[Content_Types].xml": `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>${every((_, n) => `<Override PartName="/xl/worksheets/sheet${n}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>`)}<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/></Types>`,
    "_rels/.rels": `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>`,
    "xl/workbook.xml": `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>${every((name, n) => `<sheet name="${esc(name)}" sheetId="${n}" r:id="rId${n}"/>`)}</sheets></workbook>`,
    "xl/_rels/workbook.xml.rels": `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">${every((_, n) => `<Relationship Id="rId${n}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet${n}.xml"/>`)}<Relationship Id="rId${names.length + 1}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>`,
    "xl/styles.xml": `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs></styleSheet>`,
    ...Object.fromEntries(names.map((name, i) => [`xl/worksheets/sheet${i + 1}.xml`, `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>${rowsOf(sheets[name])}</sheetData></worksheet>`])),
  });
}

const XLSX = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
const sha = (b) => createHash("sha256").update(b).digest("hex");

/** The workbook's three versions: the first two committed, the third proposed. */
export const VERSIONS = [
  [["Region", "Budget", "Spent"], ["Gulf", 40000, 31200], ["Levant", 25000, 12480], ["Total", 65000, 43680]],
  [["Region", "Budget", "Spent"], ["Gulf", 42000, 31200], ["Levant", 25000, 14980], ["Maghreb", 18000, 2100], ["Total", 85000, 48280]],
  [["Region", "Budget", "Spent"], ["Gulf", 42000, 31200], ["Levant", 23000, 14980], ["Maghreb", 20000, 2100], ["Total", 85000, 48280]],
];

function keep(hub, name, bytes) {
  const out = cmd(hub, "attachment.upload", { name, mime: XLSX, data: bytes.toString("base64") });
  const id = out?.output?.id ?? out?.result?.id ?? idIn(out, "att");
  if (!id) throw new Error(`attachment.upload gave no id: ${J(out).slice(0, 600)}`);
  return id;
}

/**
 * Seeds the deliverable world into the demo hub at `hub` (the demo's data folder, `app.hub`): a project thread that
 * owns "Q4 budget.xlsx" with rev 1 and rev 2 committed and rev 3 proposed, a note on it, an ask in the thread pinning
 * rev 2, and a notice delivering rev 2. Also writes the workbook into the Studio machine's Film folder for Files.
 *
 * `proposal: false` leaves rev 3 out: the head (rev 2, editable) is then the only revision the card's crop can open. With
 * a proposal waiting, the crop opens the head until the card has read the file and the proposal after, so a run that
 * must open one revision every time (webkit-qa/file-panel-equivalence.mjs) seeds none.
 */
export function seedDeliverables(hub, { name = "Q4 budget.xlsx", proposal = true, plain = false, in: into = null, askTitle: said = null, blocks = null } = {}) {
  // `plain`: titles as a person writes them, for pictures; else each run's are its own.
  const own = plain ? "" : ` ${Date.now().toString(36)}`;
  const askTitle = said ?? `Sign off the Q4 budget${own}`;
  // `in`: a thread there is already, in its own project; else one made for it in the first project.
  const projects = rows(hub, "project");
  const project = into ? (rows(hub, "thread").find((t) => t.id === into)?.project ?? null) : (projects[0]?.id ?? null);
  const title = `Budget review${own}`;
  if (!into) cmd(hub, "thread.create", { ...(project ? { project } : { project: null }), title, harness: "claude-code" });
  const thread = into ?? rows(hub, "thread").find((t) => t.title === title)?.id;
  if (!thread) throw new Error("the thread was not made");

  const bytes = (proposal ? VERSIONS : VERSIONS.slice(0, -1)).map((v) => workbook(v));
  const first = keep(hub, name, bytes[0]);
  const reg = cmd(hub, "deliverable.register", { ...(project ? { project } : {}), thread, name, media_type: XLSX, source: { kind: "artifact", attachment: first } }, thread);
  const deliverable = idIn(reg, "del");
  if (!deliverable) throw new Error(`deliverable.register gave no id: ${J(reg).slice(0, 600)}`);

  // Each revision's id as the hub reads it back (`deliverables.get`): a command's output names other ids too.
  const detail = () => hubRead(hub, "deliverables.get", { deliverable });
  const revs = [];
  let head = null;
  for (let i = 0; i < bytes.length; i++) {
    const att = i === 0 ? first : keep(hub, name, bytes[i]);
    const proposed = proposal && i === bytes.length - 1;
    cmd(
      hub,
      "deliverable.commit_revision",
      {
        deliverable,
        ...(proposed ? { state: "proposed" } : {}),
        content_ref: { kind: "attachment", attachment: att },
        sha256: sha(bytes[i]),
        byte_size: bytes[i].length,
        summary: ["First cut of the Q4 budget", "Added the Maghreb line", "Moved 2,000 from Levant to Maghreb"][i],
        change_set_summary: { headline: ["First cut", "Maghreb added", "Levant to Maghreb"][i], changed_count: i + 1 },
        ...(head ? { expect_head: head } : {}),
      },
      thread,
    );
    const d = detail();
    const rev = proposed ? (d.proposed ?? []).map((r) => r.id).find((id) => !revs.includes(id)) : (d.head?.id ?? d.deliverable?.head_revision);
    if (!rev) throw new Error(`no revision read back after commit ${i + 1}: ${J(d).slice(0, 800)}`);
    revs.push(rev);
    if (!proposed) head = rev;
  }

  // A note the agent left on the head, so Notes has something in it.
  try {
    cmd(hub, "deliverable.note_add", { deliverable, revision: head, selector: { kind: "whole" }, body: "Check the Levant spend against the October actuals.", send: true }, thread);
  } catch (e) {
    console.log(`note: ${e.message.slice(0, 300)}`);
  }

  // An ask in the thread that pins the head, and a notice that delivers it.
  cmd(
    hub,
    "ask.raise",
    {
      thread,
      title: askTitle,
      context: "The budget is ready for sign-off before the board pack goes out on Friday.",
      ...(blocks ? { blocks } : {}),
      parts: [{ id: "ok", kind: "approve", action: "Approve the Q4 budget", does: "Sends rev 2 to the board pack.", where: "Q4 budget.xlsx", undo: "Ask for changes before Friday." }],
    },
    thread,
  );
  const ask = rows(hub, "ask").find((a) => a.title === askTitle)?.id ?? null;
  if (ask) cmd(hub, "deliverable.pin", { ask, deliverables: [{ deliverable, revision: head }] });

  const key = `dl-2c-${Date.now().toString(36)}`;
  const posted = cmd(hub, "notice.post", { text: "The Q4 budget is final. Rev 2 is what goes in the board pack.", key, ...(project ? { project } : {}), thread }, thread);
  const notice = idIn(posted, "ntc") ?? rows(hub, "notice").find((n) => n.key === key)?.id ?? null;
  if (notice) cmd(hub, "deliverable.pin", { notice, deliverables: [{ deliverable, revision: head }] });

  // The same workbook on the Studio machine, for the Files reader.
  const filesDir = join(dirname(hub), "files", "Film");
  mkdirSync(filesDir, { recursive: true });
  const filePath = join(filesDir, name);
  writeFileSync(filePath, bytes[1]);
  const node = rows(hub, "node").find((n) => /studio/i.test(String(n.name ?? "")))?.id ?? rows(hub, "node")[0]?.id ?? null;

  return { project, thread, deliverable, revs, head, proposal: proposal ? revs[revs.length - 1] : null, ask, notice, filePath, node };
}

/** One command's arguments hold at most 128 KiB (Linux's MAX_ARG_STRLEN): a larger file goes up in pieces this large. */
const PIECE = 90 << 10;

/** A file kept by the hub (`attachment.upload`), in pieces (`upload_id`, `offset`, `done`) past `PIECE`: its id. */
export function uploadKept(hub, name, mime, bytes) {
  let up;
  if (bytes.length <= PIECE) up = cmd(hub, "attachment.upload", { name, mime, data: bytes.toString("base64") });
  else {
    const upload_id = `seed-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
    for (let offset = 0; offset < bytes.length; offset += PIECE) {
      const piece = bytes.subarray(offset, offset + PIECE);
      up = cmd(hub, "attachment.upload", { name, mime, data: piece.toString("base64"), upload_id, offset, done: offset + PIECE >= bytes.length });
    }
  }
  const att = up?.output?.id ?? up?.result?.id ?? idIn(up, "att");
  if (!att) throw new Error(`attachment.upload gave no id: ${J(up).slice(0, 600)}`);
  return att;
}

/**
 * A text file kept by the hub as a thread's deliverable, one revision committed (a large one uploaded in pieces): for
 * the browser runs that look at a document's Preview over the 15 s re-read, or a long text read from the hub's stream
 * tickets a window at a time.
 */
export function seedTextDeliverable(hub, { name, mime, text, title = `Text ${Date.now().toString(36)}` }) {
  const projects = rows(hub, "project");
  const project = projects[0]?.id ?? null;
  cmd(hub, "thread.create", { ...(project ? { project } : { project: null }), title, harness: "claude-code" });
  const thread = rows(hub, "thread").find((t) => t.title === title)?.id;
  if (!thread) throw new Error("the thread was not made");
  const deliverable = registerKept(hub, { project, thread, name, mime, bytes: Buffer.from(text, "utf8") });
  return { project, thread, deliverable };
}

/** `bytes` kept by the hub and registered as `thread`'s deliverable, one revision committed: its id. */
export function registerKept(hub, { project, thread, name, mime, bytes }) {
  const att = uploadKept(hub, name, mime, bytes);
  const reg = cmd(hub, "deliverable.register", { ...(project ? { project } : {}), thread, name, media_type: mime, source: { kind: "artifact", attachment: att } }, thread);
  const deliverable = idIn(reg, "del");
  if (!deliverable) throw new Error(`deliverable.register gave no id: ${J(reg).slice(0, 600)}`);
  cmd(hub, "deliverable.commit_revision", { deliverable, content_ref: { kind: "attachment", attachment: att }, sha256: sha(bytes), byte_size: bytes.length, summary: "First cut" }, thread);
  return deliverable;
}
