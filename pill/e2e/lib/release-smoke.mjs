// The judgements of `release-os-harness-smoke.mjs` that need no hub: its
// arguments, the model each harness runs, and whether a turn passed.

import { readFileSync } from "node:fs";

/** Every harness the hub ships that pill-router serves (`PILL_ROUTER_SHIPPED`, crates/record/src/reduce/account.rs; a test keeps the two alike). */
export const ROUTER_HARNESSES = ["claude-code", "codex", "codex-security", "antigravity", "opencode", "pi", "muse"];

export const PROMPT = "Hi. Reply with exactly HI and call no tools.";

export const USAGE = `usage: node e2e/release-os-harness-smoke.mjs --hub <pill-hub> --node <pill-node> [--pill <pill>] --router <url>
  [--harnesses ${ROUTER_HARNESSES.join(",")}]
  [--out report.json] [--label <text>] [--turn-ms 180000] [--guard strict|attributed] [--strict-isolation] [--keep]
--hub, --node  the packaged programs, run where they are (their gateway and helpers are beside them)
--guard        strict: any change to a real harness home fails (default; nothing else may be running there)
               attributed: only one traced to this run, or any to a sign-in file, fails (default on macOS)
--strict-isolation  a real harness home too large to be listed whole fails too, where it is said alone otherwise
Run it as an ordinary user: Claude Code takes no full access as root.
Exits 0 when every harness asked for passed its first turn, no program crashed and nothing leaked or was left running;
1 when not, 2 on a bad call. With fewer harnesses than all, the report says \`complete: false\`.`;

const VALUES = new Set(["hub", "node", "pill", "router", "harnesses", "out", "label", "turn-ms", "guard"]);
const SWITCHES = new Set(["keep", "help", "strict-isolation"]);

/** The call's options; throws, in words for whoever made it, on one it does not know or lacks. */
export function parseArgs(argv, platform = process.platform) {
  const got = {};
  for (let i = 0; i < argv.length; i++) {
    const name = argv[i].startsWith("--") ? argv[i].slice(2) : null;
    if (SWITCHES.has(name)) got[name] = true;
    else if (VALUES.has(name)) {
      const value = argv[++i];
      if (value === undefined || value.startsWith("--")) throw new Error(`--${name} needs a value`);
      got[name] = value;
    } else throw new Error(`unknown argument ${argv[i]}`);
  }
  if (got.help) return { help: true };
  for (const name of ["hub", "node", "router"]) if (!got[name]) throw new Error(`--${name} is required`);
  const harnesses = [...new Set((got.harnesses ?? ROUTER_HARNESSES.join(",")).split(",").map((h) => h.trim()).filter(Boolean))];
  const unknown = harnesses.filter((h) => !ROUTER_HARNESSES.includes(h));
  if (unknown.length || !harnesses.length) throw new Error(`--harnesses takes ${ROUTER_HARNESSES.join(", ")}${unknown.length ? `, not ${unknown.join(", ")}` : ""}`);
  const turnMs = Number(got["turn-ms"] ?? 180_000);
  if (!Number.isInteger(turnMs) || turnMs < 1000) throw new Error("--turn-ms is a number of milliseconds, at least 1000");
  const guard = got.guard ?? (platform === "darwin" ? "attributed" : "strict");
  if (!["strict", "attributed"].includes(guard)) throw new Error("--guard is strict or attributed");
  return { hub: got.hub, node: got.node, pill: got.pill ?? null, router: got.router.replace(/\/+$/, ""), harnesses, out: got.out ?? null, label: got.label ?? null, turnMs, guard, strictIsolation: !!got["strict-isolation"], keep: !!got.keep };
}

/** Codex Security runs Codex's models: pill-router names Codex alone for them. */
const namedAs = (harness) => (harness === "codex-security" ? "codex" : harness);

