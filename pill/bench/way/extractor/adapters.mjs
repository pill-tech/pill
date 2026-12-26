// WayBench's fact extractor, part 5: model adapters. An adapter is
// `{ id, family, async complete(prompt) -> text }`; the extractor never
// knows which provider is behind one. Three ship:
//
// - `chatAdapter`: any OpenAI-compatible `/v1/chat/completions` endpoint;
//   pill-router by default (`http://127.0.0.1:8317`), which routes every
//   panel model whatever its family.
// - `anthropicAdapter`: Anthropic's `/v1/messages`, for a BYO key.
// - `mockAdapter`: a function of the prompt, for tests and offline runs.
//
// `panelFromEnv()` builds the panel a run uses:
//
//   PILL_BENCH_EXTRACTOR          router (default) | byo | off
//   PILL_BENCH_EXTRACTOR_MODELS   comma-separated `model` or `model@family` (default: DEFAULT_PANEL)
//
//   router: every model through pill-router (or any one compatible gateway)
//     PILL_BENCH_EXTRACTOR_URL      the gateway (default: PILL_HIVE_BENCH_ROUTER, else pill-router's)
//     PILL_BENCH_EXTRACTOR_KEY      the gateway's own key, if it has one
//
//   byo: each model straight to its own provider, with that provider's key
//     PILL_BENCH_EXTRACTOR_KEY_<FAMILY>   ANTHROPIC, OPENAI or GOOGLE: the key for that family's models
//     PILL_BENCH_EXTRACTOR_URL_<FAMILY>   optional: another endpoint for that family
//     or PILL_BENCH_EXTRACTOR_KEY with PILL_BENCH_EXTRACTOR_URL: one gateway you name, serving every model
//
// A key is only ever sent to the host it was given for: a BYO key goes to
// its own family's provider (or the endpoint named beside it), never to
// pill-router. A panel a BYO setup cannot serve is refused before any
// request. Keys stay in this process, in the request's auth header only, and
// errors never echo them. Every configuration error is the bench's
// (`infra: true`), never a trial's failure.

import { DEFAULT_PANEL, withDefaults } from "./prompt.mjs";

export const DEFAULT_EXTRACTOR_URL = process.env.PILL_HIVE_BENCH_ROUTER || "http://127.0.0.1:8317";

/** An adapter's error: marked infrastructure (the bench's, not the agent's), with the key scrubbed. */
function adapterError(what, detail, key) {
  let msg = `${what}: ${String(detail ?? "").slice(0, 300)}`;
  if (key) msg = msg.split(key).join("<key>");
  const err = new Error(msg);
  err.infra = true;
  return err;
}

const timeoutSignal = (ms) => AbortSignal.timeout(ms);

/** A configuration error of the extractor: the bench's, never a trial's. */
export function configError(message) {
  const err = new Error(message);
  err.infra = true;
  return err;
}

/**
 * An OpenAI-compatible chat adapter (pill-router, or any compatible
 * endpoint at `url` + `path`). JSON is asked for in the prompt; the
 * `response_format` switch is sent only to families known to take it (never
 * to an Anthropic model, routed or not). No `temperature` is sent: the
 * panel's models refuse one through pill-router (HTTP 400), and the panel's
 * majority vote, not sampling, is what keeps the facts stable.
 */
export function chatAdapter({ model, family = "unknown", url = DEFAULT_EXTRACTOR_URL, path = "/v1/chat/completions", key = null, timeoutMs = 120_000, fetchImpl = fetch } = {}) {
  const jsonMode = family === "openai" || family === "google";
  return {
    id: model,
    family,
    async complete(prompt) {
      let res;
      try {
        res = await fetchImpl(`${url.replace(/\/$/, "")}${path}`, {
          method: "POST",
          headers: { "content-type": "application/json", ...(key ? { authorization: `Bearer ${key}` } : {}) },
          body: JSON.stringify({ model, messages: [{ role: "user", content: prompt }], ...(jsonMode ? { response_format: { type: "json_object" } } : {}) }),
          signal: timeoutSignal(timeoutMs),
        });
      } catch (e) {
        throw adapterError(`extractor ${model}`, e?.message ?? e, key);
      }
      const text = await res.text();
      if (!res.ok) throw adapterError(`extractor ${model} answered ${res.status}`, text, key);
      try {
        const body = JSON.parse(text);
        return body?.choices?.[0]?.message?.content ?? "";
      } catch {
        throw adapterError(`extractor ${model} answered no JSON`, text, key);
      }
    },
  };
}

/** Anthropic's Messages API, for a BYO key. */
export function anthropicAdapter({ model, key, url = "https://api.anthropic.com", timeoutMs = 120_000, fetchImpl = fetch } = {}) {
  return {
    id: model,
    family: "anthropic",
    async complete(prompt) {
      let res;
      try {
        res = await fetchImpl(`${url.replace(/\/$/, "")}/v1/messages`, {
          method: "POST",
          headers: { "content-type": "application/json", "x-api-key": key, "anthropic-version": "2023-06-01" },
          body: JSON.stringify({ model, max_tokens: 1024, messages: [{ role: "user", content: prompt }] }),
          signal: timeoutSignal(timeoutMs),
        });
      } catch (e) {
        throw adapterError(`extractor ${model}`, e?.message ?? e, key);
      }
      const text = await res.text();
      if (!res.ok) throw adapterError(`extractor ${model} answered ${res.status}`, text, key);
      try {
        const body = JSON.parse(text);
        return (body?.content ?? []).filter((c) => c.type === "text").map((c) => c.text).join("");
      } catch {
        throw adapterError(`extractor ${model} answered no JSON`, text, key);
      }
    },
  };
}

