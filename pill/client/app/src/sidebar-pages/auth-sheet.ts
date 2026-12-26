// Sidebar Pages S5b: the host's own sheet for a View's `pill.auth`. A View never draws a sign-in form and never sees a
// credential: it asks (`pill.auth.connect`), and the app draws this sheet over it, outside the View's frame. What the
// member types goes from the sheet straight to their hub (`Pill.pageAuthConnect`), where it is kept sealed; the sheet
// keeps nothing (no browser storage, no copy on the device) and clears its fields once it is done. Every answer the
// View hears is how the sign-in stands (bridge.ts `sanitizeAuthStatus`), never a value.
//
// `createHostAuth` is the `HostApi.auth` the shell (S4) hands `mountPage` for one View: the client calls, and the sheet
// it shows to connect or disconnect. The sheet itself is drawn with the kit's own parts (`dialog.u-sheet`, `.u-field`,
// `.u-input`, `.u-btn`), in the member's words: a View, never a page.

import { httpsUrl } from "./bridge";
import type { AuthConnectOpts, AuthKind, AuthScope, AuthScopeOpts, AuthStatus, HostApi } from "./types";

/** The sheet's words. */
export const AUTH_COPY = {
  note: "Sign in once. Your credentials stay encrypted on your Pill Hub and are never readable by this View's code.",
  page: "This View only",
  workspace: "All your Views",
  keptFor: "Kept for",
  account: "Account",
  accountHint: "Optional label shown in this View so you know which account is connected",
  workspaceWarning: "Any View outside a sealed project can run actions with this sign-in.",
  signIn: "Sign in",
  signingIn: "Signing in…",
  cancel: "Cancel",
  disconnect: "Disconnect",
  disconnecting: "Disconnecting…",
  busy: "Another sign-in is open",
  sealed: "A View in a sealed project uses only its own sign-ins, never one for all your Views",
} as const;

/** The words for where a sign-in is kept. */
export function scopeWords(scope: AuthScope): string {
  return scope === "workspace" ? AUTH_COPY.workspace : AUTH_COPY.page;
}

/** One field of the sheet, for a kind of sign-in. */
export interface AuthField {
  name: "secret" | "access_token" | "refresh_token" | "cookies" | "account_label";
  label: string;
  /** Typed as a password: never shown, never offered to the browser's password manager. */
  secret: boolean;
  required: boolean;
  multiline?: boolean;
  placeholder?: string;
}

const ACCOUNT_FIELD: AuthField = { name: "account_label", label: AUTH_COPY.account, secret: false, required: false, placeholder: "you@example.com" };

/** What the sheet asks for, by the kind of sign-in the View named. */
export const AUTH_FIELDS: Readonly<Record<AuthKind, readonly AuthField[]>> = {
  api_key: [{ name: "secret", label: "API key", secret: true, required: true }, ACCOUNT_FIELD],
  bearer: [{ name: "secret", label: "Token", secret: true, required: true }, ACCOUNT_FIELD],
  oauth: [
    { name: "access_token", label: "Access token", secret: true, required: true },
    { name: "refresh_token", label: "Refresh token (optional)", secret: true, required: false },
    ACCOUNT_FIELD,
  ],
  cookies: [{ name: "cookies", label: "Cookies", secret: true, required: true, multiline: true, placeholder: "cookies.txt (Netscape) or JSON" }, ACCOUNT_FIELD],
};

/** A sign-in whole, as it goes to the hub (`PageAuthBundle`). */
export interface AuthBundle {
  kind: AuthKind;
  secret?: string;
  access_token?: string;
  refresh_token?: string;
  cookies?: string;
  account_label?: string;
}

/**
 * What the sheet's fields make: the parts the kind needs (trimmed; a cookie jar as it is, but for its ends), an account
 * label of at most 120 characters. Refused, naming the field, when a required one is empty.
 */
export function bundleOf(kind: AuthKind, values: Readonly<Record<string, string>>): AuthBundle {
  const bundle: AuthBundle = { kind };
  for (const field of AUTH_FIELDS[kind]) {
    const raw = values[field.name] ?? "";
    const value = field.name === "account_label" ? raw.replace(/[\u0000-\u001f\u007f-\u009f]/g, "").trim().slice(0, 120) : raw.trim();
    if (!value) {
      if (field.required) throw new Error(`${field.label} is empty`);
      continue;
    }
    bundle[field.name] = value;
  }
  return bundle;
}

