# The open session format

A way to bring past work with an agent into pill.dev, whatever tool it was done in. It is a
folder of files. pill.dev reads the folder where it lies, as a `source` (see `record.md`),
and never changes it. A session in it is for Memory only: it is found by search
(`recall.search`) and by a question about past work, and opens to be read (`recall.read`). It
is never continued as a thread.

The sessions of the agent programs a machine already carries need none of this: the node
reads those in their own shape. This format is for everything else.

Status: the format is settled and read. A node indexes a folder of these files as a source,
and the hub takes the same files when they are uploaded into Memory.

## The folder

- Any depth of folders. Every file whose name ends in `.session.jsonl` is one session. Other
  files are ignored.
- UTF-8, one JSON object on each line, no blank lines.

## The first line: the session

```json
{"pill_session": 1, "id": "2026-03-04-gateway-fix", "title": "Client address in the proxy",
 "started_at": "2026-03-04T09:12:00Z", "ended_at": "2026-03-04T10:40:00Z",
 "tool": "the program it was done in", "model": "the model it ran on",
 "folder": "/where/it/worked", "group": "a name to keep sessions together", "parent": "another session's id"}
```

| Field | Needed | What it is |
| --- | --- | --- |
| `pill_session` | yes | The version of this format: `1` |
| `id` | yes | Unique in the folder and never changed. Two files with one id are one session, and the file changed last wins |
| `title` | no | With none, the first line of the first message is used |
| `started_at`, `ended_at` | no | RFC 3339, with a zone. With none, the file's own times are used |
| `tool`, `model` | no | Free text, shown as written |
| `folder` | no | Where the work was done |
| `group` | no | A name. Sessions with the same name are listed together; nothing is made from it |
| `parent` | no | The `id` of the session that started this one, for a helper |

## Every later line: one entry, in order

```json
{"from": "person", "text": "Why does the gateway log the proxy's address?", "at": "2026-03-04T09:12:00Z"}
{"from": "agent", "thinking": "The header is read after the proxy rewrites it."}
{"from": "agent", "action": "Read the gateway's request filter", "tool": "read", "input": "filter.go", "output": "..."}
{"from": "agent", "action": "Ran the tests", "tool": "shell", "input": "go test ./gateway", "output": "FAIL ...", "failed": true}
{"from": "agent", "text": "It reads the wrong header. The fix is two lines."}
{"from": "other", "name": "Reviewer", "text": "Checked. The second line is not needed."}
{"note": "Compacted", "text": "What it went on from: the fix is in, the test is red."}
```

- An entry needs `from` and one of `text`, `thinking` or `action`. Or it is a `note`: something
  that happened to the session itself, with optional `text`.
- `from` is `person` (whoever the session belonged to), `agent`, or `other` (another agent or
  another person, with a `name`).
- `action` is a plain label for one thing the agent did. `tool`, `input` and `output` are
  optional strings; `failed` is true when it did not work. Output may be cut short.
- `at` is optional. Without it, the order in the file is the order.
- `files` is an optional list of paths, relative to the session's file, for pictures and
  documents that were part of the entry.

Anything else on a line is kept and ignored, so a writer may carry what it likes.

## What must not be in it

Keys, tokens, passwords and one-time codes. Replace each with `[removed]`. The folder is
indexed for search and may be read by an agent answering a question about past work.

## A prompt for an agent

Hand this to an agent that can read the history, with the two places filled in:

```
Write my past sessions from <where they are> into the folder <folder>, in the pill.dev open
session format, so that I can search and read them there.

One file for each session, named <id>.session.jsonl, UTF-8, one JSON object on each line.

Line 1 is the session: {"pill_session": 1, "id": ...} and, where you know them, "title",
"started_at" and "ended_at" (RFC 3339 with a zone), "tool", "model", "folder", "group" (a name
that keeps related sessions together) and "parent" (the id of the session that started it).
The id must be unique and must be the same if you write the session again.

Every later line is one entry, in the order it happened:
  {"from": "person", "text": ...}      what I wrote
  {"from": "agent", "text": ...}       what the agent answered
  {"from": "agent", "thinking": ...}   its reasoning, if it was kept
  {"from": "agent", "action": "a plain label for what it did", "tool": ..., "input": ...,
   "output": ..., "failed": true or false}
  {"from": "other", "name": ..., "text": ...}   anyone else
  {"note": ..., "text": ...}           something that happened to the session itself
Add "at" to an entry where you know the time.

Keep the words as they were. Do not summarise and do not leave sessions out. Cut an action's
output to its first and last lines if it is longer than a few thousand characters. Replace
every key, token, password and one-time code with [removed].

Work through all of it, then tell me how many sessions you wrote, the earliest and latest
dates, and anything you could not read.
```