/**
 * A mock adapter: `respond(prompt, parsed)` answers facts (an object: those
 * it leaves out at their defaults, so every key is said, as the prompt asks
 * of a model) or text; `parsed` holds the member, request and reply cut back out of the
 * prompt, so a mock can answer by reply.
 */
export function mockAdapter({ id = "mock", family = "mock", respond }) {
  return {
    id,
    family,
    calls: 0,
    async complete(prompt) {
      this.calls++;
      const out = await respond(prompt, parsePrompt(prompt));
      return typeof out === "string" ? out : JSON.stringify(withDefaults(out));
    },
  };
}

/** The history, member, request and reply a built prompt holds (mocks answer by them). */
export function parsePrompt(prompt) {
  const grab = (tag) => {
    const m = String(prompt).match(new RegExp(`<${tag}>\\n([\\s\\S]*?)\\n</${tag}>`));
    return m ? m[1] : "";
  };
  return { history: grab("history"), member: grab("member"), request: grab("request"), reply: grab("reply") };
}

/** `model` or `model@family` entries, as PILL_BENCH_EXTRACTOR_MODELS lists them. */
export function parsePanel(spec) {
  if (!spec) return DEFAULT_PANEL.map((m) => ({ ...m }));
  return String(spec)
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean)
    .map((s) => {
      const [id, family = "unknown"] = s.split("@");
      return { id, family };
    });
}

/**
 * Each family's own provider, for a BYO key: where its models are served
 * and how (Google's OpenAI-compatible endpoint takes chat completions).
 */
export const BYO_PROVIDERS = {
  anthropic: { url: "https://api.anthropic.com", make: (m, key, url, fetchImpl) => anthropicAdapter({ model: m.id, key, url, fetchImpl }) },
  openai: { url: "https://api.openai.com", make: (m, key, url, fetchImpl) => chatAdapter({ model: m.id, family: "openai", url, key, fetchImpl }) },
  google: { url: "https://generativelanguage.googleapis.com/v1beta/openai", make: (m, key, url, fetchImpl) => chatAdapter({ model: m.id, family: "google", url, path: "/chat/completions", key, fetchImpl }) },
};

/**
 * The panel of adapters the environment names (see the top of this file);
 * null when the extractor is off. Throws an infrastructure error (`infra`)
 * for any setup it cannot serve safely.
 */
export function panelFromEnv(env = process.env, { fetchImpl = fetch } = {}) {
  const mode = (env.PILL_BENCH_EXTRACTOR || "router").toLowerCase();
  if (mode === "off") return null;
  const panel = parsePanel(env.PILL_BENCH_EXTRACTOR_MODELS);
  if (mode === "router") return panel.map((m) => chatAdapter({ model: m.id, family: m.family, url: env.PILL_BENCH_EXTRACTOR_URL || env.PILL_HIVE_BENCH_ROUTER || DEFAULT_EXTRACTOR_URL, key: env.PILL_BENCH_EXTRACTOR_KEY || null, fetchImpl }));
  if (mode === "byo") {
    // One gateway the person names, with its key: every model goes there, and only there.
    if (env.PILL_BENCH_EXTRACTOR_KEY || env.PILL_BENCH_EXTRACTOR_URL) {
      if (!env.PILL_BENCH_EXTRACTOR_KEY || !env.PILL_BENCH_EXTRACTOR_URL) throw configError("PILL_BENCH_EXTRACTOR=byo: PILL_BENCH_EXTRACTOR_KEY and PILL_BENCH_EXTRACTOR_URL go together (one gateway serving every model); for each provider's own key use PILL_BENCH_EXTRACTOR_KEY_<FAMILY>");
      return panel.map((m) => chatAdapter({ model: m.id, family: m.family, url: env.PILL_BENCH_EXTRACTOR_URL, key: env.PILL_BENCH_EXTRACTOR_KEY, fetchImpl }));
    }
    const missing = [];
    const out = panel.map((m) => {
      const fam = String(m.family).toLowerCase();
      const provider = BYO_PROVIDERS[fam];
      const key = env[`PILL_BENCH_EXTRACTOR_KEY_${fam.toUpperCase()}`];
      if (!provider || !key) {
        missing.push(`${m.id} (${m.family}): ${provider ? `set PILL_BENCH_EXTRACTOR_KEY_${fam.toUpperCase()}` : "no known provider for this family"}`);
        return null;
      }
      return provider.make(m, key, env[`PILL_BENCH_EXTRACTOR_URL_${fam.toUpperCase()}`] || provider.url, fetchImpl);
    });
    if (missing.length) throw configError(`PILL_BENCH_EXTRACTOR=byo cannot serve this panel with the keys given: ${missing.join("; ")}`);
    return out;
  }
  throw configError(`PILL_BENCH_EXTRACTOR is router, byo or off: ${mode}`);
}
