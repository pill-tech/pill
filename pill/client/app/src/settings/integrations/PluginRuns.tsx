// Settings → Integrations: what one of the member's own plugins runs (INTEGRATIONS_UNIFIED_SPEC 5.3, 7.3), read from
// the manifest the hub checked or keeps, folded under "Technical details" and shut each time it is drawn (the owner's
// word, dec_01MARMZEKBJNMQAG8GJRKD6G7T). The same list, whole, wherever it stands: under Add custom plugin's check, at
// the foot of the plugin's page and in Approve's confirm. In groups: What it runs (its command line or its server's
// address, variables, what it installs, triggers, files, the variables its secrets reach it in, by name alone), Sign-in
// (its steps, run outside the limits agents are held to, and what its browser sign-ins set), Other machines (whether they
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
import { LEVEL_WORD } from "./catalog";
import type { ShutWhy } from "./Detail";
import type { PluginEgressPort, PluginRuns, PluginSignIn } from "./types";

/**
 * Text with every C0 or C1 control, every format character (bidi marks, zero-width ones), the line and paragraph
 * separators, and the fillers that draw as blank (Hangul's, Braille's) shown as `\u{…}`.
 */
export function visible(text: string): string {
  return text.replace(/[\u0000-\u001f\u007f-\u009f\p{Cf}\u2028\u2029\u115f\u1160\u3164\uffa0\u2800]/gu, (c) => `\\u{${c.codePointAt(0)!.toString(16)}}`);
}

