// Settings → Integrations, the sign-in sheet (Surface B): what a sign-in asks the member to type or pick, drawn from
// the manifest's own lists and never from a screen written for one service (INTEGRATIONS_UNIFIED_SPEC 6.4, 6.5, 6.6;
// the preview's `int-3-setup-fields.js`).
//
// - Several ways in (`auth.providers[]`): two or three with short names are a segmented control at the sheet's top,
//   the first chosen; more, and the sheet opens on their list (a row is the press), and the one chosen stays at the
//   top as a select. What was typed that is not secret is kept by its name when the way changes; a secret never is.
//   Two, one of them with a choice of its own (Telegram's QR or phone): that choice alone, the other a quiet line.
// - The inputs (`auth.fields[]`, then `auth.secrets[]`): the fields that are made nowhere; one step for each page
//   something is made on (inputs that share a `create_url`), its address filled as the member types and offered
//   only once it is whole and `https`; the secrets that are made nowhere; and what the way fixes, folded.
// - A secret goes into the sealed field and nowhere else. Its value is read at the press, by name, handed to
//   `profileSecretSet` once, and the field is cleared. It is never put in a signal, a row, storage or a log.
//
// Nothing here is drawn that the manifest does not say: a sign-in with no inputs draws none.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { isImeComposing } from "../../kit/ime";
import { Field, Fold, Facts, Seg, Select, SetupWait, Spin } from "../../kit";
import { Ic } from "../../ui";
import { LRow, LRows } from "../DetailParts";
import { fillUrl, linkLabel, pinnedSubdomain, tidySubdomain } from "./catalog";
import { SealedSecretField } from "./secretField";
import type { SealedSecretFieldHandle } from "./secretField";
import type { Setup } from "./SetupSheet";
import type { Level, RawInput, RawOption, RawWay } from "./types";
import { localeNow } from "../../i18n/current";
import "../../i18n/catalogs/en/settingsInline";
import { t } from "../../i18n/t";
import { colon } from "../commas";

// ------------------------------------------------------------------ words

