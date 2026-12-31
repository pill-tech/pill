// Skills (UNIFIED_SPEC 7.12, Skills; Settings 16): the skills the hub keeps for the whole workspace, and who gets each.
// It takes the place of each machine's own list "Skills" on the shipped Places tab. Pages: the list
// (`#/settings/skills`), adding one from a folder (`/add`), a skill's page (`/<short name>`) and a text file's page
// (`/<short name>/<path>`). Sends `skill.create`, `skill.update`, `skill.put_files`, `skill.set_access`,
// `skill.delete`; reads `skill.get_file`.
//
// The area is U5-A's `AreaDef` (`skillsArea`): its pages draw their bodies on the ledger's parts and never their own
// name or Back, which the shell draws from `title`. Its rows are read once for the shell and the pages alike
// (`skillRows`), so `title` says "Not found" only once they have loaded and the skill asked for is not among them.
//
// Also the second kind of "Access" (7.12, "The section Access"), written once and shared with MCP servers: who gets a
// skill or a server (`audience`) and where it is used (`runtime`). Nothing is bound to either, so no change asks first.

import { For, Show, createMemo, createRoot, createSignal, onCleanup, runWithOwner } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { isMachine } from "@pill/sync";
import type { Row } from "@pill/sync";
import { read, send, useHealth, useRows, useRowsLoaded } from "../sync";
import { Ic, str } from "../ui";
import { ago, size } from "../kit/say";
import { toast } from "../kit/Toast";
import { Field } from "../kit/Field";
import { Search as KitSearch } from "../kit/Search";
import { phone } from "../kit/frame";
import { MidPath } from "../files/MidPath";
import { LChoice, LCode, LSubset, LSwitch, LText, Why } from "./Form";
import type { Wrote } from "./Form";
import { LActs, LDanger, LEmpty, LPage, LRow, LRows, LSection } from "./DetailParts";
import { Confirm } from "./Overlay";
import { plainWords } from "../shell/refusals";
import { awaySaid, awayWord, machineHealth } from "./placesWords";
import { shared } from "./areaPage";
import type { AreaDef, AreaProps } from "./areaPage";
import { notFound } from "./shared";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { manyOf } from "./listWords";
import { factComma } from "./commas";

// ------------------------------------------------------------------ limits (`crates/proto/src/skills_mcp.rs`)

export const SKILL_FILES_MOST = 1024;
export const SKILL_FILE_MOST = 2 * 1024 * 1024;
export const SKILL_MD_MOST = 512 * 1024;
export const SKILL_BUNDLE_MOST = 10 * 1024 * 1024;
export const SKILLS_MOST = 500;
export const SKILL_NAME_MOST = 120;
export const SKILL_DESCRIPTION_MOST = 500;
/** Past this many skills the list has a search field. */
export const SEARCH_FROM = 12;

// ------------------------------------------------------------------ words

/** The area's own line on the list of areas: it counts nothing. */
export function skillsLine(n: number): string {
  return n === 0 ? t("settings.skills.noSkillsYet") : n === 1 ? t("settings.skills.n1Skill") : t("settings.skills.skills", { n });
}

/** Names as a list says them: "Atlas", "Atlas and Northwind", then "{n} projects". */
export function listed(names: string[], many = "projects"): string {
  if (names.length <= 1) return names.join("");
  if (names.length === 2) return t("settings.devices.and", { names: names[0]!, names2: names[1]! });
  return manyOf(names.length, many);
}

// ------------------------------------------------------------------ the access policy (`AccessPolicy`)

export type NodeScope = { kind: "none" } | { kind: "all" } | { kind: "specific"; nodes: string[] };
export type Audience = { kind: "all" } | { kind: "scoped"; projects: string[]; assistant: boolean };
export type Runtime = { kind: "all" } | { kind: "scoped"; nodes: NodeScope; sandboxes: boolean; vms: boolean };
export interface Access {
  audience: Audience;
  runtime: Runtime;
}

/** A policy as the wire gives it, read with every default the record has: missing parts are "all". */
export function accessOf(v: unknown): Access {
  const a = (v ?? {}) as Row;
  const au = (a.audience ?? {}) as Row;
  const rt = (a.runtime ?? {}) as Row;
  const audience: Audience =
    au.kind === "scoped" ? { kind: "scoped", projects: Array.isArray(au.projects) ? (au.projects as unknown[]).map(str) : [], assistant: au.assistant === true } : { kind: "all" };
  let runtime: Runtime = { kind: "all" };
  if (rt.kind === "scoped") {
    const n = (rt.nodes ?? {}) as Row;
    const nodes: NodeScope = n.kind === "all" ? { kind: "all" } : n.kind === "specific" ? { kind: "specific", nodes: Array.isArray(n.nodes) ? (n.nodes as unknown[]).map(str) : [] } : { kind: "none" };
    runtime = { kind: "scoped", nodes, sandboxes: rt.sandboxes === true, vms: rt.vms === true };
  }
  return { audience, runtime };
}

/** Who gets it, in a few words: "Everyone", the projects, "The Assistant", "{a} and the Assistant", "No one". */
export function whoWords(a: Access, project: (id: string) => string): string {
  if (a.audience.kind === "all") return t("settingsInline.skills.everyone");
  const ps = listed(a.audience.projects.map(project));
  if (ps && a.audience.assistant) return t("settings.skills.assistant", { ps });
  if (ps) return ps;
  return a.audience.assistant ? t("settings.skills.assistant2") : t("settings.skills.noOne");
}

/** Where it is used, after a comma ("on all machines", "on {machine}", "in cloud sandboxes", "in Isolated VMs", "in
 * some places"); "" everywhere; null nowhere. */
