// What a client deflates on its way up (`wire.ts`): a long command or read, when that makes it smaller, as the hub's own
// `codec.rs` writes and reads it; and what it never does: a frame that may carry a secret, whose size would say
// something of it. The hub's half is the real one: the stand-in (`pill-sync`'s feed over the real record) reads them.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { inflateRawSync } from "node:zlib";

import { ALWAYS_SECRET, SECRET_ARGS, keptOffDevice } from "../src/disk.js";
import { FLAG_BINARY, FLAG_DEFLATE, VERSION, writeFrame } from "../src/frames.js";
import type { ClientFrame, Get, Row } from "../src/frames.js";
import { startLocal } from "../src/local.js";
import { DEFLATE_MOST, DEFLATE_OVER, cmdWaitsForWelcome, encode, inflate, mayDeflate, readWaitsForWelcome } from "../src/wire.js";
import { PILL, StandIn, until } from "./hub.js";

const decoder = new TextDecoder();
/** Text that deflates well, `n` characters of it. */
const prose = (n: number) => "a line of a pasted log, much like the one before it\n".repeat(Math.ceil(n / 52)).slice(0, n);
const LONG = prose(8_000);

const cmd = (name: string, args: Record<string, unknown>) => ({ t: "cmd", id: "c1", name, args }) as unknown as ClientFrame;
const read = (name: string, args: Record<string, unknown>) => ({ t: "get", req: 1, what: "read", name, args }) as unknown as ClientFrame;

/** It goes as it is: no flag, and the JSON's own bytes. */
function plain(frame: ClientFrame, why: string) {
  const bytes = encode(frame);
  assert.deepEqual([bytes[0], bytes[1]], [VERSION, 0], why);
  assert.equal(decoder.decode(bytes.subarray(2)), writeFrame(frame), why);
}

test("a long command or read is deflated, smaller, and inflates to the same JSON here and by zlib", () => {
  for (const frame of [cmd("thread.send", { thread: "thr_1", text: LONG }), cmd("wiki.write", { slug: "a", body: `${LONG} é 漢 🙂` }), read("recall.ask", { question: LONG })]) {
    const text = writeFrame(frame);
    const bytes = encode(frame);
    assert.deepEqual([bytes[0], bytes[1]], [VERSION, FLAG_DEFLATE]);
    assert.ok(bytes.length < Buffer.byteLength(text) / 4, `${bytes.length} of ${text.length}`);
    assert.equal(decoder.decode(inflate(bytes.subarray(2))), text);
    assert.equal(inflateRawSync(bytes.subarray(2)).toString("utf8"), text, "raw DEFLATE, ended");
    assert.equal(bytes.byteLength, bytes.buffer.byteLength, "a buffer of its own");
  }
});

test("only from 512 bytes of JSON, only when smaller, and only up to 2 MiB", () => {
  const of = (n: number) => {
    const empty = writeFrame(cmd("thread.send", { text: "" })).length;
    return cmd("thread.send", { text: "x".repeat(n - empty) });
  };
  assert.equal(writeFrame(of(DEFLATE_OVER)).length, DEFLATE_OVER);
  plain(of(DEFLATE_OVER - 1), "a byte short");
  assert.equal(encode(of(DEFLATE_OVER))[1], FLAG_DEFLATE);
  // Every character once: nothing to gain, so as it is.
  const once = String.fromCodePoint(...Array.from({ length: 900 }, (_, i) => 0x4e00 + ((i * 7919) % 20_000)));
  const frame = cmd("thread.send", { text: once });
  const bytes = encode(frame);
  assert.ok(bytes.length <= Buffer.byteLength(writeFrame(frame)) + 2, "never larger");
  assert.equal(DEFLATE_MOST, 2 * 1024 * 1024);
  assert.equal(encode(of(DEFLATE_MOST))[1], FLAG_DEFLATE);
  plain(of(DEFLATE_MOST + 1), "a byte past: it would hold its thread up too long");
});

test("a file's bytes stay as they are on a binary line, and are deflated as base64 on any other", () => {
  const data = new Uint8Array(4_000).fill(7);
  const upload = cmd("attachment.upload", { upload_id: "ul_1", offset: 0, name: LONG, data });
  assert.equal(encode(upload, true)[1], FLAG_BINARY, "never both");
  const other = encode(upload);
  assert.equal(other[1], FLAG_DEFLATE);
  assert.equal(JSON.parse(decoder.decode(inflate(other.subarray(2)))).args.data, Buffer.from(data).toString("base64"));
});

