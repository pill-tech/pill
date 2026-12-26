// A notice's project, as every list of notices files it: the one it names, else that of its thread (who posted it, else
// the one it is about). One rule for the Inbox (its marks, a project's own Inbox, `NeedsYou.tsx`) and an overview's
// Notices (`glance/Glance.tsx`), and the one Notice Focus opens it by (`originProject`, `NoticeView.tsx`). The hub's page
// of notices (`Mirror::notice_project`, crates/sync), Inbox History and a chip's card (`entity_detail.rs`, crates/hub), what
// a message says of a notice it names (`reduce/attach.rs`, crates/record) and where its chip opens (`attach/entities.ts`,
// `EntityHover.tsx`) file by it too: change them together.

import { createMemo } from "solid-js";
import type { Accessor } from "solid-js";
import type { Row } from "@pill/sync";
import { useRowsSettled } from "../sync";
import { noticeThreadOf } from "./mobileInbox";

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
 * `noticeProjectOf` for these notices, the threads it asks (none for a notice that names its project) read from the
 * device's copy (`projectOf`), and whether the copy has answered for every one of them (`postersIn`): a thread it does not
 * hold (deleted) is answered for too, and its notice is Home's.
 */
export function useNoticeProject(notices: Accessor<readonly Row[]>): { projectOf: (n: Row) => string; postersIn: () => boolean } {
  const keys = createMemo(() => noticeThreadsOf(notices().filter((n) => !text(n.project))), { equals: (a, b) => a.length === b.length && a.every((k, i) => k === b[i]) });
  const { rows: posters, settled } = useRowsSettled("thread", keys);
  const threadProject = createMemo(() => new Map(posters().map((t) => [text(t.id), text(t.project)])));
  return { projectOf: (n) => noticeProjectOf(n, threadProject()), postersIn: settled };
}
