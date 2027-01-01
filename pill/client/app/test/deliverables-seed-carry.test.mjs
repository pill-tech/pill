// The shared seed's files (`deliverables-seed.mjs`) against the real hub: a thread registers, revises and drafts with a
// file uploaded as the member, in one piece or several, in a project or in none, and what it makes stays its own. The
// hub's rule stands beside it: a file carried nowhere, or into another project alone, is refused to the thread.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { openApp } from "./browser.mjs";
import { HUB, cmd, hubRead, registerKept, rows, uploadKept } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const MD = "text/markdown";
const sha = (b) => createHash("sha256").update(b).digest("hex");
/** Past one command's 90 KiB piece, so `uploadKept` sends it in several. */
const LARGE = Buffer.from("A line of a long report.\n".repeat(9_000));

test("a thread uses the files the seed uploads for it, and no other project's", { timeout: 120_000 }, async (t) => {
  const app = await openApp({ quiet: true, signal: t.signal });
  try {
    const { hub } = app;
    const project = (name) => (cmd(hub, "project.create", { name }), rows(hub, "project").find((p) => p.name === name).id);
    const threadIn = (at, title) => (cmd(hub, "thread.create", { project: at, title, harness: "claude-code" }), rows(hub, "thread").find((x) => x.title === title).id);
    const ours = project("Carried files");
    const theirs = project("Other files");
    const head = (deliverable) => hubRead(hub, "deliverables.get", { deliverable }).head;

    for (const [where, at] of [["in a project", ours], ["in no project", null]]) {
      const thread = threadIn(at, `Files ${where}`);
      for (const [size, bytes] of [["one piece", Buffer.from("# One\n")], ["several pieces", LARGE]]) {
        const name = `${size} ${where}.md`;
        const deliverable = registerKept(hub, { project: at, thread, name, mime: MD, bytes });
        const first = head(deliverable);
        assert.equal(first.sha256, sha(bytes), `${name}: its first revision`);
        const next = Buffer.concat([bytes, Buffer.from("More.\n")]);
        cmd(hub, "deliverable.commit_revision", { deliverable, content_ref: { kind: "attachment", attachment: uploadKept(hub, name, MD, next) }, sha256: sha(next), byte_size: next.length, summary: "More", expect_head: first.id }, thread);
        assert.equal(head(deliverable).sha256, sha(next), `${name}: a later revision`);
        const row = rows(hub, "deliverable").find((d) => d.id === deliverable);
        assert.ok(J(row.created_by).includes(thread), `${name}: the thread's own, not the member's: ${J(row.created_by)}`);
      }
      const title = `Send the figures ${where}`;
      const figures = Buffer.from("month,orders\n2026-12,1502\n");
      const draft = { id: "mail", kind: "outward_draft", channel: "email", to: ["dana.kim@example.com"], subject: "Figures", body: "Hi Dana,\n\nThe figures you asked for.", from_label: "Sam Rivera", integration_id: "fastmail", attachments: [{ name: "figures.csv", attachment: uploadKept(hub, "figures.csv", "text/csv", figures), media_type: "text/csv", size: figures.length }] };
      cmd(hub, "ask.raise", { title, context: "Dana asked for the figures.", parts: [draft] }, thread);
      assert.ok(rows(hub, "ask").some((a) => a.title === title), `a draft with a file ${where}`);
    }

    // Straight to the hub, past the seed's `cmd`: nothing is carried for it.
    const registerRaw = (at, thread, attachment) => {
      try {
        return execFileSync(HUB, ["cmd", "deliverable.register", J({ project: at, thread, name: "Raw.md", media_type: MD, source: { kind: "artifact", attachment } }), "--as-thread-id", thread, "--data", hub], { stdio: ["ignore", "pipe", "pipe"], timeout: 20_000 }).toString();
      } catch (e) {
        return `${e.stdout}${e.stderr}`;
      }
    };
    const mine = threadIn(ours, "Ours");
    const other = threadIn(theirs, "Theirs");
    const att = uploadKept(hub, "Raw.md", MD, Buffer.from("# Raw\n"));
    assert.match(registerRaw(ours, mine, att), /no file `att_\w+` is kept on the hub/, "carried nowhere");
    cmd(hub, "deliverable.register", { project: ours, thread: mine, name: "Carried.md", media_type: MD, source: { kind: "artifact", attachment: att } }, mine);
    assert.match(registerRaw(theirs, other, att), /no file `att_\w+` is kept on the hub/, "carried into another project alone");
  } finally {
    await app.close();
  }
});