export function whereWords(a: Access, node: (id: string) => string): string | null {
  const r = a.runtime;
  if (r.kind === "all") return "";
  const kinds: string[] = [];
  if (r.nodes.kind === "all") kinds.push(t("settings.skills.allMachines"));
  else if (r.nodes.kind === "specific" && r.nodes.nodes.length === 1) kinds.push(t("settings.skills.on", { node: node(r.nodes.nodes[0]!) }));
  else if (r.nodes.kind === "specific" && r.nodes.nodes.length > 1) kinds.push(t("settings.skills.somePlaces"));
  if (r.sandboxes) kinds.push(t("settings.skills.cloudSandboxes"));
  if (r.vms) kinds.push(t("settings.skills.isolatedVms"));
  if (!kinds.length) return null;
  return kinds.length === 1 ? kinds[0]! : t("settings.skills.somePlaces");
}

/** A list row's end (7.12, Skills): "Off", "No one", "Nowhere", or who and, unless everywhere, where after a comma. */
export function accessWords(v: unknown, on: boolean, names: { project: (id: string) => string; node: (id: string) => string }): string {
  if (!on) return t("settingsInline.advancedWords.off");
  const a = accessOf(v);
  const who = whoWords(a, names.project);
  if (who === t("settings.skills.noOne")) return who;
  const where = whereWords(a, names.node);
  if (where === null) return t("settingsInline.skills.nowhere");
  return where ? `${who}${factComma()}${where}` : who;
}

/** Who loses a thing that is deleted, as its confirm says it: "Threads", "Threads in {projects}", "Threads in
 * {projects} and the Assistant", "The Assistant"; "" when no one gets it now. */
export function whoLoses(v: unknown, on: boolean, project: (id: string) => string): string {
  if (!on) return "";
  const a = accessOf(v);
  if (a.audience.kind === "all") return t("settingsInline.places.threads");
  const ps = listed(a.audience.projects.map(project));
  if (ps && a.audience.assistant) return t("settings.skills.threadsAssistant", { ps });
  if (ps) return t("settings.skills.threads", { ps });
  return a.audience.assistant ? t("settings.skills.assistant2") : "";
}

// ------------------------------------------------------------------ a folder read as a skill

/** One file of a chosen folder: its path inside the folder, its size, whether the system says it is a link. */
export interface FolderFile {
  path: string;
  size: number;
  link?: boolean;
}

/** The one sentence for a folder that cannot be a skill, or "" (7.12, Skills: the eight, in order). `mdText`: whether
 * SKILL.md read as UTF-8 (unknown: true). */
export function folderProblem(files: FolderFile[], mdText = true): string {
  const md = files.find((f) => f.path === "SKILL.md");
  if (!md) return t("settings.skills.folderHasNoSkillMd");
  if (files.some((f) => f.path.split("/").includes(".git"))) return t("settings.skills.skillCannotHoldGitFolder", { folder: ".git" });
  const link = files.find((f) => f.link);
  if (link) return t("settings.skills.skillsFilesMustInsideFolder", { path: link.path });
  if (files.length > SKILL_FILES_MOST) return t("settings.skills.skillHoldsFilesMostFolder", { skillFilesMost: String(SKILL_FILES_MOST), n: String(files.length) });
  const big = files.find((f) => f.path !== "SKILL.md" && f.size > SKILL_FILE_MOST);
  if (big) return t("settings.skills.fileCan2MbMost", { path: big.path, n: size(big.size) });
  if (md.size > SKILL_MD_MOST) return t("settings.skills.skillMdCan512Kb", { n: size(md.size) });
  const total = files.reduce((n, f) => n + f.size, 0);
  if (total > SKILL_BUNDLE_MOST) return t("settings.skills.skillCan10MbMost", { n: size(total) });
  if (!mdText) return t("settings.skills.skillMdNotPlainText");
  return "";
}

/** The short name a skill's own address can never be: `#/settings/skills/add` is the page that adds one. */
export const SLUG_KEPT = "add";
const SLUG_RULE = () => t("settings.skills.lowercaseLettersDigitsHyphensUnderscores");
const SLUG_NOT_FREE = () => t("settings.skills.shortNameNotAvailableChoose");

/** Why a short name will not do, under its field, or "" (the lab's order: its form, `add`, another skill's). `taken`:
 * the skill that has it already, by name. */
export function slugProblem(slug: string, taken?: string): string {
  const s = slug.trim();
  if (!/^[a-z0-9][a-z0-9_-]{0,63}$/.test(s)) return SLUG_RULE();
  if (s === SLUG_KEPT) return SLUG_NOT_FREE();
  if (taken !== undefined) return t("settings.skills.alreadyHasShortName", { taken });
  return "";
}

/**
 * The hub's refusal of a short name, in the page's words, or "" when it is about something else: a skill the hub keeps
 * already ("a skill named `x` is kept already") is named when this screen knows it, else the name is not available.
 */
export function slugRefusal(reason: string, slug: string, skills: Row[]): string {
  if (/kept already|already kept/i.test(reason)) {
    const one = skills.find((x) => str(x.slug) === slug.trim());
    return one ? t("settings.skills.alreadyHasShortName2", { name: str(one.name) }) : SLUG_NOT_FREE();
  }
  if (/slug|short name/i.test(reason)) return /lowercase|letters|digits/i.test(reason) ? SLUG_RULE() : SLUG_NOT_FREE();
  return "";
}

/** A short name made from a folder's name: lowercase, other characters as hyphens, at most 64. */
export function slugFrom(folder: string): string {
  return folder
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, "-")
    .replace(/^[-_]+/, "")
    .replace(/-+$/, "")
    .slice(0, 64);
}