/** The member's device's sign-in calls: `Pill` of `@pill/sync` (`pageAuthStatus`, ...). */
export interface AuthClient {
  pageAuthStatus(provider: string, opts: { page?: string; scope?: AuthScope }): Promise<AuthStatus>;
  pageAuthConnect(provider: string, bundle: AuthBundle, opts: { page?: string; scope?: AuthScope }): Promise<AuthStatus>;
  pageAuthDisconnect(provider: string, opts: { page?: string; scope?: AuthScope }): Promise<AuthStatus>;
  onSidebarPageAuthChanged(fn: (change: { page?: string; status: AuthStatus }) => void): () => void;
}

/** One sheet the host shows: a form to connect, or a confirm to disconnect. */
export interface SheetRequest {
  mode: "connect" | "disconnect";
  provider: string;
  /** The provider's name as the sheet shows it. */
  label: string;
  kind: AuthKind;
  scope: AuthScope;
  /** The View's title, when the host knows it. */
  view?: string;
  loginUrl?: string;
  hint?: string;
  /** How it stands as the sheet opens. */
  status: AuthStatus;
  /** Aborted when the View goes (unmounted, revoked): the sheet closes as called off, its fields emptied. */
  signal?: AbortSignal;
  /** Sends what was typed (a confirm sends nothing): `null` once done, else why not, for the sheet to say. */
  submit(values: Record<string, string>): Promise<string | null>;
}

/** Shows a sheet; `true` once it was submitted and done, `false` when the member called it off. */
export type Present = (request: SheetRequest) => Promise<boolean>;

export interface HostAuthDeps {
  client: AuthClient;
  /** The View's id. */
  page: string;
  /** The View's title, for the sheet's words. */
  view?: string;
  /** How a sheet is shown: the kit's sheet in `doc` (`domSheet`) when left out. */
  present?: Present;
  doc?: Document;
  /**
   * The View is in a sealed project: a sign-in for all the member's Views (`scope: "workspace"`) is refused here at
   * once, before the hub is asked (the hub refuses it too).
   */
  sealed?: boolean;
  /** Aborted when the View unmounts: an open sheet closes as called off, and nothing more is asked for it. */
  signal?: AbortSignal;
}

const message = (err: unknown) => (err instanceof Error ? err.message : String(err ?? "it failed")).slice(0, 300);

const refused = (code: string, why: string) => Object.assign(new Error(why), { code });

/**
 * Whether a change heard while the first answer was awaited is newer than what is known: a later version, or a
 * disconnect of what was connected. Anything else is what the answer already says.
 */
function newer(change: AuthStatus, known: AuthStatus): boolean {
  if (typeof change.version === "number") return typeof known.version !== "number" || change.version > known.version;
  return known.connected && !change.connected;
}

/** The most changes held while a feed's first answer is awaited; past it, the oldest go. */
const HELD_MOST = 32;

/**
 * `HostApi.auth` for one mounted View: how a sign-in stands, the host's sheet to connect or disconnect one, and its
 * changes from any of the member's devices. One sheet at a time: another `connect` or `disconnect` meanwhile is
 * refused (`busy`).
 */
