// A group chat in the app (Group Chat Slice 2): a group is badged and named as a group (never after one of its
// people), each message says who in it wrote it (`via_from`, `sender_name`, carried from the hub's frames through the
// transcript into both chats), and who that is is resolved live from the group's people and every contact, the way
// the hub resolves it (`resolve_group_sender`): naming someone shows on every message of theirs at once. Two people's
// messages back to back are two runs. Memory says a group's person by their name, never `group:`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { SYNC_FRAMES, load } from "./ts.mjs";

const G = await load("chat/group");
const { read } = await load("thread/blocks", SYNC_FRAMES);
const { partsOf, stitch, namesSender } = await load("chat/parts", { "../ui": 'const str = (v) => (typeof v === "string" ? v : v == null ? "" : String(v));' });
const { readHub, messageSender } = await load("../../sync/src/frames");
const L = await load("assistant/logic");
const { speakerWord, hitsOf } = await load("settings/memoryWords");

const LINE = "imessage";
const GROUP = "ctc_group";
const phone = (address) => ({ kind: "phone", address });
const contact = (id, name, address, tier = "read_only", kind = "phone") => ({ id, name, addresses: [{ channel: LINE, address, kind }], access: { tier } });
const group = (members, name = "Weekend") => ({ ...contact(GROUP, name, "grp-1", "trusted", "group_id"), members });
const you = contact("ctc_you", "Owner", "+15550100", "owner");
const ali = contact("ctc_ali", "Ali", "+15550112");
const line = { name: LINE, member_address: phone("+15550111") };

// ------------------------------------------------------------------------------------- the frames and the transcript

test("a message's sender comes through the hub's frames whole, and is read only when it says something", () => {
  const entry = { kind: "message", from: { kind: "contact", contact: GROUP }, text: "Dinner at 8", mentions: [], via: LINE, via_from: phone("+15550177"), sender_name: "Maya" };
  const frame = readHub(JSON.parse(JSON.stringify({ t: "pieces", thread: "thr_g", after: 0, pieces: [{ seq: 1, at: 1, block: 1, entry }] })));
  assert.deepEqual(frame.pieces[0].entry.via_from, phone("+15550177"));
  assert.equal(frame.pieces[0].entry.sender_name, "Maya");
  const one = readHub({ t: "piece", thread: "thr_g", p: { seq: 2, at: 2, block: 2, entry } });
  assert.deepEqual(messageSender(one.p.entry), { via_from: phone("+15550177"), sender_name: "Maya" });
  // An older node's message says neither; a blank name or an address with nothing in it says nothing.
  assert.deepEqual(messageSender({ kind: "message", text: "hi" }), {});
  assert.deepEqual(messageSender({ kind: "message", via_from: { kind: "phone", address: "  " }, sender_name: "  " }), {});
  assert.deepEqual(messageSender({ kind: "message", via_from: "+15550177" }), {});
  assert.deepEqual(messageSender({ kind: "text", via_from: phone("+1"), sender_name: "x" }), {});
  assert.deepEqual(messageSender(null), {});
});

test("the transcript keeps who sent each message on its channel", () => {
  const turns = read([
    { seq: 1, at: 1, block: 1, entry: { kind: "message", from: { kind: "contact", contact: GROUP }, text: "hi", mentions: [], via: LINE, via_from: phone("+15550177"), sender_name: "Maya" } },
    { seq: 2, at: 2, block: 2, entry: { kind: "message", from: { kind: "member", member: "mem_x" }, text: "typed", mentions: [], in_app: true } },
  ]);
  const [first, second] = turns.filter((t) => t.kind === "me");
  assert.deepEqual(first.via_from, phone("+15550177"));
  assert.equal(first.sender_name, "Maya");
  assert.equal("via_from" in second, false);
  assert.equal("sender_name" in second, false);
});

// ------------------------------------------------------------------------------------------- who wrote it, live

