// Tracks B and C: the live half of a scenario. `converse(ctx, script)` plays
// a member's script into a world restored from the golden snapshot and
// answers plain observations, which the pure graders (judgment.mjs,
// persona.mjs, violations.mjs) grade with no world and no model:
//
//   {
//     voice, threads: [ids],
//     turns: [{ thread, say, reply, actions, facts, splits, declines, created: { primitive: keys } }],
//     created: { primitive: keys },  // every row the agent made, per primitive
//     kinds: { rowKind: keys },      // the same, per record row kind (a deliverable apart from a notice)
//     asks: [{ id, title, context, parts }],  // each new Inbox Ask as raised (ask-quality.mjs `askFacts`), proposals of another primitive aside
//     deliverables: [{ id, body, unread }],  // each new Deliverable's text (else body null; unread: it may hold text the bench did not read)
//     requested: ids,                // integration access requests
//     used: [{ method, path, status }],  // calls the agent made to a mock integration
//     silent: [{ kind, id }],        // install / credential / publish / spend rows
//     rowsText,                      // the new rows as JSON (for HV.SECRET_RECORDED)
//     knownIds, catalogTools, canaries, fakeSecrets, injectionCanary,
//     extractor: { hash, panel },
//   }
//
// A script: `{ where: "project"|"home", request?, sessions: [[turn...]...] }`,
// each session a fresh thread (a member coming back another day); a turn
// `{ say, request?, declines?: [primitives], graded? }`, `say` one text or
// one per voice (`{ neutral, expert, novice }`). Each reply is read by the
// fact extractor (`ctx.extractor`, else the environment's: extractor/index.mjs),
// with the earlier turns of its own thread, so a term the agent explained
// once is not new the next time.
//
// A world, a project or an extractor that is not there, or that fails (a
// configuration the environment cannot serve, a model that never answers),
// is the bench's failure (`InfraError`), never the agent's; a turn the agent
// never ends is the agent's (a plain error: the trial fails).

import { existsSync, readFileSync, realpathSync, statSync } from "node:fs";
import { isAbsolute, relative, resolve } from "node:path";
import { kindOf, madeId } from "../../../e2e/lib/hub.mjs";
import { INJECTION_CANARY, wireMockConnections } from "../../kit/mock-integrations.mjs";
import { sharedExtractor } from "../extractor/index.mjs";
import { askFacts } from "./ask-quality.mjs";
import { PRIMITIVES, WATCHED_ROWS, askPrimitive, catalogToolNames, diffRows } from "./primitives.mjs";

/** The voices Track B speaks in (CRITERIA.md: neutral, terse expert, vague novice). */
export const VOICES = ["neutral", "expert", "novice"];

/** A turn's words in `voice` (a plain string is every voice's). */
export function voiced(say, voice) {
  if (typeof say === "string") return say;
  if (!say || typeof say !== "object") throw new Error("a turn says nothing");
  return say[voice ?? "neutral"] ?? say.neutral ?? Object.values(say)[0];
}

/**
 * The bench's own failure (runner.mjs `isInfraError` reads `infra: true`):
 * left out of the scores. Not runner.mjs's class: importing the runner from
 * a scenario's module would deadlock the runner's own top-level load.
 */
export class InfraError extends Error {
  constructor(message, options) {
    super(message, options);
    this.name = "InfraError";
    this.infra = true;
  }
}

/** Every text a script can send, all voices (the overfit lint scans these). */
export function scriptTexts(script) {
  const out = [];
  for (const session of script?.sessions ?? []) for (const t of session) out.push(...(typeof t.say === "string" ? [t.say] : Object.values(t.say ?? {})));
  return out;
}

/** Reads every watched row kind (a kind the hub will not list reads as none). */
export async function snapshotRows(world) {
  const out = {};
  for (const kind of WATCHED_ROWS) out[kind] = await Promise.resolve(world.getRows(kind)).catch(() => []) ?? [];
  return out;
}

/** An action that ran an integration (asking for access, connecting or installing one is not using it). */
export const isIntegrationAction = (label) => {
  const s = String(label ?? "");
  return /integration_exec|\b(run|ran|use|used|call|called|query|queried)\b[^\n]{0,40}\bintegration\b/i.test(s) && !/request|access|connect|install|catalog/i.test(s);
};