/** The wires each harness's requests go to pill-router in, as the hub has it (`PillRouterModel::speaks_with`, crates/proto/src/api.rs); the rest speak any over HTTP. */
const WIRES = { "claude-code": ["anthropic"], codex: ["openai_responses"], "codex-security": ["openai_responses"], muse: ["openai_responses"], antigravity: ["antigravity_grant"] };
const HTTP_WIRES = ["anthropic", "openai_responses", "openai_chat"];

/** Small, fast models first, by the family each harness runs best. */
const PREFERRED = {
  "claude-code": [/^claude-haiku-5/, /^claude-haiku/, /^claude-sonnet/],
  codex: [/^gpt-[\d.]+-luna$/, /^gpt-[\d.]+-terra$/, /^gpt-/],
  "codex-security": [/^gpt-[\d.]+-luna$/, /^gpt-[\d.]+-terra$/, /^gpt-/],
  antigravity: [/^gemini-[\d.]+-hydrogen$/, /^gemini-[\d.]+-hydrogen/, /^gemini-/],
  opencode: [/^glm-[\d.]+-flash$/, /^claude-haiku/, /^deepseek-.*flash$/],
  pi: [/^glm-[\d.]+-flash$/, /^claude-haiku/, /^deepseek-.*flash$/],
  muse: [/^gpt-[\d.]+-luna$/, /^glm-[\d.]+-flash$/, /^deepseek-.*flash$/],
};

/** Newer versions first within a family (`gpt-6-luna` before `gpt-5.6-luna`). */
const newestFirst = (a, b) => b.localeCompare(a, "en", { numeric: true });

/**
 * The models `harness` could run now, best first (`models`), and why there is
 * none (`why`). As the hub judges it, pill-router has to name the harness for
 * a model and serve the model in a wire the harness speaks; and it has to be
 * able to serve it now, and the hub to have synced it (`synced`, the ids of
 * its model rows; null: not looked at).
 */
export function candidateModels(harness, capabilities, synced = null) {
  const has = synced && new Set(synced);
  const speaks = WIRES[harness] ?? HTTP_WIRES;
  const named = (capabilities?.models ?? []).filter((m) => !m.image_generation && (m.recommended_harnesses ?? []).includes(namedAs(harness)));
  const spoken = named.filter((m) => (m.wires ?? []).some((w) => speaks.includes(w)));
  const now = spoken.filter((m) => m.available !== false && !m.dry && (!has || has.has(m.id)));
  const why = now.length
    ? null
    : !named.length
      ? "pill-router names no model for it"
      : !spoken.length
        ? `pill-router names ${named.length} models for it, none served over ${speaks.join(" or ")}, all it speaks`
        : `none of the ${spoken.length} models pill-router serves it is available now and synced`;
  const rank = (id) => {
    const at = PREFERRED[harness].findIndex((p) => p.test(id));
    return at < 0 ? PREFERRED[harness].length : at;
  };
  return { models: now.map((m) => m.id).sort((a, b) => rank(a) - rank(b) || newestFirst(a, b)), why };
}

/** Runs `work` over `list`, `width` at a time; the answers in order. */
export async function pooled(list, width, work) {
  const out = new Array(list.length);
  let next = 0;
  await Promise.all(
    Array.from({ length: Math.max(1, Math.min(width, list.length)) }, async () => {
      while (next < list.length) {
        const i = next++;
        out[i] = await work(list[i], i);
      }
    }),
  );
  return out;
}

