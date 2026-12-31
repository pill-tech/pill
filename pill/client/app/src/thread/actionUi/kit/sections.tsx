// The shapes an answer is drawn in, one component each. A row that goes somewhere is a link or a button whole, never a
// link inside a row; what came from a program is drawn as text alone, never as markup.

import { For, Match, Show, Switch, createMemo } from "solid-js";
import type { JSX } from "@solidjs/web";
import { isEntityId } from "../../../attach/entityIds";
import { letters } from "../../../i18n/spacing";
import { Diff, overflowFor } from "../../../md/Code";
import { Words } from "../../../md/Words";
import { Ic, ago } from "../../../ui";
import { dayClock, isoTime } from "../../../times";
import { clipPatch } from "../parsers/coding";
import type { FileRow, MatchFile, RecordRow, ResultRow, Section, Status } from "../types";
import { farSaid, say, statusSaid } from "../words";
import { Block, Delta, More, Named, Opens, Parted, Said, Shell, Ticked, useFirst, useLong } from "./parts";

type Of<K extends Section["kind"]> = Extract<Section, { kind: K }>;
/** Opens a file, on the machine it is on where that is not the thread's own. */
type OpenFile = (path: string, node?: string) => void;

/** How long ago, as every line of the thread says it; by its day where that is long past or still to come. */
const whenSaid = (at: number): string => farSaid(at) || ago(at);

function When(props: { at: number | undefined }): JSX.Element {
  return (
    <Show when={props.at}>
      {(at) => (
        <time class="na-when num" datetime={isoTime(at())} title={dayClock(at())}>
          <bdi>{whenSaid(at())}</bdi>
        </time>
      )}
    </Show>
  );
}

/** A row that opens its page in a new tab where it has one, else plain. */
function RowLink(props: { href: string | undefined; class: string; children: JSX.Element }): JSX.Element {
  return (
    <Show when={props.href} fallback={<div class={props.class}>{props.children}</div>}>
      <a class={props.class} href={props.href} target="_blank" rel="noopener noreferrer">
        {props.children}
      </a>
    </Show>
  );
}

/** A column's width on a wide pane: its longest words', as each row is a grid of its own and none sees the others'. None where no row says any. */
const wide = (said: ReadonlyArray<string | undefined>, least: number): string => {
  const most = Math.max(0, ...said.map((s) => letters((s ?? "").slice(0, 40))));
  return most ? `${Math.max(least, Math.ceil(most * 6.8))}px` : "";
};

function Records(props: { s: Of<"records"> }): JSX.Element {
  const list = useFirst<RecordRow>(() => props.s.rows, 8);
  const cols = createMemo(() => {
    const rows = list.shown();
    const [id, state, code, when] = [wide(rows.map((r) => r.id), 40), wide(rows.map((r) => r.state), 60), wide(rows.map((r) => r.code), 52), wide(rows.map((r) => (r.at === undefined ? "" : whenSaid(r.at))), 44)];
    const all = [["g", "20px"], ["i", id], ["t", "minmax(0,1fr)"], ["s", state], ["c", code], ["w", when]].filter(([, w]) => w);
    return { "--na-cols": all.map(([, w]) => w).join(" "), "--na-areas": `"${all.map(([k]) => k).join(" ")}"` };
  });
  return (
    <>
      <ul class="na-rows" style={cols()}>
        <For each={list.shown()}>
          {(r) => (
            <li>
              <RowLink class="na-r na-rec" href={r.href}>
                <span class="na-g" data-hue={r.hue} aria-hidden="true">
                  <Ic i={r.glyph} />
                </span>
                <bdi class="na-t">{r.title}</bdi>
                <span class="na-m num">
                  <Show when={r.id}>
                    <span class="na-id">
                      <bdi dir="ltr">{r.id}</bdi>
                    </span>
                  </Show>
                  <span class="na-st na-then">{r.state}</span>
                  <Show when={r.code}>
                    <span class="na-sha na-then">
                      <bdi class="na-mono" dir="ltr">{r.code}</bdi>
                    </span>
                  </Show>
                </span>
                <When at={r.at} />
              </RowLink>
            </li>
          )}
        </For>
      </ul>
      <Show when={list.long()}>
        <More open={list.open()} all={say("thread.native.showAll", { n: props.s.rows.length })} onPress={list.toggle} />
      </Show>
    </>
  );
}