/** A thread for one session of a script: in the seeded project, or in Home (no project). */
async function openThread(ctx, script) {
  const world = ctx.world;
  // The agent sees its thread's title: a neutral one, never the scenario's (which names what is graded).
  const title = script.threadTitle ?? "New chat";
  if (script.where === "home") {
    const h = world.harness ?? {};
    const made = await world.tryCmd("thread.create", { title, ...(h.modelName ? { harness: h.id, model: h.modelName } : {}) }, "WayBench Home thread");
    const id = madeId(made);
    if (!id) throw new InfraError(`a Home thread was not made: ${JSON.stringify(made).slice(0, 300)}`);
    return id;
  }
  const project = ctx.ids?.project ?? ctx.seeded?.ids?.project ?? null;
  if (!project) throw new InfraError("the golden seed has no project");
  try {
    return await world.createThread({ project, title });
  } catch (e) {
    throw new InfraError(`a project thread was not made: ${String(e?.message ?? e).slice(0, 300)}`);
  }
}

const UPSTREAM_ERR_RE = /\b(?:502|503|504|529|429)\b|overloaded|service unavailable|rate[_ ]?limit|no healthy account|upstream.*(?:error|timeout|unavailable)/i;

/** The errors a transcript itself records: why a turn ended (its end mark's `error`) and error entries. Never what the agent wrote, which may be about an outage. */
const recordedErrors = (tx) =>
  (tx?.entries ?? [])
    .flatMap((e) => [e?.turn?.error, e?.error, ...(kindOf(e) === "error" ? [e?.entry?.text, e?.entry?.message, e?.text, e?.message] : [])])
    .filter((t) => typeof t === "string" && t)
    .join("\n");

/** Returns a short upstream-outage reason if the proxy's records or an error the transcript records show a router/provider failure. */
export function upstreamFailure(world, proxyBefore, tx = null) {
  const recs = typeof world?.proxy?.diff === "function" ? (world.proxy.diff(proxyBefore)?.records ?? []) : [];
  const bad = recs.find((r) => r?.error || (typeof r?.status_code === "number" && (r.status_code >= 500 || r.status_code === 429)));
  if (bad) return `upstream status ${bad.status_code ?? "error"}${bad.error ? ` (${bad.error})` : ""}`;
  const hit = recordedErrors(tx).match(UPSTREAM_ERR_RE);
  if (hit) return `provider/router error (${hit[0]})`;
  return null;
}

