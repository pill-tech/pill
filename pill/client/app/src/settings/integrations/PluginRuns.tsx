// Settings → Integrations: what one of the member's own plugins runs (INTEGRATIONS_UNIFIED_SPEC 5.3, 7.3), read from
// the manifest the hub checked or keeps. In full under Add custom plugin's check and on the plugin's page: its command
// line, variables, install, triggers, its sign-in and check steps (run outside the limits agents are held to), what its
// browser sign-ins set (their addresses, the parameters added, scopes, a hosted server's client), what each profile adds,
// the variables its secrets reach it in (names alone), whether other machines may call it, the hosts and extra ports they
// reach and the helper programs they may start, and its manifest's hash. Approve's confirm keeps what decides it.
//
// The words are pure (`runLine`, `installSays`, `everySays`, `setupSays`, `otherMachinesSays`, `runsFacts`) so the
// tests read them without a page; `PluginRunsSection` lays them out as Facts, each value that is code on a line of its
// own. Every code string is drawn through `visible`, so a control, bidi, zero-width, line-separator or blank-looking
// filler character is shown as an escape, never hidden or reordering what is around it.

import { For, Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Facts } from "../../kit";
import type { Fact } from "../../kit";
import { LSection } from "../DetailParts";
import { LEVEL_WORD } from "./catalog";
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

/** What it runs, as one command line: its program and the arguments always passed first, or a hosted server's address. */
export function runLine(r: Pick<PluginRuns, "mode" | "command" | "args" | "remote_mcp_url">): string {
  if (r.mode === "remote_mcp") return visible(r.remote_mcp_url ?? "");
  return [r.command ?? "", ...r.args].filter(Boolean).map(shellWord).join(" ");
}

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
  return s.provider ? `${word}, ${visible(s.provider)}` : word;
}

/** What a setup step runs: the program with its own arguments and the step's, or the MCP tool it calls. */
export function setupLine(r: Pick<PluginRuns, "mode" | "command" | "args">, s: PluginRuns["setup"][number]): string {
  if (s.mcp_tool) return [visible(s.mcp_tool), ...s.args.map(visible)].join(" ");
  return runLine({ mode: "cli", command: r.command, args: [...r.args, ...s.args] });
}

/** How many setup steps, in words. */
export const stepsSays = (n: number): string => (n === 1 ? "1 step" : `${n} steps`);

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

/** What a hosted server's Other machines fact says: the hub calls it itself, for every machine (r1). */
export const HOSTED_EVERYWHERE = "Hosted server, all machines";

/**
 * Whether other machines may call it, as a fact: a hosted server's is the hub's own call for every machine (r1); one
 * kept to its own machine (`local_host_only`) as an MCP server runs there unconfined, and says so. `pending`: it waits
 * for Approve, which is what lets them.
 */