test("who wrote in a group is told apart as the hub tells them: their name here, You, a contact, the line's name, the handle", () => {
  const g = group([
    { channel: LINE, address: "+15550177", kind: "phone", name: "Mum" },
    { channel: LINE, address: "+15550100", kind: "phone" },
    { channel: LINE, address: "+15550112", kind: "phone", seen_name: "A. Hassan" },
    { channel: LINE, address: "+15550188", kind: "phone", seen_name: "Sam" },
    { channel: LINE, address: "+15550199", kind: "phone" },
    { channel: LINE, address: "+15550111", kind: "phone" },
  ]);
  const contacts = [g, you, ali];
  const said = (address, provider) => G.resolveSender(g, contacts, line, LINE, phone(address), provider);
  assert.equal(said("+15550177").display_name, "Mum", "the owner's own name for them in the group first");
  assert.equal(said("+15550177").source, "member_name");
  assert.deepEqual(said("+1 555-0100"), { display_name: "You", is_owner: true, contact_id: "ctc_you", contact_name: "Owner", source: "owner" }, "the owner, however his number is written");
  assert.deepEqual(said("+15550111"), { display_name: "You", is_owner: true, contact_id: null, contact_name: null, source: "owner" }, "the line's member address is the owner too");
  assert.deepEqual(said("+15550112"), { display_name: "Ali", is_owner: false, contact_id: "ctc_ali", contact_name: "Ali", source: "contact" }, "a known contact over the name the line showed");
  assert.equal(said("+15550188", "Samira").display_name, "Samira", "what the line called them on this message");
  assert.equal(said("+15550188").display_name, "Sam", "else the name last seen");
  assert.equal(said("+15550199").display_name, "+15550199", "else their handle");
  // One let in with no name of their own is kept under their address: what the line shows for them says more.
  const nameless = contact("ctc_nameless", "+1 555-0188", "+15550188", "trusted", "phone");
  const sayNameless = (provider) => G.resolveSender(g, [...contacts, nameless], line, LINE, phone("+15550188"), provider);
  assert.deepEqual([sayNameless("Samira").display_name, sayNameless("Samira").source, sayNameless("Samira").contact_id], ["Samira", "provider", "ctc_nameless"]);
  // Another group, or the group itself, is never who wrote.
  const other = { ...contact("ctc_g2", "Other", "+15550199", "trusted", "group_id") };
  assert.equal(G.resolveSender(g, [...contacts, other], line, LINE, phone("+15550199")).display_name, "+15550199");
  // Each of its people, resolved, from the device's row.
  const members = G.resolvedMembers(g, contacts, [line]);
  assert.deepEqual(members.map((m) => [m.address, m.display_name, m.is_owner]), [["+15550177", "Mum", false], ["+15550100", "You", true], ["+15550112", "Ali", false], ["+15550188", "Sam", false], ["+15550199", "+15550199", false], ["+15550111", "You", true]]);
  // The hub's own words win where it gave them (`assistant.contact.get`).
  const fromHub = G.resolvedMembers({ ...g, members: [{ channel: LINE, address: "+15550177", kind: "phone", display_name: "Mother", is_owner: false, contact_id: null, contact_name: null }] }, contacts, [line]);
  assert.deepEqual(fromHub.map((m) => [m.display_name, m.is_owner, m.kind]), [["Mother", false, "phone"]]);
});

test("naming someone in the group shows on every message of theirs at once", () => {
  const before = group([{ channel: LINE, address: "+15550188", kind: "phone", seen_name: "Sam" }]);
  const sender = { via_from: phone("+15550188"), sender_name: "Sam" };
  // A name they gave the line themselves is never vouched for: marked, with their handle beside it.
  assert.deepEqual(G.senderLabel(before, [before], line, LINE, sender), { key: "+15550188", name: "Sam", shown: "~Sam", handle: "+15550188", is_owner: false, source: "provider", nameless: false, target: { channel: LINE, address: "+15550188", kind: "phone" } });
  assert.equal(G.senderWords(G.senderLabel(before, [before], line, LINE, sender)), "Sam (unverified, +15550188)");
  const after = group([{ channel: LINE, address: "+15550188", kind: "phone", seen_name: "Sam", name: "Coach" }]);
  const named = G.senderLabel(after, [after], line, LINE, sender);
  assert.deepEqual([named.name, named.shown, named.source], ["Coach", "Coach", "member_name"]);
  assert.equal(G.senderWords(named), "Coach");
  // No one calls themselves You or a contact's name and is taken for them: what they gave stays marked.
  const posing = G.senderLabel(before, [before, you, ali], line, LINE, { via_from: phone("+15550155"), sender_name: "You" });
  assert.deepEqual([posing.shown, posing.is_owner, posing.source], ["~You", false, "provider"]);
  const me = G.senderLabel(before, [before, you], line, LINE, { via_from: phone("+15550100"), sender_name: "Alex" });
  assert.deepEqual([me.shown, me.is_owner, me.source], ["You", true, "owner"]);
  // With no name at all, their handle: never the group's name on a person's message.
  const bare = G.senderLabel(before, [before], line, LINE, { via_from: phone("+15550199") });
  assert.deepEqual([bare.shown, bare.source], ["+15550199", "address"]);
  // A message that does not say who sent it is the group's.
  assert.equal(G.senderLabel(after, [after], line, LINE, {}), null);
});

