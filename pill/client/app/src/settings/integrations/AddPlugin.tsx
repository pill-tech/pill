// Settings → Integrations → Add custom plugin (INTEGRATIONS_UNIFIED_SPEC 5.3; the foot of the preview's `int-2-area.js`).
//
// One choice, one form, and what came of it. From a file: the path of a `pill-plugin.json` on a machine, checked
// there, then what it adds and "Add plugin". Ask an agent: what it should connect to, and a brief shown before it is
// sent, opened in a new thread. The page has one primary at a time. A plugin always starts In test: agents cannot use
// it until the member approves it on its page. A hub that has no plugin commands (its catalog lists no plugins, or it
// refuses `integration.plugin_*` by name) gets no Check or Add button that can only fail: the page says so instead.

import { Show, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { discussBrief } from "../../route";
import type { Brief } from "../../route";
import { plainWords } from "../../shell/refusals";
import { Btn, Facts, Field, Seg } from "../../kit";
import { LActs, LPage, LRows, LSection } from "../DetailParts";
import { LChoice, Why } from "../Form";
import { leaveSettings } from "../areaPage";
import type { GoTo } from "../areaPage";
import { PLUGINS_NOT_HERE, hereMachine, pluginAdd, pluginCheck, readRuns, reloadCatalog, useListsPlugins, useMachines } from "./api";
import { categoryOf, machineIn, machineName } from "./catalog";
import { TechnicalDetails, runsOn } from "./PluginRuns";
import { pluginShut } from "./PluginDetail";
import { IntegrationIcon } from "./parts";
import { parsePluginIcon } from "./iconParse";
import type { PluginRuns } from "./types";

/** The file a plugin is described by. */
export const PLUGIN_FILE = "pill-plugin.json";

/** What is wrong with a path before it is checked, or "" (5.3). */
export function pathProblem(path: string): string {
  const p = path.trim();
  if (!p) return "Give the file's full path.";
  if (!/(^|[/\\])pill-plugin\.json$/.test(p)) return `The file must be named ${PLUGIN_FILE}.`;
  return "";
}

/** A refusal of the check that says the file is not there. */
// Not "missing": a manifest's own check says that of a field ("install is missing"), never of the file.
const missing = (reason: string) => /no (such )?file|not found|does not exist|doesn't exist|enoent/i.test(reason);

/** What the check's hash is for, under it: Add takes the file only as it was checked. */
export const PIN_SAYS = "Adding it refuses the file if it changes after this check.";

/** What a screen reader hears when a check lands. */
export const checkedSays = (name: string): string => `${name} passed the check. What it adds is below.`;

/** What a refused Add says when the file changed since its check: check it again. */
export const CHANGED_SAYS = "The file changed after it was checked. Check it again, then add it.";

/** A refused Add, in words: the file changed since its check, or the hub's reason. */
export const addRefused = (reason: string): string => (/changed since it was checked/i.test(reason) ? CHANGED_SAYS : plainWords(reason, "Not added"));

/** What a plugin page says when the hub has no plugin commands yet: never a fault of the file or its path. */
export const PLUGINS_NOT_HERE_SAYS = "This hub cannot add your own plugins yet. Update Pill on it, then try again.";

/** What a refused check says: the hub cannot add plugins; no file there; or the hub's reason, in words. */
export function checkRefused(reason: string, machine: string): string {
  if (reason === PLUGINS_NOT_HERE) return PLUGINS_NOT_HERE_SAYS;
  if (missing(reason)) return `No file at that path on ${machine}.`;
  return plainWords(reason, "This file did not pass the check.");
}

/** The brief an agent is sent for a plugin, a paragraph each (5.3): shown before it is sent. */
export function pluginBriefLines(ask: string): string[] {
  return [
    "Build a Pill plugin for this:",
    ask.trim(),
    `Write a ${PLUGIN_FILE} of the integration kind, with the command-line tool or MCP server it runs beside it. If it needs a sign-in, say which kind. If it watches for events, check on a timer or hold a stream: no webhooks.`,
    AGENT_MANAGED_BRIEF,
    "Leave it in test. I will approve it in Settings, Integrations.",
  ];
}

/**
 * The brief's word for a cloud, VPS or infrastructure plugin: how its agents make a server and attach it as an
 * Agent-Managed sandbox, said in `agent_hints.agent_managed_node` (docs/plugins/integration.md).
 */
export const AGENT_MANAGED_BRIEF =
  "If it makes cloud servers, VPSs or VMs, fill in agent_hints.agent_managed_node as pill/docs/plugins/integration.md says: supported: true, transports, cloud_init_flag if its program takes cloud-init user data, provisioning_steps, ssh_key_setup (register the project's hub_ssh_public_key from agent_node_list with the provider once and reuse it by fingerprint, or put it in the server's authorized_keys where the provider keeps no keys), firewall_guidance, session_guidance and teardown_command.";

/** The same, as the brief a new thread opens with (nothing is sent until the member presses Start). */
export function pluginBrief(ask: string): Brief {
  return {
    project: null,
    kind: "New plugin",
    title: "Build a Pill plugin",
    facts: [["Connects to", ask.trim()]],
    instruction: pluginBriefLines(ask).join("\n\n"),
    prompt: "Anything else the plugin should do?",
  };
}

interface Checked {
  file: string;
  node: string;
  name: string;
  kind: string;
  category: string;
  program: string;
  /** `sha256:` of the text checked, where the hub said one: Add is pinned to it. */
  hash: string;
  runs?: PluginRuns;
  /** Its icon's SVG, where its manifest names one. */
  iconSvg?: string;
}

/** "From a file" where the hub can add plugins; where it cannot, that said in their place. */
function FromFileOrNot(props: { go: GoTo }): JSX.Element {
  const lists = useListsPlugins();
  const [refused, setRefused] = createSignal(false);
  return (
    <Show when={lists() !== false && !refused()} fallback={<p class="us-none um-int-add-no">{PLUGINS_NOT_HERE_SAYS}</p>}>
      <FromFile go={props.go} notHere={() => setRefused(true)} />
    </Show>
  );
}

function FromFile(props: { go: GoTo; notHere: () => void }): JSX.Element {
  const machines = useMachines();
  // A plugin is read on one machine: any of the member's own that is connected (never a cloud sandbox).
  const hosts = createMemo(() => machines().filter((m) => m.connected && !m.cloud));
  const [picked, setPicked] = createSignal("");
  const host = () => {
    const h = hosts();
    const p = picked();
    if (p && h.some((m) => m.id === p)) return p;
    return (h.find((m) => m.id === hereMachine()) ?? h.find((m) => m.hub) ?? h[0])?.id ?? "";
  };
  const [path, setPath] = createSignal("");
  const [error, setError] = createSignal("");
  const [checking, setChecking] = createSignal(false);
  const [adding, setAdding] = createSignal(false);
  const [why, setWhy] = createSignal("");
  const [done, setDone] = createSignal<Checked | null>(null);
  let field: HTMLInputElement | HTMLTextAreaElement | undefined;

  const check = async () => {
    if (checking()) return;
    setDone(null);
    setWhy("");
    const file = path().trim();
    const no = pathProblem(file) || (host() ? "" : "Connect a machine first.");
    if (no) {
      setError(no);
      return field?.focus();
    }
    setError("");
    setChecking(true);
    const node = host();
    const a = await pluginCheck(file, node);
    setChecking(false);
    if (!a.ok && a.reason === PLUGINS_NOT_HERE) return props.notHere();
    if (!a.ok) {
      setError(checkRefused(a.reason, machineIn(machines(), node)));
      return field?.focus();
    }
    const o = a.output;
    setDone({
      // The file as its machine found it (links followed), so Add reads the one that was checked.
      file: o.file || file,
      node,
      name: o.name || file.split(/[/\\]/).slice(-2, -1)[0] || "Plugin",
      kind: (o.plugin_kind ?? o.kind) === "mcp" ? "MCP server" : "Command-line tool",
      category: categoryOf(o.category)?.name ?? "",
      program: o.program ?? "",
      hash: o.manifest_sha256 ?? "",
      runs: readRuns(o.execution),
      ...(typeof o.icon_svg === "string" && o.icon_svg.trim() ? { iconSvg: o.icon_svg } : {}),
    });
  };
  const add = async () => {
    const d = done();
    if (!d || adding()) return;
    setWhy("");
    setAdding(true);
    const a = await pluginAdd(d.file, d.node, d.hash || undefined);
    setAdding(false);
    if (!a.ok && a.reason === PLUGINS_NOT_HERE) return props.notHere();
    if (!a.ok && addRefused(a.reason) === CHANGED_SAYS) {
      // What was checked is gone: no Add of it again, only a new check (Check file is the primary once more).
      setDone(null);
      setError(CHANGED_SAYS);
      return field?.focus();
    }
    if (!a.ok) return void setWhy(addRefused(a.reason));
    reloadCatalog();
    props.go("integrations", a.output.id ? ["plugins", a.output.id] : []);
  };

  return (
    <>
      <form
        class="us-form"
        onSubmit={(e) => {
          e.preventDefault();
          void check();
        }}
      >
        <Field
          label="Plugin file"
          mono
          placeholder={`~/weatherdesk/${PLUGIN_FILE}`}
          hint={`The ${PLUGIN_FILE} that describes the tool.`}
          value={path()}
          error={error() || undefined}
          ref={(el) => (field = el)}
          onInput={(v) => {
            setPath(v);
            setError("");
            setDone(null);
          }}
        />
        {/* The machine only when more than one can run it. */}
        <Show when={hosts().length > 1}>
          <LRows>
            <LChoice
              name="On"
              value={host()}
              options={hosts().map((m) => ({ value: m.id, name: m.name }))}
              onChange={(v) => {
                setPicked(v);
                setDone(null);
                return true;
              }}
            />
          </LRows>
        </Show>
        <LActs>
          <Btn type="submit" kind={done() ? "" : "pri"} disabled={checking()} aria-busy={checking() ? "true" : undefined}>
            {checking() ? "Checking" : "Check file"}
          </Btn>
        </LActs>
      </form>
      {/* One line is said when a check lands; the facts under it are read at the reader's own pace. */}
      <p class="u-sr" role="status">
        {done() ? checkedSays(done()!.name) : ""}
      </p>
      <div class="um-int-add-out">
        <Show when={done()}>
          {(d) => (
            <>
              <LSection name="What it adds">
                <Facts
                  facts={[
                    { k: "Name", v: d().name },
                    { k: "Kind", v: d().kind },
                    // Its own icon, as threads and Settings will show it; without one (or one that cannot be drawn), the default.
                    {
                      k: "Icon",
                      v: (
                        <span class="um-int-add-ic">
                          <IntegrationIcon kind="plugin" svg={d().iconSvg} size={26} />
                          {parsePluginIcon(d().iconSvg) ? "" : "Default"}
                        </span>
                      ),
                    },
                    { k: "Runs on", v: runsOn(d().runs, machineName(machines(), d().node)) },
                    ...(d().category ? [{ k: "Listed under", v: d().category }] : []),
                    { k: "Starts", v: "Waiting for approval", help: "Agents cannot use it until you approve it." },
                  ]}
                />
              </LSection>
              <TechnicalDetails runs={d().runs} machine={machineName(machines(), d().node)} others="test" shut={pluginShut(d(), d().node, machines(), machines.loaded())} program={d().program} file={d().file} hash={d().hash || undefined} hashHelp={PIN_SAYS} />
              <LActs>
                <Btn kind="pri" disabled={adding()} aria-busy={adding() ? "true" : undefined} onClick={() => void add()}>
                  Add plugin
                </Btn>
              </LActs>
              <Why why={why()} />
            </>
          )}
        </Show>
      </div>
    </>
  );
}

function AskAgent(): JSX.Element {
  const [ask, setAsk] = createSignal("");
  const [error, setError] = createSignal("");
  const [written, setWritten] = createSignal("");
  let field: HTMLInputElement | HTMLTextAreaElement | undefined;
  const write = () => {
    const text = ask().trim();
    if (!text) {
      setWritten("");
      setError("Say what the plugin is for.");
      return field?.focus();
    }
    setError("");
    setWritten(text);
  };
  return (
    <>
      <form
        class="us-form"
        onSubmit={(e) => {
          e.preventDefault();
          write();
        }}
      >
        <Field
          label="What should it connect to?"
          multiline
          placeholder="Track my parcels and tell me when one is out for delivery"
          value={ask()}
          error={error() || undefined}
          ref={(el) => (field = el)}
          onInput={(v) => {
            setAsk(v);
            setError("");
          }}
        />
        <LActs>
          <Btn type="submit" kind={written() ? "" : "pri"}>
            Write the brief
          </Btn>
        </LActs>
      </form>
      <div class="um-int-add-out" role="status">
        <Show when={written()}>
          {(t) => (
            <>
              <LSection name="Brief" note="Not sent">
                <div class="um-int-brief">
                  {pluginBriefLines(t()).map((p) => (
                    <p>{p}</p>
                  ))}
                </div>
              </LSection>
              <LActs>
                <Btn
                  kind="pri"
                  icon="i-compose"
                  onClick={() => {
                    // As `BuildWithAgent` does: Settings closes, and the new thread waits, Not sent, for Start.
                    const b = pluginBrief(t());
                    leaveSettings();
                    discussBrief(b);
                  }}
                >
                  Open in a new thread
                </Btn>
              </LActs>
            </>
          )}
        </Show>
      </div>
    </>
  );
}

/** `…/plugins/add`. */
export function AddPlugin(props: { go: GoTo }): JSX.Element {
  const [how, setHow] = createSignal<"file" | "agent">("file");
  // A hub that cannot add plugins: nothing an agent builds could be approved here either, so only that is said.
  const lists = useListsPlugins();
  return (
    <LPage>
      <Show when={lists() !== false}>
        <Seg
          label="How to add it"
          value={how()}
          options={[
            { value: "file", name: "From a file" },
            { value: "agent", name: "Ask an agent" },
          ]}
          onChange={setHow}
        />
      </Show>
      <div class="um-int-add">
        <Show when={how() === "agent" && lists() !== false} fallback={<FromFileOrNot go={props.go} />}>
          <AskAgent />
        </Show>
      </div>
    </LPage>
  );
}