test("a frame that may carry a secret is never deflated, however long", () => {
  const frames: Array<[string, unknown]> = [
    ["hello", { t: "hello", token: "pd_1", tails: Object.fromEntries(Array.from({ length: 200 }, (_, i) => [`thr_${i}`, i])) }],
    ["pair", { t: "pair", token: "pd_1", name: LONG }],
    ["secret_intake get_spec", { t: "secret_intake", op: "get_spec", token: LONG }],
    ["secret_intake submit", { t: "secret_intake", op: "submit", token: "sit_1", payload: LONG }],
    ["register_push", { t: "register_push", provider: "apns", device_token: LONG, push_public_key: "k" }],
    ["a kind not known", { t: "zz_new", text: LONG }],
  ];
  for (const name of [...ALWAYS_SECRET, "vault.anything_new", "secret.anything_new", "ask.answer", "ask.answer_many"]) frames.push([name, cmd(name, { note: LONG })]);
  for (const name of ["secrets.list", "secret.history", "vault.anything_new"]) frames.push([name, read(name, { note: LONG })]);
  // Any other command or read with a field a secret goes in, at any depth.
  for (const key of [...SECRET_ARGS, "secrets", "env", "headers", "Authorization"]) {
    frames.push([`${key}`, cmd("some.command", { note: LONG, [key]: { A: "x" } })]);
    frames.push([`${key}, deeper`, cmd("some.command", { note: LONG, list: [{ of: { [key]: "x" } }] })]);
    frames.push([`${key} of a read`, read("some.read", { note: LONG, [key]: "x" })]);
  }
  // Commands whose `key` is a pasted key, and an integration's sign-in steps, which carry codes.
  for (const name of ["account.add", "api_provider.add", "api_provider.update", "dictation.set_transcription", "sandbox_provider.add", "plugin.attach"]) frames.push([name, cmd(name, { note: LONG, key: "sk-1" })]);
  for (const name of ["integration.owner_step", "integration.owner_step_input", "integration.owner_step_start"]) frames.push([name, cmd(name, { note: LONG })]);
  frames.push(["a machine's own proof", cmd("integration.extension_pair", { note: LONG, step: "start", host_proof: "f" })]);
  frames.push(["a vault's token", cmd("integration.owner_step", { note: LONG, step: "probe", verify_token: "s.x" })]);
  frames.push(["channel.add", cmd("channel.add", { note: LONG, secrets: [{ name: "TOKEN", value: "x" }] })]);
  // A View's sign-in, whatever it is of; what is typed into a terminal; and a read not known here.
  const connect = (bundle: Record<string, unknown>) => ({ t: "get", req: 1, what: "sidebar_page_auth", provider: "p", action: { op: "connect", bundle } });
  frames.push(["a cookie jar", connect({ kind: "cookies", cookies: LONG })]);
  frames.push(["headers", connect({ kind: "bearer", extra_headers: { "X-Key": LONG } })]);
  frames.push(["a label alone", connect({ kind: "cookies", account_label: LONG })]);
  frames.push(["a paste", { t: "get", req: 1, what: "terminal_input", node: "nod_1", terminal_id: "pty-1", viewer_id: "v", seq: 1, data_b64: Buffer.from(LONG).toString("base64") }]);
  frames.push(["typed on a desktop taken over", { t: "get", req: 1, what: "cua_input", thread: "thr_1", seq: 1, event: { kind: "type_text", text: LONG } }]);
  frames.push(["a read of no kind known", { t: "get", req: 1, what: "zz_new", note: LONG }]);
  // Those fields in a read or a command that may be deflated otherwise.
  for (const key of ["cookies", "extra_headers"]) {
    frames.push([`${key} of a read`, read("some.read", { note: LONG, [key]: "x" })]);
    frames.push([`${key} of a command`, cmd("some.command", { note: LONG, [key]: { A: "x" } })]);
  }
  for (const [why, frame] of frames) {
    assert.equal(mayDeflate(frame as ClientFrame), false, why);
    plain(frame as ClientFrame, why);
  }
  // The same fields empty hold none.
  assert.equal(mayDeflate(cmd("some.command", { note: LONG, token: null, secret: "" })), true);
});

test("the names guarded here are the hub's own (`pill_proto::vault`)", () => {
  const vault = readFileSync(join(PILL, "crates/proto/src/vault.rs"), "utf8");
  const reads = readFileSync(join(PILL, "crates/proto/src/reads.rs"), "utf8");
  const body = (of: string) => new RegExp(`pub fn ${of}\\(name: &str\\) -> bool \\{([^}]*)\\}`).exec(vault)?.[1] ?? assert.fail(`no ${of}`);
  const said = (text: string) => [...text.matchAll(/"([^"]+)"/g)].map((m) => m[1]!);
  const commands = said(body("guarded_command"));
  assert.ok(commands.includes("vault.") && commands.includes("ask.answer"), commands.join());
  for (const name of commands) assert.equal(mayDeflate(cmd(name.endsWith(".") ? `${name}x` : name, { note: LONG })), false, name);
  // The vault's own, whatever they carry, wait for a line's welcome; an answer to an ask only with a secret in it.
  for (const name of commands) assert.equal(cmdWaitsForWelcome(name.endsWith(".") ? `${name}x` : name, {}), name.endsWith("."), name);
  const history = /SECRET_HISTORY_READ: &str = "([^"]+)"/.exec(reads)?.[1];
  assert.ok(history && body("guarded_read").includes("SECRET_HISTORY_READ"));
  for (const name of [...said(body("guarded_read")), history]) {
    assert.equal(mayDeflate(read(name, { note: LONG })), false, name);
    assert.equal(readWaitsForWelcome(read(name, {}) as Get), true, name);
  }
});