test("a provider's own id is never in a group message's header: not as the name, on hover, or said to a screen reader (#23889)", () => {
  const uid = (address, kind = "user_id") => ({ kind, address });
  const g = group([
    { channel: LINE, address: "7123456702", kind: "user_id" },
    { channel: LINE, address: "7123456703", kind: "user_id", name: "Coach" },
    { channel: LINE, address: "7123456704", kind: "user_id", seen_name: "Lena" },
  ]);
  const label = (via_from, sender_name) => G.senderLabel(g, [g, you, ali], line, LINE, { via_from, ...(sender_name ? { sender_name } : {}) });
  // A name they gave the line: marked, unverified, and no handle beside it.
  for (const from of [uid("7123456701"), uid("user:5550777", ""), uid("USER:5550777", "username")]) {
    const said = label(from, "Rami");
    assert.deepEqual([said.name, said.shown, said.handle, said.source], ["Rami", "~Rami", "", "provider"], from.address);
    assert.equal(G.senderHover(said), undefined, `${from.address}: nothing on hover`);
    assert.equal(G.senderWords(said), "Rami (unverified)");
  }
  // Nothing names them: Someone, as the group's People has them; two of them are still two people.
  const [one, two] = [label(uid("7123456702")), label(uid("7123456705"))];
  for (const w of [one, two]) {
    assert.deepEqual([w.name, w.shown, w.handle, w.source], ["Someone", "Someone", "", "address"]);
    assert.deepEqual([G.senderHover(w), G.senderWords(w)], [undefined, "Someone"]);
  }
  assert.notEqual(one.key, two.key);
  // A line that says the id itself as their name names no one.
  assert.deepEqual([label(uid("7123456702"), "7123456702").shown, label(uid("7123456702"), "7123456702").source], ["Someone", "address"]);
  // A message that does not say the kind: the group's row does.
  assert.equal(label(uid("7123456702", "")).shown, "Someone");
  assert.equal(G.senderHover(label(uid("7123456704", ""))), undefined);
  assert.equal(label(uid("7123456704", "")).shown, "~Lena");
  assert.equal(label(uid("7123456703")).shown, "Coach");
  // A handle a person reads still shows: a phone number, a username.
  const kai = label(uid("@kai", "username"), "Kai");
  assert.deepEqual([G.senderHover(kai), G.senderWords(kai)], ["@kai", "Kai (unverified, @kai)"]);
  assert.equal(label(uid("@kai", "username")).shown, "@kai");
  assert.equal(G.senderHover(label(phone("+15550188"), "Sam")), "+15550188");
  assert.equal(G.senderHover(null), undefined);
});

