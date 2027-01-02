// The page for the deliverable note attachments checks and pictures: the Deliverable Surface built by Vite as the app
// builds it, under the app's own CSS and icon sprite, with what App.tsx hands it at startup: the app's own mic
// (Dictation's `VoiceButton`), the composer's live waveform bar (`registerDeliverableVoiceHost`) and a field's Attach
// (`registerNoteAttach`), here with stand-ins for what needs the hub's line: an upload the test settles (or one that
// lands by itself), an Attach window of two references, a kept picture's preview, a download. The recorder is staged
// (`stage`: a headless Chrome has no microphone). A hub that records every command, or one that predates attachments.
// Shared by deliverables-note-attach-browser.test.mjs and deliverables-note-attach-shots.mjs.

import { createServer } from "node:http";
import { existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { COARSE_FLAGS, openChrome } from "./deliverables-voice-harness.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { requestPath, sendFile } from "./static-files-lib.mjs";

export { COARSE_FLAGS };

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const J = JSON.stringify;

const ENTRY = `import { render } from "@solidjs/web";
import { Show, createSignal } from "solid-js";
import ${J(resolve(SRC, "design/unified.css"))};
import ${J(resolve(SRC, "design/dictation.css"))};
import ${J(resolve(SRC, "design/dictation-wave.css"))};
import ${J(resolve(SRC, "deliverables/deliverables.css"))};
import ${J(resolve(SRC, "deliverables/adapters/adapters.css"))};
import ${J(resolve(SRC, "design/no-focus-outline.css"))};
import sprite from ${J(resolve(SRC, "design/sprite.svg") + "?raw")};
import { bootDeliverables } from ${J(resolve(SRC, "deliverables/boot.ts"))};
import { DeliverableSurface } from ${J(resolve(SRC, "deliverables/DeliverableSurface.tsx"))};
import { registerDeliverableMic, registerDeliverableVoiceHost } from ${J(resolve(SRC, "deliverables/mic.tsx"))};
import { clearNote, goingNow, noteSlot, registerNoteAttach, uploadsNow, attachedNow } from ${J(resolve(SRC, "deliverables/notes/noteAttach.ts"))};
import { queueReply, queuedReplies, queuedAttached, clearReplies } from ${J(resolve(SRC, "deliverables/replyQueue.ts"))};
import { sendAttachAware } from ${J(resolve(SRC, "deliverables/holdCompat.ts"))};
import { PILL_MIME_PREFIX, REF_MIME, readRefPayload, refPayload } from ${J(resolve(SRC, "attach/format.ts"))};
import { VoiceBar, VoiceNotice, useVoiceHost } from ${J(resolve(SRC, "dictation/voiceHost.tsx"))};
import { VoiceButton, onDictationSetup } from ${J(resolve(SRC, "dictation/VoiceButton.tsx"))};
import { stage, cancel, standInLevels } from ${J(resolve(SRC, "dictation/record.ts"))};

document.body.insertAdjacentHTML("afterbegin", sprite);
const ME = { kind: "member", member: "mem_1" };
const AGENT = { kind: "thread", thread: "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV" };
const PROJECT = "prj_01ARZ3NDEKTSV4RRFFQ69G5FAW";
onDictationSetup(() => {});

/** A picture drawn here, as a kept picture's preview reads back: a soft gradient with a block, in either theme. */
function pictureUrl(seed = 0): string {
  const c = document.createElement("canvas");
  c.width = 96;
  c.height = 96;
  const g = c.getContext("2d")!;
  const grad = g.createLinearGradient(0, 0, 96, 96);
  grad.addColorStop(0, seed % 2 ? "#3a4a5c" : "#6b7f8e");
  grad.addColorStop(1, seed % 2 ? "#c9d3da" : "#e7dccb");
  g.fillStyle = grad;
  g.fillRect(0, 0, 96, 96);
  g.fillStyle = "rgba(255,255,255,0.7)";
  g.fillRect(18, 52, 60, 10);
  g.fillRect(18, 68, 40, 10);
  return c.toDataURL("image/png");
}
/** A real PNG file, for a drop or a paste. */
async function pngFile(name = "screenshot.png"): Promise<File> {
  const blob = await (await fetch(pictureUrl(1))).blob();
  return new File([blob], name, { type: "image/png" });
}
const textFile = (name: string, size = 182_000, type = "application/pdf") => new File([new Uint8Array(size)], name, { type });

// ---------------------------------------------------------------------------------- the stand-in Attach host
/** The upload: lands by itself (\`auto\`, half way first), or waits for the test (\`ok\`, \`fail\`). */
const up = { auto: true, delay: 120, calls: [] as any[], made: 0 };
const upload = (file: File, o: any) =>
  new Promise<{ id: string; name: string; mime: string }>((res, rej) => {
    const c: any = { name: o.name, mime: o.mime, size: file.size, stopped: o.stopped };
    c.ok = (id?: string) => res({ id: id ?? "att_" + String(++up.made).padStart(3, "0"), name: o.name, mime: o.mime });
    c.fail = (why: string) => rej(new Error(why));
    c.progress = (n: number) => o.onProgress(n);
    up.calls.push(c);
    if (up.auto) {
      o.onProgress(Math.round(file.size / 2));
      setTimeout(() => c.ok(), up.delay);
    }
  });
const REFS = [
  { kind: "outcome", id: "out_01ARZ3NDEKTSV4RRFFQ69G5FB0", title: "Close Q4 books" },
  { kind: "item", id: "itm_01ARZ3NDEKTSV4RRFFQ69G5FB1", title: "Reconcile the ledger totals" },
];
const titles = new Map<string, string>();
const opened: any[] = [];
const downloads: any[] = [];
/** The Attach window: two references to pick, and files handed in by the test (\`__t.pick.files\`). */
function Picker(p: any) {
  (window as any).__picker = p;
  return (
    <Show when={p.open}>
      <div role="dialog" aria-label="Attach" class="t-picker" style="position:fixed;inset:auto 16px 16px auto;z-index:50;display:grid;gap:4px;padding:8px;border-radius:12px;background:var(--u-panel);box-shadow:var(--u-shadow-pop);color:var(--u-text);font:var(--u-t-ui)">
        {REFS.map((r) => (
          <button type="button" class="t-pick" data-id={r.id} onClick={() => (p.onPick(r), p.onOpenChange(false))}>
            {r.title}
          </button>
        ))}
        <button type="button" class="t-pick-close" onClick={() => p.onOpenChange(false)}>
          Close
        </button>
      </div>
    </Show>
  );
}
const ownDrag = { ref: null as any };
const host = {
  upload,
  Picker,
  open: (kind: string, id: string) => void opened.push({ kind, id }),
  title: (id: string) => titles.get(id) ?? "",
  remember: (id: string, title: string) => void (title && titles.set(id, title)),
  picture: (id: () => string, mime: () => string) => () => (mime().startsWith("image/") ? pictureUrl(id().length) : null),
  download: async (id: string, name: string) => void downloads.push({ id, name }),
  drag: {
    carriesRef: (e: DragEvent) => !!ownDrag.ref || Array.from(e.dataTransfer?.types ?? []).includes(REF_MIME),
    carriesOurs: (e: DragEvent) => !!ownDrag.ref || Array.from(e.dataTransfer?.types ?? []).some((t) => t.startsWith(PILL_MIME_PREFIX)),
    readRef: (e: DragEvent) => readRefPayload(e.dataTransfer?.getData(REF_MIME) ?? "") ?? ownDrag.ref,
    clearOwnDrag: () => void (ownDrag.ref = null),
  },
};

/** A canvas that only says whether Notes is open; \`real\`: the Markdown adapter, for the pictures. */
function Probe(p: any) {
  return <div class="t-probe" data-notes-open={String(!!p.notesOpen)} style="height:100%;display:grid;place-items:center;color:var(--u-text-2);font:var(--u-t-ui)">Q4 plan</div>;
}
const probe = { id: "probe", kind: "data", canHandle: () => true, capabilities: () => ({ view: true, annotate: true, edit: true, search: false, outline: false, compare: false, selectors: ["cells"] }), Component: Probe };

function mount(o: any) {
  // What Add note held from an earlier mount (it is kept per deliverable, as a move between places keeps it).
  if (o.keep !== true) clearNote(noteSlot(o.id ?? "del_v", "add"));
  registerDeliverableMic(o.mic === false ? null : VoiceButton);
  registerDeliverableVoiceHost(o.wave === false ? null : { useVoiceHost, VoiceBar, VoiceNotice });
  registerNoteAttach(o.attach === false ? null : (host as any));
  const el = document.createElement("div");
  el.className = "t-shot";
  el.style.cssText = "position:fixed;inset:0;display:flex;justify-content:flex-end;background:var(--u-ground);color:var(--u-text)";
  el.innerHTML = o.side ? '<div class="t-thread" style="flex:1;min-width:0;padding:24px;color:var(--u-text-2);font:var(--u-t-ui)">Thread · Q4 plan</div>' : "";
  const box = document.createElement("div");
  box.style.cssText = "display:grid;min-width:0;height:100%;" + (o.side ? "width:" + o.side + "px;flex:none;border-left:1px solid var(--u-line);" : "flex:1;");
  el.append(box);
  document.body.append(el);
  const log = { calls: [] as any[] };
  const raw = async (name: string, args: any) => {
    log.calls.push({ name, args });
    await new Promise((r) => setTimeout(r, o.slow ?? 10));
    if (o.oldHub && args && ("files" in args || "refs" in args)) throw new Error("invalid: unknown field \`files\`, expected one of \`deliverable\`, \`body\`");
    return {};
  };
  // As DeliverableView sends a deliverable's commands: an older hub's refusal of attachments said in plain words.
  const send = (name: string, args: any) => sendAttachAware(name, args, raw);
  const d = { id: o.id ?? "del_v", name: o.name ?? "plan.md", media_type: o.type ?? "text/markdown", source: { kind: "artifact", attachment: "att_v" }, scope: "owner", project: PROJECT, revision_count: 6, head_revision: "rev_6", thread: o.thread, archived: false, created_at: 0, updated_at: 0, created_by: AGENT, rev: 0, created_rev: 0 };
  const r = { id: "rev_6", deliverable: d.id, seq: 6, state: "committed", parents: ["rev_5"], actor: ME, summary: "Edited in Pill", created_at: 0, byte_size: 400 };
  const dispose = render(
    () => (
      <DeliverableSurface
        deliverable={d as any}
        revision={r as any}
        fileUrl={o.url ?? "/f/plan.md"}
        placement={o.placement}
        theme={o.theme ?? "dark"}
        me={ME}
        notes={o.notes ?? []}
        thread={o.thread}
        sendCommand={send as any}
        adapter={o.real ? undefined : (probe as any)}
        onStartThread={async () => null}
        onPlacementChange={() => {}}
        onClose={() => {}}
        notesOpen={o.notesOpen}
        attachmentsEnabled={o.bridged ? false : undefined}
        authorName={(a: any) => (a.kind === "member" ? "You" : "Agent")}
      />
    ),
    box,
  );
  return { el, log, dispose: () => (dispose(), el.remove()) };
}

/** Drops \`files\` (or a reference) on what \`sel\` finds, as a drag from the desktop or the app would: enter, over, drop. */
async function drop(sel: string, what: { files?: File[]; ref?: any; leave?: boolean }) {
  const at = (window as any).__m.el.querySelector(sel);
  const dt = new DataTransfer();
  for (const f of what.files ?? []) dt.items.add(f);
  if (what.ref) dt.setData(REF_MIME, refPayload(what.ref));
  const fire = (type: string, on: Element = at) => on.dispatchEvent(new DragEvent(type, { dataTransfer: dt, bubbles: true, cancelable: true }));
  // The page drawn again between the steps (Solid writes the DOM once the event's work settles).
  const drawn = () => new Promise((r) => setTimeout(r, 0));
  fire("dragenter");
  fire("dragover");
  const inner = at.querySelector("textarea");
  if (inner) (fire("dragenter", inner), fire("dragleave", at));
  await drawn();
  const outlined = at.hasAttribute("data-drag");
  if (what.leave) fire("dragleave", inner ?? at);
  else fire("drop", inner ?? at);
  await drawn();
  return { outlined, after: at.hasAttribute("data-drag") };
}
/** Pastes \`files\` into what \`sel\` finds, as Cmd+V of a screenshot would. */
function paste(sel: string, files: File[]) {
  const at = (window as any).__m.el.querySelector(sel);
  const dt = new DataTransfer();
  for (const f of files) dt.items.add(f);
  at.focus();
  return at.dispatchEvent(new ClipboardEvent("paste", { clipboardData: dt, bubbles: true, cancelable: true }));
}

bootDeliverables();
/** What a field holds now, for a failure's message. */
const held = (field = "add") => ({ held: attachedNow(noteSlot("del_v", field)), going: goingNow(noteSlot("del_v", field)), uploads: uploadsNow(noteSlot("del_v", field)).map((u) => [u.name, u.state, u.why]) });
(window as any).__t = { held, mount, queueReply, queuedReplies, queuedAttached, clearReplies, stage, cancel, standInLevels, up, opened, downloads, titles, drop, paste, pngFile, textFile, REFS };
(window as any).__ready = true;
`;

const PLAN = "# Q4 plan\n\nShip the totals view by Friday and close the ledger gaps.\n\n## Risks\n\n- The tax line is still estimated.\n- Two suppliers have not confirmed.\n\n## Next\n\n- Reconcile the ledger totals.\n- Close the Q4 books.\n";

/** Builds the page, serves it, opens a Chrome on it: `page`, `close`, and `open(flags)` for a finger's Chrome. */
export async function harness({ img = false } = {}) {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  const srcDir = mkdtempSync(join(here, ".dlattach-src-"));
  const outDir = mkdtempSync(join(tmpdir(), "pill-dlattach-out-"));
  let server;
  let page;
  const close = async () => {
    await page?.close();
    await new Promise((r) => (server ? server.close(() => r()) : r()));
    for (const dir of [srcDir, outDir]) if (existsSync(dir)) rmSync(dir, { recursive: true, force: true });
  };
  const HELPERS = `
    window.__q = (sel) => window.__m.el.querySelector(sel);
    window.__qa = (sel) => [...window.__m.el.querySelectorAll(sel)];
    window.__text = (sel) => (window.__q(sel)?.textContent ?? "").replace(/\\s+/g, " ").trim();
    window.__btn = (label, root) => [...(root ? window.__q(root) : window.__m.el).querySelectorAll("button")].find((b) => b.textContent.replace(/\\s+/g, " ").trim() === label || b.getAttribute("aria-label") === label);
    true;
  `;
  let url = "";
  const open = async (flags = []) => {
    await page?.close();
    page = await openChrome(url, { flags, img });
    await page.until("window.__ready === true", 30_000);
    await page.run(HELPERS);
    return page;
  };
  try {
    writeFileSync(join(srcDir, "entry.tsx"), ENTRY);
    writeFileSync(join(srcDir, "index.html"), '<!doctype html><html data-mode="ink"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"></head><body style="margin:0;background:var(--u-ground)"><script type="module" src="./entry.tsx"></script></body></html>\n');
    await build({
      configFile: false,
      root: srcDir,
      logLevel: "warn",
      plugins: [solid()],
      define: { __PILL_APP_VERSION__: JSON.stringify("") },
      resolve: { alias: SYNC_ALIAS },
      worker: { format: "es" },
      build: { outDir, emptyOutDir: true, target: "es2022", sourcemap: false, minify: false },
    });
    server = createServer((req, res) => {
      const path = requestPath(req, res);
      if (path === null) return;
      if (path === "/f/plan.md") return void res.writeHead(200, { "content-type": "text/markdown" }).end(PLAN);
      sendFile(res, outDir, path);
    });
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
    url = `http://127.0.0.1:${server.address().port}/`;
    await open();
  } catch (e) {
    await close();
    throw e;
  }
  return { get page() { return page; }, open, close };
}