test("what waits for a line's welcome: a command or a read that may carry a secret, and all asked of one terminal", () => {
  for (const name of [...ALWAYS_SECRET, "vault.anything_new", "secret.anything_new"]) assert.equal(cmdWaitsForWelcome(name, {}), true, name);
  const waits: Array<[string, Record<string, unknown>]> = [
    ["account.add", { kind: "key", key: "sk-1" }],
    ["git_account.add", { forge: "github", token: "t" }],
    ["channel.add", { secrets: [{ name: "TOKEN", value: "x" }] }],
    ["integration.owner_step", { step: "login_complete", code: "4/0" }],
    ["integration.owner_step", { step: "probe", verify_token: "s.x" }],
    ["integration.extension_pair", { integration: "your-browser", step: "start", host_proof: "f" }],
    ["integration.remote_mcp_oauth_finish", { session_id: "s", returned_url: "https://a.example/?code=1" }],
    ["ask.answer", { ask: "ask_1", value: { kind: "given", secret: "x" } }],
    ["ask.answer_many", { answers: [{ ask: "ask_1", value: { kind: "given", saved: "x" } }] }],
  ];
  for (const key of [...SECRET_ARGS, "secrets", "env", "headers", "Authorization", "extra_headers", "credential", "cookie", "cookies"]) {
    waits.push(["some.command", { [key]: { A: "x" } }], ["some.command", { list: [{ of: { [key]: "x" } }] }]);
    assert.equal(readWaitsForWelcome(read("some.read", { of: [{ [key]: "x" }] }) as Get), true, `${key} of a read`);
  }
  for (const [name, args] of waits) assert.equal(cmdWaitsForWelcome(name, args), true, `${name} ${JSON.stringify(args)}`);
  const goes: Array<[string, unknown]> = [
    ["ask.answer", { ask: "ask_1", value: { kind: "yes" } }],
    ["thread.send", { thread: "thr_1", text: "the password is in the vault", key: "k1" }],
    ["item.close", { item: "itm_1" }],
    ["seen.mark", { thread: "thr_1", seq: 4 }],
    ["wiki.write", { slug: "vault.notes", body: "b", token: null, secret: "" }],
    ["attachment.upload", { upload_id: "ul_1", offset: 0, data: new Uint8Array(8) }],
    ["integration.owner_step", { integration_id: "github", session_id: "ostep_1" }],
    ["integration.extension_pair", { integration: "your-browser", step: "poll", host_proof: "" }],
    ["some.command", null],
  ];
  for (const [name, args] of goes) assert.equal(cmdWaitsForWelcome(name, args), false, name);

  const get = (what: string, more: Record<string, unknown> = {}) => ({ t: "get", req: 1, what, ...more }) as unknown as Get;
  for (const what of ["subscribe", "unsubscribe", "input", "resize", "close", "status"]) assert.equal(readWaitsForWelcome(get(`terminal_${what}`, { node: "nod_1", terminal_id: "pty-1" })), true, what);
  for (const name of ["secrets.list", "secret.history", "vault.anything_new", "secret.anything_new"]) assert.equal(readWaitsForWelcome(read(name, {}) as Get), true, name);
  for (const frame of [
    get("terminal_open", { node: "nod_1", cols: 80, rows: 24 }), get("terminal_list"), get("threads", { threads: ["thr_1"] }), get("threads_page", { search_kind: "text", query: "secret" }),
    get("board_read", { name: "board.read", args: { channel: "a" } }), get("file", { path: "/a/.env" }), get("settings"), get("sidebar_page_auth", { provider: "p", action: { op: "status" } }), read("recall.ask", { question: "token" }),
  ] as Get[]) assert.equal(readWaitsForWelcome(frame), false, JSON.stringify(frame));
});

/** The source of a crate's file. */
const rust = (path: string) => readFileSync(join(PILL, path), "utf8");
/** Each struct of a Rust source with its fields: their names and types. */
function structs(source: string): Map<string, Array<{ name: string; type: string }>> {
  const out = new Map<string, Array<{ name: string; type: string }>>();
  for (const [, name, body] of source.matchAll(/^pub struct (\w+) \{\n([\s\S]*?)^\}/gm)) {
    out.set(name!, [...body!.matchAll(/^    pub (\w+): (.+),$/gm)].map((f) => ({ name: f[1]!, type: f[2]! })));
  }
  return out;
}