export function createHostAuth(deps: HostAuthDeps): NonNullable<HostApi["auth"]> {
  const present = deps.present ?? domSheet(deps.doc ?? document);
  const at = (scope: AuthScope) => ({ page: deps.page, scope });
  /** Refused here at once: a sealed View's sign-in for all the member's Views, or any ask once the View is gone. */
  const wall = (scope: AuthScope) => {
    if (deps.sealed && scope === "workspace") throw refused("sealed", AUTH_COPY.sealed);
    if (deps.signal?.aborted) throw refused("gone", "the View is gone");
  };
  let open = false;
  const one = async (scope: AuthScope, run: () => Promise<AuthStatus>): Promise<AuthStatus> => {
    wall(scope);
    if (open) throw refused("busy", AUTH_COPY.busy);
    open = true;
    try {
      return await run();
    } finally {
      open = false;
    }
  };
  const status = async (provider: string, opts: AuthScopeOpts) => {
    wall(opts.scope);
    return deps.client.pageAuthStatus(provider, at(opts.scope));
  };
  const signal = deps.signal ? { signal: deps.signal } : {};
  return {
    status,
    connect: (provider: string, opts: AuthConnectOpts) =>
      one(opts.scope, async () => {
        let now = await status(provider, opts);
        await present({
          ...signal,
          mode: "connect",
          provider,
          label: opts.label ?? provider,
          kind: opts.kind,
          scope: opts.scope,
          ...(deps.view ? { view: deps.view } : {}),
          ...(opts.loginUrl ? { loginUrl: opts.loginUrl } : {}),
          ...(opts.hint ? { hint: opts.hint } : {}),
          status: now,
          submit: async (values) => {
            try {
              now = await deps.client.pageAuthConnect(provider, bundleOf(opts.kind, values), at(opts.scope));
              return null;
            } catch (err) {
              return message(err);
            }
          },
        });
        return now;
      }),
    disconnect: (provider: string, opts: AuthScopeOpts) =>
      one(opts.scope, async () => {
        let now = await status(provider, opts);
        if (!now.connected) return now;
        await present({
          ...signal,
          mode: "disconnect",
          provider,
          label: provider,
          kind: now.kind ?? "api_key",
          scope: opts.scope,
          ...(deps.view ? { view: deps.view } : {}),
          status: now,
          submit: async () => {
            try {
              now = await deps.client.pageAuthDisconnect(provider, at(opts.scope));
              return null;
            } catch (err) {
              return message(err);
            }
          },
        });
        return now;
      }),
    subscribe: (provider: string, opts: AuthScopeOpts, emit: (status: unknown) => void, fail?: (err: unknown) => void) => {
      wall(opts.scope);
      let on = true;
      // Nothing is told until the hub has answered how it stands for this View and scope: a scope it refuses (all the
      // member's Views, for a View in a sealed project) is never heard of, however its sign-ins change meanwhile.
      let answered = false;
      const held: AuthStatus[] = [];
      // A change of this provider in this scope: of this View's own, or of every View's.
      const stop = deps.client.onSidebarPageAuthChanged((change) => {
        const s = change.status;
        if (!on || s.provider !== provider || s.scope !== opts.scope) return;
        if (opts.scope === "page" && change.page !== deps.page) return;
        if (answered) return emit(s);
        if (held.push(s) > HELD_MOST) held.shift();
      });
      const end = () => {
        on = false;
        held.length = 0;
        stop();
      };
      status(provider, opts).then(
        (s) => {
          if (!on) return;
          answered = true;
          emit(s);
          let known = s;
          for (const change of held.splice(0)) {
            if (!newer(change, known)) continue;
            emit(change);
            known = change;
          }
        },
        (err) => {
          if (!on) return;
          end();
          fail?.(err);
        },
      );
      return end;
    },
  };
}

/** The sheet's own few rules beside the kit's: its note, where it is kept, its link. Tokens alone, no colour of its own. */
export const AUTH_SHEET_CSS = `
.pa-sheet .u-sheet-b{display:grid;gap:16px}
.pa-sheet .pa-lede{color:var(--u-text-2);font:var(--u-t-ui)}
.pa-sheet .pa-note{padding:12px;border-radius:var(--u-r-panel);background:var(--u-step);color:var(--u-text);font:var(--u-t-ui)}
.pa-sheet .pa-warn{color:var(--u-text-2);font:var(--u-t-ui)}
.pa-sheet .pa-id{flex:none;max-width:40%;margin-right:8px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;color:var(--u-text-2);font:var(--u-t-code)}
html[data-u-at="phone"] .pa-sheet .pa-id{margin-right:12px}
.pa-sheet .pa-kept{display:flex;align-items:baseline;justify-content:space-between;gap:12px;font:var(--u-t-ui)}
.pa-sheet .pa-kept>span:first-child{color:var(--u-text-2)}
.pa-sheet .pa-link{justify-self:start;color:var(--u-text);font:var(--u-t-ui);text-decoration:underline;text-underline-offset:3px}
.pa-sheet .pa-hint{color:var(--u-text-2);font:var(--u-t-small)}
.pa-sheet .pa-error{color:var(--u-text);font:var(--u-t-ui)}
.pa-sheet .pa-error:empty{display:none}
.pa-sheet .u-input.pa-secret{font:var(--u-t-code);-webkit-text-security:disc}
@media (pointer: coarse){.pa-sheet .u-btn{height:44px}.pa-sheet .u-input:not(textarea){height:44px}.pa-sheet .pa-link{padding:12px 0}}
`;