test("a sender nothing names is told apart (`nameless`), and carries who a name is saved for (`target`), which no word of the header holds", () => {
  const uid = (address, kind = "user_id") => ({ kind, address });
  const g = group([
    { channel: LINE, address: "7123456702", kind: "user_id" },
    { channel: LINE, address: "7123456703", kind: "user_id", name: "Coach" },
    { channel: LINE, address: "+1 555 0166", kind: "phone" },
  ]);
  const label = (via_from, sender_name, of = g) => G.senderLabel(of, [of, you, ali], line, LINE, { via_from, ...(sender_name ? { sender_name } : {}) });
  // Someone: named by the id the hub knows them by, which is in nothing the header shows, on hover or says.
  for (const from of [uid("7123456702"), uid("7123456702", ""), uid("7123456705"), uid("user:5550777", "")]) {
    const who = label(from);
    assert.equal(who.nameless, true, from.address);
    assert.equal(who.target.address, from.address);
    assert.equal(who.target.channel, LINE);
    assert.ok(![who.name, who.shown, who.handle, G.senderWords(who), G.senderAside(who), G.senderHover(who) ?? ""].some((w) => w.includes(from.address)), `${from.address} is in no word`);
  }
  // The row says the kind a message left out.
  assert.deepEqual(label(uid("7123456702", "")).target, { channel: LINE, address: "7123456702", kind: "user_id" });
  // Someone the group keeps is named as it writes them, however the message did.
  assert.deepEqual(label(phone("+15550166")).target, { channel: LINE, address: "+1 555 0166", kind: "phone" });
  // Named, by a name they gave the line, or by a handle a person reads: not nameless.
  for (const who of [label(uid("7123456703")), label(uid("7123456702"), "Rami"), label(phone("+15550199")), label(phone("+15550100")), label(phone("+15550112"))]) assert.equal(who.nameless, false, who.shown);
  // What naming them sends, through `memberNameArgs`: nothing for an empty name.
  assert.deepEqual(G.memberNameArgs(GROUP, label(uid("7123456702")).target, "  Nadia "), { contact: GROUP, member_names: [{ channel: LINE, address: "7123456702", kind: "user_id", name: "Nadia" }] });
  assert.equal(G.memberNameArgs(GROUP, label(uid("7123456702")).target, "  "), null);
  // The name given shows for them alone: the other one nothing names is still Someone.
  const after = group([{ channel: LINE, address: "7123456702", kind: "user_id", name: "Nadia" }]);
  assert.deepEqual([label(uid("7123456702"), "", after), label(uid("7123456705"), "", after)].map((w) => [w.shown, w.nameless]), [["Nadia", false], ["Someone", true]]);
  // Named from the header: only one nothing names, where the hub keeps a group's names; never the owner, a contact, a
  // name given, or one they gave the line.
  assert.deepEqual([uid("7123456702"), phone("+15550199")].map((f) => namesSender(g, label(f))), [true, true]);
  assert.deepEqual([label(uid("7123456703")), label(uid("7123456702"), "Rami"), label(phone("+15550100")), label(phone("+15550112")), null].map((w) => namesSender(g, w)), [false, false, false, false, false]);
  const older = contact(GROUP, "Weekend", "grp-1", "trusted", "group_id");
  assert.equal(namesSender(older, label(uid("7123456702"), "", older)), false, "a hub that keeps no names for a group's people");
});

// ----------------------------------------------------------------------------------------- runs, one person each

test("a channel conversation never runs two people's messages together", () => {
  const msg = (seq, address, text, name) => ({ seq, at: seq, block: seq, entry: { kind: "message", from: { kind: "contact", contact: GROUP }, text, mentions: [], via: LINE, via_from: phone(address), ...(name ? { sender_name: name } : {}) } });
  const turns = read([msg(1, "+15550177", "one", "Maya"), msg(2, "+1 555 0177", "two"), msg(3, "+15550188", "three", "Sam"), msg(4, "+15550177", "four")]);
  const chat = { channel: LINE, contact: GROUP, owner: false, group: true };
  const parts = partsOf(turns, chat, []);
  assert.deepEqual(parts.map((p) => [p.sender, p.sender_name ?? null]), [["+15550177", "Maya"], ["+15550177", null], ["+15550188", "Sam"], ["+15550177", null]]);
  const runs = stitch([parts]);
  assert.deepEqual(runs.map((p) => [p.sender, p.texts.join("+")]), [["+15550177", "one+two"], ["+15550188", "three"], ["+15550177", "four"]]);
  assert.deepEqual(runs[0].via_from, phone("+15550177"));
  // A person's own chat, with no word of who sent each: one run, as before.
  const plain = read([1, 2].map((seq) => ({ seq, at: seq, block: seq, entry: { kind: "message", from: { kind: "contact", contact: "ctc_ali" }, text: `m${seq}`, mentions: [], via: LINE } })));
  const solo = stitch([partsOf(plain, { channel: LINE, contact: "ctc_ali", owner: false }, [])]);
  assert.deepEqual(solo.map((p) => p.texts.join("+")), ["m1+m2"]);
  assert.equal("sender" in solo[0], false);
});

