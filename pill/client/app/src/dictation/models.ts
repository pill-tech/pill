// What Settings shows for each local dictation model: its bar, the one line
// under it, and its buttons, read from the hub's status alone. Kept apart
// from the screen so every state is tested without a browser.

export type RunnerState = "available" | "auto_installable" | "downloading" | "failed" | "missing";

export interface CatalogItem {
  id: string;
  label: string;
  language: string;
  note: string;
  runtime: string;
  recommended: boolean;
  bytes: number;
  state: "not_installed" | "downloading" | "installed" | "failed";
  received?: number;
  error?: string;
  active?: boolean;
  /** What a download in progress fetches in all, its runner included; else `bytes`. */
  total_bytes?: number;
  /** How the runner it needs stands; left out when there is one, and by an older hub. */
  runner?: RunnerState;
  runner_error?: string;
}

/** What a button does. */
export type ModelAct = "install" | "download" | "use" | "remove" | "cancel" | "cancel_runner";

export interface ModelAction {
  label: string;
  act: ModelAct;
  look: "btn" | "pri" | "lk";
}

export interface ModelView {
  runner: RunnerState;
  /** The model or its runner is on its way: one bar either way. */
  fetching: boolean;
  pct: number;
  /** The line under the model, if any; `error` when something failed. */
  line: { text: string; error: boolean } | null;
  /** Shows "In use": the model in use, with nothing left to do for it. */
  tag: boolean;
  actions: ModelAction[];
}

const RUNNER: Record<string, string> = { parakeet_onnx: "Parakeet", whisper_ggml: "Whisper" };

/**
 * What a model waits on while there is no progress to show for it: the runner it needs being set up, or a download not
 * yet a percent in. "" once a percent says more, and where nothing is on its way.
 */
export function setupSays(m: Pick<CatalogItem, "state">, v: Pick<ModelView, "runner" | "fetching" | "pct">): string {
  if (m.state === "installed" && v.runner === "downloading") return "Setting up runner";
  return v.fetching && v.pct === 0 ? "Downloading" : "";
}

export const pct = (a: number, b: number) => (b ? Math.min(100, Math.floor((a / b) * 100)) : 0);

/** Why the hub's install of a runner failed, as the member reads it. */
export function runnerWhy(error: string | undefined): string {
  const e = (error ?? "").toLowerCase();
  if (e.includes("does not start")) {
    const lib = /(lib[\w+-]+\.so[\w.]*|glibc(?:xx)?_[\d.]+)/i.exec(error ?? "")?.[1];
    // A library there but not what the runner wants: none is named as missing.
    if (!lib || e.includes("symbol")) return "The runner can't start on the hub";
    return e.includes("not found (required by") ? `The runner can't start on the hub: it needs a newer ${lib}` : `The runner can't start on the hub: it needs ${lib}`;
  }
  if (e.includes("pinned checksum") || e.includes("larger than its pinned size")) return "The runner download didn't match";
  if (["could not be reached", "did not answer", "answered", "no data for", "too many redirects", "client error", "connect", "dns"].some((w) => e.includes(w))) return "The runner download didn't finish";
  return "The runner didn't install";
}

/**
 * How one model shows. `runners` is the status's map of where the hub found
 * runners: an older hub says nothing else.
 */
export function modelView(m: CatalogItem, inUse: boolean, runners: Record<string, string> | undefined): ModelView {
  const runner: RunnerState = m.runner ?? (runners?.[m.runtime] ?? runners?.command ? "available" : "missing");
  const installed = m.state === "installed";
  const fetching = m.state === "downloading" || (installed && runner === "downloading");
  const hint = { text: `Needs a ${RUNNER[m.runtime] ?? "model"} runner on the hub`, error: false };
  // No runner here and none the hub can install: download only, never put in use.
  const manual = runner === "missing";
  const view: ModelView = { runner, fetching, pct: pct(m.received ?? 0, m.total_bytes ?? m.bytes), line: null, tag: false, actions: [] };
  const add = (label: string, act: ModelAct, look: ModelAction["look"]) => view.actions.push({ label, act, look });
  switch (m.state) {
    case "not_installed":
      if (manual) (view.line = hint), add("Download", "download", "btn");
      else add("Install and use", "install", "btn");
      break;
    case "failed":
      view.line = { text: "Download failed", error: true };
      add("Try again", manual ? "download" : "install", "btn");
      break;
    case "downloading":
      add("Cancel", "cancel", "lk");
      break;
    case "installed":
      if (runner === "downloading") {
        add("Cancel", "cancel_runner", "lk");
        break;
      }
      if (runner === "failed") {
        view.line = { text: runnerWhy(m.runner_error), error: true };
        add("Try again", "install", "pri");
        if (!inUse) add("Remove", "remove", "lk");
        break;
      }
      if (manual) view.line = hint;
      if (inUse) {
        if (runner === "auto_installable") add("Install runner", "install", "pri");
        else view.tag = true;
      } else {
        if (!manual) add("Use", "use", "pri");
        add("Remove", "remove", "lk");
      }
      break;
  }
  return view;
}