test("every command that takes a pasted key (`PastedKey`) is kept off the device and never deflated", () => {
  const source = rust("crates/proto/src/command.rs");
  /** Each command: its name, its variant, its arguments' type. */
  const commands = [...source.matchAll(/^    "([\w.]+)" => (\w+)\((?:\w+::)*(\w+)\)/gm)].map((m) => ({ name: m[1]!, variant: m[2]!, args: m[3]! }));
  assert.ok(commands.length > 300, `${commands.length} commands read`);
  // A command's arguments may be in any file of the crate, its modules' folders too.
  const files = (readdirSync(join(PILL, "crates/proto/src"), { recursive: true }) as string[]).filter((f) => f.endsWith(".rs"));
  const fields = new Map(files.flatMap((f) => [...structs(rust(`crates/proto/src/${f}`))]));
  const pasted: string[] = [];
  for (const { name, args } of commands) {
    for (const field of fields.get(args) ?? []) {
      const given = /\bPastedKey\b/.test(field.type) ? LONG : /\bSecretName\b/.test(field.type) ? [{ name: "TOKEN", value: LONG }] : null;
      if (given === null) continue;
      pasted.push(name);
      const carried = { note: LONG, [field.name]: given };
      assert.equal(keptOffDevice(name, carried), true, `${name}'s ${field.name} is kept off the device`);
      plain(cmd(name, carried), `${name}'s ${field.name}`);
    }
  }
  // Those the hub takes a pasted value out of (`carries_pasted`) are all among them.
  const body = /fn carries_pasted\(command: &Command\) -> bool \{([\s\S]*?)^\}/m.exec(rust("crates/hub/src/way_in.rs"))?.[1] ?? assert.fail("no carries_pasted");
  const taken = [...body.matchAll(/Command::(\w+)\(a\)/g)].map((m) => commands.find((c) => c.variant === m[1])?.name ?? m[1]!);
  assert.ok(taken.includes("pill_router.connect") && taken.includes("pill_router.update") && taken.length >= 12, taken.join());
  for (const name of taken) assert.ok(pasted.includes(name), `${name} takes a pasted value`);
  // Without its key a command is kept, and may be deflated, as ever.
  assert.equal(keptOffDevice("pill_router.update", { enabled: true }), false);
});

test("a sign-in for a View (`PageAuthBundle`) has no secret this does not know by name", () => {
  const bundle = structs(rust("crates/proto/src/sidebar_page.rs")).get("PageAuthBundle") ?? assert.fail("no PageAuthBundle");
  const names = bundle.map((f) => f.name);
  assert.ok(names.includes("cookies") && names.includes("extra_headers") && names.includes("secret"), names.join());
  const open = ["kind", "token_type", "expires_at", "account_label"];
  // By the field's name alone: the read it goes in is never deflated at all.
  for (const name of names) assert.equal(mayDeflate(read("some.read", { [name]: "x" })), open.includes(name), name);
});

test("the real feed reads a deflated command: a long message arrives whole, and one deflated beside plain ones in order", async () => {
  const hub = await StandIn.start();
  try {
    const thread = (await hub.ask("thread", { title: "A thread" })).id as string;
    const { pill, close } = await startLocal({ url: hub.url, token: hub.token, waitFirst: 20, waitMost: 200, dialMost: 1_000 });
    try {
      await pill.until((s) => s.caughtUp);
      const texts = ["short", `${prose(200_000)} é 漢 🙂`, "short again", prose(600)];
      assert.deepEqual(texts.map((text) => encode(cmd("thread.send", { thread, text }))[1]), [0, FLAG_DEFLATE, 0, FLAG_DEFLATE]);
      const answers = await Promise.all(texts.map((text) => pill.send("thread.send", { thread, text }).answer));
      assert.ok(answers.every((a) => a.ok), JSON.stringify(answers));
      const queued = async () => {
        const rows = (await hub.ask("copy")).rows.threads as Array<{ kind: string; row: Row }>;
        return (rows.find((r) => r.kind === "thread" && r.row.id === thread)?.row.queued as Row[]).map((m) => String(m.text));
      };
      await until(async () => (await queued()).length === texts.length, 5_000, "every message kept");
      const kept = await queued();
      // A long text may be kept cut in the row: what is there is what was sent.
      kept.forEach((text, i) => assert.ok(text === texts[i] || (text.length > 100 && texts[i]!.startsWith(text.slice(0, 100))), `message ${i}: ${text.length} of ${texts[i]!.length}`));
    } finally {
      await close();
    }
  } finally {
    await hub.stop();
  }
});
