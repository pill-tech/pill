// A Telegram group whose people the line knows by numeric user ids, in the demo hub: who wrote what, as a node writes it
// in the group's thread (`via_from`, `sender_name`). For group-sender-ids.test.mjs and pictures of the same chat. The
// line is the fixture channel the demo's iMessage is (demo/run.mjs `fixtureChannel`), taught Telegram's kinds of address
// and a sender's name; nothing real is reached.
//
// Who the hub has seen (a person's `seen_name`, which People reads) only comes of a message the line took in, so each is
// posted to the line's hook as well. The group's rule is off, so the hub keeps who wrote and how they are called and
// goes no further: no turn is woken and nothing joins the chat, whose words are the ones written here.

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { HUB, cmd, rows } from "./deliverables-seed.mjs";

const FIXTURE = resolve(dirname(fileURLToPath(import.meta.url)), "../../../crates/plugin/tests/fixtures/webhook-channel");
const LINE = "Telegram";
const HOOK = "a-test-webhook-secret";
const GROUP = { id: "-100777", name: "Gym", members: [] };

/** The line's plugin, made in the hub's own folder, installed, and its channel added. */
function addLine(hub) {
  const to = join(dirname(hub), "senders-channel");
  mkdirSync(to, { recursive: true });
  copyFileSync(join(FIXTURE, "icon.svg"), join(to, "icon.svg"));
  let main = readFileSync(join(FIXTURE, "main.mjs"), "utf8");
  for (const [was, now] of [
    ['from: { kind: "username", address: posted.from },\n        parts,', "from: posted.from,\n        from_name: posted.from_name,\n        parts,"],
    ["key: `group:${posted.group.id}`", "key: posted.group.id"],
  ]) {
    if (!main.includes(was)) throw new Error(`the fixture channel changed: ${was}`);
    main = main.replace(was, () => now);
  }
  writeFileSync(join(to, "main.mjs"), main);
  const m = JSON.parse(readFileSync(join(FIXTURE, "pill-plugin.json"), "utf8"));
  Object.assign(m, { id: "dev.example.demo.telegram", name: LINE });
  m.capabilities.addresses = [
    { kind: "user_id", pattern: "(user:)?[0-9]{1,20}", example: "100001" },
    { kind: "username", pattern: "@?[A-Za-z0-9_]{3,32}", example: "@someone" },
    { kind: "group_id", pattern: "-[0-9]{1,20}", example: "-100200" },
  ];
  for (const a of m.auth) if (a.kind === "webhook_secret") a.verify = { header: "x-secret", scheme: "equals" };
  const manifest = JSON.stringify(m, null, 2);
  writeFileSync(join(to, "pill-plugin.json"), manifest);
  // A secret's value on stdin, never in the arguments.
  for (const [name, value] of [["test/telegram-token", "a-test-token"], ["test/telegram-webhook", HOOK]]) execFileSync(HUB, ["secret", name, "--data", hub], { input: value, stdio: ["pipe", "ignore", "pipe"], timeout: 20_000 });
  cmd(hub, "plugin.install", {
    id: m.id, name: m.name, version: m.version, kind: m.kind,
    manifest_hash: `sha256:${createHash("sha256").update(manifest).digest("hex")}`,
    source: { kind: "file", path: to }, package: to,
    permissions: { network: m.permissions.network ?? [], public_webhook: !!m.permissions.public_webhook, files: [] },
    offers: { audience: "groups", addresses: m.capabilities.addresses.map((a) => a.kind), voices: false },
  });
  cmd(hub, "channel.add", { name: LINE, plugin: m.id, secrets: [{ name: "token", secret_ref: "test/telegram-token" }, { name: "webhook", secret_ref: "test/telegram-webhook" }], assistant: false });
}

/** `people` ([address, kind, name]) as the line took them in, waited for until the group's row holds each. */
async function seenOnLine(hub, gym, people) {
  const post = async ([address, kind, name], i) => {
    const at = readFileSync(join(hub, "hooks.addr"), "utf8").trim();
    const body = JSON.stringify({ type: "message", id: `seen-${address}-${i}`, from: { kind, address }, ...(name ? { from_name: name } : {}), text: "Hi", group: GROUP, at: Date.now() });
    return (await fetch(`http://${at}/hooks/${LINE}`, { method: "POST", headers: { "content-type": "application/json", "x-secret": HOOK }, body })).status;
  };
  const end = Date.now() + 60_000;
  // The line may still be starting: posted again until it is taken.
  for (const [i, p] of people.entries()) {
    let status = 0;
    while ((status = await post(p, i).catch(() => 0)) !== 200) {
      if (Date.now() > end) throw new Error(`the line's hook answered ${status}`);
      await new Promise((r) => setTimeout(r, 300));
    }
  }
  for (;;) {
    const members = rows(hub, "contact").find((c) => c.id === gym)?.members ?? [];
    if (people.every(([address, , name]) => members.some((m) => m.address === address && (!name || m.seen_name === name)))) return;
    if (Date.now() > end) throw new Error(`not seen on the line: ${JSON.stringify(members)}`);
    await new Promise((r) => setTimeout(r, 300));
  }
}

