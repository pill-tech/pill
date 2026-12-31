// An API provider and models.dev on this machine, for the tests and pictures of adding one (provider-picker-shots.mjs).
// The provider answers by its base URL's first part:
//
//   /big      240 models, ids alone          /forty    40 models        /nolist   no list; answers any model asked
//   /deny     the key turned down (401)      /slow     its list after 6 s
//   /four     400 models                          /long     460, one in seven of them a long id
//   /hang     listed as the key is tried, then never again              /fail     then an error
//
// Nothing here reaches past this machine, and no key is kept.

import { createServer } from "node:http";

const KNOWN = [
  ["anthropic", "claude-opus-5-6", "Claude Opus 5.6", 200_000, true, true, true],
  ["anthropic", "claude-sonnet-5-6", "Claude Sonnet 5.6", 200_000, true, true, true],
  ["anthropic", "claude-haiku-5-5", "Claude Haiku 5.5", 200_000, true, false, true],
  ["openai", "gpt-6-sol", "GPT-6 Sol", 400_000, true, true, true],
  ["openai", "gpt-6-luna", "GPT-6 Luna", 400_000, true, true, false],
  ["moonshotai", "kimi-k3", "Kimi K3", 262_144, true, true, false],
  ["zai", "glm-6", "GLM 6", 200_000, true, true, false],
  ["deepseek", "deepseek-v4", "DeepSeek V4", 128_000, true, true, false],
  ["meta", "llama-4-70b", "Llama 4 70B", 128_000, true, false, false],
  ["meta", "llama-4-70b-instruct", "Llama 4 70B Instruct", 128_000, true, false, false],
  ["meta", "llama-4-scout", "Llama 4 Scout", 10_000_000, true, false, true],
  ["alibaba", "qwen4-coder", "Qwen4 Coder", 256_000, true, false, false],
];
/** What the big provider lists: eight models.dev knows, the rest ids it does not. */
const LISTED = KNOWN.filter(([, id]) => !id.startsWith("llama")).map(([, id]) => id);
const FAMILIES = ["atlas", "birch", "cobalt", "delta", "ember", "falcon", "garnet", "harbor", "indigo", "juniper"];
export const many = (n) => [...LISTED, ...Array.from({ length: n - LISTED.length }, (_, i) => `${FAMILIES[i % FAMILIES.length]}-${1 + Math.floor(i / FAMILIES.length)}-chat`)];

/** As long as OpenRouter's list, its rows of more than one height: a long id wraps on a phone. */
export const long = (n = 460) => many(n).map((id, i) => (i % 7 === 3 ? `${id}-instruct-extended-context-preview-2026-12-01-experimental` : id));

const listen = (server) => new Promise((done) => server.listen(0, "127.0.0.1", () => done(`http://127.0.0.1:${server.address().port}`)));

/** A pill-router on this machine that serves `ids` (40 models) by API key. */
export async function routerStandIn(ids = many(40)) {
  const models = ids.map((id) => ({ id, wires: ["openai_responses", "openai_chat", "anthropic"], recommended_harnesses: ["pi"], http_tools_supported: true, available: true, tier_kinds: ["api"], input: { modalities: ["text"], tiers: [{ kind: "api", provider: "api" }] }, efforts: [] }));
  const server = createServer((req, res) => {
    const known = req.url === "/v1/capabilities";
    res.writeHead(known ? 200 : 404, { "content-type": "application/json" }).end(known ? JSON.stringify({ service: "pill-router", version: "0.4.0", auth: { data_plane_protected: false }, grant_brokers: { antigravity: { available: false } }, models }) : "{}");
  });
  return { url: await listen(server), close: () => (server.closeAllConnections?.(), server.close()) };
}

/** `{ url(mode), dev, searched, close }`: a base URL for a mode, models.dev's address, and what it was asked. */
export async function standIns() {
  const tried = new Map();
  const provider = createServer((req, res) => {
    const say = (status, body) => res.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify(body));
    const [, mode, ...rest] = req.url.split("?")[0].split("/");
    const list = (ids) => say(200, { object: "list", data: ids.map((id) => ({ id, object: "model" })) });
    if (mode === "deny") return say(401, { error: { message: "invalid api key" } });
    if (req.method === "POST") return req.resume().on("end", () => say(200, { id: "r", object: "response", status: "completed", output: [] }));
    if (mode === "nolist" || rest.at(-1) !== "models") return say(404, { error: { message: "not found" } });
    const n = (tried.get(mode) ?? 0) + 1;
    tried.set(mode, n);
    if (mode === "forty") return list(many(40));
    if (mode === "four") return list(many(400));
    if (mode === "long") return list(long());
    if (mode === "slow") return void setTimeout(() => list(many(12)), 6000);
    if (n > 1 && mode === "hang") return undefined;
    if (n > 1 && mode === "fail") return say(500, { error: { message: "down" } });
    return list(many(240));
  });
  const searched = [];
  const catalog = {};
  for (const [maker, id, name, context, tools, reasoning, vision] of KNOWN)
    (catalog[maker] ??= { id: maker, models: {} }).models[id] = { id, name, tool_call: tools, reasoning, modalities: { input: vision ? ["text", "image"] : ["text"] }, limit: { context } };
  const dev = createServer((req, res) => {
    searched.push(req.url);
    res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify(catalog));
  });
  const [at, devAt] = [await listen(provider), await listen(dev)];
  return {
    url: (mode) => (tried.delete(mode), `${at}/${mode}`),
    dev: `${devAt}/api.json`,
    searched,
    close: () => {
      for (const s of [provider, dev]) s.closeAllConnections?.(), s.close();
    },
  };
}
