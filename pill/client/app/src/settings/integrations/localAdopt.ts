// Settings → Integrations, "Use existing sign-in on Studio": a built-in's own CLI or app already signed in on the machine
// chosen. The pure half: which integrations have one, when the sheet may look, what it says of what it found, and the
// look itself (one at a time, the last machine chosen the only one that counts). `LocalAdoptPanel.tsx` draws it.
//
// The sheet asks only where the hub offers it (`feat:local_signin_adopt`) and the machine says it can
// (`local_signin_adopt` in the catalog's word on each machine): anywhere else nothing is sent and nothing is drawn. A
// look reads and keeps nothing; the sign-in is used only by the member's press.

import type { ProfileRow, RawWay } from "./types";

/** What the hub says of a look (`integration.local_signin_detect`). Never a secret, nor a path. */
export interface LocalSigninSaid {
  found?: boolean;
  source_label?: string;
  account_hint?: string;
  provider_hint?: string;
  detail?: string;
}

/** A sign-in found on a machine, as the sheet keeps it. */
export interface LocalSignin {
  /** The machine it is on: one found on another never stands for it. */
  node: string;
  /** Whose it is: "GitHub CLI". */
  label: string;
  /** The account, where the CLI names one. */
  account: string;
  /** The way in a profile made from it signs in with; "" for an integration's only one. */
  way: string;
  /** What more is known: `temporary`, `running`, `installed`, `set_up`. */
  detail: string;
  /** A press uses it. Dia's is said alone: macOS's own permission signs it in. */
  adopts: boolean;
}

interface Source {
  source: string;
  /** The way in it makes a profile of, where that is not the one a pasted token goes in. */
  way?: string;
  /** Looked for and said, never used by a press. */
  readinessOnly?: true;
  /** Nothing is copied: the machine's own service answers. */
  uncopied?: true;
}

/** The built-ins looked for, by id, as the hub and its machines name each one's own (`LocalSigninSource`). */
export const ADOPT_SOURCES: Readonly<Record<string, Source>> = {
  aws: { source: "aws_local_config" },
  github: { source: "github_local_config" },
  cloudflare: { source: "cloudflare_local_config", way: "oauth" },
  gcp: { source: "gcp_local_config" },
  vercel: { source: "vercel_local_config" },
  flyctl: { source: "flyctl_local_config" },
  railway: { source: "railway_local_config" },
  netlify: { source: "netlify_local_config" },
  heroku: { source: "heroku_local_config" },
  planetscale: { source: "planetscale_local_config" },
  tailscale: { source: "tailscale_local_daemon", uncopied: true },
  dia: { source: "dia_local_app", readinessOnly: true, uncopied: true },
};

const sourceOf = (id: string): Source | undefined => (Object.hasOwn(ADOPT_SOURCES, id) ? ADOPT_SOURCES[id] : undefined);

export interface LookAsked {
  integration: string;
  /** The hub offers it (`feat:local_signin_adopt`). */
  offered: boolean;
  /** What the catalog says the machine can do. */
  machine: { local_signin_adopt?: boolean; online?: boolean } | undefined;
  /** The profile signed in again, and the way it signs in. */
  again?: Pick<ProfileRow, "fields">;
  ownWay?: string;
  /** The way a pasted token goes in, where the integration has several (`auth.legacy_provider`). */
  legacyWay?: string;
}

/**
 * Whether the sheet may look on the machine chosen. Never for a profile that signs in another way, or that keeps values
 * of its own (a key's ID, an organization): the hub refuses those, so none is offered.
 */
export function mayLook(o: LookAsked): boolean {
  const s = sourceOf(o.integration);
  if (!s || !o.offered || o.machine?.local_signin_adopt !== true || o.machine.online === false) return false;
  if (!o.again) return true;
  const way = s.way ?? o.legacyWay;
  return !s.readinessOnly && (!way || way === o.ownWay) && Object.keys(o.again.fields ?? {}).length === 0;
}

/** An account's name as it is shown: one line, at most 80 characters, an address kept whole; "" for a token or a path. */
export function adoptAccount(said: unknown): string {
  // eslint-disable-next-line no-control-regex
  const one = (typeof said === "string" ? said : "").replace(/[\u0000-\u001f\u007f-\u009f\u200b-\u200f\u202a-\u202e\u2060-\u2069\ufeff]/g, " ").replace(/\s+/g, " ").trim();
  if (!one || one.length > 80 || /[/\\]/.test(one)) return "";
  const address = /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(one);
  return address || !(/^eyJ/.test(one) || (!one.includes(" ") && (one.split(".").length >= 3 || one.length > 40))) ? one : "";
}

/** What a look found on `node`, or null where it found nothing the sheet can offer. */
export function foundOn(integration: string, node: string, said: LocalSigninSaid | undefined): LocalSignin | null {
  const s = sourceOf(integration);
  if (!s || said?.found !== true || !said.source_label) return null;
  return { node, label: said.source_label, account: adoptAccount(said.account_hint), way: said.provider_hint ?? "", detail: said.detail ?? "", adopts: !s.readinessOnly };
}

const STATE: Readonly<Record<string, string>> = { running: "Running", installed: "Installed", set_up: "Set up" };

/** What the panel says under its name (`adoptTitle`), as facts: whose it is, how it signs in and where the copy is kept. */
export function adoptFacts(integration: string, f: LocalSignin, o: { machine: string; way?: Pick<RawWay, "name"> }): { k: string; v: string }[] {
  const state = Object.hasOwn(STATE, f.detail) ? STATE[f.detail]! : "";
  return [
    { k: "Source", v: f.label },
    ...(f.account ? [{ k: "Account", v: f.account }] : []),
    ...(f.way && o.way?.name ? [{ k: "Sign-in", v: o.way.name }] : []),
    ...(f.detail === "temporary" ? [{ k: "Keys", v: "Temporary" }] : []),
    ...(state ? [{ k: "Status", v: state }] : []),
    ...(sourceOf(integration)?.uncopied ? [] : [{ k: "Stored", v: `Isolated on ${o.machine}` }]),
  ];
}

/** The panel's name: the machine it was found on. */
export const adoptTitle = (machine: string): string => `Found on ${machine}`;

/** The press's words; `missed`, after one that was not used: the same press again, once it is renewed on the machine. */
export const adoptLabel = (machine: string, missed = false): string => (missed ? "Check again" : `Use existing sign-in on ${machine}`);

/** A new press's own name: 32 random hex digits (`randomUUID` is missing over plain http). */
export const attemptId = (): string => [...globalThis.crypto.getRandomValues(new Uint8Array(16))].map((b) => b.toString(16).padStart(2, "0")).join("");

/**
 * Looks, one machine at a time: asked of another (or of none, ""), what the last found is let go at once and an answer
 * still on its way for it is dropped. A look that fails, or finds nothing, says nothing.
 */
export function looks(d: { detect: (node: string) => Promise<{ ok: true; output: LocalSigninSaid } | { ok: false; reason: string }>; integration: string; show: (found: LocalSignin | null) => void }): { look: (node: string) => Promise<void>; stop: () => void } {
  let turn = 0;
  return {
    look: async (node) => {
      const my = ++turn;
      d.show(null);
      if (!node) return;
      const a = await d.detect(node).catch(() => null);
      if (my !== turn || !a?.ok) return;
      d.show(foundOn(d.integration, node, a.output));
    },
    stop: () => void turn++,
  };
}
