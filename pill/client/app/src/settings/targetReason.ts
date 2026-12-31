// Why a target takes no run now, in the app's language. The hub says it in English beside the target (`places.targets`
// `reason`: `proto/src/targets.rs` `node_blocked`, `hub/src/targets.rs`, `hub/src/sandboxes.rs` `program_of`), and a
// machine why it runs no Isolated VM (`node/src/vm`, `platform/src/vm.rs`), so each is known by its words there, which
// `test/i18n-wave-i8a.test.mjs` holds to the source. In English, and for one it does not know (a plugin's own), it is as
// the hub wrote it.

import { localeNow } from "../i18n/current";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/settingsInline";

/** Where a reason opens its brackets: what is within them is an operator's own or a path, and never part of a name. */
const BRACKET = " its operator \\(| the hub's machine \\(";
/**
 * A name, never past the `; ` that parts one provider's reason from the next's nor the `: ` after a provider's own name, so
 * no list is read as one reason, nor into a reason's brackets; and the shortest that reads: an operator's own words may
 * hold the same ones again.
 */
const reason = (words: string, stops = `; |: |${BRACKET}`): RegExp => new RegExp(`^${words.replace("NAME", `((?:(?!${stops}).)+?)`)}$`, "s");
/** One that opens with its own words, where a list opens with a provider's name: a `: ` in it is the name's own (`Office: Mac mini`). */
const opens = (words: string): RegExp => reason(words, "; ");
const REASONS: ReadonlyArray<readonly [RegExp, (name: string) => string]> = [
  [reason("the hub is paused"), () => t("settingsInline.target.hubPaused")],
  [opens("this thread runs on NAME and stays there"), (name) => t("settingsInline.target.stays", { name })],
  [/^a thread inside an Isolated VM cannot move out\b/, () => t("settingsInline.target.vmOnly")],
  [reason("none of its sandbox providers runs threads"), () => t("settingsInline.target.noneRuns")],
  [opens("no NAME sandbox is connected yet"), (name) => t("settingsInline.target.noSandbox", { name })],
  [opens("no NAME sandbox is connected for threads yet; jobs run in one made on demand"), (name) => t("settingsInline.target.jobsOnly", { name })],
  [reason("NAME is paused by its operator \\(.*\\)"), (name) => t("settingsInline.target.byOperator", { name })],
  [reason("its plugin cannot be run on the hub's machine \\(.*\\)"), () => t("settingsInline.target.pluginStuck")],
  [reason("NAME is not installed on the hub's machine \\(.*\\)"), (name) => t("settingsInline.target.notInstalled", { name })],
  [reason("NAME is offline"), (name) => t("settingsInline.target.offline", { name })],
  [reason("NAME is paused"), (name) => t("settingsInline.target.paused", { name })],
  [reason("NAME is off"), (name) => t("settingsInline.target.off", { name })],
];
/** Why a machine runs no Isolated VM: whole sentences of the node's, each as it stands there. */
const MACHINE: Readonly<Record<string, () => string>> = {
  "This machine does not offer hardware virtualization": () => t("settingsInline.vmWhy.noHardware"),
  "pill is not allowed to use hardware virtualization on this machine yet": () => t("settingsInline.vmWhy.notAllowed"),
  "Folder sharing for VMs is not installed on this machine": () => t("settingsInline.vmWhy.noSharing"),
  "Virtualization runtime is not installed on this machine": () => t("settingsInline.vmWhy.noRuntime"),
  "The Windows Hypervisor Platform is turned off on this machine": () => t("settingsInline.vmWhy.noWhp"),
  "This machine cannot seal an Isolated VM off, so it runs none": () => t("settingsInline.vmWhy.noConfinement"),
  "The virtualization runtime on this machine is not responding": () => t("settingsInline.vmWhy.notAnswering"),
  "This machine cannot run an Isolated VM right now": () => t("settingsInline.vmWhy.notNow"),
  "This Mac cannot run an Isolated VM right now": () => t("settingsInline.vmWhy.notNowMac"),
  "Guest image is not installed on this machine yet": () => t("settingsInline.vmWhy.noImage"),
  "The guest image on this machine is built for another kind of processor": () => t("settingsInline.vmWhy.otherArch"),
  "The guest image on this machine is incomplete": () => t("settingsInline.vmWhy.incomplete"),
  "The guest image on this machine has no kernel an Intel Mac can boot: install a newer one": () => t("settingsInline.vmWhy.noIntelKernel"),
  "Downloading guest image…": () => t("settingsInline.vmWhy.gettingImage"),
  "The guest image could not be downloaded. It will be tried again later": () => t("settingsInline.vmWhy.imageNotGot"),
  "Downloading the agents that run in an Isolated VM…": () => t("settingsInline.vmWhy.gettingAgents"),
  "The agents that run in an Isolated VM could not be downloaded. It will be tried again later": () => t("settingsInline.vmWhy.agentsNotGot"),
  "The guest image on this machine carries no agent, and an isolated thread's agent runs only in its VM": () => t("settingsInline.vmWhy.noAgent"),
  "The guest image on this machine carries an agent that Pill is still setting up. If this stays, restart Pill on this machine": () => t("settingsInline.vmWhy.agentNotSetUp"),
  "pill's folder on this machine is too deep for an Isolated VM": () => t("settingsInline.vmWhy.tooDeep"),
  "Isolated VMs are not available on this system": () => t("settingsInline.vmWhy.notHere"),
  "Isolated VMs on Windows are built for x86_64 only": () => t("settingsInline.vmWhy.x64Only"),
};