/** Whether a reply is the one asked for: HI alone, whatever its case, quotes or end mark. */
export const saidHi = (text) => /^["'`*]*hi["'`*]*[.!]?["'`*]*$/i.test(String(text ?? "").trim());

/**
 * The models a thread's turns were started on, as the transcript's `started`
 * marks have it. Most drivers write there the model they were asked for, so
 * the one asked is no proof that it ran; another one is, that it did not.
 */
export const modelsNoted = (entries) => [...new Set(entries.filter((e) => e.turn?.mark === "started" && e.turn.model).map((e) => e.turn.model))];

/** Every try of a thread's turns that failed, in order: the hub tries again after some failures, so one may come before a pass. */
export const failedTries = (entries) => entries.filter((e) => e.turn?.mark === "ended" && (e.turn.error || (e.turn.outcome && e.turn.outcome !== "completed"))).map((e) => String(e.turn.error || e.turn.outcome).slice(0, 600));

/** Antigravity takes the effort in the model's name (`gemini-4-neon` runs as `gemini-4-neon-high`). */
const EFFORT = /^-(minimal|low|medium|high|xhigh|max)$/;
const sameNoted = (harness, asked, noted) => noted === asked || (harness === "antigravity" && noted.startsWith(asked) && EFFORT.test(noted.slice(asked.length)));

// How the hub names a model in its usage (crates/proto/src/usage.rs,
// crates/hub/src/usage/price.rs; a test runs the hub's own cases through it).
export const NAMING = {
  prefixes: ["anthropic/", "openai/", "models/", "google/", "vertex_ai/", "bedrock/", "openrouter/", "gemini/"],
  regions: ["us.", "eu.", "apac.", "au.", "jp.", "ca.", "us-gov.", "global."],
  vendors: ["anthropic.", "openai.", "google.", "meta.", "amazon.", "mistral.", "deepseek."],
  suffixes: ["-thinking", "-minimal", "-low", "-medium", "-high", "-xhigh", "-max", "-none", "-fast", "-ultra", "-persistent"],
  tags: ["latest", "preview", "exp", "experimental", "snapshot"],
};
/** Of those suffixes, the ones that may as well be part of another model's own name (`gpt-5.1-codex-max`): only the price book can tell. */
const AMBIGUOUS = ["-thinking", "-max", "-ultra"];
const PLAIN = NAMING.suffixes.filter((s) => !AMBIGUOUS.includes(s));

/** `normalise_model`: no routing prefix, `[1m]`, `@`, `-latest` or date; Claude's versions with dashes. */
function normalised(raw) {
  let name = raw.trim().toLowerCase();
  for (const prefix of NAMING.prefixes) if (name.startsWith(prefix)) name = name.slice(prefix.length);
  name = name
    .replace(/[[@].*$/s, "")
    .replace(/-latest$/, "")
    .replace(/(?<=.)-(\d{8}|\d{4}-\d{2}-\d{2})$/, "");
  if (name.startsWith("claude")) name = name.replaceAll(".", "-");
  return name.replace(/-+$/, "");
}

/** `canonical`: the provider's own id, whatever router or cloud wrote it. */
function canonical(raw) {
  let name = normalised(raw).replaceAll(" ", "-").split("/").at(-1).split(":")[0];
  const region = NAMING.regions.find((r) => name.startsWith(r) && NAMING.vendors.some((v) => name.startsWith(v, r.length)));
  if (region) name = name.slice(region.length);
  const vendor = NAMING.vendors.find((v) => name.startsWith(v));
  if (vendor) name = name.slice(vendor.length);
  if (name.startsWith("claude")) name = name.replace(/-v\d+$/, "");
  return normalised(name);
}

/** The hub's price book: each model it prices, and the other names it knows one by. */
const BOOK = (() => {
  const { models } = JSON.parse(readFileSync(new URL("../../providers/prices.json", import.meta.url), "utf8"));
  return { ids: new Set(models.map((m) => m.id)), aliases: new Map(models.flatMap((m) => (m.aliases ?? []).map((alias) => [normalised(alias), m.id]))) };
})();
const known = (name) => (BOOK.ids.has(name) ? name : BOOK.aliases.get(name));

/** `snapshot_of`: whether a name is a priced model's with a date, a build number or a tag after it, which the hub prices as that model. */
const dated = (text) => /^\d+(-\d+)*$/.test(text) && text.replaceAll("-", "").length >= 4;
const snapshotTag = (rest) => dated(rest) || NAMING.tags.some((tag) => rest === tag || (rest.startsWith(`${tag}-`) && dated(rest.slice(tag.length + 1))));
const isSnapshot = (name) => [...BOOK.ids].some((id) => name.startsWith(`${id}-`) && snapshotTag(name.slice(id.length + 1)));

/**
 * A model's name as the hub's usage keeps it (`Book::resolve`), but for one
 * the hub does not price: that one it keeps as written. Its plain effort and
 * `-fast` name no other model and are left out here; `-max`, `-ultra` and
 * `-thinking` may name one, so they stay, and `acme-x-max` is not `acme-x`.
 */
export function usageName(raw) {
  const written = normalised(raw).split("(")[0].trim();
  const name = canonical(written) || written;
  const found = known(written) ?? known(name);
  if (found) return found;
  let bare = name;
  for (let suffix; (suffix = NAMING.suffixes.find((s) => bare.endsWith(s))); ) {
    bare = bare.slice(0, -suffix.length);
    if (known(bare)) return known(bare);
  }
  if (isSnapshot(bare)) return bare;
  let plain = name;
  for (let suffix; (suffix = PLAIN.find((s) => plain.endsWith(s))); ) plain = plain.slice(0, -suffix.length);
  return plain;
}

/**
 * How long after a turn's first usage is seen the rest of it may come: the
 * gateway writes what it took every 500 ms (`batch_every_ms`,
 * crates/gateway/src/server.rs), and the node may read Antigravity's session
 * file half written, then sleep 30 s (`EVERY`, crates/node/src/run_usage.rs)
 * and take a moment to read them all again. A test holds this above both.
 */
export const settleMs = (harness) => (harness === "antigravity" ? 35_000 : 1000);

/** The models of a turn's usage, looked at (`read`) once more after `settle()`: the first look may hold its first request alone. None seen first: none. */
export async function settledModels(first, read, settle) {
  if (!first?.length) return [];
  await settle();
  return [...new Set([...first, ...(await read())])];
}

/** Where a harness's usage comes from, apart from what Pill asked it to run. */
export const evidenceOf = (harness) => (harness === "antigravity" ? "the harness's own session file" : "the harness's requests, as the gateway took them");

/**
 * Whether a turn ran on the model asked. `used`: the models of the thread's
 * usage (`usage.thread`), the evidence; `noted`: the transcript's, which can
 * only tell against it. `verified` is false where there was no usage to tell
 * by, and `wrong` says which other model it ran.
 */
export function checkModel(harness, asked, { used = [], noted = [] }) {
  const other = used.find((m) => usageName(m) !== usageName(asked)) ?? noted.find((m) => !sameNoted(harness, asked, m));
  if (other) return { verified: false, wrong: `it ran ${other}, not ${asked}` };
  return { verified: used.length > 0, wrong: null };
}

/**
 * What a hub wrote of its own node and gateway ending under it (the lines of
 * crates/hub/src/local.rs and gateway.rs; a test keeps them alike). It starts
 * either again at once, so a run can go on over a crash and pass its turns.
 */
export function crashesIn(output) {
  const out = [];
  for (const line of String(output ?? "").split("\n")) {
    if (line.startsWith("pill-hub: this machine's node exited (")) out.push({ program: "node", said: line });
    else if (line.startsWith("pill-hub: the gateway exited (")) out.push({ program: "gateway", said: line });
    else {
      // Asked to stop, it ends by itself or by that very signal; any other end is a crash, or a stop it did not heed.
      const stopped = line.match(/^pill-hub: this machine's node stopped \((.*)\)$/);
      if (stopped && !/^(exit status: 0|signal: 15\b.*)$/.test(stopped[1])) out.push({ program: "node", said: line });
    }
  }
  return out;
}

/** How a guard's listing came out, in a word or two. */
export function isolationSaid(isolation) {
  if (!isolation) return "NOT CHECKED";
  const cut = isolation.truncated?.length ? `truncated: ${isolation.truncated.join(", ")}` : null;
  if (!isolation.pass) return `FAIL${cut ? ` (${cut})` : ""}`;
  return cut ? `PARTIAL (${cut})` : "PASS";
}

/** Why a harness did not pass. One whose turn never started has no reason of its own: the run stopped before it. */
export const whyFailed = (row) => row?.why ?? (!row ? "it was not run" : row.turn ? "its turn did not pass" : "its turn never started: the run stopped before it");

/**
 * The run's verdict from its report: `why` is every reason it fails, `complete`
 * whether it ran every harness there is. A model that could not be verified
 * fails nothing; it is counted, never said to have been proved.
 */
export function verdict(report, { harnesses, strictIsolation = false }) {
  const why = [];
  if (report.error) why.push(report.error);
  const rows = report.harnesses ?? [];
  for (const harness of harnesses) {
    const row = rows.find((r) => r.harness === harness);
    if (!row?.pass) why.push(`${harness}: ${whyFailed(row)}`);
  }
  for (const c of report.crashes ?? []) why.push(`the ${c.program} crashed: ${c.said}`);
  // Its line in the hub's output is the usual evidence; the hub's own count is a second.
  const starts = report.supervised?.node?.starts ?? 1;
  if (starts > 1 && !(report.crashes ?? []).some((c) => c.program === "node")) why.push(`the hub started its node ${starts} times: ${report.supervised.node.last_exit}`);
  // It outlives its hub, so none there to stop is one that ended by itself (with the hub gone, no line says so) or one
  // that never started: the hub's own count, read while it ran, tells which.
  const gateway = report.gateway_stop;
  if (gateway && !gateway.ok) why.push(`the gateway could not be stopped: ${gateway.error || "no reason given"}`);
  else if (gateway && !gateway.stopped && !(report.crashes ?? []).some((c) => c.program === "gateway")) why.push(gatewayGone(report.supervised?.gateway));
  const exit = report.hub_exit;
  if (!exit) why.push("the hub never ran");
  else if (exit.by_itself) why.push(`the hub stopped by itself: ${said(exit)}`);
  else if (exit.code !== 0) why.push(`the hub did not stop cleanly: ${said(exit)}`);
  if (!Array.isArray(report.leftovers)) why.push(`whether it left processes running is not known: ${report.process_error ?? "they were not looked for"}`);
  else if (report.leftovers.length) why.push(`it left ${report.leftovers.length} process${report.leftovers.length === 1 ? "" : "es"} running`);
  if (!report.isolation) why.push("the real harness homes were not checked");
  else {
    if (!report.isolation.pass) why.push(`${report.isolation.violations?.length ?? 0} changes to the real harness homes`);
    if (strictIsolation && report.isolation.truncated?.length) why.push(`not all of the real harness homes was listed: ${report.isolation.truncated.join(", ")}`);
  }
  return { pass: why.length === 0, complete: ROUTER_HARNESSES.every((h) => harnesses.includes(h)), why };
}
/** Why there was no gateway to stop after the hub, from what the hub said of it (`supervised.gateway`) while it ran. */
function gatewayGone(was) {
  if (typeof was?.starts !== "number") return "no gateway was there to stop after the hub: whether it ever started is not known";
  if (was.starts === 0 && was.pid == null) return `the gateway never started: ${was.last_exit ?? "the hub had started none by the time it was stopped"}`;
  return "the gateway ended by itself: none was there to stop after the hub";
}
const said = ({ code, signal, error }) => error ?? (signal ? `signal ${signal}` : `exit ${code}`);

/** A turn's verdict from how the hub says it ended and what it replied. */
export function judgeTurn({ ended, reply, actions = [] }) {
  if (!ended) return { pass: false, why: "the turn did not end in time" };
  if (ended.how !== "completed") return { pass: false, why: `the turn ended ${ended.how ?? "with no outcome"}${ended.reason ? `: ${ended.reason}` : ""}` };
  if (!String(reply ?? "").trim()) return { pass: false, why: "the turn completed with no reply" };
  if (!saidHi(reply)) return { pass: false, why: "the reply is not HI" };
  if (actions.length) return { pass: false, why: `it called ${actions.length} tool${actions.length === 1 ? "" : "s"}` };
  return { pass: true, why: null };
}