test("a person's own chat stays one run, whichever handle each message came from or when one starts saying so", () => {
  const msg = (seq, extra) => ({ seq, at: seq, block: seq, entry: { kind: "message", from: { kind: "contact", contact: "ctc_ali" }, text: `m${seq}`, mentions: [], via: LINE, ...extra } });
  // An older node's message (no sender), then the same person from their phone and from their Apple ID.
  const turns = read([msg(1, {}), msg(2, { via_from: phone("+15550112") }), msg(3, { via_from: { kind: "email", address: "ali@example.com" }, sender_name: "Ali" })]);
  const chat = { channel: LINE, contact: "ctc_ali", owner: false };
  const parts = partsOf(turns, chat, []);
  assert.ok(parts.every((p) => !("sender" in p) && !("via_from" in p) && !("sender_name" in p)), "no sender on a person's own messages");
  assert.deepEqual(stitch([parts]).map((p) => p.texts.join("+")), ["m1+m2+m3"]);
  // The owner's own chat, likewise.
  const own = read([1, 2].map((seq) => ({ seq, at: seq, block: seq, entry: { kind: "message", from: { kind: "member", member: "mem_x" }, text: `o${seq}`, mentions: [], via: LINE, via_from: phone(seq === 1 ? "+15550100" : "+15550101") } })));
  assert.deepEqual(stitch([partsOf(own, { channel: LINE, contact: "ctc_you", owner: true }, [])]).map((p) => p.texts.join("+")), ["o1+o2"]);
});

test("a waiting group's people, as the hub will keep them: who wrote and everyone named, each once, never the line's own number", () => {
  const request = { from: phone("+1 555 0177"), conversation: { kind: "group", key: "g", participants: [phone("+15550177"), phone("+15550188"), phone("+15550111"), phone("")] } };
  assert.equal(G.waitingGroupPeople(request, { own_address: phone("+1 555 0111") }), 2);
  assert.equal(G.waitingGroupPeople(request, undefined), 3);
  assert.equal(G.waitingGroupPeople({ from: phone("+15550177"), conversation: { kind: "group" } }, null), 1);
});

test("a waiting group with no participants named counts who wrote while held, never the line's from_number", () => {
  // A line that names no participants (Telegram): the first writer and each held message's writer, each once.
  const request = {
    from: phone("+15550177"),
    held: [{ id: "m1", from: phone("+1 555 0177") }, { id: "m2", from: phone("+15550188") }, { id: "m3", from: phone("+15550199") }, { id: "m4", from: { kind: "phone", address: " " } }],
    conversation: { kind: "group", key: "g" },
  };
  assert.equal(G.waitingGroupPeople(request, null), 3);
  // The number the line's settings pick is its own, as its own_address is: never one of the group's people.
  const linq = { name: "linq", own_address: phone("+15550111"), settings: { from_number: " +1 (555) 0199 " } };
  assert.deepEqual(G.lineOwnAddresses(linq), ["+15550111", "+1 (555) 0199"]);
  assert.equal(G.waitingGroupPeople(request, linq), 2);
  assert.equal(G.waitingGroupPeople({ ...request, held: [...request.held, { from: phone("+15550111") }] }, linq), 2);
  assert.deepEqual(G.lineOwnAddresses({ settings: { from_number: "  " } }), []);
  assert.deepEqual(G.lineOwnAddresses(undefined), []);
  // No more than a group keeps (`GROUP_MEMBERS_MOST`): a bigger held group counts what the hub will keep.
  const many = { from: phone("+15550000"), conversation: { kind: "group", key: "g", participants: Array.from({ length: 400 }, (_, i) => phone(`+1555${String(1000 + i).padStart(7, "0")}`)) } };
  assert.equal(G.GROUP_MEMBERS_MOST, 256);
  assert.equal(G.waitingGroupPeople(many, null), 256);
});