/** A front matter field of SKILL.md (`name:`, `description:`) on one line, or "". */
export function frontField(md: string, field: string): string {
  const m = /^---\r?\n([\s\S]*?)\r?\n---/.exec(md);
  if (!m) return "";
  const line = m[1]!.split(/\r?\n/).find((l) => l.startsWith(`${field}:`));
  if (!line) return "";
  let v = line.slice(field.length + 1).trim();
  if (v.length >= 2 && ((v.startsWith('"') && v.endsWith('"')) || (v.startsWith("'") && v.endsWith("'")))) v = v.slice(1, -1);
  return v.startsWith(">") || v.startsWith("|") ? "" : v;
}

/**
 * SKILL.md's front matter `description`, as the hub reads it for a new skill: one line, quoted or not, or a folded
 * (`>`) or kept (`|`) block; at most 500 characters. "" when it has none. A description saved empty takes this.
 */
export function mdDescription(md: string): string {
  const lines = md.split(/\r?\n/);
  if ((lines[0] ?? "").trimEnd() !== "---") return "";
  for (let i = 1; i < lines.length && lines[i]!.trimEnd() !== "---"; i++) {
    const line = lines[i]!;
    if (!line.startsWith("description:")) continue;
    const v = line.slice("description:".length).trim();
    let said: string;
    if (!v || v.startsWith(">") || v.startsWith("|")) {
      const block: string[] = [];
      while (i + 1 < lines.length && lines[i + 1]!.trimEnd() !== "---" && (lines[i + 1]!.startsWith(" ") || lines[i + 1]!.startsWith("\t") || !lines[i + 1]!.trim())) block.push(lines[++i]!.trim());
      said = block.join(v.startsWith("|") ? "\n" : " ").trim();
    } else said = v.length >= 2 && ((v.startsWith('"') && v.endsWith('"')) || (v.startsWith("'") && v.endsWith("'"))) ? v.slice(1, -1) : v;
    // Control characters other than a line's end and a tab are dropped, as the hub drops them.
    return [...said].filter((c) => c === "\n" || c === "\t" || c.charCodeAt(0) >= 32).join("").slice(0, SKILL_DESCRIPTION_MOST).trim();
  }
  return "";
}

/** A chosen folder, read: its name, its files with their bytes, and SKILL.md's text. */
interface Folder {
  name: string;
  files: Array<FolderFile & { file: File }>;
  md: string;
  mdText: boolean;
  total: number;
  problem: string;
}

/** The files of a folder picked by an `<input webkitdirectory>`, each by its path inside the folder. */
async function readFolder(list: FileList | null): Promise<Folder | null> {
  const all = [...(list ?? [])];
  if (!all.length) return null;
  const rel = (f: File) => (f as File & { webkitRelativePath?: string }).webkitRelativePath || f.name;
  const name = rel(all[0]!).split("/")[0] ?? "";
  const files = all.map((file) => ({ path: rel(file).split("/").slice(1).join("/") || file.name, size: file.size, file }));
  const mdFile = files.find((f) => f.path === "SKILL.md");
  let md = "";
  let mdText = true;
  if (mdFile && mdFile.size <= SKILL_MD_MOST) {
    try {
      md = new TextDecoder("utf-8", { fatal: true }).decode(await mdFile.file.arrayBuffer());
    } catch {
      mdText = false;
    }
  }
  const total = files.reduce((n, f) => n + f.size, 0);
  return { name, files, md, mdText, total, problem: folderProblem(files, mdText) };
}

/** A folder's files as the wire takes them: text as `utf8`, anything else as `base64`. */
async function filesOut(f: Folder): Promise<Array<{ path: string; utf8?: string; base64?: string }>> {
  const dec = new TextDecoder("utf-8", { fatal: true });
  return Promise.all(
    f.files.map(async (x) => {
      const bytes = new Uint8Array(await x.file.arrayBuffer());
      try {
        return { path: x.path, utf8: dec.decode(bytes) };
      } catch {
        let s = "";
        for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
        return { path: x.path, base64: btoa(s) };
      }
    }),
  );
}

/**
 * A folder picked by the system's own folder chooser (`<input webkitdirectory>`): the hidden input to place on the
 * page, `open` for whatever button asks for it (a section's action, a page's button), and whether it is being read.
 */
function useFolderPick(onPick: (f: Folder) => void): { input: JSX.Element; open: () => void; reading: Accessor<boolean> } {
  let el: HTMLInputElement | undefined;
  const [reading, setReading] = createSignal(false);
  const input = (
    <input
      ref={(i) => {
        el = i;
        i.setAttribute("webkitdirectory", "");
      }}
      type="file"
      multiple
      hidden
      tabindex="-1"
      aria-hidden="true"
      onChange={async (e) => {
        const t = e.currentTarget;
        setReading(true);
        try {
          const f = await readFolder(t.files);
          if (f) onPick(f);
        } finally {
          setReading(false);
          t.value = "";
        }
      }}
    />
  );
  return { input, open: () => el?.click(), reading };
}

// ------------------------------------------------------------------ the rows Access reads

/** Projects (with whether a sealed compartment holds each), machines with their state, and the names of both. */
export function useAccessRows() {
  const projects = useRows("project", () => ({ kind: "project", order: [{ field: "name" }] }));
  const compartments = useRows("compartment", () => ({ kind: "compartment" }));
  const nodes = useRows("node", () => ({ kind: "node", order: [{ field: "name" }] }));
  const health = useHealth();
  const machines = createMemo(() => nodes().filter(isMachine));
  const sealed = (p: Row) => !!str(p.compartment) && compartments().some((c) => c.id === p.compartment && c.sealed === true);
  /** Why a machine is away, as its State on Places says it; "" while it is up. */
  const away = (n: Row) => {
    const h = machineHealth(health(), n);
    return h?.up === true ? "" : awaySaid(awayWord(h));
  };
  const project = (id: string) => str(projects().find((p) => p.id === id)?.name) || t("settingsInline.sandboxes.project");
  const node = (id: string) => str(nodes().find((n) => n.id === id)?.name) || t("settingsInline.skills.machine");
  return { projects, machines, sealed, away, project, node, anySealed: () => projects().some(sealed) };
}