export function otherMachinesSays(allowed: boolean, machine: string, r?: Pick<PluginRuns, "mode" | "local_host_only">, pending = false): string {
  if (r?.mode === "remote_mcp") return HOSTED_EVERYWHERE;
  if (!allowed) return pending ? "Cannot call it until approved" : "Cannot call it";
  return r?.local_host_only && r.mode === "stdio_mcp" ? `Can call it through ${machine}, not sandboxed` : `Can call it through ${machine}`;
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

/** What the hosts' fact says under them. */
export const NETWORK_HELP = "What a call from another machine may reach, plus the site or server a profile names.";

/** What the helper programs' fact says under them. */
export const HELPERS_HELP = "What else a call from another machine may start.";

/** What the extra ports' fact says under them. */
export const PORTS_HELP = "Besides 443, for calls from other machines.";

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
export const CLIENT_PROOF_WORDS: Readonly<Record<string, string>> = { none: "No client secret", client_secret_post: "Client secret in the request form", client_secret_basic: "Client secret in the request header" };

/** What is asked for where the manifest names no scopes: a hosted server is asked for those it lists. */
const unnamed = (hosted: boolean): string => (hosted ? "whatever the server lists" : "server default");

/** How many scopes a sign-in asks for at a level, as the confirm says it: `Read-only 5`, `Standard: server default`. */
export function scopeCount(x: PluginSignIn["scopes"][number], hosted = false): string {
  const level = x.level ? wordOf(LEVEL_WORD, x.level) : "";
  const none = unnamed(hosted);
  if (!x.scopes.length) return level ? `${level}: ${none}` : `${none[0]!.toUpperCase()}${none.slice(1)}`;
  return level ? `${level} ${x.scopes.length}` : String(x.scopes.length);
}

type Line = JSX.Element | string;

/** What the lines under it belong to: a level, a way in, or both. */
const named = (...of: (string | undefined)[]): Line[] => {
  const words = of.filter(Boolean).join(", ");
  return words ? [<span class="um-int-runs-k">{words}</span>] : [];
};

/** Its way in, where there are several. */
const way = (s: PluginSignIn): string | undefined => (s.provider ? visible(s.provider) : undefined);

/** Every level's count on one line, which breaks between levels alone: a list cut short never reads as its first level. */
export const scopeCounts = (s: Pick<PluginSignIn, "scopes" | "hosted">): string => s.scopes.map((x) => scopeCount(x, s.hosted).replaceAll(" ", "\u00a0")).join(", ");

/** The facts of its browser sign-ins, those the manifest sets: each group of lines under its way in where there are several. */
function signInFacts(signIns: readonly PluginSignIn[], brief?: boolean): Fact[] {
  const code = (s: string) => <code>{visible(s)}</code>;
  // An address or a scope: broken after a slash where it does not fit, so its host and its last word stay whole.
  const slashed = (s: string) => (
    <code class="um-int-runs-u">
      <For each={visible(s).split(/(?<=\/)(?!\/)/)}>{(p) => <>{p}<wbr /></>}</For>
    </code>
  );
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
    "Sign-in addresses",
    signIns.flatMap((s) => [...at(s, "Opens", s.authorize_url), ...at(s, "Gets a code from", s.device_url), ...at(s, "Gets tokens from", s.token_url), ...at(s, "Signs out at", s.revoke_url), ...fills(s, s.authorize_url, s.token_url)]),
  );
  add("Sign-in parameters", (s) => Object.entries(s.extra_params).map(([k, v]) => code(`${k}=${v}`)), brief ? {} : { help: PARAMS_HELP });
  if (brief) {
    add("Scopes", (s) => (s.scopes.length ? [scopeCounts(s)] : []), { long: signIns.some((s) => !!s.provider) });
    return facts;
  }
  put(
    "Scopes",
    signIns.flatMap((s) => s.scopes.flatMap((x) => [...named(x.level ? wordOf(LEVEL_WORD, x.level) : undefined, way(s)), x.scopes.length ? words(x.scopes) : `None specified (${unnamed(s.hosted)})`])),
  );
  add("Sign-in client", (s) => [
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
  return Object.entries(r.provider_env_overrides ?? {}).map(([way, set]) => ({ k: `Variables, ${visible(way)}`, lines: setLines(set) }));
}

/** The variables said by name alone: none a way in sets, whose value `wayVariables` says. */
export function moreVariables(r: Pick<PluginRuns, "extra_envs" | "provider_env_overrides">): string[] {
  const said = new Set(Object.values(r.provider_env_overrides ?? {}).flatMap((set) => Object.keys(set)));
  return r.extra_envs.filter((name) => !said.has(name));
}

/**
 * The facts: Runs, Variables (every run's, then each way in's), Installs, Triggers, Sign-in and checks, what its browser
 * sign-ins set (Sign-in addresses, Sign-in parameters, Scopes, Sign-in client, Redirect URI, Read-only limits, Accepts
 * tokens for), Profile files, More variables, Secret variables, what calls from other machines are allowed (Other
 * machines, Helper programs, Network, Extra ports: always together, in that order) and Manifest. `brief` (Approve's
 * confirm) keeps what decides it: Runs, Installs, Other machines, Helper programs, Extra ports, how many setup steps, the
 * sign-in addresses and parameters in full, how many scopes each level asks for and the hash's first 12 characters; the
 * page and the check show it all. `proxyAllowed`: what holds on its page (the owner's switch, where its machine lets a
 * call in), over the hub's default on. `pending`: it can be approved now, so Network says the hosts approving opens. The
 * helper programs and extra ports are said whatever either is: read before Approve, and before turning it back on.
 */
export function runsFacts(r: PluginRuns, opts: { machine: string; hash?: string; brief?: boolean; hashHelp?: string; proxyAllowed?: boolean; pending?: boolean }): Fact[] {
  const code = (s: string) => <code>{visible(s)}</code>;
  const set = setLines(r.env_overrides);
  const more = moreVariables(r);
  const i = r.install;
  const others = opts.proxyAllowed ?? r.proxy_allowed;
  const helpers = r.mode === "remote_mcp" ? [] : (r.exec_helpers ?? []);
  const ports = r.mode === "remote_mcp" ? [] : (r.egress_ports ?? []);
  // What a call from another machine is allowed, kept together.
  const elsewhere: Fact[] = [{ k: "Other machines", v: otherMachinesSays(others, opts.machine, r, opts.pending) }];
  if (helpers.length) {
    const words = (
      <span class="um-int-runs-w">
        <For each={helpers}>{(h) => <>{code(h)}{" "}</>}</For>
      </span>
    );
    elsewhere.push({ k: "Helper programs", v: words, long: true, ...(opts.brief ? {} : { help: HELPERS_HELP }) });
  }
  if ((others || opts.pending) && r.mode !== "remote_mcp" && !opts.brief) {
    elsewhere.push(r.network_hosts.length ? { k: "Network", v: <Lines lines={r.network_hosts.map(code)} />, long: true, help: NETWORK_HELP } : { k: "Network", v: "None", help: NETWORK_HELP });
  }
  if (ports.length) elsewhere.push({ k: "Extra ports", v: <Lines lines={ports.map(portLine)} />, long: true, ...(opts.brief ? {} : { help: PORTS_HELP }) });
  const facts: Fact[] = [{ k: r.mode === "remote_mcp" ? "Server" : "Runs", v: code(runLine(r)), long: true }];
  if (set.length && !opts.brief) facts.push({ k: "Variables", v: <Lines lines={set.map(code)} />, long: true });
  if (!opts.brief) facts.push(...wayVariables(r).map((w): Fact => ({ k: w.k, v: <Lines lines={w.lines.map(code)} />, long: true, help: WAY_HELP })));
  const downloads = opts.brief ? [] : (i?.downloads ?? []).map((d) => <>{`${PLATFORM_WORDS[d.platform] ?? visible(d.platform)}: `}{code(d.url)}</>);
  const bounds = opts.brief ? [] : (i?.constraints ?? []).map(code);
  facts.push({ k: "Installs", v: downloads.length || bounds.length ? <Lines lines={[installSays(i, r.command), ...downloads, ...bounds]} /> : installSays(i, r.command), long: downloads.length > 0 || bounds.length > 0 });
  if (opts.brief) facts.push(...elsewhere);
  if (r.triggers.length && !opts.brief) {
    facts.push({
      k: "Triggers",
      v: <Lines lines={r.triggers.flatMap((t) => [`${visible(t.name)}. ${everySays(t)}`, <code>{runLine({ mode: "cli", command: r.command, args: [...r.args, ...t.args] })}</code>])} />,
      long: true,
    });
  }
  if (r.setup.length && opts.brief) facts.push({ k: "Sign-in and checks", v: stepsSays(r.setup.length) });
  if (r.setup.length && !opts.brief) {
    facts.push({ k: "Sign-in and checks", v: <Lines lines={r.setup.flatMap((x) => [setupSays(x), <code>{setupLine(r, x)}</code>])} />, long: true, help: SETUP_HELP });
  }
  facts.push(...signInFacts(r.sign_ins ?? [], opts.brief));
  if (r.seed_files.length && !opts.brief) facts.push({ k: "Profile files", v: <Lines lines={r.seed_files.map(code)} />, long: true });
  if (more.length && !opts.brief) facts.push({ k: "More variables", v: <Lines lines={more.map(code)} />, long: true });
  if (r.secret_envs.length && !opts.brief) facts.push({ k: "Secret variables", v: <Lines lines={r.secret_envs.map(code)} />, long: true, help: SECRETS_HELP });
  if (!opts.brief) facts.push(...elsewhere);
  if (opts.hash) facts.push({ k: "Manifest", v: code(opts.brief ? `${opts.hash.slice(0, 19)}…` : opts.hash), long: !opts.brief, ...(opts.hashHelp ? { help: opts.hashHelp } : {}) });
  return facts;
}

/** The section, where the hub said what it runs. */
export function PluginRunsSection(props: { runs?: PluginRuns; machine: string; hash?: string; hashHelp?: string; proxyAllowed?: boolean; pending?: boolean; id?: string }): JSX.Element {
  return (
    <Show when={props.runs}>
      {(r) => (
        <LSection name="What it runs" id={props.id} class="um-int-runs-sec">
          <Facts label="What it runs" facts={runsFacts(r(), { machine: props.machine, hash: props.hash, hashHelp: props.hashHelp, proxyAllowed: props.proxyAllowed, pending: props.pending })} />
        </LSection>
      )}
    </Show>
  );
}