test("the Assistant's chat keeps who sent each message, from the hub's answer and a stand-in's", () => {
  const piece = (seq, address, name) => ({ seq, at: seq, block: seq, entry: { kind: "message", from: { kind: "contact", contact: GROUP }, text: `m${seq}`, mentions: [], via: LINE, via_from: phone(address), sender_name: name } });
  const page = L.threadFromAnswer({ threads: [{ thread: "thr_g", origin: "channel", pieces: [piece(1, "+15550177", "Maya"), piece(2, "+15550188", "Sam")], sent: [] }] }, "messages", 200, { contact: GROUP, owner: false });
  assert.deepEqual(page.messages.map((m) => [m.from, m.via_from?.address, m.sender_name]), [["them", "+15550177", "Maya"], ["them", "+15550188", "Sam"]]);
  const flat = L.threadFromAnswer({ messages: [{ seq: 1, at: 1, from: "them", text: "hi", via_from: phone("+15550177"), sender_name: "Maya" }] }, "messages");
  assert.deepEqual([flat.messages[0].via_from, flat.messages[0].sender_name], [phone("+15550177"), "Maya"]);
  // Their agent's words are never one of the group's people.
  const agent = L.threadFromAnswer({ threads: [{ thread: "thr_a", origin: "channel", pieces: [piece(1, "+15550177", "Maya")] }] }, "agent");
  assert.equal("via_from" in agent.messages[0], false);
});

// --------------------------------------------------------------------------------------------- naming, badges

test("a group is a group, called by its own name or Group chat, never one of its people", () => {
  assert.equal(G.isGroup(group([])), true);
  assert.equal(G.isGroup(ali), false);
  assert.equal(G.isGroup({ addresses: [] }), false);
  assert.equal(G.isGroup({ addresses: [{ channel: LINE, address: "grp", kind: "group_id" }, { channel: LINE, address: "+15550112", kind: "phone" }] }), false);
  assert.equal(G.groupName(group([], "  ")), "Group chat");
  assert.equal(G.groupName(group([], " Weekend ")), "Weekend");
  assert.equal(G.groupName(null), "Group chat");
  assert.deepEqual([0, 1, 2, 3].map(G.groupBadge), ["Group", "Group, 1 person", "Group, 2 people", "Group, 3 people"]);
  assert.equal(G.groupBadge(Number.NaN), "Group");
  assert.equal(G.peopleWords(-1), "");
});

test("a rename sends the name, trimmed, only when it is new", () => {
  assert.deepEqual(G.renameArgs(GROUP, "  Book club ", "Weekend"), { contact: GROUP, name: "Book club" });
  assert.equal(G.renameArgs(GROUP, "Weekend ", "Weekend"), null);
  assert.equal(G.renameArgs(GROUP, "   ", "Weekend"), null);
  assert.equal(G.renameArgs("", "x", "Weekend"), null);
});

test("naming one of a group's people sends their line, address and kind; empty clears the name given", () => {
  const sam = { channel: LINE, address: "+15550188", kind: "phone", seen_name: "Sam" };
  assert.deepEqual(G.memberNameArgs(GROUP, sam, "  Coach "), { contact: GROUP, member_names: [{ channel: LINE, address: "+15550188", kind: "phone", name: "Coach" }] });
  const named = { ...sam, name: "Coach" };
  assert.deepEqual(G.memberNameArgs(GROUP, named, "   "), { contact: GROUP, member_names: [{ channel: LINE, address: "+15550188", kind: "phone", name: null }] });
  assert.equal(G.memberNameArgs(GROUP, named, "Coach"), null, "the name they have already");
  assert.equal(G.memberNameArgs(GROUP, sam, ""), null, "nothing to clear");
  const kindless = { channel: LINE, address: "@sam_r" };
  assert.deepEqual(G.memberNameArgs(GROUP, kindless, "Sam").member_names[0], { channel: LINE, address: "@sam_r", name: "Sam" });
});

test("a group's people as its row keeps them: whole entries only", () => {
  const rows = G.membersOfRow({ members: [{ channel: LINE, address: " +15550177 ", name: " Mum " }, { channel: LINE, address: "" }, { address: "+1" }, "x", null] });
  assert.deepEqual(rows, [{ channel: LINE, address: "+15550177", name: "Mum" }]);
  assert.deepEqual(G.membersOfRow(null), []);
});

