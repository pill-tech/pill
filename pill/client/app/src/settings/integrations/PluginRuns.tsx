// Settings → Integrations: what one of the member's own plugins runs (INTEGRATIONS_UNIFIED_SPEC 5.3, 7.3), read from
// the manifest the hub checked or keeps, folded under "Technical details" and shut each time it is drawn (the owner's
// word, dec_01MARMZEKBJNMQAG8GJRKD6G7T). The same list, whole, wherever it stands: under Add custom plugin's check, at
// the foot of the plugin's page and in Approve's confirm. In groups: What it runs (its command line or its server's
// address and what a setup choice makes of it, variables, what it installs, triggers, files, the variables its secrets reach it in, by name alone), Sign-in
// (its steps, run outside the limits agents are held to, and what its browser sign-ins set), Machine access (a Mac alone,
// files outside its own folders, what macOS has to permit), Other machines (whether they
// may use it, the helper programs such a call may start, the hosts and extra ports it reaches) and Plugin file (where it
// is, its checksum). A manifest's `remote_mcp_headers` are said nowhere (dec_01MARFXMZFNYRMS22KWHJK0SKA).
//
// What stands unfolded is said by each surface in a few plain facts; `runsOn` and `otherMachinesSays` are the two they
// share. The words are pure (`runLine`, `installSays`, `everySays`, `setupSays`, `otherMachinesSays`, `detailGroups`) so
// the tests read them without a page; `TechnicalDetails` lays them out as Facts, each value that is code on a line of its
// own. Every code string is drawn through `visible`, so a control, bidi, zero-width, line-separator or blank-looking
// filler character is shown as an escape, never hidden or reordering what is around it.

import { For, Show, createMemo } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Facts, Fold } from "../../kit";
import type { Fact } from "../../kit";
import { LEVEL_WORD, cap } from "./catalog";
import type { ShutWhy } from "./Detail";
import type { PluginEgressPort, PluginRuns, PluginSetupValue, PluginSignIn } from "./types";
import "../../i18n/catalogs/en/settingsInline";
import { t } from "../../i18n/t";
import { nameComma } from "../commas";

/**
 * Text with every C0 or C1 control, every format character (bidi marks, zero-width ones), the line and paragraph
 * separators, and the fillers that draw as blank (Hangul's, Braille's) shown as `\u{…}`.
 */
export function visible(text: string): string {
  return text.replace(/[\u0000-\u001f\u007f-\u009f\p{Cf}\u2028\u2029\u115f\u1160\u3164\uffa0\u2800]/gu, (c) => `\\u{${c.codePointAt(0)!.toString(16)}}`);
}

/** A name in braces Pill fills in as it runs (`{cursor}`, `{param:page}`), never what a shell would open out (`{a,b}`). */
const FILLED = /\{[\w:-]+(?:\.[\w:-]+)*\}/g;

