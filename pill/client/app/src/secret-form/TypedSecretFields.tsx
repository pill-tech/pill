// The fields of a typed vault secret (wiki `security/native-vault-cards-and-secret-forms` 2.1, VC-3): a card's
// cardholder, number (its brand found as it is typed, grouped, Luhn-checked), expiry and CVV with the browser's own card
// autofill names; a password's username, password and address; a one-time code's Base32 key or `otpauth://` link;
// an API key; and a custom secret's own fields. One component for the `pill.link/secret` form, a `secret` ask's part in
// Inbox and in a thread, and Settings' Add card and Add secret.
//
// Every value lives in its field alone: never in a signal, a store, a draft, the outbox or a log. What the component
// holds is what a field says of itself (empty or not, the brand of a card's first digits, the words of its problem).
// `read()` takes the values once, for the caller to build its payload and send; `wipe()` empties every field at once.

import { For, Show, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { BRAND_NAMES, cardBrand, cardLeast, cardMost, cardNumberProblem, cvvProblem, digitsOf, expiryProblem, formatCardNumber, formatExpiry, luhnOk, parseOtpauth, totpProblem } from "@pill/sync/vault";
import type { CardBrand, SecretFieldInput, SecretFieldSpec, SecretKind } from "@pill/sync/vault";
import { isImeComposing } from "../kit/ime";
import { Ic } from "./bits";
import { say, saySync } from "./say";
import type { Word } from "./say";

/** What the caller does with the fields. */
export interface TypedSecretHandle {
  /** Every field's value by its key, read now, once. */
  read(): Record<string, string>;
  /** Every field emptied (to what it started with), and what was said of them. */
  wipe(): void;
  /** Problems said under their fields (a press with something missing); the first one takes the focus. */
  show(problems: Record<string, string>): void;
  focus(): void;
}

export interface TypedSecretFieldsProps {
  kind: SecretKind;
  /** A custom secret's fields. */
  fields?: readonly SecretFieldSpec[];
  /** What a field starts with, by its key: only what is no secret (a one-time code's issuer, its account). */
  start?: Readonly<Record<string, string>>;
  /** Ids start with it. */
  id: string;
  busy?: boolean;
  /** Called as fields fill and empty: whether every required one holds something (of a custom secret, one at least). */
  onFilled?: (filled: boolean) => void;
  /** Called as a field comes to hold something: from the first character typed, long before `onFilled` says yes. */
  onTyped?: () => void;
  handleRef?: (h: TypedSecretHandle) => void;
  /** An Enter in a one-line field. */
  onEnter?: () => void;
}

/** `label`: a custom field's own words; any other's is `word`, said as it is drawn, so the list is the same in any language. */
type F = { key: string; label?: string; word?: Word; input: SecretFieldInput | "cardholder" | "username" | "url" | "issuer" | "account"; required: boolean; half?: boolean };

const labelOf = (f: F): string => (f.word ? say(f.word) : (f.label ?? ""));

/** The fields each kind draws, in order. */
export function fieldsOf(kind: SecretKind, custom: readonly SecretFieldSpec[] = []): F[] {
  switch (kind) {
    case "card":
      return [
        { key: "cardholder", word: "field.cardholder", input: "cardholder", required: true },
        { key: "number", word: "field.cardNumber", input: "card_number", required: true },
        { key: "expiry", word: "field.expiry", input: "expiry", required: true, half: true },
        { key: "cvv", word: "field.cvv", input: "cvv", required: true, half: true },
      ];
    case "password":
      return [
        { key: "username", word: "field.username", input: "username", required: false },
        { key: "password", word: "field.password", input: "secret", required: true },
        { key: "url", word: "field.website", input: "url", required: false },
      ];
    case "totp":
      return [
        { key: "secret", word: "field.setupKey", input: "totp", required: true },
        { key: "issuer", word: "field.issuer", input: "issuer", required: false, half: true },
        { key: "account", word: "field.account", input: "account", required: false, half: true },
      ];
    case "custom":
      return custom.map((f) => ({ key: f.key, label: f.label, input: f.input, required: f.required !== false }));
    default:
      return [{ key: "value", word: kind === "api_key" ? "field.apiKey" : "field.value", input: "secret", required: true }];
  }
}

/**
 * Whether what the fields hold (`full`, by key) can be sent: every required one filled, and of a custom secret, whose
 * fields may all be optional, one at least: the hub keeps none with no field.
 */
export function filledEnough(kind: SecretKind, fields: readonly { key: string; required: boolean }[], full: Readonly<Record<string, boolean>>): boolean {
  return fields.every((f) => !f.required || full[f.key]) && (kind !== "custom" || fields.some((f) => full[f.key]));
}

/**
 * The browser's autofill name for a field: its card names for a card (so a card kept by the browser fills in), and
 * nothing else: a username or a secret is never offered to, or taken by, the browser's own password manager.
 */
function autocompleteOf(f: F, kind: SecretKind): string {
  if (kind === "card") return { cardholder: "cc-name", number: "cc-number", expiry: "cc-exp", cvv: "cc-csc" }[f.key] ?? "off";
  return "off";
}

let drawn = 0;

export function TypedSecretFields(props: TypedSecretFieldsProps): JSX.Element {
  const uid = `${props.id}-${++drawn}`;
  const els = new Map<string, HTMLInputElement | HTMLTextAreaElement>();
  // The same fields are the same list: its ask read again (an answer to another part, an update) names them anew, and a
  // field drawn afresh for that would lose what is typed in it.
  const list = createMemo(() => fieldsOf(props.kind, props.fields ?? []), { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) });
  const [problems, setProblems] = createSignal<Record<string, string>>({}, { ownedWrite: true });
  const [filled, setFilled] = createSignal<Record<string, boolean>>({}, { ownedWrite: true });
  const [brand, setBrand] = createSignal<Record<string, CardBrand>>({}, { ownedWrite: true });
  const [luhn, setLuhn] = createSignal<Record<string, "ok" | "bad" | "">>({}, { ownedWrite: true });
  const [shown, setShown] = createSignal<Record<string, boolean>>({}, { ownedWrite: true });
  const [otp, setOtp] = createSignal<{ digits: number; period: number } | null>(null, { ownedWrite: true });

  const tell = (key: string, words: string) => setProblems((p) => (p[key] === words ? p : { ...p, [key]: words }));
  // Which fields hold something, now: a signal's write is read only once its update has run, so the count of the
  // required ones is kept beside it, never read back from it in the same turn.
  let full: Record<string, boolean> = {};
  const fill = (key: string, on: boolean) => {
    full = { ...full, [key]: on };
    setFilled(full);
    if (on) props.onTyped?.();
    props.onFilled?.(filledEnough(props.kind, list(), full));
  };

  /** What is wrong with a field's value, `done` once the member left it. */
  const problemOf = (f: F, value: string, done: boolean): string => {
    if (!value.trim()) return done && f.required ? say("problem.required") : "";
    switch (f.input) {
      case "card_number":
        return saySync(cardNumberProblem(value, done));
      case "expiry":
        return saySync(expiryProblem(value, Date.now(), done));
      case "cvv":
        return saySync(cvvProblem(value, props.kind === "card" ? (brand().number ?? "card") : "card", done));
      case "totp":
        return saySync(totpProblem(value, done));
      case "url":
        return done && !/^(https?:\/\/)?[^\s/]+\.[^\s]{2,}$/i.test(value.trim()) ? say("problem.address") : "";
      default:
        return "";
    }
  };

  const onInput = (f: F, el: HTMLInputElement | HTMLTextAreaElement, e: InputEvent) => {
    if (f.input === "card_number") {
      // Grouped as typed; the caret stays after the same digit.
      const before = digitsOf(el.value.slice(0, el.selectionStart ?? el.value.length)).length;
      const next = formatCardNumber(el.value);
      if (next !== el.value) {
        el.value = next;
        let at = 0;
        for (let seen = 0; at < next.length && seen < before; at++) if (/\d/.test(next[at]!)) seen++;
        el.setSelectionRange(at, at);
      }
      const d = digitsOf(next);
      const b = cardBrand(d);
      setBrand((x) => ({ ...x, [f.key]: b }));
      setLuhn((x) => ({ ...x, [f.key]: d.length >= cardLeast(b) ? (luhnOk(d) ? "ok" : "bad") : "" }));
    } else if (f.input === "expiry") {
      const next = formatExpiry(el.value, e.inputType?.startsWith("delete"));
      if (next !== el.value) el.value = next;
    } else if (f.input === "cvv") {
      const next = digitsOf(el.value).slice(0, 4);
      if (next !== el.value) el.value = next;
    } else if (f.input === "totp") {
      // An otpauth link pasted whole: its issuer and account fill their own fields, where nothing was typed in them.
      const auth = parseOtpauth(el.value);
      setOtp(auth ? { digits: auth.digits, period: auth.period } : null);
      if (auth) {
        for (const [k, v] of [
          ["issuer", auth.issuer],
          ["account", auth.account],
        ] as const) {
          const other = els.get(k);
          if (other && (!other.value || other.value === startOf(k)) && v) {
            other.value = v;
            fill(k, true);
          }
        }
      }
    }
    fill(f.key, el.value.trim() !== "");
    tell(f.key, problemOf(f, el.value, false));
  };

  const startOf = (key: string): string => props.start?.[key] ?? "";
  const handle: TypedSecretHandle = {
    read() {
      const out: Record<string, string> = {};
      for (const f of list()) out[f.key] = els.get(f.key)?.value ?? "";
      return out;
    },
    wipe() {
      for (const [key, el] of els) {
        el.value = startOf(key);
        if (el.dataset.masked !== undefined) el.dataset.covered = "";
      }
      setProblems({});
      full = {};
      setFilled({});
      setBrand({});
      setLuhn({});
      setShown({});
      setOtp(null);
      props.onFilled?.(filledEnough(props.kind, list(), full));
    },
    show(p) {
      // Said by the caller, or by what it checked the values with (`buildPayload`).
      setProblems(Object.fromEntries(Object.entries(p).map(([key, words]) => [key, saySync(words)])));
      const first = list().find((f) => p[f.key]);
      if (first) els.get(first.key)?.focus();
    },
    focus() {
      els.get(list()[0]?.key ?? "")?.focus();
    },
  };
  props.handleRef?.(handle);
  // Gone from the page: nothing left behind in a field.
  onCleanup(() => {
    for (const el of els.values()) el.value = "";
    els.clear();
  });

  const field = (f: F) => {
    const id = `${uid}-${f.key}`;
    const p = () => problems()[f.key] ?? "";
    const masked = () => f.input === "secret" || f.input === "cvv";
    const mono = () => f.input === "card_number" || f.input === "totp" || f.input === "secret" || f.input === "cvv" || f.input === "expiry";
    const ref = (el: HTMLInputElement | HTMLTextAreaElement) => {
      els.set(f.key, el);
      // Once, as it is drawn: a `value` among its attributes would be written again with any other of them, over what is typed.
      const start = untrack(() => startOf(f.key));
      if (start) el.value = start;
    };
    const common = () => ({
      id,
      name: autocompleteOf(f, props.kind) === "off" ? undefined : autocompleteOf(f, props.kind),
      class: mono() ? "u-input mono vf-in" : "u-input vf-in",
      readonly: props.busy,
      // Said to assistive tech, never left to the browser: its own "Please fill out this field." would stand over the
      // form (and in its colour); a missing field is said under it in the form's words instead ("Required").
      "aria-required": f.required ? ("true" as const) : undefined,
      autocomplete: autocompleteOf(f, props.kind),
      autocapitalize: "off" as const,
      autocorrect: "off" as const,
      spellcheck: "false" as const,
      "aria-invalid": p() ? ("true" as const) : undefined,
      "aria-describedby": `${id}-h`,
      "data-1p-ignore": props.kind === "card" ? undefined : "",
      "data-lpignore": props.kind === "card" ? undefined : "true",
    });
    const inputMode = () => (f.input === "card_number" || f.input === "cvv" || f.input === "expiry" ? "numeric" : f.input === "url" ? "url" : "text");
    const placeholder = () =>
      ({ card_number: "1234 1234 1234 1234", expiry: "MM/YY", cvv: props.kind === "card" && brand().number === "amex" ? say("problem.digits4") : say("problem.digits3"), url: "example.com", totp: say("hint.setupKey"), cardholder: say("hint.nameOnCard") })[f.input as string] ?? "";
    const maxLength = () => (f.input === "card_number" ? cardMost(brand()[f.key] ?? "card") + 4 : f.input === "expiry" ? 7 : f.input === "cvv" ? 4 : undefined);
    return (
      <div class={{ "u-field": true, "vf-f": true, "vf-half": !!f.half }} data-state={p() ? "error" : undefined} data-key={f.key}>
        <label for={id}>
          {labelOf(f)}
          <Show when={!f.required}>
            <span class="vf-opt">{say("optional")}</span>
          </Show>
        </label>
        <div class="vf-box">
          <Show
            when={f.input === "multiline"}
            fallback={
              <input
                {...common()}
                ref={ref}
                // Never a password field (a browser would offer to keep it): covered by the type's own discs instead.
                type="text"
                data-masked={masked() ? "" : undefined}
                data-covered={masked() && !shown()[f.key] ? "" : undefined}
                inputmode={inputMode()}
                placeholder={placeholder()}
                maxlength={maxLength()}
                onInput={(e) => onInput(f, e.currentTarget, e as InputEvent)}
                onBlur={(e) => tell(f.key, problemOf(f, e.currentTarget.value, e.currentTarget.value !== ""))}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && !isImeComposing(e)) {
                    e.preventDefault();
                    props.onEnter?.();
                  }
                }}
              />
            }
          >
            <textarea {...common()} ref={ref} rows={3} onInput={(e) => onInput(f, e.currentTarget, e as InputEvent)} />
          </Show>
          <Show when={f.input === "card_number" && (filled()[f.key] ?? false)}>
            <span class="vf-tail">
              <span class="u-chip vf-brand" data-brand={brand()[f.key] ?? "card"}>
                {(brand()[f.key] ?? "card") === "card" ? say("kind.card") : BRAND_NAMES[brand()[f.key]!]}
              </span>
              <Show when={luhn()[f.key] === "ok"}>
                <Ic i="i-check" class="u-ic vf-ok" />
              </Show>
            </span>
          </Show>
          <Show when={masked() && f.input !== "cvv"}>
            <button
              type="button"
              class="u-ib vf-eye"
              data-tip={say(shown()[f.key] ? "hide" : "show")}
              aria-label={say(shown()[f.key] ? "hideField" : "showField", { name: labelOf(f) })}
              aria-pressed={shown()[f.key] ? "true" : "false"}
              onClick={() => setShown((s) => ({ ...s, [f.key]: !s[f.key] }))}
            >
              <Ic i="i-eye" class="u-ic" />
            </button>
          </Show>
        </div>
        <p class="u-field-h vf-h" id={`${id}-h`} role={p() ? "alert" : undefined}>
          <Show when={p()}>
            <Ic i="i-fault" class="u-ic" />
            {p()}
          </Show>
          <Show when={!p() && f.input === "totp" && otp()}>
            {(o) => (
              <span class="vf-chips">
                <span class="u-chip">{say("otp.digits", { n: String(o().digits) })}</span>
                <span class="u-chip">{say("otp.period", { n: String(o().period) })}</span>
              </span>
            )}
          </Show>
        </p>
      </div>
    );
  };

  return (
    <div class="vf-fields" data-kind={props.kind} aria-busy={props.busy ? "true" : undefined}>
      <For each={list()}>{(f) => field(f)}</For>
    </div>
  );
}
