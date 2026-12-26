// OpenCode and Pi on several sources at once, for the tests and pictures of them (multi-source-live.test.mjs,
// multi-source-shots.mjs): a pill-router on this machine, and a workspace where one model runs on three sources.

import { createServer } from "node:http";

const J = JSON.stringify;
export const SONNET = "claude-sonnet-4-6";
/** As the picker says it. */
export const SONNET_WORDS = "Claude Sonnet 4.6";

const tiers = (...kinds) => kinds;
const routed = (id, kinds, more = {}) => ({ id, wires: ["openai_responses", "openai_chat", "anthropic"], recommended_harnesses: ["opencode", "pi", ...(id.startsWith("claude") ? ["claude-code"] : id.startsWith("gpt") ? ["codex"] : [])], http_tools_supported: true, available: true, tier_kinds: kinds, input: { modalities: ["text", "image"], tiers: kinds.map((kind) => ({ kind, provider: kind })) }, efforts: ["low", "medium", "high"], ...more });
export const ROUTED = [
  routed(SONNET, tiers("subscription", "api")),
  routed("claude-opus-5-5", tiers("subscription")),
  routed("gpt-6-sol", tiers("subscription")),
  routed("gpt-6-terra", tiers("subscription", "api")),
  routed("kimi-k2.5", tiers("api")),
  routed("glm-5.3", tiers("api"), { input: { modalities: ["text"], tiers: [{ kind: "api", provider: "api" }] } }),
  routed("deepseek-v4", tiers("api"), { available: false }),
  routed("qwen3.5-coder", tiers("api"), { efforts: [] }),
];
/** A pill-router that answers what it serves: `{ url, close }`. */
export const startRouter = () =>
  new Promise((done) => {
    const caps = { service: "pill-router", version: "0.4.0", auth: { data_plane_protected: false }, grant_brokers: { antigravity: { available: false } }, models: ROUTED };
    const server = createServer((req, res) => {
      res.writeHead(req.url === "/v1/capabilities" ? 200 : 404, { "content-type": "application/json" });
      res.end(req.url === "/v1/capabilities" ? J(caps) : "{}");
    });
    server.listen(0, "127.0.0.1", () => done({ url: `http://127.0.0.1:${server.address().port}`, close: () => server.close() }));
  });

/** OpenCode on every source it has, as `harness.set_sources` takes them. */
export const FULL = { harness: "opencode", account: true, pill_router: true, providers: ["OpenRouter", "Acme Router"] };

/**
 * OpenCode on all of `FULL` and Pi on two, by the hub's own commands. `cmd(name, args)` and `rows(kind)` go to the hub;
 * `synced(ok)` waits until `ok()`.
 */
export async function seedSources({ cmd, rows, synced, url }) {
  for (const name of ["opencode", "pi"]) cmd("harness.add", { name, version: "1" });
  cmd("account.turn_on", { account: "OpenRouter" });
  const listed = [
    [SONNET, "anthropic/claude-sonnet-4.6", true, { supports_tools: true, supports_reasoning: true, supports_vision: true, context_window: 200_000 }],
    ["kimi-k2.5", "moonshotai/kimi-k2.5", true, { supports_tools: true, supports_reasoning: true, context_window: 262_144 }],
    ["mistral-large-4", "mistralai/mistral-large-4", false, { supports_tools: true, context_window: 128_000 }],
    ["llama-5-maverick", "meta-llama/llama-5-maverick", false, { supports_vision: true, context_window: 1_000_000 }],
    ["qwen3.5-coder", "qwen/qwen3.5-coder", false, { supports_tools: true, context_window: 256_000 }],
  ];
  for (const [model, id, enabled, caps] of listed) cmd("account.set_model", { account: "OpenRouter", model, id, enabled, caps });
  cmd("api_provider.add", { name: "Acme Router", preset: "custom", base_url: "https://router.example/v1", wire: "openai_compatible", models: { "acme-large": "acme-large" }, harnesses: [], verify: false, key: "demo-acme-router" });
  cmd("pill_router.connect", { url });
  await synced(() => Object.keys(rows("workspace")[0]?.pill_router?.models ?? {}).length === ROUTED.length);
  cmd("harness.set_sources", FULL);
  cmd("harness.set_sources", { harness: "pi", pill_router: true, providers: ["OpenRouter"] });
  cmd("harness.set_auth", { harness: "claude-code", mode: "account" });
}
