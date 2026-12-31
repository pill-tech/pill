// A web deploy's two owner actions on its card (NI-W1), each the hub's own command, never recorded or kept for a replay
// (`client/sync/src/disk.ts` KEPT_OFF): Promote to Prod raises the hub's pre-flight ask in Inbox (the promotion runs on
// the member's yes there, never from here), and Roll back runs the rollback to the previous healthy deploy now.

import { hasFeature } from "../../features";
import { HUB_SAYS } from "../../shell/refusals";
import { send, status } from "../../sync";
import "../../i18n/catalogs/en/deliverables";
import { t } from "../../i18n/t";

export const PROMOTE_ASK_COMMAND = "integration.web_deploy_promote_ask";
export const ROLLBACK_COMMAND = "integration.web_deploy_rollback";

/** What a hub says it takes both commands with (`client/sync/src/frames.ts` WEB_DEPLOY_ACTIONS). */
export const WEB_DEPLOY_ACTIONS_FEATURE = "web_deploy_actions";

/**
 * Whether the hub on the line takes the two actions and offers web deploys as a product feature (`web_deploy_release`),
 * told again as the line welcomes: never on an older hub, one whose release keeps the feature hidden, nor before a
 * welcome.
 */
export function hubSupportsWebDeployActions(): boolean {
  const f = status()?.features;
  return Array.isArray(f) && f.includes(WEB_DEPLOY_ACTIONS_FEATURE) && hasFeature("web_deploy_release");
}

/** What a command said: its output, or the hub's reason it refused (empty when the line dropped). */
export type WebDeployAnswer<T> = { ok: true; output: T } | { ok: false; reason: string };

/** The pre-flight ask raised for a promotion (a new one, or the one still open for this deploy). */
export interface PromoteRaised {
  kind?: "raised";
  ask?: { id?: string; project?: string | null };
}

/** The revision a rollback committed. */
export interface RolledBack {
  kind?: "deliverable";
  deliverable?: { op?: "revision"; deliverable?: string; revision?: string; seq?: number; state?: string; head_revision?: string };
}

async function call<T>(name: string, args: Record<string, unknown>): Promise<WebDeployAnswer<T>> {
  try {
    const a = await send(name, args).answer;
    if (!a.ok) {
      const reason = (a as { reason?: unknown }).reason;
      return { ok: false, reason: typeof reason === "string" ? reason : "" };
    }
    return { ok: true, output: ((a as { output?: unknown }).output ?? {}) as T };
  } catch {
    return { ok: false, reason: "" };
  }
}

/** The revision named, when there is one: a card on its head may not know its revision's id yet. */
const target = (a: { deliverable: string; revision?: string | null }) => ({ deliverable: a.deliverable, ...(a.revision ? { revision: a.revision } : {}) });

/** Raises the hub's `Promote preview to Production` ask for this deploy (`integration.web_deploy_promote_ask`). */
export const promoteWebDeploy = (a: { deliverable: string; revision?: string | null }) => call<PromoteRaised>(PROMOTE_ASK_COMMAND, target(a));

/** Rolls production back to the previous healthy deploy (`integration.web_deploy_rollback`). */
export const rollbackWebDeploy = (a: { deliverable: string; revision?: string | null }) => call<RolledBack>(ROLLBACK_COMMAND, target(a));

/** The ask's id a promotion raised, or null when the answer named none. */
export function raisedAskId(out: PromoteRaised | null | undefined): string | null {
  const id = out?.ask?.id;
  return typeof id === "string" && /^ask_[0-9A-HJKMNP-TV-Z]{26}$/.test(id) ? id : null;
}

/** A command that did not come through: its few words for the chip, and the hub's own reason (the chip's title). */
export type Fault = { word: string; reason: string };

/** What the hub puts before the reason of a rollback not run, after its own (`HUB_SAYS`). */
const NOT_RUN = /^the rollback did not go through: /;

/**
 * The hub's refusals, each by the words it begins with: `hub`, as `crates/hub/src/integrations` writes it (`{…}` what it
 * fills in), and the chip's few words, given the provider's name. Held to that source by
 * test/web-deploy-release-card.test.mjs. Matched whole from their start, so a provider's own words, which come after the
 * hub's (`Vercel refused the rollback: …`), are never read as one.
 */
export const HUB_FAULTS: readonly { hub: string; word: (provider: string) => string }[] = [
  { hub: "the rollback may have run, check {said}: {why}", word: (provider) => t("deliverables.fault.unconfirmed", { provider }) },
  { hub: "Production rolled back, but the card was not updated: {error}", word: () => t("deliverables.fault.notUpdated") },
  { hub: "{} is not connected", word: (provider) => t("deliverables.fault.notConnected", { provider }) },
  { hub: "{} is turned off in Settings, Integrations", word: (provider) => t("deliverables.fault.turnedOff", { provider }) },
  { hub: "the {} profile `{slug}` this deploy ran as is gone", word: (provider) => t("deliverables.fault.accountMissing", { provider }) },
  { hub: "no machine keeps this account", word: (provider) => t("deliverables.fault.accountMissing", { provider }) },
  { hub: "{} is away", word: () => t("deliverables.fault.machineAway") },
  { hub: "that deploy is no longer the newest", word: () => t("deliverables.fault.newer") },
  { hub: "that deploy is on Production already", word: () => t("deliverables.fault.onProd") },
  { hub: "a promotion of this deploy's app is still building", word: () => t("deliverables.fault.building") },
  { hub: "only a ready preview goes to Production", word: () => t("deliverables.fault.notReady") },
  { hub: "only a ready Production deploy rolls back", word: () => t("deliverables.fault.notReady") },
  { hub: "{} deploys are not {what} from Pill yet", word: (provider) => t("deliverables.fault.unsupported", { provider }) },
  { hub: "an integration's setup is the owner's alone", word: () => t("deliverables.fault.ownerOnly") },
  { hub: "the hub is still starting", word: () => t("deliverables.fault.hubStarting") },
];

/** A refusal's words as they begin: what the hub fills in is short, and never a sentence of its own. */
const begins = (hub: string): RegExp =>
  new RegExp(
    `^${hub
      .split(/\{[^}]*\}/)
      .map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"))
      .join("[^:;]{1,80}?")}`,
  );
const FAULTS = HUB_FAULTS.map((f) => ({ says: begins(f.hub), word: f.word }));

/**
 * The hub's reason in a few words. What became of Production is told apart, never folded into "failed": a rollback that
 * may have run, one that ran though its card was not kept, and a line that dropped before the hub answered (it may have
 * acted). A reason not known here is the action's own word.
 */
export function faultOf(reason: string, provider: string, other: string): Fault {
  const said = reason.replace(/\s+/g, " ").trim().replace(HUB_SAYS, "");
  if (!said) return { word: t("deliverables.fault.noAnswer"), reason: said };
  const why = said.replace(NOT_RUN, "");
  const word = FAULTS.find((f) => f.says.test(why))?.word(provider) ?? other;
  return { word, reason: said };
}