// ------------------------------------------------------------------ objects that stay the same across reads

/**
 * Lists drawn by reference (U5-A's `LSubset`, `LLongChoice`, `LTable`) draw a row again for every new object, which
 * drops the focus and an open sheet's place on each heartbeat (P1-3). `stableBy` makes one object per id, once, in a
 * root of its own (so it may hold memos), and gives back the same object while the id stays listed; its getters read
 * the latest rows, so what it says stays current. An id no longer listed is let go. Called where a component is made:
 * its roots go with the component.
 */
export function stableBy<O>(): (ids: string[], make: (id: string) => O) => O[] {
  const made = new Map<string, { o: O; dispose: () => void }>();
  onCleanup(() => {
    for (const m of made.values()) m.dispose();
    made.clear();
  });
  return (ids, make) => {
    const keep = new Set(ids);
    for (const [k, m] of [...made]) if (!keep.has(k)) (m.dispose(), made.delete(k));
    return ids.map((id) => {
      const had = made.get(id);
      if (had) return had.o;
      // Owned by no one, not by the memo that asks (its next run would dispose the root and freeze the object's memos):
      // `made` and the cleanup above dispose it.
      const box = runWithOwner(null, () => createRoot((dispose) => ({ o: make(id), dispose })));
      made.set(id, box);
      return box.o;
    });
  };
}

// ------------------------------------------------------------------ Access, the second kind

/**
 * Who gets a skill or an MCP server, and where it is used. Each change holds at once, and a refused one puts the row
 * back with a toast (the ledger's write from a row). "Only some" and "Some machines" open their list first ("Only
 * some" starts with the Assistant on, so it holds at once; "Some machines" holds once a machine is named and changes
 * nothing if its list is closed). `hostNode`: an MCP server's machine, marked "Runs the server" in "Which machines".
 */
export function ToolAccess(props: { access: unknown; on: boolean; save: (access: Access, on?: boolean) => Promise<boolean>; hostNode?: string }): JSX.Element {
  const r = useAccessRows();
  const a = () => accessOf(props.access);
  // "Some machines" chosen with none named yet: held here, never sent, until a machine is named.
  const [picking, setPicking] = createSignal(false);
  const put = async (next: Access): Promise<Wrote> => ((await props.save(next)) ? true : t("settingsInline.form.notChanged"));
  const audience = () => a().audience;
  const runtime = () => a().runtime;
  const scopedRt = (): Extract<Runtime, { kind: "scoped" }> => (runtime().kind === "scoped" ? (runtime() as Extract<Runtime, { kind: "scoped" }>) : { kind: "scoped", nodes: { kind: "all" }, sandboxes: true, vms: true });
  const machinesKind = () => (picking() ? "specific" : scopedRt().nodes.kind);
  const named = () => {
    const n = scopedRt().nodes;
    return n.kind === "specific" ? n.nodes : [];
  };
  const projectOpts = () => r.projects().map((p) => ({ value: str(p.id), name: str(p.name), hint: r.sealed(p) ? t("settings.skills.sealed") : undefined }));
  // One option per machine, the same object across heartbeats (P1-3): its words read the latest rows.
  const machineOpt = stableBy<{ value: string; name: string; hint?: string }>();
  const machineOpts = createMemo(() =>
    machineOpt(
      r.machines().map((n) => str(n.id)),
      (id) => {
        const n = () => r.machines().find((x) => str(x.id) === id);
        return {
          value: id,
          get name() {
            return str(n()?.name);
          },
          get hint() {
            const row = n();
            if (!row) return undefined;
            const state = row.state === "off" ? t("settingsInline.advancedWords.off") : row.state === "paused" ? t("settingsInline.projectPage.paused") : r.away(row);
            const host = props.hostNode && id === props.hostNode ? t("settings.skills.runsServer") : "";
            return [host, state].filter(Boolean).join(factComma()) || undefined;
          },
        };
      },
    ),
  );
  const everyoneLine = () => (r.anySealed() ? t("settings.skills.sealedProjectsOutsideContactsLeft") : t("settings.skills.outsideContactsLeftOut"));
  return (
    <LSection find="Access" name={t("settingsInline.detailParts.access")} note={props.on ? undefined : t("settingsInline.advancedWords.off")} class="tac">
      <LRows label={t("settingsInline.detailParts.access")}>
        <LChoice
          seg
          find="Who gets it" name={t("settings.skills.whoGets")}
          line={audience().kind === "all" ? everyoneLine() : undefined}
          value={audience().kind === "all" ? "all" : "some"}
          options={[
            { value: "all", name: t("settingsInline.skills.everyone") },
            { value: "some", name: t("settings.skills.onlySome") },
          ]}
          onChange={(v) => put({ ...a(), audience: v === "all" ? { kind: "all" } : { kind: "scoped", projects: [], assistant: true } })}
          refused={t("settingsInline.form.notChanged")}
        />
        <Show when={audience().kind === "scoped" ? (audience() as Extract<Audience, { kind: "scoped" }>) : null}>
          {(au) => (
            <>
              <LSubset
                name={t("settingsInline.settings.projects")}
                none={t("settingsInline.projectPage.none")}
                many="projects"
                search={t("settingsInline.skills.searchProjects")}
                options={projectOpts()}
                value={au().projects}
                onChange={(ps) => void put({ ...a(), audience: { ...au(), projects: ps } }).then((w) => w === true || toast({ text: String(w), tone: "fault" }))}
              />
              <LSwitch find="Assistant" name={t("settings.auth.assistant")} line={t("settings.skills.neverOutsideContacts")} checked={au().assistant} onChange={(v) => put({ ...a(), audience: { ...au(), assistant: v } })} refused={t("settingsInline.form.notChanged")} />
            </>
          )}
        </Show>
        <LChoice
          seg
          find="Where it's used" name={t("settings.skills.whereUsed")}
          value={runtime().kind === "all" ? "all" : "some"}
          options={[
            { value: "all", name: t("settingsInline.sandboxes.everywhere") },
            { value: "some", name: t("settings.skills.somePlaces2") },
          ]}
          onChange={(v) => (setPicking(false), put({ ...a(), runtime: v === "all" ? { kind: "all" } : { kind: "scoped", nodes: { kind: "all" }, sandboxes: true, vms: true } }))}
          refused={t("settingsInline.form.notChanged")}
        />
        <Show when={runtime().kind === "scoped"}>
          <LChoice
            find="Machines" name={t("settingsInline.updates.machines3")}
            value={machinesKind()}
            options={[
              { value: "all", name: t("settings.skills.allMachines2") },
              { value: "specific", name: t("settings.skills.someMachines") },
              { value: "none", name: t("settingsInline.projectPage.none") },
            ]}
            onChange={(v) => {
              if (v === "specific") return named().length ? true : (setPicking(true), true);
              setPicking(false);
              return put({ ...a(), runtime: { ...scopedRt(), nodes: v === "all" ? { kind: "all" } : { kind: "none" } } });
            }}
            refused={t("settingsInline.form.notChanged")}
          />
          <Show when={machinesKind() === "specific"}>
            <LSubset
              name={t("settings.skills.whichMachines")}
              none={t("settingsInline.projectPage.none")}
              many="machines"
              search={t("settings.skills.searchMachines")}
              least={1}
              openFirst={picking()}
              onDismiss={() => setPicking(false)}
              options={machineOpts()}
              value={named()}
              onChange={(ns) => {
                // At least one: a list emptied is not sent.
                if (!ns.length) return;
                setPicking(false);
                void put({ ...a(), runtime: { ...scopedRt(), nodes: { kind: "specific", nodes: ns } } }).then((w) => w === true || toast({ text: String(w), tone: "fault" }));
              }}
            />
          </Show>
          <LSwitch find="Cloud sandboxes" name={t("settings.sandboxes.cloudSandboxes")} checked={scopedRt().sandboxes} onChange={(v) => put({ ...a(), runtime: { ...scopedRt(), sandboxes: v } })} refused={t("settingsInline.form.notChanged")} />
          <LSwitch find="Isolated VMs" name={t("settings.isolatedVms.isolatedVms")} line={t("settings.skills.allowingMachineDoesNotAllow")} checked={scopedRt().vms} onChange={(v) => put({ ...a(), runtime: { ...scopedRt(), vms: v } })} refused={t("settingsInline.form.notChanged")} />
        </Show>
      </LRows>
    </LSection>
  );
}

