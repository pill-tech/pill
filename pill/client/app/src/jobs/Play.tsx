// A command block in a reply, with Play: pressed, it runs on the thread's
// machine, in its folder (`job.start`), and its output and exit show under
// the block. The last run of each block is kept for the tab's life, so a
// reload shows it again.

import { Show, createEffect, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { send, the, useRow } from "../sync";
import { useModel } from "../model";
import { Ic, str } from "../ui";
import { plainReason } from "../attach/format";
import { Output } from "./Output";
import { effectiveTarget } from "../thread/execLocation";
import { CopyButton, WrapButton } from "../kit/Code";
import { announce } from "../shell/Announcer";
import { CODE_FACE, afterFonts, commandStop } from "../md/codeStop";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/jobs";

/**
 * Whether a thread runs in an Isolated VM: where it runs as the hub places it (`effectiveTarget`: its own target,
 * else its role's, else its project's, else the workspace's, a thread that lives on a machine never taking a sandbox
 * it cannot run in). Its commands run only in the VM, so Play is not offered (the hub refuses it too).
 */
export function useIsolated(thread: () => string | null | undefined): () => boolean {
  const row = useRow("thread", () => thread() ?? null);
  const role = useRow("role", () => str(row()?.role) || null);
  const node = useRow("node", () => str(row()?.node) || null);
  const m = useModel();
  return () => {
    const t = row();
    if (!t) return false;
    const project = m.projects().find((p) => p.id === str(t.project));
    const nodes = node() ? [node()!] : [];
    return effectiveTarget({ thread: t, role: role(), project, workspace: m.workspace(), nodes }).startsWith("vm:");
  };
}

/** A short, steady name for a block's text, to keep its last run under. */
export function blockKey(text: string): string {
  let h = 2166136261;
  for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 16777619);
  return (h >>> 0).toString(36);
}

const kept = (thread: string, key: string) => `pill:play:${thread}:${key}`;

function lastRun(thread: string, key: string): string | null {
  try {
    return sessionStorage.getItem(kept(thread, key));
  } catch {
    return null;
  }
}

/** Starts a job for a thread; its id, or why it could not. */
export async function runJob(thread: string, command: string): Promise<{ job: string } | { why: string }> {
  const job = the().newId("job_");
  try {
    const a = await send("job.start", { id: job, thread, command }).answer;
    if (!a.ok) return { why: plainReason((a as { reason?: unknown }).reason, t("jobs.job.didNotRun")) };
    return { job };
  } catch {
    return { why: t("jobs.job.didNotRun") };
  }
}

export function Play(props: { thread: string; body: string; commands: string[]; lang: string }): JSX.Element {
  const key = () => blockKey(props.commands.join("\n"));
  const [job, setJob] = createSignal<string | null>(lastRun(props.thread, key()));
  const [why, setWhy] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const isolated = useIsolated(() => props.thread);
  // Long lines wrap at any character on request, instead of scrolling sideways; off by default, as code is written.
  const [wrap, setWrap] = createSignal(false);
  // Its lines scroll sideways inside the frame, and only then is the `pre` a tab stop, so a keyboard can read a line past
  // the edge where WebKit (the Mac app, an iPad) never focuses a scroller by itself; wrapped, or fitting, it is none
  // (`commandStop`, as a fenced block's). Read after layout: as the frame's width changes, on each press of Wrap, as
  // the command changes, and once the code face is in (its swap widens the lines, not the frame: `afterFonts`, which
  // asks for the face itself, as `ready` may have settled before it started).
  let pre: HTMLPreElement | undefined;
  const stop = () => commandStop(pre, wrap());
  let sizes: ResizeObserver | undefined;
  let fonts: (() => void) | undefined;
  // Said in the body, not from `onSettled`: a block dropped before it settles never runs that, and would go on listening.
  onCleanup(() => {
    sizes?.disconnect();
    sizes = undefined;
    fonts?.();
    fonts = undefined;
  });
  const watch = (el: HTMLPreElement) => {
    pre = el;
    sizes?.disconnect();
    fonts?.();
    fonts = afterFonts(el, () => stop(), undefined, CODE_FACE);
    if (typeof ResizeObserver !== "function") return;
    sizes = new ResizeObserver(() => stop());
    sizes.observe(el);
  };
  createEffect(
    () => [wrap(), props.body] as const,
    () => void stop(),
  );
  const play = async () => {
    setBusy(true);
    setWhy("");
    const got = await runJob(props.thread, props.commands.join("\n"));
    setBusy(false);
    if ("why" in got) return setWhy(got.why);
    try {
      sessionStorage.setItem(kept(props.thread, key()), got.job);
    } catch {
      // Shown until the tab closes all the same.
    }
    setJob(got.job);
  };
  return (
    <div class="cbk" data-wrap={wrap() ? "" : undefined}>
      <div class="cbhd">
        <span class="cbl">{props.lang}</span>
        {/* Wrap and Copy work wherever the block is read; Run only where its thread's machine takes it. */}
        <div class="cba">
          <WrapButton wrapped={wrap} onToggle={() => setWrap((w) => !w)} />
          <CopyButton text={() => props.body} label={t("jobs.job.copyCode")} say={announce} />
          <Show when={!isolated()}>
            <button type="button" class="btn cbp" disabled={busy()} onClick={play} aria-label={props.commands[0] === undefined ? t("jobs.job.runTheCommand") : t("jobs.job.runNamed", { command: props.commands[0] })}>
              <Ic i="i-play" class="ic s" />
              <span>{job() ? t("jobs.job.runAgain") : t("jobs.job.run")}</span>
            </button>
          </Show>
        </div>
      </div>
      <pre class="cbc" role="group" aria-label={props.lang ? t("jobs.job.codeIn", { lang: props.lang }) : t("jobs.job.code")} ref={watch}>
        <code>{props.body}</code>
      </pre>
      <Show when={why()}>
        <p class="why" role="status">
          {why()}
        </p>
      </Show>
      <Show when={job()} keyed>
        {(id) => <Output job={id} compact />}
      </Show>
    </div>
  );
}