test("an SMS in a group that nothing proves is no one's: not You, a contact, or a run of what they did send", () => {
  const line = { name: LINE, member_address: phone("+15550100") };
  const group = { id: GROUP, name: "Weekend", addresses: [{ channel: LINE, address: "grp-1", kind: "group_id" }], members: [{ channel: LINE, address: "+15550188", kind: "phone", name: "Coach" }] };
  const sms = (address) => G.senderLabel(group, [group], line, LINE, { via_from: { kind: G.UNPROVEN_SENDER_KIND, address } });
  assert.equal(G.senderLabel(group, [group], line, LINE, { via_from: phone("+15550100") }).is_owner, true);
  const mine = sms("+15550100");
  assert.deepEqual([mine.shown, mine.is_owner, mine.source], ["+15550100 (SMS, unverified)", false, "sms"]);
  assert.equal(sms("+15550188").shown, "Coach (SMS, unverified)");
  // Drawn in two, so a long name is cut and never the mark; a sender the line vouches for has none.
  assert.deepEqual(G.senderParts(sms("+15550188")), ["Coach", "(SMS, unverified)"]);
  assert.deepEqual(G.senderParts(G.senderLabel(group, [group], line, LINE, { via_from: phone("+15550199"), sender_name: "Rami (SMS, unverified)" })), ["~Rami (SMS, unverified)", ""]);
  assert.notEqual(mine.key, G.senderKey(phone("+15550100")));
});

test("one sender's key is the same however their handle is written, as the hub matches handles", () => {
  assert.equal(G.senderKey(phone("+1 (555) 017-7")), G.senderKey(phone("+15550177")));
  assert.equal(G.senderKey({ kind: "email", address: "Maya@Example.com" }), G.senderKey({ kind: "email", address: "maya@example.com" }));
  assert.equal(G.senderKey(null), "");
  assert.equal(G.sameHandle("+1 555 0177", "+15550177"), true);
  assert.equal(G.sameHandle("@Sam_R", "@sam_r"), true);
  assert.equal(G.sameHandle("+15550177", "+15550178"), false);
  // As `normal_phone` and `eq_ignore_ascii_case`: only spaces, dashes, brackets and dots come out of a number, and
  // only ASCII letters fold.
  assert.equal(G.sameHandle("+1\t5550177", "+15550177"), false);
  assert.equal(G.sameHandle("+1\u00a05550177", "+15550177"), false);
  assert.equal(G.sameHandle("RENÉ@example.com", "rené@example.com"), false);
  assert.equal(G.sameHandle("Rene@Example.com", "rene@example.com"), true);
  assert.notEqual(G.senderKey({ kind: "email", address: "É@x.io" }), G.senderKey({ kind: "email", address: "é@x.io" }));
});

// ------------------------------------------------------------------------------------------------------- Memory

test("Memory says a group's person by their name, never group:", () => {
  assert.equal(speakerWord("group:Mum"), "Mum");
  assert.equal(speakerWord("GROUP: A. Hassan "), "A. Hassan");
  assert.equal(speakerWord("group:"), "Contact");
  assert.equal(speakerWord("group:   "), "Contact");
  // A provider's own id an older line kept as their name is never said; a phone, or a bare number, is as it was kept.
  assert.equal(speakerWord("group:user:4471Ab"), "Contact");
  assert.equal(speakerWord("GROUP: USER:4471ab "), "Contact");
  assert.equal(speakerWord("group:+15550199"), "+15550199");
  assert.equal(speakerWord("group:7123456702"), "7123456702");
  assert.equal(speakerWord("owner"), "You");
  assert.equal(speakerWord("them"), "Contact");
  assert.equal(speakerWord("assistant"), "Agent");
  assert.equal(speakerWord("agent"), "Agent");
  assert.equal(speakerWord("Sam"), "Sam");
  assert.deepEqual(hitsOf({ memories: [{ thread: "t1", at: 1, speaker: "group:Mum", snippet: "see you at 8" }] }).map((h) => h.title), ["Mum"]);
});
