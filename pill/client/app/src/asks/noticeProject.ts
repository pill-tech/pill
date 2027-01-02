// A notice's project, as every list of notices files it: the one it names, else that of its thread (who posted it, else
// the one it is about). One rule for the Inbox (its marks, a project's own Inbox, `NeedsYou.tsx`) and an overview's
// Notices (`glance/Glance.tsx`), and the one Notice Focus opens it by (`originProject`, `NoticeView.tsx`). The hub's page
// of notices (`Mirror::notice_project`, crates/sync), Inbox History, a chip's card (`entity_detail.rs`, crates/hub) and
// `record.rows` read for a project (`About::project_of`, reads.rs, crates/hub), what a message says of a notice it names
// (`reduce/attach.rs`, crates/record) and where its chip opens (`attach/entities.ts`, `EntityHover.tsx`) file by it too:
// change them together. So one a Home thread posts about a project's thread is Home's in all of them.
//
// They part, on purpose, where a notice names no project and its thread is gone. The lists here, the hub's page and Notice
// Focus read live threads alone, so there it is Home's. The hub keeps the row, and some of its readers still go by it:
// - One the member removed: Inbox History alone reads its project (`filed_in`, inbox_history.rs, crates/hub), so what a
//   project was told stays in that project's History.
// - A hidden check-in the hub has swept: Inbox History, a chip's card, what a message says of the notice and `record.rows`
//   read for a project all read its project, for a reader who may see what it left (`swept_project_of`, crates/hub;
//   `of_swept`, `reduce/attach.rs`). Where a chip opens goes by it too, once the hub has resolved the notice (`openEntity`,
//   `attach/entities.ts`).

import { createEffect, createMemo } from "solid-js";
import type { Accessor } from "solid-js";
import type { Row } from "@pill/sync";
import { hydrator, link, useRowsSettled, workingSetActive } from "../sync";
import { noticeThreadOf } from "./mobileInbox";
import { listedNotice } from "./rowAnswer";

export { noticeThreadOf };

const text = (v: unknown): string => (typeof v === "string" ? v : "");

/** The threads of these notices (`noticeThreadOf`), each once, in their order. */
export function noticeThreadsOf(notices: readonly Row[]): string[] {
  return [...new Set(notices.map(noticeThreadOf).filter(Boolean))];
}

/** A notice's project: the one it names, else its thread's (`threadProject`), else none (Home's). */
export function noticeProjectOf(n: Row, threadProject: ReadonlyMap<string, string>): string {
  return text(n.project) || threadProject.get(noticeThreadOf(n)) || "";
}

/**
 * `noticeProjectOf` for the listed ones of these notices, the threads it asks (none for a notice that names its project)
 * read from the device's copy (`projectOf`), and whether the copy has answered for every one of them (`postersIn`): a
 * thread it does not hold is answered for too, and its notice is Home's until the thread comes. The hub's own alerts, never
 * listed, ask for none: one often outlives its thread (a swept check-in), which nothing listed waits on.
 */
export function useNoticeProject(notices: Accessor<readonly Row[]>): { projectOf: (n: Row) => string; postersIn: () => boolean } {
  const keys = createMemo(() => noticeThreadsOf(notices().filter((n) => listedNotice(n) && !text(n.project))), { equals: (a, b) => a.length === b.length && a.every((k, i) => k === b[i]) });
  const { rows: posters, settled } = useRowsSettled("thread", keys);
  const threadProject = createMemo(() => new Map(posters().map((t) => [text(t.id), text(t.project)])));
  // One the copy says it lacks (at rest, outside the working set) is asked for by id, as `useRow` asks for Notice Focus, so
  // a notice that comes in live about it is not left Home's. Keyed on a memo of the line and the ids: a busier row never
  // asks again, and one the hub says is gone is not asked for twice on a line (`hydrator`).
  const missing = createMemo(() => {
    if (!settled() || !workingSetActive()) return "";
    const ids = keys().filter((id) => !threadProject().has(id));
    return ids.length ? `${link()}\u0000${ids.join(",")}` : "";
  });
  createEffect(missing, (want) => {
    if (!want) return;
    for (const id of want.slice(want.indexOf("\u0000") + 1).split(",")) hydrator.want("thread", id);
  });
  return { projectOf: (n) => noticeProjectOf(n, threadProject()), postersIn: settled };
}