// ------------------------------------------------------------------ the area's rows, read once

/**
 * The skills the hub keeps, read once for the shell (`title`, `says`, `index`) and the pages alike: `shared`'s root is
 * owned by no one, so the first computation that asks never takes the rows with it when it runs again.
 */
const skillRows: () => { rows: Accessor<Row[]>; loaded: Accessor<boolean> } = shared(() => useRowsLoaded("skill", () => ({ kind: "skill", order: [{ field: "name" }] })));

/** A page's name (U5-A's `title`): the list, "Add skill", a skill by its name, a file by its path. A skill or a file
 * not among rows that have loaded is "Not found"; while they load, "Skill". */
export function skillTitle(path: string[], rows: Row[], loaded: boolean): string {
  if (!path.length) return t("settings.skills.skills2");
  if (path[0] === SLUG_KEPT) return path.length === 1 ? t("settings.skills.addSkill") : notFound();
  const s = rows.find((x) => str(x.slug) === path[0]);
  if (!s) return loaded ? notFound() : t("settings.skills.skill");
  if (path.length === 1) return str(s.name) || str(s.slug);
  // A file's path is one part of the address (`scripts/run.sh` whole, as the lab has it): Back from it is the skill.
  if (path.length > 2) return notFound();
  const file = path[1]!;
  return ((s.files as Row[] | undefined) ?? []).some((f) => str(f.path) === file) ? file : notFound();
}

/** What Search finds in Skills: the area's rows, and each skill by its name and short name. */
export function skillsIndex(rows: Row[]): Array<{ words: string; name: string; path: string[] }> {
  return [
    { name: "Skills", words: "skills skill folder SKILL.md", path: [] },
    { name: "Add skill", words: "add skill folder upload", path: [SLUG_KEPT] },
    ...rows.map((s) => ({ name: str(s.name) || str(s.slug), words: `skill ${str(s.slug)} ${str(s.description)}`, path: [str(s.slug)] })),
  ];
}

/** Skills as U5-A's shell mounts it. A skill's page holds a table of its files: the wide measure (ruling 25). */
export const skillsArea: AreaDef = {
  Area: (p) => <SkillsArea path={p.path} go={p.go} />,
  title: (path) => skillTitle(path, skillRows().rows(), skillRows().loaded()),
  index: () => skillsIndex(skillRows().rows()),
  says: () => skillsLine(skillRows().rows().length),
  wide: (path) => path.length === 1 && path[0] !== SLUG_KEPT,
};