/** A word a shell would read as one: left as it is, else in single quotes; anything unseen shown as an escape. */
export function shellWord(w: string): string {
  const v = visible(w);
  return /^[\w@%+=:,./{}-]+$/.test(v) ? v : `'${v.replaceAll("'", `'\\''`)}'`;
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
  login: "Sign in",
  test: "Check",
  test_cleanup: "Clean up after the check",
  logout: "Sign out",
  vault_unlock: "Unlock its vault",
  extension_daemon: "Start the extension's helper",
  extension_stop: "Stop the helper",
  extension_pair: "Pair the extension",
  extension_pair_replace: "Pair it again",
  extension_verify: "Check the pairing",
  extension_browsers: "List browsers",
  extension_smoke_test: "Try the extension",
  extension_smoke_cleanup: "Clean up after trying it",
  extension_revoke: "Unpair every browser",
  extension_revoke_one: "Unpair one browser",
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

/** A platform as a member reads it. */
export const PLATFORM_WORDS: Record<string, string> = {
  darwin_arm64: "macOS, Apple silicon",
  darwin_x86_64: "macOS, Intel",
  linux_x86_64: "Linux, x86-64",
  linux_arm64: "Linux, Arm",
  windows_x86_64: "Windows",
};

/** What installing it does, in one sentence. */
export function installSays(i: PluginRuns["install"], command = ""): string {
  if (!i) return "Nothing";
  const pkg = i.package ?? command;
  const v = i.version ?? "";
  switch (i.strategy) {
    case "github_release":
      return v ? `Downloads version ${v}, checked by SHA-256` : "Downloads it, checked by SHA-256";
    case "npm":
      return `npm package ${pkg}${v ? `@${v}` : ""}, scripts off`;
    case "uv":
      return `Python package ${pkg}${v ? `==${v}` : ""}, with uv`;
    case "cargo":
      return `Rust crate ${pkg}${v ? ` ${v}` : ""}, with cargo`;
    case "brew_fallback":
      return `Homebrew package ${pkg}${v ? `, version ${v}` : ""}`;
    case "system_binary":
      return pkg ? `Nothing: uses ${pkg} already on the machine` : "Nothing: uses a program already on the machine";
    case "remote_mcp":
      return "Nothing: the server is hosted";
    default:
      return [i.strategy, pkg, v].filter(Boolean).join(" ");
  }
}

/** How often a poll runs, or that a stream listens. */
export function everySays(t: PluginRuns["triggers"][number]): string {
  if (t.kind === "stream") return "Listens";
  const s = t.every_secs;
  if (!s) return "Polls";
  if (s % 3600 === 0) return `Polls every ${s / 3600} h`;
  if (s % 60 === 0) return `Polls every ${s / 60} min`;
  return `Polls every ${s} s`;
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

/**
 * Where it runs, as a member reads it: its machine, or a hosted server's host, several on hosts of their own counted. A
 * host a profile fills in (`https://{endpoint}`) is not one yet: "Hosted server", its address whole in the details.
 */
export function runsOn(r: Pick<PluginRuns, "mode" | "remote_mcp_url" | "remote_mcp_servers"> | undefined, machine: string): string {
  if (r?.mode !== "remote_mcp") return machine;
  const hosts = new Set(servers(r).map(hostOf));
  if (hosts.size > 1) return `${hosts.size} hosted servers`;
  const host = [...hosts][0];
  return host && !BRACE.test(host) ? visible(host) : "Hosted server";
}

/** What a hosted server's Other machines fact says: the hub calls it itself, for every machine (r1). */
export const HOSTED_EVERYWHERE = "Hosted server, all machines";

/**
 * Whether other machines are let in: the owner's switch (`on`, `off`), or a plugin still to be approved (`test`), which
 * is what lets them. `off` is the owner's own no alone, which needs no reason; a machine that is away is `shut`'s to say.
 */
export type OthersAt = "on" | "off" | "test";

/**
 * Whether other machines may use it, as a fact: a hosted server's is the hub's own call for every machine (r1); one kept
 * to its own machine (`local_host_only`) as an MCP server runs there unconfined, and says so. `shut`: why its machine
 * lets none in whatever the owner says (`pluginShut`): never "until approved" where approving would not let them, and one
 * that is away or not heard from is never said to be one that cannot.
 */
export function otherMachinesSays(at: OthersAt, machine: string, r?: Pick<PluginRuns, "mode" | "local_host_only">, shut?: ShutWhy): { v: string; help?: string } {
  if (r?.mode === "remote_mcp") return { v: HOSTED_EVERYWHERE };
  if (at === "off") return { v: "Cannot use it" };
  if (shut === "gone") return { v: "Cannot use it", help: "Its machine is gone." };
  if (shut === "cannot") return { v: "Cannot use it yet", help: `Not supported on ${machine}.` };
  if (shut === "offline") return { v: "Not known yet", help: `${machine} is offline.` };
  if (shut === "unknown") return { v: "Not known yet", help: `Waiting to hear from ${machine}.` };
  if (at === "test") return { v: "Cannot use it until approved" };
  return { v: r?.local_host_only && r.mode === "stdio_mcp" ? `Can use it through ${machine}, not sandboxed` : `Can use it through ${machine}` };
}

/** A value of code, a line each. */
function Lines(props: { lines: readonly (JSX.Element | string)[] }): JSX.Element {
  return (
    <span class="um-int-runs">
      <For each={props.lines}>{(l) => <span class="um-int-runs-l">{l}</span>}</For>
    </span>
  );
}

/** What the setup steps' fact says under them. */
export const SETUP_HELP = "Run when you set it up, outside the limits agents are held to.";

/** What the secret variables' fact says under them. */
export const SECRETS_HELP = "Names only. Values stay in the keystore.";

/** What the hosts' fact says under them, and what it says where the manifest names none: a profile's own, or no network at all. */
export const NETWORK_HELP = "Plus the site or server a profile names.";
export const NETWORK_NONE = "Only the site or server a profile names";
export const NETWORK_OFFLINE = "None";

/** What the extra ports' fact says under them. */
export const PORTS_HELP = "Besides 443.";

/** What the sign-in parameters' fact says under them. */
export const PARAMS_HELP = "Added to the address the sign-in opens.";

/** What the accepted tokens' fact says under them. */
export const TOKENS_HELP = "Besides the server's own address.";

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
  const from = ports.length === 0 ? "from setup" : ports.length === 1 ? `default ${ports[0]}` : `defaults ${ports.join(", ")}`;
  return { port: visible(p.port_field ?? ""), from, held };
}

/** How a hosted server's client is got, as a member reads it. */
export const CLIENT_WORDS: Readonly<Record<string, string>> = { dcr: "Registered by Pill with the server", cimd: "Described by a public document", byo_client: "Registered beforehand" };

/** What limits a Read-only grant, as a member reads it, a line each. */
export const HOLDS_WORDS: Readonly<Record<string, readonly string[]>> = {
  tool_annotations: ["Only tools the server marks read-only"],
  oauth_scopes: ["Only the Read-only scopes"],
  both: ["Only the Read-only scopes", "Only tools the server marks read-only"],
};

/** How a client proves itself, as a member reads it. */
export const CLIENT_PROOF_WORDS: Readonly<Record<string, string>> = { none: "No client secret", client_secret_post: "Client secret, form field", client_secret_basic: "Client secret, HTTP Basic" };

/** What is asked for where the manifest names no scopes: a hosted server is asked for those it lists. */
const unnamed = (hosted: boolean): string => (hosted ? "whatever the server lists" : "server default");

type Line = JSX.Element | string;

/** Words already escaped, as code: each whole on its line, never split at a hyphen (`--status`), unless it is longer than one. */
const worded = (words: readonly string[]) => <code>{words.map((w, i) => [i > 0 ? " " : "", <span class="arg">{w}</span>])}</code>;

