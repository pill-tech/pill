// Attach a plugin built by hand (Places, Cloud sandboxes; Settings, Channels): one the hub found in its plugin folders
// (`plugins.available`), picked from a list, or another folder or program on the hub's machine, checked by the hub
// end to end (`plugin.validate`: the path, the manifest, the program, its key, that it
// describes itself and handles errors, and for a channel the conformance probes), each check shown as it passed or
// failed, then attached (`plugin.attach`), which checks it again. A pasted key goes once, as its value, and the hub
// keeps it under a name it picks.

import { For, Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { hasFeature } from "../features";
import { read, send } from "../sync";
import { Ic, str } from "../ui";
import { Toggle as KitToggle } from "../kit/Field";
import { FormRow, TextIn, uid } from "./Form";
import { codeRuns } from "./sessionFormat";
import { plainName, shownLine, shownName } from "./shownText";
export { shownLine, shownName };
import { OutLink, safeHref, siteName } from "./DetailParts";
import { BadgeLine, capabilityChips } from "./sandboxBadges";
import type { BadgeWords } from "./sandboxBadges";
import "../design/detail-pages.css";
import "../design/r5b-ops.css";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { factComma } from "./commas";

// A stack trace, a panic, JSON or a record id: never shown as it is.
const RAW = /\bat \S+ \(|\.[a-z]{1,4}:\d+:\d+|\bpanicked\b|\bbacktrace\b|\btraceback\b|^\s*[{[]|\b[a-z]{2,8}_[0-9A-HJKMNP-TV-Z]{20,}\b/i;

/**
 * A hub sentence about a plugin or a key, kept as the hub wrote it: these name what to fix (`boat.dev's API key is 16
 * to 512 characters long: this one is 5`, `./bin/provider cannot be run`), so they are shown, its code in code. The
 * fallback for anything raw.
 */
export function hubWords(reason: unknown, fallback: string): string {
  const t = (typeof reason === "string" ? reason : reason instanceof Error ? reason.message : "").trim().replace(/\s+/g, " ");
  if (!t || RAW.test(t) || t.length > 600) return fallback;
  const said = t.replace(/\s*[\u2014\u2013]\s*/g, ", ").replace(/\s\u00b7\s/g, ", ");
  return said[0]!.toUpperCase() + said.slice(1);
}

/** Words with their code (`x`) set as code. */
export function Said(props: { text: string; class?: string; role?: "alert" | "status" }): JSX.Element {
  return (
    <p class={props.class ?? "q"} role={props.role}>
      <For each={codeRuns(props.text)}>{(r) => (r.code ? <code>{r.text}</code> : <>{r.text}</>)}</For>
    </p>
  );
}

const CHECK: Record<string, string> = {
  get path() { return t("settings.desktopIntegrationSection.location"); },
  get manifest() { return t("settings.attachPlugin.manifest"); },
  get program() { return t("settings.attachPlugin.program"); },
  get secret() { return t("settings.attachPlugin.key"); },
  get describe() { return t("settings.attachPlugin.describesItself"); },
  get errors() { return t("settings.attachPlugin.handlesErrors"); },
  get count() { return t("settings.attachPlugin.countsSandboxes"); },
  get name() { return t("settingsInline.devices.name"); },
  get probe() { return t("settings.attachPlugin.conformance"); },
};

/** A check's name as a person reads it: `probe: sends a reply` reads "Conformance, sends a reply". */
export function checkLabel(name: string): string {
  const [head, ...rest] = name.split(":");
  const base = CHECK[head!.trim()] ?? (head!.trim() ? head!.trim()[0]!.toUpperCase() + head!.trim().slice(1) : t("settings.attachPlugin.check"));
  const more = rest.join(":").trim();
  return more ? `${base}${factComma()}${more}` : base;
}

/**
 * A plugin the hub found in its plugin folders, for the list. One installed or attached already is left out. A sandbox
 * plugin's GPUs and Macs, as its manifest says them, are its chips.
 */
type Found = { id: string; name: string; version: string; path: string; taken: boolean; setupUrl: string; setupNote: string; badges: BadgeWords[] };

const foundOf = (a: Row): Found[] =>
  ((a.plugins as Row[] | undefined) ?? [])
    .map((p) => ({
      id: str(p.id),
      name: shownName(str(p.name)) || shownName(str(p.id)),
      version: shownName(str(p.version)),
      path: str(p.path),
      taken: p.attached === true || p.installed === true,
      // Where it is set up outside pill.dev, as its manifest says (`plugins.available[].setup_url`, `setup_note`).
      setupUrl: safeHref(p.setup_url),
      setupNote: shownLine(str(p.setup_note)),
      // What its sandboxes may be (`plugins.available[].resources` and `capabilities`, from its manifest).
      badges: p.kind === "sandbox" ? capabilityChips(p.resources, p.capabilities, hasFeature("sandbox_screens")) : [],
    }))
    .filter((p) => p.id && p.path && !p.taken);

type Check = { name: string; ok: boolean; detail: string };
type Validation = { ok: boolean; summary: string; checks: Check[]; name: string; version: string };

const validationOf = (a: Row): Validation => ({
  ok: a.ok === true,
  summary: str(a.summary),
  name: str(a.name),
  version: str(a.version),
  checks: ((a.checks as Row[] | undefined) ?? []).map((c) => ({ name: str(c.name), ok: c.ok === true, detail: str(c.detail) })),
});

/**
 * Whether what was checked can be attached: every check passed, or only the plugin's own name failed and another is
 * typed (the hub checks that one as it attaches).
 */
export function attachable(v: Pick<Validation, "ok" | "checks"> | null, name: string): boolean {
  if (!v) return false;
  if (v.ok) return true;
  const failed = v.checks.filter((c) => !c.ok);
  return !!name.trim() && failed.length > 0 && failed.every((c) => c.name === "name");
}

/**
 * The checked plugin's own name, where it can stand as the Name field's placeholder: "" for one the hub's check failed,
 * or that would turn the field's text around, hide some of it or show nothing (an older hub checks no channel plugin's).
 */
export function ownName(v: Pick<Validation, "name" | "checks"> | null): string {
  const name = v?.name.trim() ?? "";
  if (v?.checks.some((c) => !c.ok && c.name === "name")) return "";
  return plainName(name) ? name : "";
}

/** What the hub saw, under the check's own name: a detail that opens with that name (`describe: the plugin exited 3`) says it once. */
export const checkDetail = (c: Pick<Check, "name" | "detail">): string => (c.detail.startsWith(`${c.name}: `) ? c.detail.slice(c.name.length + 2) : c.detail);

/**
 * The checks as rows: passed or failed, what it is, and what the hub saw. The hub's line on the whole is drawn under them
 * when it adds something ("Lab can be attached"). After a failure it is that check's row over again, one line below it:
 * then it is a screen reader's alone, which hears it as the checks land.
 */
function Checks(props: { v: Validation }): JSX.Element {
  const told = () => props.v.checks.some((c) => !c.ok);
  return (
    <div class="apv" data-ok={props.v.ok ? "" : undefined}>
      <ul class="apc" aria-label={t("settings.places.checks")}>
        <For each={props.v.checks}>
          {(c) => (
            <li class={c.ok ? "ok" : "bad"}>
              <Ic i={c.ok ? "i-check" : "i-fail"} class="ic s" />
              <span class="apcn">
                <b>{checkLabel(c.name)}</b>
                <span class="sr">{c.ok ? t("settings.attachPlugin.passed") : t("settings.attachPlugin.failed")}</span>
              </span>
              <Show when={c.detail}>
                <Said class="apcd" text={hubWords(checkDetail(c), c.ok ? t("settingsInline.attachPlugin.passed2") : t("settingsInline.updates.failed"))} />
              </Show>
            </li>
          )}
        </For>
      </ul>
      <Show when={props.v.summary}>
        <Said class={props.v.ok ? "aps" : told() ? "aps bad sr" : "aps bad"} role="status" text={hubWords(props.v.summary, props.v.ok ? t("settings.attachPlugin.canAttached") : t("settings.attachPlugin.cantAttachedYet"))} />
      </Show>
    </div>
  );
}

/** A refusal of `plugin.attach` (7.8, ruled 13 December): the hub's own reason when it sends one, else this. */
export const NOT_ATTACHED = () => t("settings.attachPlugin.hubDidNotAttachTry");

/**
 * The form: where the plugin is, what to call it, its key and heavy jobs (a sandbox's), Validate, then Attach.
 * `done` hears the attached plugin's name (empty on Cancel), for the page that follows to say "{name} attached".
 */
export function AttachPlugin(props: { kind: "sandbox" | "channel"; done: (attached?: string) => void }): JSX.Element {
  const [path, setPath] = createSignal("");
  const [name, setName] = createSignal("");
  const [key, setKey] = createSignal("");
  const [heavy, setHeavy] = createSignal(false);
  const [checking, setChecking] = createSignal(false);
  const [attaching, setAttaching] = createSignal(false);
  const [checked, setChecked] = createSignal<{ path: string; v: Validation } | null>(null, { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  const id = uid("ap");
  // What the hub found to attach; null until it answers. None found (or an older hub): the folder field alone.
  const [found, setFound] = createSignal<Found[] | null>(null, { ownedWrite: true });
  void read<Row>("plugins.available", { kind: props.kind })
    .then((a) => setFound(foundOf(a)))
    .catch(() => setFound([]));
  // The plugin picked by its folder; "" for another folder.
  const [picked, setPicked] = createSignal<string | null>(null);
  const other = () => found() !== null && (!found()!.length || picked() === "");
  const at = () => path().trim();
  const current = () => (checked()?.path === at() ? checked()!.v : null);
  const ready = () => attachable(current(), name());
  let n = 0;
  const validate = async () => {
    if (!at() || checking()) return;
    const mine = ++n;
    // The path checked, as it was asked: an edit while the hub checks never takes these checks.
    const target = at();
    setChecking(true);
    setWhy("");
    try {
      const a = await read<Row>("plugin.validate", { kind: props.kind, path: target });
      if (mine === n) setChecked({ path: target, v: validationOf(a) });
    } catch (e) {
      if (mine === n) setWhy(hubWords(e, t("settings.attachPlugin.couldntCheckTryAgain")));
    } finally {
      if (mine === n) setChecking(false);
    }
  };
  const attach = async () => {
    if (!ready() || attaching()) return;
    setAttaching(true);
    setWhy("");
    try {
      const a = await send("plugin.attach", {
        kind: props.kind,
        path: at(),
        ...(name().trim() ? { name: name().trim() } : {}),
        ...(props.kind === "sandbox" && key().trim() ? { key: key().trim() } : {}),
        ...(props.kind === "sandbox" && heavy() ? { use_for_heavy_jobs: true } : {}),
      }).answer;
      if (a.ok) return props.done(shownName(name().trim() || current()?.name || ""));
      setWhy(hubWords((a as { reason?: unknown }).reason, NOT_ATTACHED()));
    } catch {
      setWhy(NOT_ATTACHED());
    } finally {
      setAttaching(false);
    }
  };
  return (
    <form
      class="stf apf"
      aria-label={t("settings.sandboxes.attachPlugin")}
      onSubmit={(e) => {
        e.preventDefault();
        void (ready() ? attach() : validate());
      }}
    >
      <div class="stfb">
        <Show when={found()?.length}>
          <fieldset class="popts">
            <legend class="sr">{t("settings.attachPlugin.plugin")}</legend>
            <For each={found()!}>
              {(p, i) => {
                const pick = () => {
                  setPicked(p.path);
                  setPath(p.path);
                  void validate();
                };
                const rid = `${id}-f${i()}`;
                // A plugin with a setup page: the link is the label's sibling, never inside it (no link in a label).
                return (
                  <Show
                    when={p.setupUrl || p.setupNote}
                    fallback={
                      <label class={{ popt: true, on: picked() === p.path }}>
                        <input type="radio" name={`${id}-f`} value={p.path} checked={picked() === p.path} onChange={pick} />
                        <span>
                          <b>{p.name}</b>
                          <Show when={p.version}>
                            <span class="q">{p.version}</span>
                          </Show>
                          <BadgeLine chips={p.badges} class="apb" />
                        </span>
                      </label>
                    }
                  >
                    <div class={{ popt: true, chx: true, on: picked() === p.path }} onClick={(e) => !(e.target as Element).closest("a, input, label") && picked() !== p.path && pick()}>
                      <input
                        type="radio"
                        id={rid}
                        name={`${id}-f`}
                        value={p.path}
                        checked={picked() === p.path}
                        aria-labelledby={p.badges.length ? `${rid}-n ${rid}-b` : `${rid}-n`}
                        aria-describedby={p.setupNote ? `${rid}-d` : undefined}
                        onChange={pick}
                      />
                      <span class="chxb">
                        <label class="chxt" for={rid}>
                          <b id={`${rid}-n`}>{p.name}</b>
                          <Show when={p.version}>
                            <span class="q">{p.version}</span>
                          </Show>
                          {/* The radio is named by its name and its badges, as a plain row's label reads both. */}
                          <BadgeLine chips={p.badges} class="apb" id={`${rid}-b`} />
                        </label>
                        <Show when={p.setupNote}>
                          <span class="chxd" id={`${rid}-d`}>
                            {p.setupNote}
                          </span>
                        </Show>
                        <Show when={p.setupUrl}>
                          <OutLink href={p.setupUrl}>{t("settings.attachPlugin.openDashboard", { siteName: siteName(p.setupUrl) })}</OutLink>
                        </Show>
                      </span>
                    </div>
                  </Show>
                );
              }}
            </For>
            <label class={{ popt: true, on: picked() === "" }}>
              <input
                type="radio"
                name={`${id}-f`}
                value=""
                checked={picked() === ""}
                onChange={() => {
                  setPicked("");
                  setPath("");
                }}
              />
              <span>
                <b>{t("settings.attachPlugin.anotherFolder")}</b>
              </span>
            </label>
          </fieldset>
        </Show>
        <Show when={other()}>
          <FormRow label={props.kind === "sandbox" ? t("settings.attachPlugin.folderProgram") : t("settings.attachPlugin.folder")} id={`${id}-p`}>
            <TextIn id={`${id}-p`} value={path()} onInput={setPath} placeholder={props.kind === "sandbox" ? "/opt/plugins/lab-boxes" : "/opt/plugins/my-channel"} required code />
          </FormRow>
        </Show>
        <FormRow label={t("settingsInline.devices.name")} id={`${id}-n`}>
          <TextIn id={`${id}-n`} value={name()} onInput={setName} placeholder={ownName(current()) || t("settings.attachPlugin.manifest2")} />
        </FormRow>
        <Show when={props.kind === "sandbox"}>
          <FormRow label={t("settings.sandboxes.apiKey")} id={`${id}-k`}>
            <TextIn id={`${id}-k`} type="password" value={key()} onInput={setKey} placeholder={t("settings.places.optional")} />
          </FormRow>
          <KitToggle class="bwz-heavy" label={t("settings.sandboxes.useHeavyJobs")} hint={t("settings.sandboxes.buildsTestSuitesInstallsContainers")} checked={heavy()} onChange={(v) => setHeavy(v)} />
        </Show>
      </div>
      <Show when={current()}>{(v) => <Checks v={v()} />}</Show>
      <Show when={why()}>
        <Said class="q why" role="alert" text={why()} />
      </Show>
      <div class="set stfa">
        <button type="button" class="btn ton" onClick={() => props.done()}>
          {t("settingsInline.form.cancel")}
        </button>
        <span class="sp" />
        <button type={ready() ? "button" : "submit"} class="btn ton" disabled={!at() || checking()} data-busy={checking() ? "" : undefined} onClick={ready() ? () => void validate() : undefined}>
          {checking() ? t("settingsInline.updates.checking") : current() ? t("settingsInline.places.checkAgain") : t("settings.attachPlugin.validate")}
        </button>
        {/* The hub probes the plugin again as it attaches (up to a minute): the button says so meanwhile. */}
        <button type={ready() ? "submit" : "button"} class="btn pri" disabled={!ready() || attaching()} data-busy={attaching() ? "" : undefined}>
          {attaching() ? t("settings.attachPlugin.attaching") : t("settings.attachPlugin.attach")}
        </button>
      </div>
    </form>
  );
}