// ------------------------------------------------------------------ the pages

export function SkillsArea(props: AreaProps): JSX.Element {
  const { rows: skills } = skillRows();
  const page = () => props.path[0] ?? "";
  const skill = () => skills().find((s) => str(s.slug) === page());
  return (
    <Show when={page()} fallback={<SkillList skills={skills()} go={props.go} />}>
      <Show when={page() !== SLUG_KEPT} fallback={<AddSkill skills={skills()} go={props.go} />}>
        {/* Not among the rows yet: the shell says notFound() once they have loaded (`title`). */}
        <Show when={skill()}>
          {(s) => (
            <Show when={props.path.length > 1} fallback={<SkillPage skill={s()} skills={skills()} go={props.go} />}>
              <Show when={props.path.length === 2}>
                <SkillFile skill={s()} path={props.path[1]!} />
              </Show>
            </Show>
          )}
        </Show>
      </Show>
    </Show>
  );
}

function SkillList(props: { skills: Row[]; go: AreaProps["go"] }): JSX.Element {
  const r = useAccessRows();
  const [q, setQ] = createSignal("");
  const shown = createMemo(() => {
    const t = q().trim().toLowerCase();
    if (!t) return props.skills;
    return props.skills.filter((s) => `${str(s.name)} ${str(s.slug)} ${str(s.description)}`.toLowerCase().includes(t));
  });
  return (
    <LPage>
      <LSection find="Installed" name={t("settingsInline.skills.installed")} action={{ label: t("settings.skills.addSkill"), add: true, onPress: () => props.go("skills", [SLUG_KEPT]) }}>
        <Show when={props.skills.length > SEARCH_FROM}>
          <KitSearch label={t("settings.skills.searchSkills")} value={q()} onInput={setQ} class="us-find" />
        </Show>
        <Show when={props.skills.length} fallback={<LEmpty text={t("settings.skills.noSkillsYet")} />}>
          <Show when={shown().length} fallback={<p class="us-none" role="status">{t("settings.skills.noSkillCalled", { q: q().trim() })}</p>}>
            <LRows label={t("settings.skills.skills2")}>
              <For each={shown()} keyed={(s) => str(s.id)}>
                {(s) => <LRow name={str(s().name)} line={str(s().description) || undefined} value={accessWords(s().access, s().on !== false, r)} onOpen={() => props.go("skills", [str(s().slug)])} />}
              </For>
            </LRows>
          </Show>
        </Show>
      </LSection>
    </LPage>
  );
}

function AddSkill(props: { skills: Row[]; go: AreaProps["go"] }): JSX.Element {
  const [folder, setFolder] = createSignal<Folder | null>(null);
  const [name, setName] = createSignal("");
  const [slug, setSlug] = createSignal("");
  const [desc, setDesc] = createSignal("");
  const [slugWhy, setSlugWhy] = createSignal("");
  const [nameWhy, setNameWhy] = createSignal("");
  const [why, setWhy] = createSignal("");
  const [adding, setAdding] = createSignal(false);
  const pick = (f: Folder) => {
    setFolder(f);
    setWhy("");
    setSlugWhy("");
    setNameWhy("");
    setName((frontField(f.md, "name") || f.name).slice(0, SKILL_NAME_MOST));
    setSlug(slugFrom(f.name));
    setDesc("");
  };
  const picker = useFolderPick(pick);
  const taken = (s: string) => {
    const t = props.skills.find((x) => str(x.slug) === s.trim());
    return t ? str(t.name) : undefined;
  };
  const can = () => !!folder() && !folder()!.problem && !!name().trim() && !!slug().trim() && !adding();
  const add = async () => {
    const f = folder();
    if (!f || !can()) return;
    const bad = slugProblem(slug(), taken(slug()));
    if (bad) return void setSlugWhy(bad);
    // What is added, as it was when Add was pressed: the fields stay editable while the folder uploads (P2-7).
    const sent = { slug: slug().trim(), name: name().trim(), description: desc().trim() };
    setAdding(true);
    setWhy("");
    try {
      const files = await filesOut(f);
      const a = await send("skill.create", { slug: sent.slug, name: sent.name, ...(sent.description ? { description: sent.description } : {}), files }).answer;
      if (!a.ok) {
        const reason = str((a as { reason?: unknown }).reason);
        const said = slugRefusal(reason, sent.slug, props.skills);
        if (said) setSlugWhy(said);
        else if (/name/i.test(reason) && !/file|folder/i.test(reason)) setNameWhy(plainWords(reason, t("settings.places.giveName")));
        else setWhy(plainWords(reason, t("settings.skills.folderDidntUploadTryAgain")));
        return;
      }
      toast(t("settingsInline.deviceConnections.added", { name: sent.name }));
      props.go("skills", [sent.slug]);
    } catch {
      setWhy(t("settings.skills.folderDidntUploadTryAgain"));
    } finally {
      setAdding(false);
    }
  };
  return (
    <Show
      when={props.skills.length < SKILLS_MOST}
      fallback={<LPage lead={t("settings.skills.workspaceHolds500SkillsMost")}>{null}</LPage>}
    >
      <LPage lead={t("settings.skills.skillFolderSkillMdRoot")}>
        <Show
          when={folder()}
          fallback={
            <LActs>
              <button type="button" class="u-btn pri" disabled={picker.reading()} onClick={picker.open}>
                {t("settings.skills.chooseFolder")}
              </button>
            </LActs>
          }
        >
          {(f) => (
            <>
              <LSection find="Folder" name={t("settings.attachPlugin.folder")} action={{ label: t("settings.skills.chooseAnother"), onPress: picker.open, disabled: adding() || picker.reading() }}>
                <LRows label={t("settings.attachPlugin.folder")}>
                  <LRow name={f().name} line={t(f().files.length === 1 ? "settings.skills.files.one" : "settings.skills.files.many", { n: String(f().files.length), n2: size(f().total) })} />
                </LRows>
                {/* One sentence for a folder that cannot be a skill, under its row: no fields. */}
                <Why why={f().problem} />
              </LSection>
              <Show when={!f().problem}>
                <form
                  class="us-form"
                  aria-label={t("settings.skills.addSkill")}
                  onSubmit={(e) => {
                    e.preventDefault();
                    void add();
                  }}
                >
                  <Field label={t("settingsInline.devices.name")} value={name()} error={nameWhy()} onInput={(v) => (setName(v.slice(0, SKILL_NAME_MOST)), setNameWhy(""))} />
                  <Field label={t("settings.skills.shortName")} mono value={slug()} error={slugWhy()} onInput={(v) => (setSlug(v.slice(0, 64)), setSlugWhy(""))} />
                  <Field label={t("settings.skills.description")} multiline value={desc()} placeholder={t("settings.skills.takenSkillMd")} onInput={(v) => setDesc(v.slice(0, SKILL_DESCRIPTION_MOST))} />
                  <Why why={why()} />
                  <LActs>
                    <button type="submit" class="u-btn pri" disabled={!can()} aria-busy={adding() ? "true" : undefined}>
                      {adding() ? t("settingsInline.desktopIntegrationSection.adding") : t("settingsInline.form.add")}
                    </button>
                  </LActs>
                </form>
              </Show>
            </>
          )}
        </Show>
        {/* Last: the page's first section stands at its top, with nothing over it to be spaced from. */}
        {picker.input}
      </LPage>
    </Show>
  );
}