/** One reason, said. `own`: the name it opens with, where that is known, whatever the name holds (`Office: Lab`). */
const one = (reason: string, own?: string): string | undefined => {
  if (Object.hasOwn(MACHINE, reason)) return MACHINE[reason]!();
  const words = own === undefined ? reason : `NAME${reason.slice(own.length)}`;
  for (const [says, said] of REASONS) {
    const m = says.exec(words);
    if (m) return said(own === undefined ? (m[1] ?? "") : m[1]!.replace("NAME", () => own));
  }
  return undefined;
};

const NAME_ENDS = new RegExp(`; |${BRACKET}`);
/** What a provider's reason opens with where it does not name the provider. */
const NAMELESS = /^(?:its plugin cannot be run|\S+ is not installed) on the hub's machine \(/;

/**
 * One provider's reason, after its name (`Lab: …`), said. The name is the shortest that reads; one with a `: ` of its own
 * (`Office: Lab: …`) only where its reason is about that same name or names none, so no other words are taken for a name.
 */
function entry(words: string): string | undefined {
  const end = words.search(NAME_ENDS);
  const first = words.indexOf(": ");
  for (let at = first; at > 0 && (end < 0 || at < end); at = words.indexOf(": ", at + 1)) {
    const name = words.slice(0, at);
    const its = words.slice(at + 2);
    const own = at > first && its.startsWith(`${name} is `) ? name : undefined;
    if (at > first && own === undefined && !NAMELESS.test(its)) continue;
    const why = one(its, own);
    if (why !== undefined) return t("settingsInline.target.of", { name, why });
  }
  return undefined;
}

/** Providers tried in order each say their own, by name (`Lab: …; Cloud: …`): each said, or none where one is not known. */
function each(reason: string): string | undefined {
  const out: string[] = [];
  // A `; ` may be an operator's own, within its brackets: a part goes on until it reads.
  let held = "";
  let last = "";
  for (const part of reason.split("; ")) {
    held = held ? `${held}; ${part}` : part;
    const said = entry(held);
    if (said === undefined) continue;
    out.push(said);
    last = held;
    held = "";
  }
  if (held) {
    // What is left with no name before it is no provider's: the end of the last one's brackets, if that still reads with it,
    // and then that is what is said of it.
    const whole = last && !held.includes(": ") ? entry(`${last}; ${held}`) : undefined;
    if (whole === undefined) return undefined;
    out[out.length - 1] = whole;
  }
  return out.join("；");
}

/** The hub's reason, or a machine's, as the app says it. */
export const reasonSaid = (reason: string): string => (localeNow() === "en" ? reason : (each(reason) ?? one(reason) ?? reason));