// A label inside a sentence: "Server address" is "the server address". A name of its own keeps its capital.
const COMMON = new Set("Company Server Site Subdomain Username Email Organization Project Region Password Port Space Client Service Sync Access Token Personal Application App Session Secret Auth Account Restricted Encryption Your Phone Calendar Contacts Apple".split(" "));
/** A label as it is said inside a sentence: "Server address" → "server address"; "AccessKey ID" stays. */
export const noun = (label: string): string => (COMMON.has(label.split(/[\s-]/)[0] ?? "") ? label.charAt(0).toLowerCase() + label.slice(1) : label);
/** "a" or "an", by how the word is written, but for one said "you": "a user ID", "a username". */
export const an = (word: string): string => (/^(?!use)[aeiou]/i.test(word) ? "an" : "a");
/** The word with "a" or "an" before it; alone in a language that has neither. */
export const withAn = (word: string): string => (localeNow() === "en" ? `${an(word)} ${word}` : word);
/** An address without its scheme or a slash at its end. */
export const bare = (address: string): string => address.replace(/^[a-z][a-z0-9+.-]*:\/\//i, "").replace(/\/+$/, "");

/** An input's label as it is shown: "Username (optional)" where it may be left empty. */
export const labelOf = (d: RawInput): string => {
  const l = d.label ?? d.name;
  return d.required === false && !/\(optional\)$/i.test(l) ? t("settingsInline.setupFields.optional", { l }) : l;
};
/** Its label without "(optional)", for a sentence. */
const plainLabel = (d: RawInput): string => (d.label ?? d.name).replace(/\s*\(optional\)$/i, "");
/** What a page whose address waits on an empty field says in its link's place ("Type the subdomain above first."), else "". */
export const waitsOn = (url: string | undefined, fields: readonly RawInput[], values: Readonly<Record<string, string>>): string => {
  const d = fields.find((f) => (url?.includes(`{${f.name}}`) || url?.includes(`{${f.name}.`)) && !values[f.name]);
  return d ? t("settingsInline.setupFields.typeAboveFirst", { noun: noun(plainLabel(d)) }) : "";
};

/** A way's flow, as one of the ten kinds where it is one. */
export const flowOf = (w: RawWay | undefined): string => String(w?.flow ?? "none");

// ------------------------------------------------------------------ several ways in (6.4)

/** How the choice of ways is drawn: two or three with names of 18 characters or fewer are a segmented control; more is the list. */
export function waysMode(ways: readonly RawWay[] | null | undefined): "none" | "seg" | "list" {
  if (!ways || ways.length < 2) return "none";
  return ways.length <= 3 && ways.every((w) => (w.name ?? "").length <= 18) ? "seg" : "list";
}

/**
 * Two ways in, one with a choice of its own (`telegram_auth`: a QR or a phone number): that choice is the sheet's one
 * switch, and the other way is a quiet line under it (`WayLine`), never a second switch over the first. Null for any
 * other ways, which keep `WaysChoice`.
 */
export function quietWay(ways: readonly RawWay[] | null | undefined): { main: RawWay; other: RawWay } | null {
  if (ways?.length !== 2) return null;
  const main = ways.find((w) => w.telegram_auth);
  const other = ways.find((w) => !w.telegram_auth);
  return main && other ? { main, other } : null;
}

/** "Use a session string": the other way, as an action. */
export const useWay = (w: RawWay): string => {
  const n = noun(w.name ?? "");
  return t("settingsInline.setupFields.use", { n: withAn(n) });
};

/** The other way in, one quiet line of words to press; `back`, over its own form, the way back. */
export function WayLine(props: { words: string; back?: boolean; onPick: () => void }): JSX.Element {
  return (
    <button type="button" class="um-int-way" data-back={props.back ? "" : undefined} onClick={() => props.onPick()}>
      <Show when={props.back}>
        <Ic i="i-back" class="u-ic" />
      </Show>
      <span>{props.words}</span>
    </button>
  );
}

/** The sheet opens here when there are several ways and none is chosen: one row for each, the press is the row. */
export function WaysList(props: { ways: readonly RawWay[]; label: string; onPick: (id: string) => void }): JSX.Element {
  return (
    <LRows label={props.label}>
      <For each={props.ways}>{(w) => <LRow name={w.name ?? ""} line={w.note || undefined} onOpen={() => props.onPick(w.id ?? "")} detailKey={`via-${w.id ?? ""}`} />}</For>
    </LRows>
  );
}

/**
 * The way chosen, at the sheet's top: a segmented control for a few, a select of names for more with the chosen way's
 * line under it, or, on a second sign-in, the way in words. The control stays where it is when the way changes under it.
 */
export function WaysChoice(props: { ways: readonly RawWay[]; label: string; value: string; fixed?: boolean; onPick: (id: string) => void }): JSX.Element {
  const kid = `um-int-pv-${++seq}`;
  const chosen = () => props.ways.find((w) => w.id === props.value);
  const name = () => chosen()?.name ?? "";
  return (
    <div class="um-int-f" data-k="provider">
      <span class="um-int-k" id={kid}>
        {props.label}
      </span>
      <Show
        when={!props.fixed}
        fallback={<p class="um-int-v">{name()}</p>}
      >
        <Show
          when={waysMode(props.ways) === "seg"}
          fallback={
            <>
              <Select
                aria-label={`${props.label}${colon()}${name()}`}
                aria-describedby={`${kid}-h`}
                value={props.value}
                options={props.ways.map((w) => ({ value: w.id ?? "", name: w.name ?? "" }))}
                onChange={(v) => props.onPick(v)}
              />
              <p class="u-field-h" id={`${kid}-h`} aria-live="polite">
                {chosen()?.note ?? ""}
              </p>
            </>
          }
        >
          <Seg label={props.label} value={props.value} options={props.ways.map((w) => ({ value: w.id ?? "", name: w.name ?? "" }))} onChange={(v) => props.onPick(v)} />
        </Show>
      </Show>
    </div>
  );
}

let seq = 0;

// ------------------------------------------------------------------ the inputs (6.5)

/** One page something is made on: its address, and the inputs it gives, in the manifest's order. */
export interface MadeStep {
  url: string;
  title: string;
  note: string;
  inputs: RawInput[];
}

/** The steps of a way: one for each `create_url`, its title from the first input that names it (6.6 rule 3). */
export function stepsOf(fields: readonly RawInput[], secrets: readonly RawInput[]): MadeStep[] {
  const all = [...fields, ...secrets];
  const urls = [...new Set(all.map((d) => d.create_url).filter((u): u is string => !!u))];
  return urls.map((url) => {
    const inputs = all.filter((d) => d.create_url === url);
    return { url, title: makeTitle(inputs[0]!), note: inputs[0]!.create_note ?? "", inputs };
  });
}

/** What making an input is called: the manifest's own words, else "Create a token". */
const makeTitle = (d: RawInput): string => {
  const what = noun(plainLabel(d));
  return d.create_label ?? t("settingsInline.setupFields.create", { what: withAn(what) });
};

/** How an input with no page of its own is come by ("In Flighty on your iPhone, ..."): with a page, its step says it. */
export const pagelessNote = (d: RawInput | undefined): string => (d?.create_url ? "" : (d?.create_note ?? "").trim());

/** One key made on one page keeps the three steps it has always had: make it, its permissions, paste it. */
export function loneKey(fields: readonly RawInput[], secrets: readonly RawInput[]): RawInput | undefined {
  const steps = stepsOf(fields, secrets);
  const made = secrets.filter((d) => d.create_url);
  return steps.length === 1 && made.length === 1 && !fields.some((d) => d.create_url) ? made[0] : undefined;
}

/** A select drawn as a segmented control: two or three options with short labels. */
export const fewOptions = (d: RawInput): boolean => (d.options?.length ?? 0) >= 2 && (d.options?.length ?? 0) <= 3 && (d.options ?? []).every((o) => o.label.length <= 10);

/** A select with nothing to choose: its one option is the answer, so it is said in words and no control is drawn. */
export const soleOption = (d: RawInput): RawOption | undefined => (d.type === "select" && !d.none && d.options?.length === 1 ? d.options[0] : undefined);

/** The line under a choice: what the chosen option says of itself, else what the field says. */
export const choiceHint = (d: RawInput, value: string | undefined): string => d.options?.find((o) => o.value === value)?.hint || d.hint || "";

/**
 * An address finished for the member: `https://` where none was typed, no slash at its end; a server's name loses its
 * scheme and path; a company's subdomain (`domain`: what follows it, `.bamboohr.com`) is taken out of a whole address.
 */
export function tidyValue(d: RawInput, raw: string, domain?: string): string {
  if (domain) return tidySubdomain(raw, domain);
  let v = raw.trim();
  if (d.type === "url" && v && !/^[a-z][a-z0-9+.-]*:\/\//i.test(v)) v = `https://${v}`;
  // As the hub reads an address (`HTTPS://` is `https://`): the field's pattern then sees what the hub checks.
  if (d.type === "url") v = v.replace(/^https:\/\//i, "https://");
  if (d.type === "url") v = v.replace(/\/+$/, "");
  if (d.type === "host") v = bare(v).replace(/\/.*$/, "");
  return v;
}

/** What stops the sheet at a field, in words; "" when it is fine. */
export function fieldMiss(d: RawInput, v: string): string {
  if (!v) return d.required === false ? "" : d.type === "select" ? t("settingsInline.setupFields.choose", { noun: withAn(noun(plainLabel(d))) }) : t("settingsInline.setupFields.type", { noun: noun(plainLabel(d)) });
  if (d.type === "email" && !/^\S+@\S+\.\S+$/.test(v)) return t("settingsInline.setupFields.typeWholeAddressPartAfter");
  // An address is https alone, as the record's own `check_url_field` takes it: never http:, ftp:, javascript: or another.
  if (d.type === "url" && !/^https:\/\/[^\s/?#]/i.test(v)) return t("settingsInline.setupFields.useAddressStartsHttps");
  if ((d.type === "url" || d.type === "host") && /\s/.test(v)) return t("settingsInline.setupFields.addressHasNoSpaces");
  if (d.pattern && d.type !== "select") {
    try {
      // Matched whole, as the hub's own check matches it (`^(?:pattern)$`).
      if (!new RegExp(`^(?:${d.pattern})$`).test(v)) return t("settingsInline.setupFields.doesNotLookLike", { noun: withAn(noun(plainLabel(d))) });
    } catch {
      // A pattern that is not one: nothing is checked against it.
    }
  }
  return "";
}

/** What stops the sheet at a secret, from its size only: the value itself is read for this and let go. */
export function secretMiss(d: RawInput, v: string, who: string, lone: boolean): string {
  const what = noun(plainLabel(d));
  const short = lone ? (what.split(" ").pop() ?? what) : what;
  if (!v.trim()) return d.required === false ? "" : t(/password/i.test(what) ? "settingsInline.setupFields.pasteFirst.yes" : "settingsInline.setupFields.pasteFirst.no", { short });
  // Only a manifest's own `min` says how short is too short: a real password may be short.
  if (d.min && v.length < d.min) return lone ? t("settingsInline.setupFields.tooShort", { who: withAn(who), short }) : t("settingsInline.setupFields.tooShort2", { what: withAn(what) });
  if (d.pattern) {
    try {
      if (!new RegExp(d.pattern).test(v)) return lone ? t("settingsInline.setupFields.doesNotLookLike2", { who: withAn(who), short }) : t("settingsInline.setupFields.doesNotLookLike3", { what: withAn(what) });
    } catch {
      // As for a field.
    }
  }
  return "";
}

/** What the sign-in's inputs give the sheet that draws them. */
export interface InputsHandle {
  /** Every input in turn: the first that stops the sheet says why under itself and takes the focus. */
  check(): boolean;
  /** Each secret's value, by name, read from its sealed field now. Send it at once and keep nothing. */
  secrets(): Record<string, string>;
  /** Empties every sealed field (after the sign-in took them, or when the sheet lets them go). */
  clear(): void;
  /** The account the inputs name: the `account_from` input, else the email typed. */
  account(): string;
  /** The server typed, where there is one. */
  host(): string;
  testSays(): string;
  failSays(): string;
}

export interface InputsProps {
  /** The way: its `fields`, `secrets`, `preset`. */
  way: RawWay;
  /** Every way of the integration, for the labels of what this one fixes. */
  ways: readonly RawWay[] | null;
  /** The integration's name, which a secret's field is read with ("Auth token for Sentry"). */
  name: string;
  /** Whose sign-in it is: the provider's name where there are several, else the integration's. */
  who: string;
  /** A hosted server's host as the manifest gives it (`{subdomain}.bamboohr.com`): a company's subdomain is tidied by it. */
  server?: string;
  values: () => Readonly<Record<string, string>>;
  setValue: (name: string, value: string) => void;
  level: () => Level | undefined;
  /** "Can do", under the label given, with the lines given: the frame's own part. */
  can: (label: string, lines: (l: Level) => string[]) => JSX.Element;
  /** Secrets are asked (a browser's session brings its own). */
  secrets?: boolean;
  /** Read-only while a sign-in is tested. */
  busy?: boolean;
  /** Enter in a field does what the primary does. */
  onEnter?: (e: KeyboardEvent) => void;
  /** The way's steps at the vendor, drawn before what they give. */
  guide?: () => JSX.Element;
  /** The inputs drawn over `guide`, by name: the choices the pages it opens follow. */
  first?: readonly string[];
  ref: (h: InputsHandle) => void;
}

interface Checked {
  d: RawInput;
  miss: () => string;
  say: (text: string) => void;
  focus: () => void;
  el: () => HTMLElement | undefined;
}

/** Whether a way asks for anything at all. */
export const asksAnything = (way: RawWay | undefined, secrets = true): boolean => !!(way?.fields?.length || (secrets && way?.secrets?.length));

/** What to tick for each level, from the first input that says it (a key, or an app's own ID): "Can do" is then the inputs' own part. */
export const permissionsOf = (inputs: readonly RawInput[]): RawInput["permissions"] => inputs.find((d) => d.permissions && Object.keys(d.permissions).length)?.permissions;

/** What a sign-in asks for (6.5), in the spec's order. Draws nothing where the manifest asks for nothing. */
export function Inputs(props: InputsProps): JSX.Element {
  const fields = () => props.way.fields ?? [];
  const secrets = () => (props.secrets === false ? [] : (props.way.secrets ?? []));
  const lone = createMemo(() => loneKey(fields(), secrets()));
  const steps = createMemo(() => stepsOf(fields(), secrets()));
  const perms = createMemo(() => permissionsOf([...secrets(), ...fields()]));
  const order: Checked[] = [];
  const handles = new Map<string, SealedSecretFieldHandle>();
  const touched = new Set<string>();
  const [errs, setErrs] = createSignal<Record<string, string>>({}, { ownedWrite: true });
  const err = (name: string) => errs()[name] ?? "";
  const setErr = (name: string, text: string) => setErrs((e) => ({ ...e, [name]: text }));

  // What starts as a default is a value from the first: a page's address and the test read it.
  for (const d of fields()) {
    const has = props.values()[d.name];
    const sole = soleOption(d);
    // What is said in words is what is sent, whatever was kept from before.
    if (sole) {
      if (has !== sole.value) props.setValue(d.name, sole.value);
    } else if (has === undefined || has === "") {
      if (d.default !== undefined) props.setValue(d.name, String(d.default));
      else if (d.type === "select" && !d.none && fewOptions(d)) props.setValue(d.name, d.options?.[0]?.value ?? "");
      else if (d.type === "select" && !d.none && d.options?.length) props.setValue(d.name, d.options[0]!.value);
    }
    if (d.port && (props.values()[d.port.name] ?? "") === "" && d.port.default !== undefined) props.setValue(d.port.name, String(d.port.default));
  }
  /** The `vars` of each select's chosen option: what a page's address may name (`{site.app}`). */
  const vars = (): Record<string, Record<string, string>> => {
    const out: Record<string, Record<string, string>> = {};
    for (const d of fields()) if (d.type === "select") out[d.name] = d.options?.find((o) => o.value === props.values()[d.name])?.vars ?? {};
    return out;
  };
  const keyDown = (el: HTMLElement) =>
    el.addEventListener("keydown", (e) => {
      const k = e as KeyboardEvent;
      if (k.key === "Enter" && !k.shiftKey && !isImeComposing(k) && el.tagName === "INPUT") {
        k.preventDefault();
        props.onEnter?.(k);
      }
    });

  // ---------------------------------------------------------------- one control for each input
  function Typed(p: { d: RawInput }): JSX.Element {
    const d = p.d;
    let input: HTMLInputElement | HTMLTextAreaElement | undefined;
    order.push({ d, miss: () => fieldMiss(d, finish()), say: (t) => setErr(d.name, t), focus: () => input?.focus({ preventScroll: true }), el: () => input });
    const finish = () => {
      const pinned = pinnedSubdomain(props.server, props.way);
      const v = tidyValue(d, props.values()[d.name] ?? "", pinned?.input === d.name ? pinned.domain : undefined);
      if (v !== (props.values()[d.name] ?? "")) props.setValue(d.name, v);
      return v;
    };
    return (
      <Field
        label={labelOf(d)}
        value={props.values()[d.name] ?? ""}
        hint={d.hint}
        error={err(d.name) || undefined}
        placeholder={d.placeholder}
        type={d.type === "email" ? "email" : "text"}
        mono={!!d.code || d.type === "url" || d.type === "host"}
        disabled={props.busy}
        required={d.required !== false}
        ref={(el) => {
          input = el;
          keyDown(el);
          el.addEventListener("blur", () => void finish());
          if (d.type === "email") el.setAttribute("autocomplete", "email");
          if (d.type === "url") el.setAttribute("inputmode", "url");
        }}
        onInput={(v) => {
          props.setValue(d.name, v);
          setErr(d.name, "");
        }}
      />
    );
  }

  /** A server's name with its port beside it. The port follows the security chosen until the member types one. */
  function WithPort(p: { d: RawInput }): JSX.Element {
    const d = p.d;
    const port = d.port!;
    let input: HTMLInputElement | HTMLTextAreaElement | undefined;
    // Said once the field is there, and again as the language changes: a ref itself reads nothing.
    createEffect(() => t("settingsInline.setupFields.portOf", { label: plainLabel(d) }), (label) => input?.setAttribute("aria-label", label));
    const portMiss = () => {
      const v = (props.values()[port.name] ?? "").trim();
      return /^\d{1,5}$/.test(v) && +v > 0 && +v < 65536 ? "" : t("settingsInline.setupFields.typePortNumber");
    };
    const typed = <Typed d={d} />;
    order.push({ d: { name: port.name, get label() { return t("settingsInline.setupFields.port"); } }, miss: portMiss, say: (t) => setErr(port.name, t), focus: () => input?.focus({ preventScroll: true }), el: () => input });
    return (
      <div class="um-int-hp">
        {typed}
        <Field
          label={t("settingsInline.setupFields.port")}
          value={props.values()[port.name] ?? ""}
          error={err(port.name) || undefined}
          mono
          disabled={props.busy}
          ref={(el) => {
            input = el;
            keyDown(el);
            el.setAttribute("inputmode", "numeric");
            el.setAttribute("maxlength", "5");
          }}
          onInput={(v) => {
            touched.add(port.name);
            props.setValue(port.name, v.trim());
            setErr(port.name, "");
          }}
        />
      </div>
    );
  }

  /** The one option there is, in words: its name, and what it says of itself under it. */
  function Said(p: { d: RawInput; option: RawOption }): JSX.Element {
    return (
      <div class="um-int-f" data-k={p.d.name}>
        <span class="um-int-k">{labelOf(p.d)}</span>
        <p class="um-int-v">{p.option.label}</p>
        <p class="u-field-h">{choiceHint(p.d, p.option.value)}</p>
      </div>
    );
  }

  /**
   * One of a list: two or three short ones as a segmented control, more as the kit's select. It shows names alone: the
   * chosen one's hint is the line under it, where it is read whole. A choice may move another input.
   */
  function Picked(p: { d: RawInput }): JSX.Element {
    const d = p.d;
    const opts = d.options ?? [];
    let wrap: HTMLDivElement | undefined;
    const kid = `um-int-sel-${++seq}`;
    order.push({
      d,
      miss: () => fieldMiss(d, props.values()[d.name] ?? ""),
      say: (t) => setErr(d.name, t),
      focus: () => wrap?.querySelector<HTMLElement>(fewOptions(d) ? '[aria-checked="true"], button, [role=radio]' : "select")?.focus({ preventScroll: true }),
      el: () => wrap,
    });
    const pick = (v: string) => {
      props.setValue(d.name, v);
      setErr(d.name, "");
      const chosen: RawOption | undefined = opts.find((o) => o.value === v);
      for (const [to, value] of Object.entries(chosen?.set ?? {})) {
        // A value the member typed is kept, unless it is one a choice put there.
        const ours = opts.map((o) => String(o.set?.[to] ?? ""));
        if (!touched.has(to) || ours.includes((props.values()[to] ?? "").trim())) props.setValue(to, String(value));
      }
    };
    return (
      <div class="um-int-f" data-k={d.name} data-state={err(d.name) ? "error" : undefined} ref={(el) => (wrap = el)}>
        <span class="um-int-k" id={kid}>
          {labelOf(d)}
        </span>
        <Show
          when={fewOptions(d)}
          fallback={
            <Select
              aria-labelledby={kid}
              aria-describedby={`${kid}-h`}
              value={props.values()[d.name] ?? ""}
              placeholder={d.none}
              disabled={props.busy}
              options={opts.map((o) => ({ value: o.value, name: o.label }))}
              onChange={pick}
            />
          }
        >
          <Seg label={plainLabel(d)} value={props.values()[d.name] ?? ""} disabled={props.busy} options={opts.map((o) => ({ value: o.value, name: o.label }))} onChange={pick} />
        </Show>
        <p class="u-field-h" id={`${kid}-h`} role={err(d.name) ? "alert" : undefined} aria-live={err(d.name) ? undefined : "polite"}>
          <Show when={err(d.name)}>
            <Ic i="i-fault" class="u-ic" />
          </Show>
          {err(d.name) || choiceHint(d, props.values()[d.name])}
        </p>
      </div>
    );
  }

  /** A secret, in the sealed field under its own label. Read with its owner: "Auth token for Sentry". */
  function Sealed(p: { d: RawInput; label?: string; lone?: boolean }): JSX.Element {
    const d = p.d;
    const kid = `um-int-sec-${++seq}`;
    let box: HTMLDivElement | undefined;
    order.push({
      d,
      // The value is read here to be measured, then let go: nothing keeps it.
      miss: () => secretMiss(d, handles.get(d.name)?.read() ?? "", props.who, !!p.lone),
      say: (t) => setErr(d.name, t),
      focus: () => handles.get(d.name)?.focus(),
      el: () => box,
    });
    return (
      <div class="um-int-f um-secret" data-k={d.name} ref={(el) => (box = el)}>
        <span class="um-int-k" id={kid}>
          {p.label ?? labelOf(d)}
        </span>
        {/* Read before it is pasted, as a page's note is. Said over the permissions instead where it has those. */}
        <Show when={d !== made() && pagelessNote(d)}>{(note) => <p class="um-int-say">{note()}</p>}</Show>
        <SealedSecretField
          name={t("settingsInline.setupFields.for", { plainLabel: plainLabel(d), name: props.name })}
          placeholder={d.placeholder ?? (p.label ? plainLabel(d) : undefined)}
          busy={props.busy}
          statusError={err(d.name) || undefined}
          onMetaChange={() => err(d.name) && setErr(d.name, "")}
          onOverLimit={(msg) => setErr(d.name, msg)}
          handleRef={(h) => handles.set(d.name, h)}
        />
        <Show when={d.hint}>
          <p class="u-field-h">{d.hint}</p>
        </Show>
      </div>
    );
  }

  const control = (d: RawInput, sealedLabel?: string): JSX.Element => {
    if (secrets().includes(d)) return <Sealed d={d} label={sealedLabel} />;
    const sole = soleOption(d);
    if (sole) return <Said d={d} option={sole} />;
    if (d.type === "select") return <Picked d={d} />;
    if (d.port) return <WithPort d={d} />;
    return <Typed d={d} />;
  };

  // ---------------------------------------------------------------- the pages things are made on
  function Where(p: { step: MadeStep }): JSX.Element {
    const to = () => fillUrl(p.step.url, props.values(), vars());
    return (
      <div class="um-int-where">
        <Show
          when={to()}
          fallback={<Show when={waitsOn(p.step.url, fields(), props.values())}>{(says) => <p class="um-int-say">{says()}</p>}</Show>}
        >
          {(href) => (
            <a class="um-int-link" href={href()} target="_blank" rel="noopener noreferrer">
              <span class="um-int-link-t" dir="ltr">
                {/* A host too long for the line breaks (after a dot or a hyphen), never cut: its end says whose site it is. */}
                <span class="um-int-link-h">
                  <For each={linkLabel(href()).host.split(/(?<=\.)/)}>
                    {(part) => (
                      <>
                        {part}
                        <wbr />
                      </>
                    )}
                  </For>
                </span>
                <span class="um-int-link-p">{linkLabel(href()).path}</span>
              </span>
              <Ic i="i-open" class="u-ic" />
              <span class="u-sr">{t("settingsInline.setupFields.opensNewTab", { title: p.step.title })}</span>
            </a>
          )}
        </Show>
        <Show when={p.step.note}>
          <p class="um-int-say">{p.step.note}</p>
        </Show>
      </div>
    );
  }
  /** "Give it these permissions": the level, and what to tick on the vendor's page for that level. */
  const permsStep = () => {
    const p = perms();
    return p ? props.can(t("settingsInline.setupFields.giveThesePermissions"), (l) => p[l] ?? []) : null;
  };

  /** The key those permissions are for, where no page makes it: how it is made is said over them, so "it" is the key. */
  const made = () => (steps().length || !perms() ? undefined : secrets().find((d) => d.permissions === perms() && pagelessNote(d)));
  /** A field with no page says how it is come by in its hint. */
  const hinted = (d: RawInput): RawInput => (pagelessNote(d) ? { ...d, hint: [pagelessNote(d), d.hint].filter(Boolean).join(" ") } : d);

  const leads = (d: RawInput) => !!props.first?.includes(d.name);
  const plain = () => fields().filter((d) => !d.create_url && !leads(d));
  const loose = () => secrets().filter((d) => !d.create_url);
  const stepItems = (): JSX.Element[] => {
    const key = lone();
    const out: JSX.Element[] = [];
    steps().forEach((s, i) => {
      if (key) {
        out.push(
          <li>
            <div>
              <span class="um-int-k">{s.title}</span>
              <Where step={s} />
            </div>
          </li>,
        );
        if (perms())
          out.push(
            <li>
              <div>{permsStep()}</div>
            </li>,
          );
        out.push(
          <li>
            <div>
              <Sealed d={key} label={t("settingsInline.setupFields.pasteHere")} lone />
            </div>
          </li>,
        );
        return;
      }
      // A step that makes one secret has said its name: the field under it says only what to do with it.
      const only = s.inputs.length === 1 && secrets().includes(s.inputs[0]!);
      out.push(
        <li>
          <div>
            <span class="um-int-k">{s.title}</span>
            <Where step={s} />
            <div class="um-int-group">
              <For each={s.inputs}>{(d) => control(d, only ? t("settingsInline.setupFields.pasteHere") : undefined)}</For>
            </div>
          </div>
        </li>,
      );
      if (perms() && i === 0)
        out.push(
          <li>
            <div>{permsStep()}</div>
          </li>,
        );
    });
    return out;
  };

  /** What this way fixes, folded: each value under the label of the input that asks for it in another way. */
  const fixed = createMemo(() => {
    const set = props.way.preset ?? {};
    const asks = (props.ways ?? []).flatMap((w) => w.fields ?? []);
    const seen = new Set<string>();
    const rows: Array<{ k: string; v: JSX.Element }> = [];
    for (const d of asks) {
      if (!(d.name in set) || seen.has(d.name)) continue;
      seen.add(d.name);
      const v = String(set[d.name]);
      if (d.type === "select") rows.push({ k: plainLabel(d), v: d.options?.find((o) => o.value === v)?.label ?? v });
      else rows.push({ k: plainLabel(d), v: <code>{`${bare(v)}${d.port && set[d.port.name] !== undefined ? `:${set[d.port.name]}` : ""}`}</code> });
    }
    return rows;
  });

  const value = (key: string | undefined) => (key ? (props.values()[key] ?? "") : "");
  /** The server's name alone: what a sentence says, never the whole path typed. */
  const server = () => bare(value(fields().find((d) => d.type === "host" || d.type === "url")?.name)).split(/[/?#]/)[0] ?? "";
  const keyWord = () => {
    const k = lone();
    return k ? (noun(plainLabel(k)).split(" ").pop() ?? "") : "";
  };
  props.ref({
    check() {
      for (const c of order) c.say("");
      // In the order they are on the page, whatever order they were drawn in.
      const shown = order.filter((c) => c.el()?.isConnected).sort((a, b) => (a.el()!.compareDocumentPosition(b.el()!) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1));
      const bad = shown.find((c) => c.miss());
      if (!bad) return true;
      bad.say(bad.miss());
      bad.focus();
      bad.el()?.scrollIntoView?.({ block: "nearest" });
      return false;
    },
    secrets() {
      const out: Record<string, string> = {};
      for (const d of secrets()) {
        const v = handles.get(d.name)?.read() ?? "";
        if (v) out[d.name] = v;
      }
      return out;
    },
    clear: () => handles.forEach((h) => h.clear(false)),
    account: () => bare(value(props.way.account_from ?? fields().find((d) => d.type === "email")?.name)),
    host: server,
    testSays: () => (lone() ? t("settingsInline.setupFields.testing", { keyWord: keyWord(), who: props.who }) : server() ? t("settingsInline.setupFields.signing", { server: server() }) : t("settingsInline.setupKinds.testingSign", { who: props.who })),
    failSays: () => (lone() ? t("settingsInline.setupFields.didNotAccept", { who: props.who, keyWord: keyWord() }) : t("settingsInline.setupFields.didNotAcceptSign", { server: server() || props.who })),
  });

  const list = createMemo(() => stepItems());
  return (
    <Show when={fields().length || secrets().length}>
      <div class="um-int-group um-int-inputs" inert={props.busy || undefined}>
        <For each={fields().filter(leads)}>{(d) => control(hinted(d))}</For>
        {props.guide?.()}
        <For each={plain()}>{(d) => control(hinted(d))}</For>
        <Show when={steps().length}>
          <ol class={list().length === 1 ? "um-int-steps um-int-steps-1" : "um-int-steps"}>{list()}</ol>
        </Show>
        {/* No steps here (the guide has the page, or the manifest names none: a server of the member's own): the level is
            chosen, and its permissions said, under the fields and over the key. */}
        <Show when={!steps().length && perms()}>
          <Show when={made()}>
            {(d) => (
              <div class="um-int-f" data-k="make">
                <span class="um-int-k">{makeTitle(d())}</span>
                <p class="um-int-say">{pagelessNote(d())}</p>
              </div>
            )}
          </Show>
          {permsStep()}
        </Show>
        <For each={loose()}>{(d) => control(d)}</For>
        <Show when={secrets().length && fixed().length}>
          <Fold summary={t("settingsInline.setupFields.serverSettings")}>
            <Facts facts={fixed()} />
          </Fold>
        </Show>
      </div>
    </Show>
  );
}

// ------------------------------------------------------------------ shared by the kinds

/** What a sheet waits for, beside the kit's spinner. `quiet`: what it stands in is read out itself, so the spinner is not too. */
export function Wait(props: { children: JSX.Element; label?: string; quiet?: boolean }): JSX.Element {
  return (
    <p class="um-int-wait">
      <Show when={props.quiet} fallback={<Spin label={props.label ?? t("settingsInline.places.waiting")} />}>
        <span class="u-spin" aria-hidden="true">
          <i />
        </span>
      </Show>
      <span>{props.children}</span>
    </p>
  );
}

/** How long a slow install goes before its wait says, once, that it is still going. */
export const INSTALL_LONG_MS = 45_000;

/**
 * What a setup on a machine may take, the first there or a tool put back. Said only of an install that has proved slow
 * (`INSTALL_SLOW_MS`). The machine's name is kept on one line ("Studio server" never parts over two) unless it is as
 * long as a line itself.
 */
export const setupHint = (hostName: string): string => t("settingsInline.setupFields.mayTakeFewMinutes", { hostName: hostName.length > 24 ? hostName : hostName.replace(/ /g, "\u00a0") });

/**
 * A slow install's wait. Slower still, its title says "Still setting up", heard once too: the words change in place, so
 * nothing moves minutes in.
 *
 * It stands under the form it was asked from, which with a guide over it is taller than a phone's sheet: brought into the
 * sheet's view as it comes, and only then, so a member who scrolls back up is left there.
 */
export function SlowSetup(props: { x: Setup; name?: string }): JSX.Element {
  const [long, setLong] = createSignal(false, { ownedWrite: true });
  const title = (still: boolean) => t(still ? "settingsInline.setupFields.stillSettingUp.yes" : "settingsInline.setupFields.stillSettingUp.no", { name: props.name ?? props.x.entry.name });
  const one = setTimeout(() => {
    setLong(true);
    // By its own words: `long()` still reads false here, as a write is seen only once it is flushed.
    props.x.say(title(true));
  }, INSTALL_LONG_MS);
  onCleanup(() => clearTimeout(one));
  let panel: HTMLElement | undefined;
  onSettled(() => {
    panel?.scrollIntoView({ block: "nearest" });
  });
  return <SetupWait ref={(el) => (panel = el)} title={title(long())} hint={setupHint(props.x.hostName())} />;
}

/**
 * What a kind waits on (`children`), and the tool's own install before it: nothing the sign-in says (a code, a page to
 * approve, a test) is true until the tool is on the machine. A tool there already answers at once, so an install is
 * "Setting up…" at first and says it may take minutes only once it is slow. `quiet`: what stands there meanwhile
 * instead; `own`, the kind's own words, where they already say what the install does ("Adding Docker to MacBook.").
 */
export function SettingUp(props: { x: Setup; name?: string; own?: boolean; quiet?: JSX.Element; children: JSX.Element }): JSX.Element {
  return (
    <Show when={props.x.installing()} fallback={props.children}>
      <Show when={props.x.installSlow()} fallback={props.own ? props.children : (props.quiet ?? <Wait label={t("settingsInline.harnesses.settingUp")}>{t("settingsInline.setupKinds.settingUp")}</Wait>)}>
        <SlowSetup x={props.x} name={props.name} />
      </Show>
    </Show>
  );
}

/** Opens an address outside Pill in a new tab, only where it is `https`. */
export function openOut(url: string | undefined): boolean {
  if (!url) return false;
  try {
    const u = new URL(url);
    if (u.protocol !== "https:") return false;
    window.open(u.href, "_blank", "noopener,noreferrer");
    return true;
  } catch {
    return false;
  }
}

/** "4:52": minutes and seconds, for a clock. */
export const clock = (sec: number): string => `${Math.floor(Math.max(0, sec) / 60)}:${String(Math.max(0, sec) % 60).padStart(2, "0")}`;

/**
 * Whole seconds left of `total`, counted from `from` (ms). The sheet's clock ticks once a second, so it can still stand
 * a moment before a code that has just come: never more than `total`, and 0 only once the time is up.
 */
export const secsLeft = (from: number, total: number, now: number): number => Math.min(total, Math.max(0, Math.ceil((from + total * 1000 - now) / 1000)));
