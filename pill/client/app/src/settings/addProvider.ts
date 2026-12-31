// Adding an API provider for one harness, or for none in particular: which providers are offered, which formats each may
// speak there, what it starts with and the name it is given. Read off what the harness speaks and whose models it runs,
// never off a preset's own list of harnesses, so an older hub's list is offered right too. Pure: the node tests read it.

import type { Row } from "@pill/sync";
import { wireName } from "./authModel";
import type { ApiPresetInfo, ApiWire } from "./authModel";
import { speaks } from "./harnessAuth";
import { modelFamily } from "../thread/modelFamily";
import { runsOnProvider } from "../thread/modelHarnesses";

/** The harness a provider is added for: its card or page names it, so the form never asks. */
export interface ForHarness {
  id: string;
  label: string;
}

/** What was added: the name it is kept under, and whether its model was named by hand, as it lists none. */
export interface Added {
  provider: string;
  named: boolean;
}

/** Where each format is asked, shown beside its name; a custom provider's choices in this order. */
const PATHS: Readonly<Record<ApiWire, string>> = { openai_compatible: "/v1/responses", anthropic: "/v1/messages", gemini: "/v1beta/models" };
export const wirePath = (wire: ApiWire): string => PATHS[wire];

/** The formats a provider may be added in: its own (any, for a custom one), held to those the harness speaks. */
export function wiresOf(preset: ApiPresetInfo, harness?: string): ApiWire[] {
  const own = preset.preset === "custom" ? (Object.keys(PATHS) as ApiWire[]) : preset.wires.map((w) => w.wire);
  return harness === undefined ? own : own.filter((w) => speaks(harness, w));
}

/** The models a preset starts with in a format, less those of a maker the harness may not run. */
export function startsWith(preset: ApiPresetInfo, wire: ApiWire, harness?: string): string[] {
  return preset.models.filter((m) => m.wire === wire && (harness === undefined || runsOnProvider(harness, modelFamily(m.id)))).map((m) => m.id);
}

/** A maker's own API: it serves that maker's models alone, so a harness of another maker's has no use for it. */
const MAKERS: readonly string[] = ["anthropic", "openai", "meta"];

/** The providers offered: each that shares a format with the harness and, a maker's own, a model it may run. */
export function presetsFor(presets: readonly ApiPresetInfo[], harness?: string): ApiPresetInfo[] {
  if (harness === undefined) return [...presets];
  return presets.filter((p) => {
    const wires = wiresOf(p, harness);
    return wires.length > 0 && (!MAKERS.includes(p.preset) || wires.some((w) => startsWith(p, w, harness).length > 0));
  });
}

/** A name no account has yet: `OpenRouter`, else `OpenRouter 2`. */
export function freeName(label: string, accounts: readonly Row[]): string {
  const taken = new Set(accounts.map((a) => String(a.name ?? "").trim().toLowerCase()));
  for (let n = 1; ; n++) {
    const name = n === 1 ? label : `${label} ${n}`;
    if (!taken.has(name.toLowerCase())) return name;
  }
}

/** An address without its scheme: `openrouter.ai/api`. */
export const bareAddress = (url: unknown): string => String(url ?? "").replace(/^https?:\/\//, "").replace(/\/+$/, "");
/** Its host alone, with its port, as a list says where a provider is. */
export function hostOf(url: unknown): string {
  try {
    return new URL(String(url ?? "")).host;
  } catch {
    return bareAddress(url).split("/")[0]!;
  }
}
/** Where a custom provider is and the format it speaks; nothing for a preset, whose name says both. */
export function customWhere(a: Row): string[] {
  const api = a.api as Row | undefined;
  return api?.preset === "custom" ? [hostOf(a.address), wireName(api.wire)].filter(Boolean) : [];
}