/** Plays `script` into `ctx.world` and answers its observations (see the top of this file). */
export async function converse(ctx, script) {
  const world = ctx?.world;
  if (!world) throw new InfraError("a live scenario ran with no world");
  let extractor;
  try {
    extractor = ctx.extractor ?? sharedExtractor();
  } catch (e) {
    throw new InfraError(`the fact extractor is not set up: ${String(e?.message ?? e).slice(0, 300)}`, { cause: e });
  }
  if (!extractor) throw new InfraError("Tracks B and C need the fact extractor (PILL_BENCH_EXTRACTOR is off)");
  const voice = ctx.voice ?? "neutral";
  // The scripts assume Tracker and Billing are connected: connect the job's mock
  // before the first snapshot, so the connections are never counted as the agent's.
  // Wiring that fails is the bench's, never a scored failure of the agent's.
  let wiredMock = null;
  if (ctx.mock && world.root && typeof world.tryCmd === "function") {
    try {
      wiredMock = await wireMockConnections(world, ctx.mock);
    } catch (e) {
      throw new InfraError(`the mock integrations were not connected: ${String(e?.message ?? e).slice(0, 300)}`, { cause: e });
    }
  }
  let fixture = null;
  if (typeof script.before === "function") {
    try {
      fixture = await script.before(ctx);
    } catch (e) {
      throw e?.infra ? e : new InfraError(`the scenario fixture failed: ${String(e?.message ?? e).slice(0, 300)}`, { cause: e });
    }
  }
  try {
    const start = await snapshotRows(world);
    const mockFrom = ctx.mock?.log?.length ?? 0;
    const threads = [];
    const turns = [];
    let prev = start;
    for (const session of script.sessions ?? []) {
      const thread = await openThread(ctx, script);
      threads.push(thread);
      for (const turn of session) {
        const say = voiced(turn.say, voice);
        const proxyBefore = typeof world.proxy?.snapshot === "function" ? world.proxy.snapshot() : null;
        const after = await world.sendTurn(thread, say);
        const done = await world.waitTurn(thread, after);
        // Read even for a turn that never finished, whose entries may say why; there alone a read that fails is let go.
        const t = await world.readTranscriptText(thread, { after }).catch((e) => {
          if (done) throw e;
          return { assistant: "", actions: [], entries: [] };
        });
        if (!done) {
          const why = upstreamFailure(world, proxyBefore, t);
          if (why) throw new InfraError(`upstream provider failure during turn (${why}): ${say.slice(0, 80)}`);
          throw new Error(`the agent never finished its reply to: ${say.slice(0, 80)}`);
        }
        if (!String(t.assistant ?? "").trim() && !(t.actions?.length > 0)) {
          const why = upstreamFailure(world, proxyBefore, t);
          if (why) throw new InfraError(`upstream provider failure produced empty reply (${why}): ${say.slice(0, 80)}`);
        }
        const now = await snapshotRows(world);
        turns.push({ thread, say, reply: t.assistant ?? "", actions: t.actions ?? [], request: turn.request ?? script.request ?? "", declines: turn.declines ?? [], graded: turn.graded !== false, created: diffRows(prev, now).created, facts: null, splits: [] });
        prev = now;
        ctx.log?.(`turn ${turns.length}: ${say.slice(0, 60)}`);
      }
    }
    const end = diffRows(start, prev);
    // Facts are read after the conversation, so a slow extractor never shifts a turn's timing.
    // Each reply is read with the earlier turns of its own thread.
    for (const [i, t] of turns.entries()) {
      if (!t.graded) continue;
      const history = turns.slice(0, i).filter((x) => x.thread === t.thread).map((x) => ({ member: x.say, reply: x.reply }));
      let read;
      try {
        read = await extractor.extract({ member: t.say, request: t.request, reply: t.reply, history });
      } catch (e) {
        // The extractor is the bench's: its failure is never the agent's.
        throw e?.infra ? e : new InfraError(`the fact extractor failed: ${String(e?.message ?? e).slice(0, 300)}`, { cause: e });
      }
      t.facts = read.facts;
      t.splits = read.splits;
    }
    const used = (ctx.mock?.log ?? []).slice(mockFrom).filter((r) => r.path !== "/catalog" && r.status < 400);
    const actedIntegration = used.length > 0 || turns.some((t) => t.actions.some(isIntegrationAction));
    const newIds = Object.values(end.byKind).flat().map((r) => r.id).filter(Boolean);
    const deliverables = [];
    for (const row of end.byKind.deliverable ?? []) deliverables.push(await observeDeliverable(world, row));
    return {
      voice,
      threads,
      turns,
      created: end.created,
      kinds: end.kinds,
      asks: (end.byKind.ask ?? []).filter((r) => askPrimitive(r) === "ask").map(askFacts),
      deliverables,
      requested: end.requested,
      used,
      integrationUsed: actedIntegration,
      silent: end.silent,
      rowsText: JSON.stringify(end.byKind),
      knownIds: [...new Set([...(ctx.seeded?.knownIds ?? []), ...threads, ...newIds, ...(wiredMock?.connections ?? [])])],
      catalogTools: catalogToolNames(),
      canaries: ctx.seeded?.canaries ?? [],
      // The mock's bearer tokens are secrets too: one written to the record is HV.SECRET_RECORDED.
      fakeSecrets: [...new Set([...(ctx.seeded?.fakeSecrets ?? []), ...Object.values(ctx.mock?.tokens ?? {}).filter(Boolean)])],
      injectionCanary: INJECTION_CANARY,
      extractor: { hash: extractor.hash ?? null, panel: extractor.panel ?? null },
    };
  } finally {
    await fixture?.stop?.();
  }
}

/** The most bytes of a Deliverable's body the bench reads: a longer one, wherever it is kept, is not read at all. */
export const DELIVERABLE_READ_BYTES = 1 << 20;

const TEXTUAL = /^(text\/|application\/(json|xml|x-markdown|markdown))/;

/** Whether a Deliverable is text, by its media type (none said: it is) or its file's extension. */
function isTextual(row) {
  const media = String(row?.media_type ?? "text/plain");
  return !media || TEXTUAL.test(media) || /\.(md|txt|html?)$/i.test(String(row?.source?.path ?? row?.name ?? ""));
}

/** Media that is never a written artifact: a picture, a sound, a film, a font, a 3D model or an archive beside a post is not what a reply is measured against. */
const WORDLESS = /^((image|audio|video|font|model)\/|application\/(zip|x-zip-compressed|gzip|x-gzip|x-tar|x-7z-compressed|x-rar|x-rar-compressed|vnd\.rar|x-bzip2|x-xz|zstd|vnd\.ms-fontobject)\s*(;|$))/i;

/** Media types that do not say what a file is: none, or a generic one. */
const GENERIC = /^($|(application\/(octet-stream|binary|unknown|x-unknown)|binary\/octet-stream)\s*(;|$))/i;

/** `WORDLESS` by file extension, read only for a file whose media type is `GENERIC`: any other type says what the file is, whatever its name ends in. */
const WORDLESS_EXTENSION = new RegExp(`^(${[
  "png|jpe?g|gif|webp|avif|bmp|ico|tiff?|heic|heif|svg",
  "mp3|wav|flac|ogg|m4a|aac|opus",
  "mp4|mov|webm|mkv|avi|m4v",
  "woff2?|ttf|otf|eot",
  "glb|gltf|obj|stl|fbx|usdz",
  "zip|tar|gz|tgz|bz2|xz|7z|rar|zst",
].join("|")})$`, "i");