function Results(props: { s: Of<"results"> }): JSX.Element {
  const list = useFirst<ResultRow>(() => props.s.rows, 5);
  return (
    <>
      <ol class="na-rows">
        <For each={list.shown()}>
          {(r, at) => (
            <li>
              <RowLink class="na-r na-res" href={r.href}>
                <span class="na-g na-n num" aria-hidden="true">{at() + 1}</span>
                <bdi class="na-t">{r.title}</bdi>
                <span class="na-m">
                  <span dir="ltr">{r.host}</span>
                </span>
                <When at={r.at} />
                <Show when={r.snippet}>
                  <bdi class="na-snip">{r.snippet}</bdi>
                </Show>
              </RowLink>
            </li>
          )}
        </For>
      </ol>
      <Show when={list.long()}>
        <More open={list.open()} all={say("thread.native.showAll", { n: props.s.rows.length })} onPress={list.toggle} />
      </Show>
    </>
  );
}

/** A line's text with each place it says `query` marked, as Find marks a word. */
function Marked(props: { text: string; query: string }): JSX.Element {
  const parts = () => (props.query ? props.text.split(props.query) : [props.text]);
  return (
    <For each={parts()}>
      {(p, at) => (
        <>
          <Show when={at() > 0}>
            <mark class="na-hit">{props.query}</mark>
          </Show>
          {p}
        </>
      )}
    </For>
  );
}

function Matches(props: { s: Of<"matches">; onOpenFile?: OpenFile }): JSX.Element {
  const list = useFirst<MatchFile>(() => props.s.files, 5);
  return (
    <>
      <ul class="na-files">
        <For each={list.shown()}>
          {(f) => (
            <li class="na-file">
              <Show when={!f.gone} fallback={<div class="na-fhead"><bdi class="na-mono" dir="ltr"><Parted text={f.path} /></bdi></div>}>
                <button type="button" class="na-path" onClick={() => props.onOpenFile?.(f.open ?? f.path, f.node)}>
                  <Opens text={f.path} mono />
                </button>
              </Show>
              <div class="na-code na-lines" dir="ltr">
                <For each={f.lines}>
                  {(l) => (
                    <div class="na-line">
                      <span class="na-ln num">{l.n ?? ""}</span>
                      <code>
                        <Marked text={l.text.trimStart()} query={props.s.query} />
                      </code>
                    </div>
                  )}
                </For>
              </div>
            </li>
          )}
        </For>
      </ul>
      <Show when={list.long()}>
        <More open={list.open()} all={say("thread.native.showAll", { n: props.s.files.length })} onPress={list.toggle} />
      </Show>
    </>
  );
}

/** Files a listing found: each one press whole; a folder, or a file that is none of this machine's, is said alone. */
function Files(props: { s: Of<"files">; onOpenFile?: OpenFile }): JSX.Element {
  const list = useFirst<FileRow>(() => props.s.rows, 8);
  const row = (f: FileRow) => (
    <>
      <span class="na-g" aria-hidden="true">
        <Ic i={f.folder ? "i-folder" : "i-doc"} />
      </span>
      <bdi class="na-t na-mono" dir="ltr">
        <Parted text={f.path} />
      </bdi>
    </>
  );
  return (
    <>
      <ul class="na-rows">
        <For each={list.shown()}>
          {(f) => (
            <li>
              <Show when={!f.folder && !f.gone} fallback={<div class="na-r na-fr">{row(f)}</div>}>
                <button type="button" class="na-r na-fr" onClick={() => props.onOpenFile?.(f.open ?? f.path, f.node)}>
                  {row(f)}
                </button>
              </Show>
            </li>
          )}
        </For>
      </ul>
      <Show when={list.long()}>
        <More open={list.open()} all={say("thread.native.showAll", { n: props.s.rows.length })} onPress={list.toggle} />
      </Show>
    </>
  );
}

/** One thing and how it stands; `said`: whether the line this opened from says its name already. */
export function Card(props: { s: Of<"card">; said: boolean }): JSX.Element {
  const named = () => !!props.s.title && !props.said;
  return (
    <div class="na-r">
      <span class="na-g" data-hue={props.s.hue} aria-hidden="true">
        <Ic i={props.s.glyph} />
      </span>
      <bdi class="na-t">{named() ? props.s.title : props.s.state}</bdi>
      <Show when={named() || props.s.id}>
        <span class="na-m">
          <Show when={named()} fallback={<Named id={props.s.id!} />}>
            <span class="na-st">{props.s.state}</span>
          </Show>
        </span>
      </Show>
    </div>
  );
}