/** A skill's files, SKILL.md first, then by path. */
const filesOf = (s: Row): Row[] => ((s.files as Row[] | undefined) ?? []).slice().sort((a, b) => (str(a.path) === "SKILL.md" ? -1 : str(b.path) === "SKILL.md" ? 1 : str(a.path).localeCompare(str(b.path))));
const fileSize = (f: Row) => (f.executable ? t("settings.skills.executable", { n: size(Number(f.size ?? 0)) }) : size(Number(f.size ?? 0)));

function SkillPage(props: { skill: Row; skills: Row[]; go: AreaProps["go"] }): JSX.Element {
  const r = useAccessRows();
  const s = () => props.skill;
  const sid = () => str(s().id);
  const name = () => str(s().name);
  const on = () => s().on !== false;
  /** A write from a row or a sheet: true when the hub took it, else the refusal's words. */
  const write = async (args: Record<string, unknown>, command = "skill.update"): Promise<Wrote> => {
    try {
      const a = await send(command, { id: sid(), ...args }).answer;
      return a.ok ? true : plainWords(str((a as { reason?: unknown }).reason), t("settingsInline.settings.notSaved"));
    } catch {
      return t("settingsInline.settings.couldntReachHubTryAgain");
    }
  };
  /** A description saved empty is SKILL.md's (7.12, Skills), read from the skill's own SKILL.md. */
  const saveDescription = async (v: string): Promise<Wrote> => {
    if (v.trim()) return write({ description: v.trim() });
    try {
      const md = await read<Row>("skill.get_file", { id: sid(), path: "SKILL.md" });
      return write({ description: mdDescription(typeof md.utf8 === "string" ? md.utf8 : typeof md.text === "string" ? md.text : "") });
    } catch {
      return t("settings.skills.skillMdCouldNotRead");
    }
  };
  // Replace files: the folder read, asked first.
  const [replace, setReplace] = createSignal<Folder | null>(null);
  const [replacing, setReplacing] = createSignal(false);
  const [replaceWhy, setReplaceWhy] = createSignal("");
  const picker = useFolderPick((f) => (setReplaceWhy(""), f.problem ? setReplaceWhy(t("settings.skills.filesNotReplaced", { problem: f.problem })) : setReplace(f)));
  const doReplace = async () => {
    const f = replace();
    if (!f) return;
    setReplace(null);
    setReplacing(true);
    setReplaceWhy("");
    try {
      const a = await send("skill.put_files", { id: sid(), upserts: await filesOut(f), replace_all: true }).answer;
      if (a.ok) toast(t("settings.skills.filesReplaced"));
      else setReplaceWhy(t("settings.skills.filesNotReplaced2"));
    } catch {
      setReplaceWhy(t("settings.skills.filesNotReplaced2"));
    } finally {
      setReplacing(false);
    }
  };
  const [deleting, setDeleting] = createSignal(false);
  const [delBusy, setDelBusy] = createSignal(false);
  const [delWhy, setDelWhy] = createSignal("");
  const who = () => whoLoses(s().access, on(), r.project);
  // The path whole, one part: `SettingsAt`'s Back drops one part and lands on the skill (P1-2).
  const openFile = (f: Row) => props.go("skills", [str(s().slug), str(f.path)]);
  return (
    <LPage>
      <LSection find="Skill" name={t("settings.skills.skill")}>
        <LRows label={t("settings.skills.skill")}>
          <LSwitch find="On" name={t("settings.places.on")} checked={on()} onChange={(v) => write({ on: v })} refused={t("settingsInline.form.notChanged")} />
          <LText find="Name" name={t("settingsInline.devices.name")} value={name()} most={SKILL_NAME_MOST} check={(v) => (v ? "" : t("settings.places.giveName"))} onSave={(v) => write({ name: v })} />
          <LText find="Description" name={t("settings.skills.description")} kind="sentence" value={str(s().description)} most={SKILL_DESCRIPTION_MOST} onSave={saveDescription} />
          <LRow find="Short name" name={t("settings.skills.shortName")} value={str(s().slug)} />
          <LRow find="Version" name={t("settingsInline.updates.version")} value={String(Number(s().version ?? 1))} />
          <Show when={Number(s().updated_at ?? 0) > 0}>
            <LRow find="Changed" name={t("settings.skills.changed")} value={ago(Number(s().updated_at))} />
          </Show>
        </LRows>
      </LSection>
      <LSection find="Files" name={t("settings.skills.files2")} note={replacing() ? t("settings.skills.replacing") : size(Number(s().total_bytes ?? 0))} action={{ label: t("settings.skills.replaceFiles"), onPress: picker.open, disabled: replacing() || picker.reading() }}>
        {/* A path too long for its cell is cut in the middle, its last part in view (A22). */}
        <Show
          when={!phone()}
          fallback={
            <LRows label={t("settings.skills.files2")}>
              <For each={filesOf(s())} keyed={(f) => str(f.path)}>
                {(f) => <LRow class="skr" name={<MidPath path={str(f().path)} />} label={str(f().path)} value={fileSize(f())} onOpen={() => openFile(f())} />}
              </For>
            </LRows>
          }
        >
          <table class="us-table skf" aria-label={t("settings.skills.files2")}>
            <thead>
              <tr>
                <th scope="col">{t("settingsInline.skills.file")}</th>
                <th scope="col" class="num">
                  {t("settings.updates.size")}
                </th>
                <td class="end" />
              </tr>
            </thead>
            <tbody>
              <For each={filesOf(s())} keyed={(f) => str(f.path)}>
                {(f) => (
                  <tr>
                    <th scope="row" class="skp">
                      <button type="button" class="us-table-b skp-b" aria-label={str(f().path)} onClick={() => openFile(f())}>
                        <MidPath path={str(f().path)} aria-hidden />
                      </button>
                    </th>
                    <td class="num">{fileSize(f())}</td>
                    <td class="end">
                      <Ic i="i-chev" class="ic s" />
                    </td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </Show>
        <Why why={replaceWhy()} />
      </LSection>
      <ToolAccess access={s().access} on={on()} save={async (access) => (await write({ access }, "skill.set_access")) === true} />
      <LDanger label={t("settings.skills.delete", { name: name() })} disabled={delBusy()} why={delWhy()} onPress={() => setDeleting(true)} />
      <Confirm
        open={!!replace()}
        title={t("settings.skills.replaceFiles2", { name: name() })}
        lead={replace() ? t(replace()!.files.length === 1 ? "settings.skills.folderHoldsFilesTheyReplace.one" : "settings.skills.folderHoldsFilesTheyReplace.many", { n: String(replace()!.files.length), n2: size(replace()!.total), version: Number(s().version ?? 1) + 1 }) : ""}
        ok={t("settings.desktopIntegrationSection.replace")}
        onOk={() => void doReplace()}
        onCancel={() => setReplace(null)}
      />
      <Confirm
        open={deleting()}
        title={t("settings.skills.delete2", { name: name() })}
        lead={who() ? t("settings.skills.canNoLongerUseFiles", { who: who() }) : t("settings.skills.noOneGetsNowFiles")}
        ok={t("settings.skills.delete3")}
        strong
        busy={delBusy()}
        onOk={() =>
          void (async () => {
            const n = name();
            setDeleting(false);
            setDelBusy(true);
            setDelWhy("");
            try {
              const a = await send("skill.delete", { id: sid() }).answer;
              if (!a.ok) return void setDelWhy(plainWords(str((a as { reason?: unknown }).reason), t("settings.skills.notDeleted")));
              toast(t("settings.skills.deleted", { n }));
              props.go("skills", []);
            } catch {
              setDelWhy(t("settingsInline.settings.couldntReachHubTryAgain"));
            } finally {
              setDelBusy(false);
            }
          })()
        }
        onCancel={() => setDeleting(false)}
      />
      {/* Last, as Add skill's: nothing over the page's first section. */}
      {picker.input}
    </LPage>
  );
}

/** A file's page: its size, and its text as a code line. A file that is not text says so. */
function SkillFile(props: { skill: Row; path: string }): JSX.Element {
  const entry = () => ((props.skill.files as Row[] | undefined) ?? []).find((f) => str(f.path) === props.path);
  const [text, setText] = createSignal<string | null>(null, { ownedWrite: true });
  const [binary, setBinary] = createSignal(false, { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  const load = () => {
    setWhy("");
    void read<Row>("skill.get_file", { id: str(props.skill.id), path: props.path })
      .then((a) => {
        const t = typeof a.utf8 === "string" ? a.utf8 : typeof a.text === "string" ? a.text : null;
        setBinary(t === null);
        setText(t ?? "");
      })
      .catch(() => setWhy(t("settingsInline.skills.notRead")));
  };
  load();
  return (
    <Show when={entry()}>
      {(f) => (
        <LPage lead={fileSize(f())}>
          <Show
            when={!why()}
            fallback={
              <LActs>
                <span class="us-none">{why()}</span>
                <button type="button" class="u-btn" onClick={load}>
                  {t("settingsInline.settings.tryAgain")}
                </button>
              </LActs>
            }
          >
            <Show when={text() !== null} fallback={<p class="us-none">{t("settings.updates.loading")}</p>}>
              <Show when={!binary()} fallback={<p class="us-none">{t("settings.skills.fileNotText")}</p>}>
                <LCode text={text()!} label={props.path} />
              </Show>
            </Show>
          </Show>
        </LPage>
      )}
    </Show>
  );
}