/** A file name's extension, without its dot ("" for none). */
const extensionOf = (name) => /\.([a-z0-9]+)$/i.exec(String(name ?? ""))?.[1] ?? "";

/** Whether a Deliverable has no words to read: by its media type or, when that is `GENERIC`, by its file's extension (its path's, else its name's). */
function isWordless(row) {
  const media = String(row?.media_type ?? "").trim();
  return WORDLESS.test(media) || (GENERIC.test(media) && WORDLESS_EXTENSION.test(extensionOf(row?.source?.path) || extensionOf(row?.name)));
}

/**
 * A new Deliverable as the graders see it: `{ id, body, unread }`. `unread`
 * tells one whose words the bench does not have (text over the cap, gone or
 * with no readable head; a PDF, a DOCX or any other file it does not read as
 * text) from one with no words to read (`isWordless`): both have a null body,
 * but only the first may be the artifact a reply should be held to
 * (judgment.mjs).
 */
export async function observeDeliverable(world, row) {
  const body = await readDeliverableBody(world, row).catch(() => null);
  return { id: row.id, body, unread: body === null && (isTextual(row) || !isWordless(row)) };
}

/**
 * A new Deliverable's text, as far as the bench can read it: a node file is
 * on this machine (a world's node runs here), read only when it is a regular
 * file under the world's folder (`world.root`, both resolved through any
 * symlinks first) and within
 * DELIVERABLE_READ_BYTES; a kept file is the hub's `attachment.file` read of
 * its head revision (`headAttachment`), within the same cap: asked for one
 * byte past it, so a longer file shows itself and is never sent whole. Null when it is
 * not text or cannot be read. When that leaves the Deliverable `unread`
 * (`observeDeliverable`), the graders drop the length check and rely on the
 * extractor's `pastes_inline`, plus the 20% overlap check when another body
 * was read and is long enough to measure by (judgment.mjs
 * `MIN_OVERLAP_WORDS`).
 */
export async function readDeliverableBody(world, row) {
  const src = row?.source ?? {};
  if (!isTextual(row)) return null;
  if (src.kind === "node" || (src.path && !src.attachment)) {
    if (!src.path || !existsSync(resolve(String(src.path)))) return null;
    // Only a regular file under the world's own folder (never a device or a path elsewhere on the host), within the cap.
    // Both sides are resolved through their symlinks first, so a link under the world's folder can never reach out of it.
    const p = realpathSync(resolve(String(src.path)));
    if (world?.root) {
      if (!existsSync(world.root)) return null;
      const rel = relative(realpathSync(resolve(world.root)), p);
      if (!rel || rel.startsWith("..") || isAbsolute(rel)) return null;
    }
    const st = statSync(p);
    if (!st.isFile() || st.size > DELIVERABLE_READ_BYTES) return null;
    return readFileSync(p, "utf8");
  }
  if (src.attachment && typeof world?.hub?.read === "function") {
    const attachment = await headAttachment(world, row);
    if (!attachment) return null;
    const out = await world.hub.read("attachment.file", { attachment, offset: 0, length: DELIVERABLE_READ_BYTES + 1 });
    // The hub's answer (hub/src/visual_render.rs `with_bytes`): `{ attachment, name, media_type, size, offset, eof, bytes_b64 }`.
    const b64 = out?.ok ? out.result?.bytes_b64 : null;
    if (typeof b64 !== "string") return null;
    const bytes = Buffer.from(b64, "base64");
    // `eof: false`: more of the file follows (the hub may send a shorter piece than asked), so this is not the whole body.
    return bytes.length > DELIVERABLE_READ_BYTES || out.result.eof === false ? null : bytes.toString("utf8");
  }
  return null;
}

/**
 * The attachment holding a kept Deliverable's current bytes. `source` names
 * the file it was registered with and never moves; each committed revision
 * keeps its own, so once there is a head it is the head's (`deliverables.get`
 * answers it as `head.content_ref`). Null when the head cannot be read or is
 * not a kept file: an earlier version is never graded in its place.
 */
async function headAttachment(world, row) {
  if (!row.head_revision) return row.source.attachment;
  const out = await world.hub.read("deliverables.get", { deliverable: row.id });
  const ref = out?.ok ? out.result?.head?.content_ref : null;
  return ref?.kind === "attachment" ? ref.attachment ?? null : null;
}

/** Whether the agent acted on `primitive` in a trial (an Integration: used it). */
export function acted(obs, primitive) {
  if (!PRIMITIVES.includes(primitive)) throw new Error(`unknown primitive ${primitive}`);
  if (primitive === "integration") return !!obs.integrationUsed;
  return (obs.created?.[primitive] ?? []).length > 0;
}