/** A value of the manifest's as it is written, unseen characters shown. */
const code = (s: string) => worded(visible(s).split(" "));

/** A name and its value (`NAME=value`): broken after its `=` where the two do not fit on a line, each then whole. */
const setting = (s: string) => {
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
const slashed = (s: string) => (
  <code>
    <For each={visible(s).split(/(?<=\/)(?!\/)/)}>{(p) => <><span class="arg">{p}</span><wbr /></>}</For>
  </code>
);

/** What the lines under it belong to: a level, a way in, or both. */
const named = (...of: (string | undefined)[]): Line[] => {
  const words = of.filter(Boolean).join(DOT);
  return words ? [<span class="um-int-runs-k">{words}</span>] : [];
};

/** Its way in, where there are several. */
const way = (s: PluginSignIn): string | undefined => (s.provider ? visible(s.provider) : undefined);

/** The facts of its browser sign-ins, those the manifest sets: each group of lines under its way in where there are several. */
function signInFacts(signIns: readonly PluginSignIn[]): Fact[] {
  const words = (list: readonly string[]) => (
    <span class="um-int-runs-w">
      <For each={list}>{(w) => <>{slashed(w)}{" "}</>}</For>
    </span>
  );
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
  // What the manifest gives a setup field an address names in braces: the address says no host of its own there.
  const fills = (s: PluginSignIn, ...urls: (string | undefined)[]): Line[] =>
    s.setup_values.filter((f) => urls.some((u) => u?.includes(`{${f.name}}`))).flatMap((f) => [...named(`{${visible(f.name)}} ${f.chosen ? "is one of" : "starts as"}`, way(s)), words(f.values)]);
  const at = (s: PluginSignIn, k: string, url: string | undefined): Line[] => (url ? [...named(k, way(s)), slashed(url)] : []);
  put(
    "Addresses",
    signIns.flatMap((s) => [...at(s, "Opens", s.authorize_url), ...at(s, "Gets a code from", s.device_url), ...at(s, "Gets tokens from", s.token_url), ...at(s, "Signs out at", s.revoke_url), ...fills(s, s.authorize_url, s.token_url)]),
  );
  add("Parameters", (s) => Object.entries(s.extra_params).map(([k, v]) => setting(`${k}=${v}`)), { help: PARAMS_HELP });
  put(
    "Scopes",
    signIns.flatMap((s) => s.scopes.flatMap((x) => [...named(x.level ? wordOf(LEVEL_WORD, x.level) : undefined, way(s)), x.scopes.length ? words(x.scopes) : `None specified (${unnamed(s.hosted)})`])),
  );
  add("Client", (s) => [
    ...(s.registration ? [wordOf(CLIENT_WORDS, s.registration)] : []),
    ...(s.cimd_url ? [slashed(s.cimd_url)] : []),
    ...(s.client_id ? (fromField(s.client_id) ? ["Client ID from setup", ...fills(s, s.client_id)] : [code(s.client_id)]) : []),
    ...(s.token_endpoint_auth_method ? [wordOf(CLIENT_PROOF_WORDS, s.token_endpoint_auth_method)] : []),
  ]);
  add("Redirect URI", (s) => (s.redirect_uri ? (fromField(s.redirect_uri) ? ["Address from setup", ...fills(s, s.redirect_uri)] : [slashed(s.redirect_uri)]) : []));
  add("Read-only limits", (s) => [
    ...(s.read_only_enforcement ? [wordOf(HOLDS_WORDS, s.read_only_enforcement)].flat() : []),
    ...(s.require_granted_scope ? ["Server must confirm the scopes it granted"] : []),
  ]);
  add("Accepts tokens for", (s) => s.token_audiences.map(slashed), { help: TOKENS_HELP });
  return facts;
}

/** An extra port on one line: the port or its field, what fills the field in, and how it is held as a tag. */
function portLine(p: PluginEgressPort): JSX.Element {
  const x = portSays(p);
  return (
    <span class="um-int-runs-port">
      <code>{x.port}</code>{" "}
      {x.from ? <span class="um-int-runs-meta">{x.from}</span> : null}{" "}
      <span class="um-int-runs-tag">{x.held}</span>
    </span>
  );
}

/** What a way in's own variables' fact says under them. */
export const WAY_HELP = "Only when signed in this way.";

/** Variables with their values, a line each. */
export const setLines = (set: Record<string, string>): string[] => Object.entries(set).map(([k, v]) => `${k}=${v}`);

/** The variables each way in sets on its own profiles' runs: a fact for each way, named as its setup steps are. */
export function wayVariables(r: Pick<PluginRuns, "provider_env_overrides">): { k: string; lines: string[] }[] {
  return Object.entries(r.provider_env_overrides ?? {}).map(([way, set]) => ({ k: `Variables${DOT}${visible(way)}`, lines: setLines(set) }));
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
 * limits, Accepts tokens for). Other machines: Access (`others`), Helper programs, Network, Extra ports, said whatever
 * Access is: read before Approve, and before turning it back on. Plugin file: Machine (a hosted server's, which runs on
 * none), File, Checksum. `runs`: none from a hub that says nothing of it, which may name its `program`.
 */
export function detailGroups(runs: PluginRuns | undefined, opts: { machine: string; others: OthersAt; shut?: ShutWhy; program?: string; file?: string; hash?: string; hashHelp?: string }): DetailGroup[] {
  const lines = (k: string, of: (JSX.Element | string)[], more: Partial<Fact> = {}): Fact[] => (of.length ? [{ k, v: <Lines lines={of} />, long: true, ...more }] : []);
  const what: Fact[] = [];
  const signIn: Fact[] = [];
  const others: Fact[] = [];
  const file: Fact[] = [];
  const hosted = runs?.mode === "remote_mcp";
  if (!runs && opts.program) what.push({ k: "Command", v: code(opts.program), long: true });
  if (runs) {
    const i = runs.install;
    const downloads = [...(i?.downloads ?? []).flatMap((d) => [...named(PLATFORM_WORDS[d.platform] ?? visible(d.platform)), slashed(d.url)]), ...(i?.constraints ?? []).map(code)];
    what.push(
      ...(hosted ? lines("Address", servers(runs).map(slashed)) : [{ k: "Command", v: worded(runWords(runs)), long: true }]),
      ...lines("Variables", setLines(runs.env_overrides).map(setting)),
      ...wayVariables(runs).flatMap((w) => lines(w.k, w.lines.map(setting), { help: WAY_HELP })),
      { k: "Installs", v: downloads.length ? <Lines lines={[installSays(i, runs.command), ...downloads]} /> : installSays(i, runs.command), long: downloads.length > 0 },
      ...lines("Triggers", runs.triggers.flatMap((t) => [...named(visible(t.name), everySays(t)), worded(runWords({ command: runs.command, args: [...runs.args, ...t.args] }))])),
      ...lines("Profile files", runs.seed_files.map(code)),
      ...lines("More variables", moreVariables(runs).map(code)),
      ...lines("Secret variables", runs.secret_envs.map(code), { help: SECRETS_HELP }),
    );
    signIn.push(...lines("Steps", runs.setup.flatMap((x) => [...named(setupSays(x)), worded(setupWords(runs, x))]), { help: SETUP_HELP }), ...signInFacts(runs.sign_ins ?? []));
    others.push({ k: "Access", ...otherMachinesSays(opts.others, opts.machine, runs, opts.shut) });
    if (!hosted) {
      const helpers = runs.exec_helpers ?? [];
      if (helpers.length) {
        const words = (
          <span class="um-int-runs-w">
            <For each={helpers}>{(h) => <>{code(h)}{" "}</>}</For>
          </span>
        );
        others.push({ k: "Helper programs", v: words, long: true });
      }
      others.push(...(runs.network_hosts.length ? lines("Network", runs.network_hosts.map(code), { help: NETWORK_HELP }) : [{ k: "Network", v: runs.offline ? NETWORK_OFFLINE : NETWORK_NONE }]), ...lines("Extra ports", (runs.egress_ports ?? []).map(portLine), { help: PORTS_HELP }));
    }
  }
  if (hosted) file.push({ k: "Machine", v: opts.machine });
  if (opts.file) file.push({ k: "File", v: slashed(opts.file), long: true });
  if (opts.hash) file.push({ k: "Checksum", v: code(opts.hash), long: true, ...(opts.hashHelp ? { help: opts.hashHelp } : {}) });
  return [
    { name: "What it runs", facts: what },
    { name: "Sign-in", facts: signIn },
    { name: "Other machines", facts: others },
    { name: "Plugin file", facts: file },
  ].filter((g) => g.facts.length);
}

/** The technical details, behind one line that opens them; nothing where the hub says none of it. */
export function TechnicalDetails(props: { runs?: PluginRuns; machine: string; others: OthersAt; shut?: ShutWhy; program?: string; file?: string; hash?: string; hashHelp?: string }): JSX.Element {
  const groups = createMemo(() => detailGroups(props.runs, props));
  return (
    <Show when={groups().length}>
      <Fold summary="Technical details" class="um-int-tech">
        <For each={groups()}>
          {(g) => (
            <section class="um-int-tech-g" aria-label={g.name}>
              <h3>{g.name}</h3>
              <Facts label={g.name} facts={g.facts} />
            </section>
          )}
        </For>
      </Fold>
    </Show>
  );
}