/** A word a shell would read as one: left as it is, else in single quotes; anything unseen shown as an escape. */
export function shellWord(w: string): string {
  const v = visible(w);
  return /^[\w@%+=:,./-]+$/.test(v.replace(FILLED, "x")) ? v : `'${v.replaceAll("'", `'\\''`)}'`;
}

/** What it runs, a word each: its program and the arguments always passed first, one with a space in it still one word. */
export function runWords(r: Pick<PluginRuns, "command" | "args">): string[] {
  return [r.command ?? "", ...r.args].filter(Boolean).map(shellWord);
}

/** The same, as one command line. */
export const runLine = (r: Pick<PluginRuns, "command" | "args">): string => runWords(r).join(" ");

/** Between the two parts of a label: what it is, then whose or how often. */
const DOT = " \u00b7 ";

/** A setup step, as a member reads it. */
export const STEP_WORDS: Record<string, string> = {
  get login() { return t("settingsInline.harnesses.sign2"); },
  get test() { return t("settingsInline.git.check"); },
  get test_cleanup() { return t("settingsInline.pluginRuns.cleanUpAfterCheck"); },
  get logout() { return t("settingsInline.devices.signOut"); },
  get vault_unlock() { return t("settingsInline.pluginRuns.unlockVault"); },
  get extension_daemon() { return t("settingsInline.pluginRuns.startExtensionsHelper"); },
  get extension_stop() { return t("settingsInline.pluginRuns.stopHelper"); },
  get extension_pair() { return t("settingsInline.pluginRuns.pairExtension"); },
  get extension_pair_replace() { return t("settingsInline.pluginRuns.pairAgain"); },
  get extension_verify() { return t("settingsInline.pluginRuns.checkPairing"); },
  get extension_browsers() { return t("settingsInline.pluginRuns.listBrowsers"); },
  get extension_smoke_test() { return t("settingsInline.pluginRuns.tryExtension"); },
  get extension_smoke_cleanup() { return t("settingsInline.pluginRuns.cleanUpAfterTrying"); },
  get extension_revoke() { return t("settingsInline.pluginRuns.unpairEveryBrowser"); },
  get extension_revoke_one() { return t("settingsInline.pluginRuns.unpairOneBrowser"); },
};

/** A setup step's name, with its way in where there are several. */
export function setupSays(s: PluginRuns["setup"][number]): string {
  const word = STEP_WORDS[s.step] ?? s.step;
  return s.provider ? `${word}${DOT}${visible(s.provider)}` : word;
}

/** What a setup step runs, a word each: the program with its own arguments and the step's, or the MCP tool it calls. */
export function setupWords(r: Pick<PluginRuns, "command" | "args">, s: PluginRuns["setup"][number]): string[] {
  if (s.mcp_tool) return [s.mcp_tool, ...s.args].map(visible);
  return runWords({ command: r.command, args: [...r.args, ...s.args] });
}

/**
 * The tool an `mcp_poll` trigger calls, on which of several servers where there are, and what it passes it, a word each;
 * none for one that runs the program. The hub says them in its `args`, after `tools/call`; a call that passes nothing says
 * no `{}`. Words in no order known here are left as they are.
 */
export function triggerCall(t: Pick<PluginRuns["triggers"][number], "kind" | "args">): string[] | undefined {
  if (t.kind !== "mcp_poll") return undefined;
  if (t.args[0] !== "tools/call") return t.args.map(visible);
  const call = t.args.slice(1);
  const words = call.length === 3 ? [call[1]!, "on", call[0]!, call[2]!] : call;
  return (words.length > 1 && words.at(-1) === "{}" ? words.slice(0, -1) : words).map(visible);
}

/** A platform as a member reads it. */
export const PLATFORM_WORDS: Record<string, string> = {
  get darwin_arm64() { return t("settingsInline.pluginRuns.macosAppleSilicon"); },
  get darwin_x86_64() { return t("settingsInline.pluginRuns.macosIntel"); },
  get linux_x86_64() { return t("settingsInline.pluginRuns.linuxX8664"); },
  get linux_arm64() { return t("settingsInline.pluginRuns.linuxArm"); },
  windows_x86_64: "Windows",
};

/** What installing it does, in one sentence. */
export function installSays(i: PluginRuns["install"], command = ""): string {
  if (!i) return t("settingsInline.auth.nothing");
  const pkg = i.package ?? command;
  const v = i.version ?? "";
  switch (i.strategy) {
    case "github_release":
      return v ? t("settingsInline.pluginRuns.downloadsVersionCheckedSha256", { v }) : t("settingsInline.pluginRuns.downloadsCheckedSha256");
    case "npm":
      return t("settingsInline.pluginRuns.npmPackageScriptsOff", { pkg, v: v ? `@${v}` : "" });
    case "uv":
      return t("settingsInline.pluginRuns.pythonPackageUv", { pkg, v: v ? `==${v}` : "" });
    case "cargo":
      return t("settingsInline.pluginRuns.rustCrateCargo", { pkg, v: v ? ` ${v}` : "" });
    case "brew_fallback":
      return t("settingsInline.pluginRuns.homebrewPackage", { pkg, v: v ? t("settingsInline.pluginRuns.version", { v }) : "" });
    case "system_binary":
      return pkg ? t("settingsInline.pluginRuns.nothingUsesAlreadyMachine", { pkg }) : t("settingsInline.pluginRuns.nothingUsesProgramAlreadyMachine");
    case "remote_mcp":
      return t("settingsInline.pluginRuns.nothingServerHosted");
    default:
      return [i.strategy, pkg, v].filter(Boolean).join(" ");
  }
}

/** How often a poll runs, or that a stream listens. */
export function everySays(one: PluginRuns["triggers"][number]): string {
  if (one.kind === "stream") return t("settingsInline.pluginRuns.listens");
  const s = one.every_secs;
  if (!s) return t("settingsInline.pluginRuns.polls");
  if (s % 3600 === 0) return t("settingsInline.pluginRuns.pollsEveryH", { s: s / 3600 });
  if (s % 60 === 0) return t("settingsInline.pluginRuns.pollsEveryMin", { s: s / 60 });
  return t("settingsInline.pluginRuns.pollsEveryS", { s });
}

/** A hosted server's address, or every one of several behind one sign-in. */
const servers = (r: Pick<PluginRuns, "remote_mcp_url" | "remote_mcp_servers">): string[] => (r.remote_mcp_servers?.length ? r.remote_mcp_servers : [r.remote_mcp_url ?? ""]).filter(Boolean);

/** A brace, as it is written or percent-encoded: what a URL parser makes of one differs from engine to engine. */
const BRACE = /[{}]|%7[bd]/i;

/** An address's host, or the whole of one that has none, as it is written; one with a setup field in it unparsed. */
const hostOf = (url: string): string => {
  const written = /^[a-z][a-z0-9+.-]*:\/\/([^/?#]*)/i.exec(url)?.[1] ?? "";
  if (BRACE.test(written)) return written;
  try {
    return new URL(url).host || url;
  } catch {
    return url;
  }
};

/** A machine as a value of its own: "Its machine" where it is not named yet, as the values beside it begin; a name as it is. */
const machineValue = (machine: string): string => (machine === t("settingsInline.git.machine") ? cap(machine) : machine);

/**
 * Where it runs, as a member reads it: its machine, or a hosted server's host, several on hosts of their own counted. A
 * host a profile fills in (`https://{endpoint}`) is not one yet: "Hosted server", its address whole in the details.
 */
export function runsOn(r: Pick<PluginRuns, "mode" | "remote_mcp_url" | "remote_mcp_servers"> | undefined, machine: string): string {
  if (r?.mode !== "remote_mcp") return machineValue(machine);
  const hosts = new Set(servers(r).map(hostOf));
  if (hosts.size > 1) return t("settingsInline.pluginRuns.hostedServers", { n: hosts.size });
  const host = [...hosts][0];
  return host && !BRACE.test(host) ? visible(host) : t("settingsInline.catalog.hostedServer");
}

/** What a hosted server's Access says once it is approved: the hub calls it itself, for every machine (r1). */
export const HOSTED_EVERYWHERE = () => t("settingsInline.pluginRuns.hostedServerAllMachines");
/** The same among the few facts that decide it, under Runs on, which says it is hosted. */
export const HOSTED_OTHERS = () => t("settingsInline.pluginRuns.canUse");

/**
 * Whether other machines are let in: the owner's switch (`on`, `off`), or a plugin still to be approved (`test`), which
 * is what lets them. `off` is the owner's own no alone, which needs no reason; a machine that is away is `shut`'s to say.
 */
export type OthersAt = "on" | "off" | "test";
const unapproved = () => t("settingsInline.pluginRuns.cannotUseUntilApproved");
/**
 * The owner's own no, or a machine that is gone: no other machine, whatever is approved. In English whatever the app
 * speaks: an ask reads it in the record's own words (`asks/PluginAsk.tsx`). What is drawn is `pluginRuns.cannotUse`.
 */
export const NEVER = "Cannot use it";

/**
 * What of it its machine's sandbox does not hold (the hub's `unconfined`): an MCP server, whoever calls it, or a
 * command-line tool's triggers alone, its calls from another machine held all the same. A hub from before `unconfined`
 * says it of an MCP server kept to its machine (`local_host_only`) and of nothing else.
 */
export function outsideSandbox(r: Partial<Pick<PluginRuns, "mode" | "local_host_only" | "unconfined" | "triggers">> | undefined): "server" | "triggers" | undefined {
  if (r?.mode === "stdio_mcp") return r.unconfined || r.local_host_only ? "server" : undefined;
  return r?.mode === "cli" && r.unconfined && r.triggers?.length ? "triggers" : undefined;
}

/**
 * Whether other machines may use it, as a fact. A hosted server's is the hub's own call for every machine (r1), but only
 * once it is approved: in test no agent may use it. `also`: what of it runs there unconfined (`outsideSandbox`), a line of
 * its own; it stands however its machine does, unless that machine is gone: he may approve it while it is away, and what
 * is not sandboxed asks for no sandbox. `shut`: why its machine lets none in whatever the owner says (`pluginShut`):
 * never "until approved" where approving would not let them, and one that is away or not heard from is never said to be
 * one that cannot.
 */
export function otherMachinesSays(at: OthersAt, machine: string, r?: Pick<PluginRuns, "mode" | "local_host_only"> & Partial<Pick<PluginRuns, "unconfined" | "triggers">>, shut?: ShutWhy): { v: string; also?: string; help?: string } {
  if (r?.mode === "remote_mcp") return { v: at === "test" ? unapproved() : HOSTED_EVERYWHERE() };
  if (at === "off") return { v: t("settingsInline.pluginRuns.cannotUse") };
  if (shut === "gone") return { v: t("settingsInline.pluginRuns.cannotUse"), help: t("settingsInline.catalog.machineGone3") };
  const out = at === "on" ? outsideSandbox(r) : undefined;
  const also = out ? { also: t(out === "server" ? "settingsInline.pluginRuns.notSandboxed" : "settingsInline.pluginRuns.triggersNotSandboxed") } : {};
  if (shut === "cannot") return { v: t("settingsInline.pluginRuns.cannotUseYet"), help: t("settingsInline.pluginRuns.notSupported", { machine }), ...also };
  if (shut === "offline") return { v: t("settingsInline.pluginRuns.notKnownYet"), help: t("settingsInline.pluginRuns.offline", { machine }), ...also };
  if (shut === "unknown") return { v: t("settingsInline.pluginRuns.notKnownYet"), help: t("settingsInline.pluginRuns.waitingHear", { machine }), ...also };
  if (at === "test") return { v: unapproved() };
  return { v: t("settingsInline.pluginRuns.canUseThrough", { machine }), ...also };
}

/**
 * The same as a fact: what is not sandboxed under who may use it, as bright, never the wrapped end of its line. With a
 * reason too, the reason stands between them, under the word it explains and drawn as a fact's help is: after both it
 * would read as why the triggers are not sandboxed.
 */
export function otherMachinesFact(k: string, { v, also, help }: ReturnType<typeof otherMachinesSays>): Fact {
  if (!also) return { k, v, ...(help ? { help } : {}) };
  return { k, v: <Lines lines={[v, ...(help ? [<span class="um-int-runs-why">{help}</span>] : []), also]} /> };
}

/** A value of code, a line each. */
export function Lines(props: { lines: readonly (JSX.Element | string)[] }): JSX.Element {
  return (
    <span class="um-int-runs">
      <For each={props.lines}>{(l) => <span class="um-int-runs-l">{typeof l === "string" ? unsplit(l) : l}</span>}</For>
    </span>
  );
}

/** The hub's own words, each hyphened one whole on its line ("SHA-256", a package's name) unless it is longer than one. */
export const unsplit = (text: string): JSX.Element => (text.includes("-") ? text.split(" ").map((w, i) => [i > 0 ? " " : "", w.includes("-") ? <span class="um-int-runs-h">{w}</span> : w]) : text);

/** What the setup steps' fact says under them. */
export const SETUP_HELP = () => t("settingsInline.pluginRuns.runWhenSetUpOutside");

/** What the secret variables' fact says under them. */
export const SECRETS_HELP = () => t("settingsInline.pluginRuns.namesOnlyValuesStayKeystore");

/** What the hosts' fact says under them, and what it says where the manifest names none: a profile's own, or no network at all. */
export const NETWORK_HELP = () => t("settingsInline.pluginRuns.plusSiteServerProfileNames");
export const NETWORK_NONE = () => t("settingsInline.pluginRuns.onlySiteServerProfileNames");
/** As the record says it, in English whatever the app speaks: an ask reads it there. What is drawn is `pluginRuns.networkNone`. */
export const NETWORK_OFFLINE = "None";

/** What the extra ports' fact says under them. */
export const PORTS_HELP = () => t("settingsInline.pluginRuns.besides443");

/** What the files' fact says under them. */
export const FILES_HELP = () => t("settingsInline.pluginRuns.outsideOwnFolders");

/** What macOS has to permit, by the name its settings give it. */
export const MAC_PERMISSION_WORDS: Readonly<Record<string, string>> = {
  get full_disk_access() { return t("settingsInline.setupKinds.fullDiskAccess"); },
  get automation() { return t("settingsInline.setupKinds.automation"); },
  get accessibility() { return t("settingsInline.setupKinds.accessibility"); },
  get contacts() { return t("settingsInline.setupKinds.contacts"); },
  get calendars() { return t("settingsInline.setupKinds.calendars"); },
  get reminders() { return t("settingsInline.setupKinds.reminders"); },
};

/** What the sign-in parameters' fact says under them. */
export const PARAMS_HELP = () => t("settingsInline.pluginRuns.addedAddressSignOpens");

/** What the accepted tokens' fact says under them. */
export const TOKENS_HELP = () => t("settingsInline.pluginRuns.besidesServersOwnAddress");

/** Whether a manifest's value is a setup field (`{client_id}`), whole. */
const fromField = (v: string): boolean => /^\{[^{}]+\}$/.test(v);

/** A word of the manifest's as a member reads it; one with no words here, as it is written. */
function wordOf<T>(words: Readonly<Record<string, T>>, k: string): T | string {
  return Object.hasOwn(words, k) ? words[k]! : visible(k);
}

/** How an extra port is held to TLS, as a member reads it. */
export const EGRESS_SECURITY_WORDS: Readonly<Record<string, string>> = { tls: "TLS", smtp_starttls: "SMTP STARTTLS" };

/** An extra port, in its parts: the port or the setup field that gives it, what fills that field in, and how it is held. */
export function portSays(p: PluginEgressPort): { port: string; from?: string; held: string } {
  const held = wordOf(EGRESS_SECURITY_WORDS, p.security);
  if (p.port !== undefined) return { port: String(p.port), held };
  const ports = p.default_ports;
  const from = ports.length === 0 ? t("settingsInline.pluginRuns.setup") : ports.length === 1 ? t("settingsInline.pluginRuns.default", { ports: `${ports[0]!}` }) : t("settingsInline.pluginRuns.defaults", { ports: ports.join(nameComma()) });
  return { port: visible(p.port_field ?? ""), from, held };
}

/** How a hosted server's client is got, as a member reads it. */
export const CLIENT_WORDS: Readonly<Record<string, string>> = { get dcr() { return t("settingsInline.pluginRuns.registeredPillServer"); }, get cimd() { return t("settingsInline.pluginRuns.describedPublicDocument"); }, get byo_client() { return t("settingsInline.pluginRuns.registeredBeforehand"); } };

/** What limits a Read-only grant, as a member reads it, a line each. */
export const HOLDS_WORDS = (): Readonly<Record<string, readonly string[]>> => ({
  tool_annotations: [t("settingsInline.pluginRuns.onlyToolsServerMarksRead")],
  oauth_scopes: [t("settingsInline.pluginRuns.onlyReadOnlyScopes")],
  both: [t("settingsInline.pluginRuns.onlyReadOnlyScopes"), t("settingsInline.pluginRuns.onlyToolsServerMarksRead")],
});

/** How a client proves itself, as a member reads it. */
export const CLIENT_PROOF_WORDS: Readonly<Record<string, string>> = { get none() { return t("settingsInline.pluginRuns.noClientSecret"); }, get client_secret_post() { return t("settingsInline.pluginRuns.clientSecretFormField"); }, get client_secret_basic() { return t("settingsInline.pluginRuns.clientSecretHttpBasic"); } };

/** What is asked for where the manifest names no scopes: a hosted server is asked for those it lists. */
const unnamed = (hosted: boolean): string => (hosted ? t("settingsInline.pluginRuns.whateverServerLists") : t("settingsInline.pluginRuns.serverDefault"));

export type Line = JSX.Element | string;

/** Words already escaped, as code: each whole on its line, never split at a hyphen (`--status`), unless it is longer than one. */
export const worded = (words: readonly string[]) => <code>{words.map((w, i) => [i > 0 ? " " : "", <span class="arg">{w}</span>])}</code>;

/**
 * A tool called: its name and what it is passed, as code; each word's space the code's own, "Calls" set back from them.
 * What it is passed breaks at its spaces, which the hub writes between its fields.
 */
export const called = (words: readonly string[]): Line => (
  <>
    <span class="um-int-runs-meta">{t("settingsInline.pluginRuns.calls")}</span>
    <code>{words.flatMap((w) => w.split(" ")).map((w) => [" ", <span class="arg">{w}</span>])}</code>
  </>
);

/** What a trigger does each time: the tool it calls, or the program with its own arguments and the trigger's. */
const triggerLine = (r: PluginRuns, t: PluginRuns["triggers"][number]): Line => {
  const call = triggerCall(t);
  return call ? called(call) : worded(runWords({ command: r.command, args: [...r.args, ...t.args] }));
};

/** What a setup step does: the tool it calls, or the program with its own arguments and the step's. */
const setupLine = (r: PluginRuns, s: PluginRuns["setup"][number]): Line => (s.mcp_tool ? called : worded)(setupWords(r, s));

/** A value of the manifest's as it is written, unseen characters shown. */
export const code = (s: string) => worded(visible(s).split(" "));

/** A name and its value (`NAME=value`): broken after its `=` where the two do not fit on a line, each then whole. */
export const setting = (s: string) => {
  const v = visible(s), at = v.indexOf("=") + 1;
  return (
    <code>
      <span class="arg">{v.slice(0, at)}</span>
      <wbr />
      <span class="arg">{v.slice(at)}</span>
    </code>
  );
};

/** An address, a scope or a path: broken after a slash where it does not fit, so its host and its last word stay whole. */
export const slashed = (s: string) => (
  <code>
    <For each={visible(s).split(/(?<=\/)(?!\/)/)}>{(p) => <><span class="arg">{p}</span><wbr /></>}</For>
  </code>
);

/** A checksum: broken only between eights of its characters, so none is left with a few alone on a line. */
export const hashed = (s: string) => {
  const v = visible(s), at = v.indexOf(":") + 1;
  return <code>{(v.slice(at).match(/.{1,8}/gu) ?? [""]).map((p, i) => [i > 0 ? <wbr /> : "", <span class="arg">{i > 0 ? p : v.slice(0, at) + p}</span>])}</code>;
};

/** Words of code, scopes or programs: each whole, a clear gap between them. */
export const spaced = (list: readonly string[], of: (word: string) => JSX.Element) => (
  <span class="um-int-runs-w">
    <For each={list}>{(w) => <>{of(w)}{" "}</>}</For>
  </span>
);

/** What the lines under it belong to: a level, a way in, or both. */
export const named = (...of: (string | undefined)[]): Line[] => {
  const words = of.filter(Boolean).join(DOT);
  return words ? [<span class="um-int-runs-k">{words}</span>] : [];
};

/** Its way in, where there are several. */
const way = (s: PluginSignIn): string | undefined => (s.provider ? visible(s.provider) : undefined);

/** Scopes, hosts or what fills a setup field in: each whole, on one line where they fit. */
const listed = (list: readonly string[]): Line => spaced(list, slashed);

/**
 * What the manifest gives each setup field an address or a client names in braces, which says none of its own there: a
 * choice's every value, or what fills it in, under its way in (`way`) where there are several.
 */
export const filled = (values: readonly PluginSetupValue[], way?: string): Line[] =>
  values.flatMap((f) => [...named(t(f.chosen ? "settingsInline.pluginRuns.one.yes" : "settingsInline.pluginRuns.one.no", { visible: `{${visible(f.name)}}` }), way), listed(f.values)]);

/** The facts of its browser sign-ins, those the manifest sets: each group of lines under its way in where there are several. */
function signInFacts(signIns: readonly PluginSignIn[]): Fact[] {
  const facts: Fact[] = [];
  const put = (k: string, lines: Line[], more: Partial<Fact> = {}) => {
    if (lines.length) facts.push({ k, v: <Lines lines={lines} />, long: true, ...more });
  };
  const add = (k: string, of: (s: PluginSignIn) => Line[], more: Partial<Fact> = {}) =>
    put(
      k,
      signIns.flatMap((s) => {
        const own = of(s);
        return own.length ? [...named(way(s)), ...own] : [];
      }),
      more,
    );
  const fills = (s: PluginSignIn, ...urls: (string | undefined)[]): Line[] =>
    filled(
      s.setup_values.filter((f) => urls.some((u) => u?.includes(`{${f.name}}`))),
      way(s),
    );
  // A hosted server's: where else its sign-in may go. Its Network is not said, so this is the one place it is read.
  const elsewhere = (s: PluginSignIn): Line[] => (s.sign_in_hosts?.length ? [...named(t("settingsInline.pluginRuns.besidesOwn"), way(s)), listed(s.sign_in_hosts)] : []);
  const at = (s: PluginSignIn, k: string, url: string | undefined): Line[] => (url ? [...named(k, way(s)), slashed(url)] : []);
  put(
    t("settingsInline.pluginRuns.addresses"),
    signIns.flatMap((s) => [...at(s, t("settingsInline.pluginRuns.opens"), s.authorize_url), ...at(s, t("settingsInline.pluginRuns.getsCode"), s.device_url), ...at(s, t("settingsInline.pluginRuns.getsTokens"), s.token_url), ...at(s, t("settingsInline.pluginRuns.signsOut"), s.revoke_url), ...fills(s, s.authorize_url, s.token_url), ...elsewhere(s)]),
  );
  add(t("settingsInline.pluginRuns.parameters"), (s) => Object.entries(s.extra_params).map(([k, v]) => setting(`${k}=${v}`)), { help: PARAMS_HELP() });
  put(
    t("settingsInline.pluginRuns.scopes"),
    signIns.flatMap((s) => s.scopes.flatMap((x) => [...named(x.level ? wordOf(LEVEL_WORD, x.level) : undefined, way(s)), x.scopes.length ? listed(x.scopes) : t("settingsInline.pluginRuns.noneSpecified", { unnamed: unnamed(s.hosted) })])),
  );
  add(t("settingsInline.devices.client"), (s) => [
    ...(s.registration ? [wordOf(CLIENT_WORDS, s.registration)] : []),
    ...(s.cimd_url ? [slashed(s.cimd_url)] : []),
    ...(s.client_id ? (fromField(s.client_id) ? [t("settingsInline.pluginRuns.clientIdSetup"), ...fills(s, s.client_id)] : [code(s.client_id)]) : []),
    ...(s.token_endpoint_auth_method ? [wordOf(CLIENT_PROOF_WORDS, s.token_endpoint_auth_method)] : []),
  ]);
  add(t("settingsInline.setupKinds.redirectUri"), (s) => (s.redirect_uri ? (fromField(s.redirect_uri) ? [t("settingsInline.pluginRuns.addressSetup"), ...fills(s, s.redirect_uri)] : [slashed(s.redirect_uri)]) : []));
  add(t("settingsInline.pluginRuns.readOnlyLimits"), (s) => [
    ...(s.read_only_enforcement ? [wordOf(HOLDS_WORDS(), s.read_only_enforcement)].flat() : []),
    ...(s.require_granted_scope ? [t("settingsInline.pluginRuns.serverMustConfirmScopesGranted")] : []),
  ]);
  add(t("settingsInline.pluginRuns.acceptsTokens"), (s) => s.token_audiences.map(slashed), { help: TOKENS_HELP() });
  return facts;
}

/** An extra port on one line: the port or its field, what fills the field in, and how it is held as a tag. */
export function portLine(x: ReturnType<typeof portSays>): JSX.Element {
  return (
    <span class="um-int-runs-port">
      <code>{x.port}</code>{" "}
      {x.from ? <span class="um-int-runs-meta">{x.from}</span> : null}{" "}
      <span class="um-int-runs-tag">{x.held}</span>
    </span>
  );
}

/** What a way in's own variables' fact says under them. */
export const WAY_HELP = () => t("settingsInline.pluginRuns.onlyWhenSignedWay");

/** Variables with their values, a line each. */
export const setLines = (set: Record<string, string>): string[] => Object.entries(set).map(([k, v]) => `${k}=${v}`);

/** The variables each way in sets on its own profiles' runs: a fact for each way, named as its setup steps are. */
export function wayVariables(r: Pick<PluginRuns, "provider_env_overrides">): { k: string; lines: string[] }[] {
  return Object.entries(r.provider_env_overrides ?? {}).map(([way, set]) => ({ k: t("settingsInline.pluginRuns.variables", { dot: DOT, visible: visible(way) }), lines: setLines(set) }));
}

/** The variables said by name alone: none a way in sets, whose value `wayVariables` says. */
export function moreVariables(r: Pick<PluginRuns, "extra_envs" | "provider_env_overrides">): string[] {
  const said = new Set(Object.values(r.provider_env_overrides ?? {}).flatMap((set) => Object.keys(set)));
  return r.extra_envs.filter((name) => !said.has(name));
}

/** Some of the technical details under one name. */
export interface DetailGroup {
  name: string;
  facts: Fact[];
}

/**
 * The technical details, in groups, one with nothing to say left out. What it runs: Command (a hosted server's Address),
 * Variables (every run's, then each way in's), Installs, Triggers, Profile files, More variables, Secret variables.
 * Sign-in: Steps, then what its browser sign-ins set (Addresses, Parameters, Scopes, Client, Redirect URI, Read-only
 * limits, Accepts tokens for). Machine access: Needs (a Mac), Files, Mac permissions. Other machines: Access (`others`), Helper programs, Network, Extra ports, said whatever
 * Access is: read before Approve, and before turning it back on. Plugin file: Machine (a hosted server's, which runs on
 * none), File, Checksum. `runs`: none from a hub that says nothing of it, which may name its `program`.
 */
export function detailGroups(runs: PluginRuns | undefined, opts: { machine: string; others: OthersAt; shut?: ShutWhy; program?: string; file?: string; hash?: string; hashHelp?: string }): DetailGroup[] {
  const lines = (k: string, of: (JSX.Element | string)[], more: Partial<Fact> = {}): Fact[] => (of.length ? [{ k, v: <Lines lines={of} />, long: true, ...more }] : []);
  const what: Fact[] = [];
  const signIn: Fact[] = [];
  const uses: Fact[] = [];
  const others: Fact[] = [];
  const file: Fact[] = [];
  const hosted = runs?.mode === "remote_mcp";
  if (!runs && opts.program) what.push({ k: t("settingsInline.pluginRuns.command"), v: code(opts.program), long: true });
  if (runs) {
    const i = runs.install;
    const parts = [...(i?.downloads ?? []).flatMap((d) => [...named(PLATFORM_WORDS[d.platform] ?? visible(d.platform)), slashed(d.url)]), ...(i?.python ? [...named("Python"), code(i.python)] : []), ...(i?.constraints?.length ? [...named(t("settingsInline.pluginRuns.heldTo")), ...i.constraints.map(code)] : [])];
    what.push(
      ...(hosted ? lines(t("settingsInline.devices.address"), [...servers(runs).map(slashed), ...filled(runs.remote_mcp_values ?? [])]) : [{ k: t("settingsInline.pluginRuns.command"), v: worded(runWords(runs)), long: true }]),
      ...lines(t("settingsInline.pluginRuns.variables2"), setLines(runs.env_overrides).map(setting)),
      ...wayVariables(runs).flatMap((w) => lines(w.k, w.lines.map(setting), { help: WAY_HELP() })),
      { k: t("settingsInline.pluginRuns.installs"), v: parts.length ? <Lines lines={[installSays(i, runs.command), ...parts]} /> : installSays(i, runs.command), long: true },
      ...lines(t("settingsInline.detail.triggers"), runs.triggers.flatMap((t) => [...named(visible(t.name), everySays(t)), triggerLine(runs, t)])),
      ...lines(t("settingsInline.pluginRuns.profileFiles"), runs.seed_files.map(code)),
      ...lines(t("settingsInline.pluginRuns.moreVariables"), moreVariables(runs).map(code)),
      ...lines(t("settingsInline.pluginRuns.secretVariables"), runs.secret_envs.map(code), { help: SECRETS_HELP() }),
    );
    signIn.push(...lines(t("settingsInline.updates.steps"), runs.setup.flatMap((x) => [...named(setupSays(x)), setupLine(runs, x)]), { help: SETUP_HELP() }), ...signInFacts(runs.sign_ins ?? []));
    others.push(otherMachinesFact(t("settingsInline.detailParts.access"), otherMachinesSays(opts.others, opts.machine, runs, opts.shut)));
    if (!hosted) {
      const permits = (runs.os_permissions ?? []).map((id) => wordOf(MAC_PERMISSION_WORDS, id));
      if (runs.macos_node_only) uses.push({ k: t("settingsInline.pluginRuns.needs"), v: t("settingsInline.pluginRuns.aMac") });
      uses.push(...lines(t("settingsInline.pluginRuns.files"), (runs.files ?? []).map(slashed), { help: FILES_HELP() }), ...lines(t("settingsInline.pluginRuns.macPermissions"), permits));
      const helpers = runs.exec_helpers ?? [];
      if (helpers.length) {
        others.push({ k: t("settingsInline.pluginRuns.helperPrograms"), v: spaced(helpers, code), long: true });
      }
      others.push(...(runs.network_hosts.length ? lines(t("settingsInline.isolatedVms.network"), runs.network_hosts.map(code), { help: NETWORK_HELP() }) : [{ k: t("settingsInline.isolatedVms.network"), v: runs.offline ? t("settingsInline.pluginRuns.networkNone") : NETWORK_NONE() }]), ...lines(t("settingsInline.pluginRuns.extraPorts"), (runs.egress_ports ?? []).map((p) => portLine(portSays(p))), { help: PORTS_HELP() }));
    }
  }
  if (hosted) file.push({ k: t("settingsInline.projectPage.machine"), v: machineValue(opts.machine) });
  if (opts.file) file.push({ k: t("settingsInline.skills.file"), v: slashed(opts.file), long: true });
  if (opts.hash) file.push({ k: t("settingsInline.pluginRuns.checksum"), v: hashed(opts.hash), long: true, ...(opts.hashHelp ? { help: opts.hashHelp } : {}) });
  return [
    { name: t("settingsInline.pluginRuns.whatRuns"), facts: what },
    { name: t("settingsInline.profile.sign"), facts: signIn },
    { name: t("settingsInline.pluginRuns.machineAccess"), facts: uses },
    { name: t("settingsInline.places.otherMachines"), facts: others },
    { name: t("settingsInline.pluginRuns.pluginFile"), facts: file },
  ].filter((g) => g.facts.length);
}

/** The technical details, behind one line that opens them; nothing where the hub says none of it. */
export function TechnicalDetails(props: { runs?: PluginRuns; machine: string; others: OthersAt; shut?: ShutWhy; program?: string; file?: string; hash?: string; hashHelp?: string }): JSX.Element {
  const groups = createMemo(() => detailGroups(props.runs, props));
  return (
    <Show when={groups().length}>
      <DetailsFold>
        <DetailGroups groups={groups()} />
      </DetailsFold>
    </Show>
  );
}

/** The one line the technical details fold behind, shut each time it is drawn: in Settings and on an ask alike. */
export function DetailsFold(props: { children: JSX.Element }): JSX.Element {
  return (
    <Fold summary={t("settingsInline.pluginRuns.technicalDetails")} class="um-int-tech">
      {props.children}
    </Fold>
  );
}

/** The technical details' groups, each under its name. On a phone every value sits under its label, a short one too: one shape to read down. */
export function DetailGroups(props: { groups: readonly DetailGroup[] }): JSX.Element {
  return (
    <For each={props.groups}>
      {(g) => (
        <section class="um-int-tech-g" aria-label={g.name}>
          <h3>{g.name}</h3>
          <Facts label={g.name} facts={g.facts.map((f) => ({ ...f, long: true }))} />
        </section>
      )}
    </For>
  );
}