/** The sheet's rules, once per document. */
function styled(doc: Document): void {
  if (doc.getElementById("pa-sheet-css")) return;
  const style = doc.createElement("style");
  style.id = "pa-sheet-css";
  style.textContent = AUTH_SHEET_CSS;
  doc.head.append(style);
}

/** The host a link goes to, as the sheet names it. */
function hostOf(url: string): string {
  try {
    return new URL(url).hostname;
  } catch {
    return "the provider";
  }
}

let seq = 0;

/**
 * The kit's sheet (`dialog.u-sheet`, modal) for a sign-in, drawn in `doc`: the fields its kind needs, typed as
 * passwords and kept out of the browser's autofill and password manager, where it is kept, a link to the provider's
 * own page when the View gave one (`https://` alone, `noopener noreferrer`). Escape, Cancel or the scrim call it off.
 * Done or called off, every field is emptied and the sheet removed.
 */
export function domSheet(doc: Document): Present {
  return (req) =>
    new Promise<boolean>((resolve) => {
      styled(doc);
      const id = `pa-${++seq}`;
      const el = <K extends keyof HTMLElementTagNameMap>(tag: K, cls?: string, text?: string): HTMLElementTagNameMap[K] => {
        const e = doc.createElement(tag);
        if (cls) e.className = cls;
        if (text !== undefined) e.textContent = text;
        return e;
      };
      const dialog = el("dialog", "u-sheet pa-sheet");
      dialog.setAttribute("aria-labelledby", `${id}-t`);
      dialog.dataset.mode = req.mode;
      const box = el("form", "u-sheet-in u-kit u-on-panel");
      box.method = "dialog";
      box.noValidate = true;
      box.autocomplete = "off";
      box.tabIndex = -1;
      const grab = el("div", "u-grab");
      grab.setAttribute("aria-hidden", "true");
      const head = el("div", "u-sheet-h");
      const title = el("h2", undefined, req.mode === "connect" ? `Sign in to ${req.label}` : `Disconnect ${req.label}?`);
      title.id = `${id}-t`;
      head.append(title);
      // The name a View gave is its own words: the provider's id beside it says which sign-in this really is.
      if (req.label !== req.provider) {
        const which = el("span", "pa-id", req.provider);
        which.id = `${id}-p`;
        dialog.setAttribute("aria-describedby", which.id);
        head.append(which);
      }
      const body = el("div", "u-sheet-b");
      const viewName = req.view ?? "This View";
      const account = req.status.account_label ? ` (${req.status.account_label})` : "";
      if (req.mode === "connect") {
        body.append(el("p", "pa-lede", req.status.connected ? `Signed in${account}. Signing in again replaces it.` : `${viewName} asks to use your ${req.label} account.`));
      } else if (req.scope === "workspace") {
        body.append(el("p", "pa-lede", `All your Views stop running with your ${req.label} account${account}. Your hub forgets it.`));
      } else {
        body.append(el("p", "pa-lede", `${viewName} stops running with your ${req.label} account${account}. Your hub forgets it.`));
      }
      if (req.mode === "connect") body.append(el("p", "pa-note", AUTH_COPY.note));
      if (req.mode === "connect" && req.scope === "workspace") body.append(el("p", "pa-warn", AUTH_COPY.workspaceWarning));
      const kept = el("div", "pa-kept");
      kept.append(el("span", undefined, AUTH_COPY.keptFor), el("span", undefined, scopeWords(req.scope)));
      body.append(kept);
      const inputs: (HTMLInputElement | HTMLTextAreaElement)[] = [];
      if (req.mode === "connect") {
        for (const field of AUTH_FIELDS[req.kind]) {
          const wrap = el("div", "u-field");
          const label = el("label", undefined, field.label);
          const input = field.multiline ? el("textarea", "u-input mono") : el("input", "u-input");
          input.id = `${id}-${field.name}`;
          input.name = field.name;
          label.htmlFor = input.id;
          input.autocomplete = "off";
          input.spellcheck = false;
          input.setAttribute("autocapitalize", "off");
          input.setAttribute("autocorrect", "off");
          input.setAttribute("data-1p-ignore", "");
          input.setAttribute("data-lpignore", "true");
          input.setAttribute("data-bwignore", "");
          if (field.placeholder) input.placeholder = field.placeholder;
          if (field.required) input.required = true;
          if (input instanceof HTMLInputElement) input.type = field.secret ? "password" : "text";
          else if (field.secret) input.classList.add("pa-secret");
          wrap.append(label, input);
          if (field.name === "account_label") {
            const hint = el("p", "u-field-h", AUTH_COPY.accountHint);
            hint.id = `${id}-account-h`;
            input.setAttribute("aria-describedby", hint.id);
            wrap.append(hint);
          }
          body.append(wrap);
          inputs.push(input);
        }
        // Checked again here, whoever asked for the sheet: `https://` with a host alone.
        let loginUrl: string | undefined;
        try {
          loginUrl = req.loginUrl === undefined ? undefined : httpsUrl(req.loginUrl);
        } catch {
          loginUrl = undefined;
        }
        if (loginUrl) {
          const link = el("a", "pa-link", `Open ${hostOf(loginUrl)} to find it`);
          link.href = loginUrl;
          link.target = "_blank";
          link.rel = "noopener noreferrer";
          link.referrerPolicy = "no-referrer";
          body.append(link);
        }
        if (req.hint) body.append(el("p", "pa-hint", req.hint));
      }
      const error = el("p", "pa-error");
      error.setAttribute("role", "alert");
      error.setAttribute("aria-live", "polite");
      body.append(error);
      const foot = el("div", "u-sheet-f");
      const cancel = el("button", "u-btn quiet", AUTH_COPY.cancel);
      cancel.type = "button";
      const go = el("button", req.mode === "connect" ? "u-btn pri" : "u-btn danger", req.mode === "connect" ? AUTH_COPY.signIn : AUTH_COPY.disconnect);
      go.type = "submit";
      foot.append(cancel, go);
      box.append(grab, head, body, foot);
      dialog.append(box);
      const before = doc.activeElement as HTMLElement | null;
      const ready = () => inputs.every((input, i) => !AUTH_FIELDS[req.kind][i]?.required || input.value.trim() !== "");
      const refresh = () => {
        go.disabled = busy || (req.mode === "connect" && !ready());
      };
      let busy = false;
      let done = false;
      // The View gone (unmounted, revoked): called off, whatever is under way.
      const gone = () => finish(false);
      const finish = (ok: boolean) => {
        if (done) return;
        done = true;
        req.signal?.removeEventListener("abort", gone);
        for (const input of inputs) input.value = "";
        try {
          if (dialog.open) dialog.close();
        } catch {
          /* already closed */
        }
        dialog.remove();
        try {
          before?.focus?.();
        } catch {
          /* gone meanwhile */
        }
        resolve(ok);
      };
      for (const input of inputs) input.addEventListener("input", refresh);
      cancel.addEventListener("click", () => !busy && finish(false));
      dialog.addEventListener("cancel", (e) => {
        e.preventDefault();
        if (!busy) finish(false);
      });
      dialog.addEventListener("click", (e) => {
        if (e.target === dialog && !busy) finish(false);
      });
      box.addEventListener("submit", (e) => {
        e.preventDefault();
        if (busy || (req.mode === "connect" && !ready())) return;
        busy = true;
        error.textContent = "";
        go.textContent = req.mode === "connect" ? AUTH_COPY.signingIn : AUTH_COPY.disconnecting;
        refresh();
        const values: Record<string, string> = {};
        for (const input of inputs) values[input.name] = input.value;
        req.submit(values).then(
          (why) => {
            busy = false;
            if (why === null) return finish(true);
            go.textContent = req.mode === "connect" ? AUTH_COPY.signIn : AUTH_COPY.disconnect;
            error.textContent = why;
            refresh();
          },
          (err) => {
            busy = false;
            go.textContent = req.mode === "connect" ? AUTH_COPY.signIn : AUTH_COPY.disconnect;
            error.textContent = message(err);
            refresh();
          },
        );
      });
      refresh();
      if (req.signal?.aborted) return finish(false);
      req.signal?.addEventListener("abort", gone, { once: true });
      doc.body.append(dialog);
      try {
        dialog.showModal();
      } catch {
        dialog.setAttribute("open", "");
      }
      // The first field to fill; a disconnect starts on its safe answer.
      (req.mode === "connect" ? (inputs[0] ?? go) : cancel).focus();
    });
}