/** The provider's ids given here: none may be on screen, on hover, or said to a screen reader. */
export const SENDER_IDS = /71234567\d\d|user:5550777/;

/** The group, its thread and its messages. Returns the group's contact id. */
export async function seedSenders(app) {
  const hub = app.hub;
  await app.until(`typeof __pill !== 'undefined' && __pill.the().status.caughtUp`, 30_000);
  addLine(hub);
  cmd(hub, "contact.add", { name: "Gym", addresses: [{ channel: LINE, address: "-100777", kind: "group_id" }] });
  const gym = rows(hub, "contact").find((c) => c.name === "Gym").id;
  const place = rows(hub, "place").find((p) => p.name === "This Mac").id;
  cmd(hub, "assistant.contact.set_tier", { contact: gym, access: { tier: "trusted" } });
  // Everyone who writes is one of its people, as the hub keeps them once they have. A person is kept once named, and
  // stays when the name is cleared: only Coach keeps the one given.
  const person = ([address, kind], name) => ({ channel: LINE, address, kind, name });
  const people = [["7123456701", "user_id"], ["7123456702", "user_id"], ["7123456704", "user_id"], ["7123456703", "user_id"], ["@kai", "username"], ["user:5550777", "user_id"]];
  cmd(hub, "assistant.contact.update", { contact: gym, runs_at: `place:${place}`, member_names: people.map((p) => person(p, p[0] === "7123456703" ? "Coach" : "x")) });
  cmd(hub, "assistant.contact.update", { contact: gym, member_names: people.filter((p) => p[0] !== "7123456703").map((p) => person(p, "")) });
  cmd(hub, "channel.rule_set", { channel: LINE, matches: "Gym", on: false });
  await seenOnLine(hub, gym, [["7123456701", "user_id", "Rami"], ["@kai", "username", "Kai"], ["user:5550777", "user_id", "Lena"]]);
  cmd(hub, "thread.create", { title: "Gym", harness: "claude-code", origin: { kind: "channel", channel: LINE, contact: gym }, place });
  const thread = rows(hub, "thread").find((t) => t.origin?.kind === "channel" && t.origin.contact === gym).id;
  const wrote = (address, text, sender_name, kind = "user_id") => ({ kind: "message", from: { kind: "thread", thread }, via: LINE, text, via_from: { kind, address }, ...(sender_name ? { sender_name } : {}) });
  const entries = [
    wrote("7123456701", "Leg day tomorrow, who's in?", "Rami"),
    wrote("7123456702", "I can do 7am"),
    wrote("7123456704", "Same, see you there"),
    wrote("7123456703", "Warm up first, please"),
    wrote("@kai", "Bringing the bands", "Kai", "username"),
    wrote("user:5550777", "Running ten minutes late", "Lena"),
  ];
  await say(app, thread, entries);
  return gym;
}
/** Entries written into a thread as its node writes them. */
export async function say(app, thread, entries) {
  const said = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, { method: "POST", body: JSON.stringify({ thread, entries }) }).then((r) => r.json());
  if (!said.ok) throw new Error(`say: ${JSON.stringify(said)}`);
}

/** What is written after `seedSenders`: the first Someone again (a run of their own), then a handle nothing names. */
export async function saidLater(app, gym) {
  const thread = rows(app.hub, "thread").find((t) => t.origin?.kind === "channel" && t.origin.contact === gym).id;
  const wrote = (address, text, kind = "user_id") => ({ kind: "message", from: { kind: "thread", thread }, via: LINE, text, via_from: { kind, address } });
  await seenOnLine(app.hub, gym, [["@noor_lifts", "username", ""]]);
  await say(app, thread, [wrote("7123456702", "I'll bring water for everyone"), wrote("@noor_lifts", "Is there parking nearby?", "username")]);
}

/** One more message in the group's chat, from someone the line knows by `address`. */
export async function saidOne(app, gym, address, text, kind = "user_id") {
  const thread = rows(app.hub, "thread").find((t) => t.origin?.kind === "channel" && t.origin.contact === gym).id;
  await say(app, thread, [{ kind: "message", from: { kind: "thread", thread }, via: LINE, text, via_from: { kind, address } }]);
}

/** Many messages in the group's chat at once, each `[address, text]`, oldest first: more than either chat reads at a time. */
export async function saidMany(app, gym, said) {
  const thread = rows(app.hub, "thread").find((t) => t.origin?.kind === "channel" && t.origin.contact === gym).id;
  const entries = said.map(([address, text]) => ({ kind: "message", from: { kind: "thread", thread }, via: LINE, text, via_from: { kind: "user_id", address } }));
  // The stand-in node writes five a second and gives one ask a minute.
  for (let i = 0; i < entries.length; i += 100) await say(app, thread, entries.slice(i, i + 100));
}