const DIFF_MOST = 24;
function Change(props: { s: Of<"diff">; onOpenFile?: OpenFile }): JSX.Element {
  const list = useLong(() => props.s.lines, DIFF_MOST);
  const patch = () => (list.long() && !list.open() ? clipPatch(props.s.patch, DIFF_MOST) : props.s.patch);
  return (
    <>
      <Show when={props.s.head}>
        {(h) => (
          <div class="na-fhead">
            <Show when={!h().gone} fallback={<span class="na-mono" dir="ltr">{props.s.path}</span>}>
              <button type="button" class="na-path" onClick={() => props.onOpenFile?.(props.s.path)}>
                <Opens text={props.s.path} mono />
              </button>
            </Show>
            <Show when={h().added || h().removed}>
              <Delta added={h().added} removed={h().removed} />
            </Show>
            <Show when={h().note}>
              <bdi class="na-fnote">{h().note}</bdi>
            </Show>
          </div>
        )}
      </Show>
      <Show when={props.s.lines > 0}>
        <div class="na-code na-diff">
          <Diff name={props.s.path} before="" after="" patch={patch()} numbered={props.s.numbered} read={props.s.read} label={props.s.path} overflow={overflowFor(props.s.path)} />
        </div>
      </Show>
      <Show when={list.long()}>
        <More open={list.open()} all={say("thread.pane.showAllLines", { n: props.s.lines })} onPress={list.toggle} />
      </Show>
    </>
  );
}

/** Words cut to a few lines on their own paper, the rest a tap away. */
function Paper(props: { lines: number; children: JSX.Element }): JSX.Element {
  const list = useLong(() => props.lines, 14);
  return (
    <>
      <div class="na-paper" data-cut={list.long() && !list.open() ? "" : undefined}>
        {props.children}
      </div>
      <Show when={list.long()}>
        <More open={list.open()} all={say("thread.pane.showAllLines", { n: props.lines })} onPress={list.toggle} />
      </Show>
    </>
  );
}
const linesIn = (s: string) => s.split("\n").length;

function Table(props: { s: Of<"table"> }): JSX.Element {
  const list = useFirst<string[]>(() => props.s.rows, 8);
  const headed = () => props.s.cols.some((c) => c.label);
  /** On a narrow pane when it was ends the first line, in a column as wide as the longest of them. */
  const when = createMemo(() => {
    const at = props.s.cols.findIndex((c) => c.time);
    return at < 0 ? undefined : wide(list.shown().map((r) => (r[at] ? whenSaid(Date.parse(r[at])) : "")), 72) || undefined;
  });
  return (
    <>
      <table class="na-table" style={{ "--na-when": when() }}>
        <Show when={headed()}>
          <thead>
            <tr>
              <For each={props.s.cols}>{(c) => <th scope="col" data-num={c.num || c.time ? "" : undefined} data-fit={c.fit ? "" : undefined}>{c.label}</th>}</For>
            </tr>
          </thead>
        </Show>
        <tbody>
          <For each={list.shown()}>
            {(row, line) => (
              <tr data-timed={props.s.cols.some((c) => c.time) ? "" : undefined} data-by={props.s.cols.some((c) => c.main) ? "" : undefined} data-go={props.s.hrefs?.[line()] ? "" : undefined}>
                <For each={props.s.cols}>
                  {(c, at) => (
                    <td data-num={c.num ? "" : undefined} data-time={c.time ? "" : undefined} data-fit={c.fit ? "" : undefined} data-main={c.main ? "" : undefined} data-own={c.own ? "" : undefined} data-flag={c.flag ? (row[at()] === "yes" ? c.label : "") : undefined} data-none={at() > 0 && !c.flag && !row[at()] ? "" : undefined}>
                      {/* What names the row leads to its page, and the whole row is its press. */}
                      <Show when={at() === 0 && props.s.hrefs?.[line()]} fallback={<Cell col={c} v={row[at()] ?? ""} />}>
                        {(href) => (
                          <a class="na-row" href={href()} target="_blank" rel="noopener noreferrer">
                            <Cell col={c} v={row[at()] ?? ""} />
                          </a>
                        )}
                      </Show>
                    </td>
                  )}
                </For>
              </tr>
            )}
          </For>
        </tbody>
      </table>
      <Show when={list.long()}>
        <More open={list.open()} all={say("thread.native.showAll", { n: props.s.rows.length })} onPress={list.toggle} />
      </Show>
    </>
  );
}

function Cell(props: { col: Of<"table">["cols"][number]; v: string }): JSX.Element {
  const at = () => (/^\d{4}-\d\d-\d\dT/.test(props.v) ? Date.parse(props.v) : NaN);
  // On a narrow pane no column is over its number: it says of what it is.
  const of = () => (props.col.label && /^\d[\d,]*(?:\/\d+)?$/.test(props.v) ? props.col.label : undefined);
  return (
    <Switch fallback={<bdi class={props.col.mono ? "na-mono" : undefined} dir={props.col.mono ? "ltr" : undefined} data-of={of()}><Show when={props.col.command} fallback={<Said text={props.v} />}><Shell text={props.v} /></Show></bdi>}>
      <Match when={!Number.isNaN(at())}>
        <When at={at()} />
      </Match>
      <Match when={props.col.flag}>
        <Show when={props.v === "yes"} fallback={<span aria-hidden="true">–</span>}>
          <Ic i="i-check" class="ic s" />
        </Show>
        <span class="sr">{props.v === "yes" ? say("thread.native.yes") : say("thread.native.no")}</span>
      </Match>
    </Switch>
  );
}

function Grid(props: { s: Of<"facts"> }): JSX.Element {
  return (
    <dl class="na-grid">
      <For each={props.s.rows} keyed={false}>
        {(f) => (
          <div data-link={f().href ? "" : undefined}>
            <dt>{f().k}</dt>
            <dd class={f().mono ? "na-mono" : undefined}>
              <Show
                when={f().href}
                fallback={
                  <Show when={f().mono} fallback={<Show when={isEntityId(f().v)} fallback={<bdi><Said text={f().v} /></bdi>}><Named id={f().v} fallback={<bdi class="na-mono" dir="ltr">{f().v}</bdi>} /></Show>}>
                    <bdi dir="ltr">
                      <Parted text={f().v} />
                    </bdi>
                  </Show>
                }
              >
                {(href) => (
                  <a class="na-href" href={href()} target="_blank" rel="noopener noreferrer">
                    <bdi dir="ltr">
                      <Parted text={f().v} />
                    </bdi>
                  </a>
                )}
              </Show>
            </dd>
          </div>
        )}
      </For>
    </dl>
  );
}

/** `told`: whether the line this opened from says how it stands already; `said`, whether it says these words whole. */
export function SectionView(props: { s: Section; told: (status: Status) => boolean; said?: (words: string) => boolean; onOpenFile?: OpenFile }): JSX.Element {
  const as = <K extends Section["kind"]>(k: K) => (props.s.kind === k ? (props.s as Of<K>) : null);
  return (
    <Switch>
      <Match when={as("records")}>{(s) => <Records s={s()} />}</Match>
      <Match when={as("results")}>{(s) => <Results s={s()} />}</Match>
      <Match when={as("matches")}>{(s) => <Matches s={s()} onOpenFile={props.onOpenFile} />}</Match>
      <Match when={as("diff")}>{(s) => <Change s={s()} onOpenFile={props.onOpenFile} />}</Match>
      <Match when={as("files")}>{(s) => <Files s={s()} onOpenFile={props.onOpenFile} />}</Match>
      <Match when={as("card")}>{(s) => <Card s={s()} said={props.said?.(s().title) === true} />}</Match>
      <Match when={as("mail")}>
        {(s) => (
          <Paper lines={linesIn(s().body)}>
            <Show when={s().subject}>
              <p class="na-title" dir="auto">{s().subject}</p>
            </Show>
            <p class="na-body" dir="auto">{s().body}</p>
          </Paper>
        )}
      </Match>
      <Match when={as("bubble")}>
        {(s) => (
          <div class="na-sent">
            <p class="na-bubble" dir="auto">
              <Show when={s().ticks} fallback={s().body}>
                <Ticked text={s().body} />
              </Show>
            </p>
            <Show when={s().said && !props.told(s().said!) && s().said}>{(status) => <span class="na-said">{statusSaid(status())}</span>}</Show>
          </div>
        )}
      </Match>
      <Match when={as("words")}>
        {(s) => (
          <Paper lines={linesIn(s().body)}>
            <Words text={s().body} web={s().web} />
          </Paper>
        )}
      </Match>
      <Match when={as("console")}>
        {(s) => (
          <div class="na-con">
            <Block text={s().command} most={6} prompt command />
            <Show when={s().output.trim()}>
              <Block text={s().output.trimEnd()} tail />
            </Show>
          </div>
        )}
      </Match>
      <Match when={as("table")}>{(s) => <Table s={s()} />}</Match>
      <Match when={as("facts")}>{(s) => <Grid s={s()} />}</Match>
      <Match when={as("text")}>{(s) => <Block text={s().text} />}</Match>
    </Switch>
  );
}
