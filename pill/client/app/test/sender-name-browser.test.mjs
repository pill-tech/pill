// Someone a group's chat cannot name, named from the header over their messages (chat/SenderName.tsx), in the
// Assistant's chat (Approved.tsx) and the channel's (ChannelChat.tsx), on a real hub (group-senders-seed.mjs: a Telegram
// group with two people it knows only by numeric ids, both Someone, one of them writing twice, and a bare handle).
// Pressed, only that run's header is a field; saved, every run of theirs takes the name at once and the other Someone
// keeps theirs; Escape, Cancel and an empty Enter send nothing; a refusal keeps what was typed. No id is ever in a word.
// Then how it is drawn: quiet, no line round anything, 44px to a finger, nothing past a 360px phone's edge. And a
// nameless request on a phone: the whole address it came from (Requests.tsx), where the bar cuts it. And a phone's keys:
// the field stays in the channel chat's sight as they come up, whose keeper would hold its foot (chatScroll.ts).
// And what goes on while a name is being typed: a message comes in (the chat still follows once it is closed, and the
// Assistant's shows it), older ones land above it or join its run, they are named elsewhere, a finger rolls on Save.
// And the chat scrolled meanwhile by its scrollbar or by the keys, which a key typed in the field is not. And the
// Assistant's chat read again: only the thread that moved, once more where a read failed, or as the line comes back.
// Needs a headless Chrome and a built hub.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openAppWithRoom as openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { SENDER_IDS, saidLater, saidMany, saidOne, seedSenders } from "./group-senders-seed.mjs";
import { CHATS, FRAMES, READS, REFUSAL, WATCH, frame, headers, holdNext, hover, inRun, key, keyboardDown, keyboardUp, press, refuseNext, tap, type } from "./sender-name-kit.mjs";

const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const REST = ["~Rami", "Someone", "Someone", "Coach", "~Kai", "~Lena", "Someone", "@noor_lifts"];
const people = (app, gym) => rows(app.hub, "contact").find((c) => c.id === gym).members;
const nameOf = (app, gym, address) => people(app, gym).find((m) => m.address === address)?.name ?? null;
/** Every word on the screen, on hover or said to a screen reader. */
const words = `[document.body.innerText, ...[...document.querySelectorAll('[title], [aria-label], [placeholder]')].flatMap((e) => ['title', 'aria-label', 'placeholder'].map((a) => e.getAttribute(a) ?? '')), ...[...document.querySelectorAll('.sr')].map((e) => e.textContent), ...[...document.querySelectorAll('input')].map((e) => e.value)].join('\\n')`;
const shown = async (app, chat) => (await app.run(headers(chat))).map((h) => h.name);
const openFields = async (app, chat) => (await app.run(headers(chat))).filter((h) => h.open).map((h) => h.key);
const focusIn = (sel) => `!!document.activeElement?.matches(${J(sel)})`;
const toastSays = (words) => `[...document.querySelectorAll('.u-toast-item:not([data-leaving])')].some((x) => x.textContent.includes(${J(words)}))`;

for (const which of ["approved", "channel"]) {
  test(`${which}: the one pressed is named, every run of theirs at once, and no one else`, async (t) => {
    const chat = CHATS[which];
    const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
    try {
      const gym = await seedSenders(app);
      await saidLater(app, gym);
      await chat.open(app, gym, REST.length);
      await app.run(WATCH);
      const sent = () => app.run(`__sent.length`);

      step("at rest: a button on each header nothing names, and on no other");
      const rest = await app.run(headers(chat));
      assert.deepEqual(rest.map((h) => h.name), REST);
      assert.deepEqual(rest.map((h) => h.button), [null, "Name Someone", "Name Someone", null, null, null, "Name Someone", "Name @noor_lifts"]);
      assert.doesNotMatch(await app.run(words), SENDER_IDS);
      const [first, second, again] = [rest[1].key, rest[2].key, rest[6].key];
      const trigger = (k) => inRun(chat, k, ".sn-b");
      const field = (k) => inRun(chat, k, "input.sn-in");

      step("pressed, that run alone is a field, with the focus; another pressed moves it");
      await press(app, trigger(second));
      await app.until(focusIn(field(second)), 5_000);
      assert.deepEqual(await openFields(app, chat), [second]);
      assert.deepEqual(await app.run(`(() => { const i = document.querySelector(${J(field(second))}); return [i.value, i.placeholder, i.getAttribute('aria-label'), i.maxLength, i.getAttribute('enterkeyhint')]; })()`), ["", "Name", "Name for Someone", 120, "done"]);
      assert.equal(await app.run(`document.querySelector(${J(inRun(chat, second, ".sn-s"))}).disabled`), true, "nothing typed: Save is off");
      await type(app, "Nope");
      await press(app, trigger(first));
      await app.until(focusIn(field(first)), 5_000);
      assert.deepEqual(await openFields(app, chat), [first]);
      assert.equal(await app.run(`document.querySelector(${J(field(first))}).value`), "", "what was typed for another stays with them");

      step("a bare handle stays in sight as they are named");
      await press(app, trigger(rest[7].key));
      await app.until(focusIn(field(rest[7].key)), 5_000);
      assert.deepEqual(await app.run(`(() => { const i = document.querySelector(${J(field(rest[7].key))}); return [i.placeholder, i.getAttribute('aria-label'), i.dir]; })()`), ["@noor_lifts", "Name for @noor_lifts", "auto"]);
      await press(app, trigger(first));
      await app.until(focusIn(field(first)), 5_000);

      step("Escape, Cancel and Enter on nothing close it, send nothing, and give the focus back");
      for (const how of ["Escape", "Cancel", "Enter"]) {
        if (!(await openFields(app, chat)).includes(first)) await press(app, trigger(first));
        await app.until(focusIn(field(first)), 5_000);
        await type(app, how === "Enter" ? "   " : "Nope");
        if (how === "Cancel") await press(app, inRun(chat, first, ".sn-x"));
        else await key(app, how);
        await app.until(focusIn(trigger(first)), 5_000);
        assert.deepEqual(await openFields(app, chat), [], how);
        assert.equal(await sent(), 0, `${how} sent nothing`);
      }
      assert.deepEqual(await shown(app, chat), REST);

      step("refused: what was typed stays, why is under it, and one press sends one name");
      await press(app, trigger(second));
      await app.until(focusIn(field(second)), 5_000);
      await type(app, "Nadia");
      await app.run(`(() => { window.__answer = () => new Promise((ok) => (window.__say = ok)); return true; })()`);
      await key(app, "Enter");
      await key(app, "Enter");
      await app.until(`document.querySelector(${J(inRun(chat, second, ".sn-e"))})?.getAttribute('aria-busy') === 'true'`, 5_000);
      assert.deepEqual([await sent(), await app.run(`document.querySelector(${J(inRun(chat, second, ".sn-s"))}).disabled`)], [1, true], "saving: sent once, Save off");
      await app.run(`(() => { __say({ ok: false, reason: ${J(REFUSAL)} }); window.__answer = null; return true; })()`);
      await app.until(`document.querySelector(${J(field(second))})?.getAttribute('aria-invalid') === 'true'`, 5_000);
      const refused = await app.run(`(() => { const i = document.querySelector(${J(field(second))}); const why = document.getElementById(i.getAttribute('aria-describedby')); const [a, b] = [i.getBoundingClientRect(), why.getBoundingClientRect()]; return { value: i.value, role: why.getAttribute('role'), text: why.textContent, under: b.top >= a.bottom, busy: i.closest('.sn-e').getAttribute('aria-busy'), focus: document.activeElement === i }; })()`);
      assert.deepEqual(refused, { value: "Nadia", role: "alert", text: refused.text, under: true, busy: null, focus: true });
      assert.ok(refused.text.length > 0, "the hub's reason");
      assert.deepEqual(await shown(app, chat), REST.map((n, i) => (i === 2 ? "" : n)), "no one is named");

      step("refused from Save with the keys: the keyboard's place shows on it, and goes back to the field");
      const plain = await app.run(`getComputedStyle(document.querySelector(${J(inRun(chat, second, ".sn-s"))})).backgroundColor`);
      await key(app, "Tab");
      await app.until(focusIn(inRun(chat, second, ".sn-s")), 5_000);
      assert.notEqual(await app.run(`getComputedStyle(document.activeElement).backgroundColor`), plain, "Save shows the keyboard is on it");
      await app.run(refuseNext);
      await key(app, "Enter");
      await app.until(`__sent.length === 2 && ${focusIn(field(second))} && document.activeElement.getAttribute('aria-invalid') === 'true'`, 5_000);
      assert.equal(await app.run(`document.activeElement.value`), "Nadia");
      // From here as a mouse has it: the time a run's focus would bring up is the keyboard's alone.
      await app.run(`(delete document.documentElement.dataset.kbd, true)`);
      await hover(app, null);

      step("saved with Enter: that person alone, by the id the hub knows them by, and the other Someone still is");
      await app.run(`(() => { document.activeElement.select(); return true; })()`);
      await type(app, "  Nadia   K ");
      await key(app, "Enter");
      const named = REST.map((n, i) => (i === 2 ? "Nadia K" : n));
      await app.until(`JSON.stringify((${headers(chat)}).map((h) => h.name)) === ${J(J(named))}`, 10_000);
      assert.deepEqual(await app.run(`__sent.at(-1)`), { contact: gym, member_names: [{ channel: "Telegram", address: "7123456704", kind: "user_id", name: "Nadia K" }] });
      assert.deepEqual([nameOf(app, gym, "7123456704"), nameOf(app, gym, "7123456702")], ["Nadia K", null]);
      assert.deepEqual(await openFields(app, chat), []);
      await app.until(`document.activeElement?.dataset?.key === ${J(second)}`, 5_000);
      await sleep(250);
      if (which === "channel") assert.equal(await app.run(`getComputedStyle(document.activeElement.querySelector(':scope>.chts')).opacity`), "0", "its time does not stay up after the save");
      await app.until(`[...document.querySelectorAll('.u-toast-item:not([data-leaving])')].some((x) => x.textContent.includes('Name saved') && x.textContent.includes('Undo'))`, 5_000);

      step("Undo: they are Someone again");
      await app.run(`[...document.querySelectorAll('.u-toast-item:not([data-leaving])')].find((x) => x.textContent.includes('Name saved')).querySelectorAll('button').forEach((b) => b.textContent.trim() === 'Undo' && b.click())`);
      await app.until(`JSON.stringify((${headers(chat)}).map((h) => h.name)) === ${J(J(REST))}`, 10_000);

      step("saved with Save: both runs of the other one at once, and their row in People");
      await press(app, trigger(again));
      await app.until(focusIn(field(again)), 5_000);
      assert.deepEqual(await openFields(app, chat), [again], "one person's other run stays as it was");
      await type(app, "Omar");
      await app.until(`!document.querySelector(${J(inRun(chat, again, ".sn-s"))}).disabled`, 5_000);
      await press(app, inRun(chat, again, ".sn-s"));
      const both = REST.map((n, i) => (i === 1 || i === 6 ? "Omar" : n));
      await app.until(`JSON.stringify((${headers(chat)}).map((h) => h.name)) === ${J(J(both))}`, 10_000);
      assert.equal(nameOf(app, gym, "7123456702"), "Omar");
      if (which === "channel") await app.until(`[...document.querySelectorAll('.ccpeople li')].some((li) => li.textContent.includes('Omar'))`, 5_000);

      step("their group changing meanwhile (someone else named elsewhere) leaves what is being typed, and the focus");
      await press(app, trigger(second));
      await app.until(focusIn(field(second)), 5_000);
      await type(app, "Half a name");
      cmd(app.hub, "assistant.contact.update", { contact: gym, member_names: [{ channel: "Telegram", address: "@noor_lifts", kind: "username", name: "Noor" }] });
      await app.until(`(${headers(chat)}).at(-1).name === 'Noor'`, 10_000);
      await sleep(300);
      assert.deepEqual(await app.run(`(() => { const i = document.querySelector(${J(field(second))}); return [i?.value ?? null, document.activeElement === i]; })()`), ["Half a name", true]);
      await key(app, "Escape");
      await app.until(focusIn(trigger(second)), 5_000);

      step("the new name lands before the hub's answer: the focus still goes to the run, and nothing fails unseen");
      await app.run(`(() => { window.__unseen = []; addEventListener('unhandledrejection', (e) => __unseen.push(String(e.reason?.message ?? e.reason))); return true; })()`);
      await press(app, trigger(second));
      await app.until(focusIn(field(second)), 5_000);
      await type(app, "Nadia");
      await app.run(holdNext);
      await key(app, "Enter");
      await app.until(`(${headers(chat)}).some((h) => h.key === ${J(second)} && h.name === 'Nadia' && !h.open)`, 10_000);
      assert.notEqual(await app.run(`document.activeElement?.dataset?.key ?? null`), second, "not answered yet");
      await app.run(`__say()`);
      await sleep(500);
      assert.deepEqual(await app.run(`[__unseen, document.activeElement?.dataset?.key ?? null]`), [[], second]);
      await app.run(`[...document.querySelectorAll('.u-toast-item:not([data-leaving])')].filter((x) => x.textContent.includes('Name saved'))[0].querySelectorAll('button').forEach((b) => b.textContent.trim() === 'Undo' && b.click())`);
      await app.until(`(${headers(chat)}).some((h) => h.key === ${J(second)} && h.button === 'Name Someone')`, 10_000);

      step("named elsewhere while their field is open: it goes with its header, and Undo gives back the name's button, not the field");
      await press(app, trigger(second));
      await app.until(focusIn(field(second)), 5_000);
      await type(app, "Half a name");
      if (which === "channel") {
        // From People beside the chat, with its own Undo (the newest toast is the first).
        const li = `.ccpeople li:nth-child(${people(app, gym).findIndex((m) => m.address === "7123456704") + 1})`;
        await app.run(`(document.querySelector(${J(`${li} button`)}).click(), true)`);
        await app.until(focusIn(".ccpeople .ccrn input"), 5_000);
        assert.deepEqual(await openFields(app, chat), [second], "still open beside it");
        await type(app, "Nadia");
        await key(app, "Enter");
      } else cmd(app.hub, "assistant.contact.update", { contact: gym, member_names: [{ channel: "Telegram", address: "7123456704", kind: "user_id", name: "Nadia" }] });
      await app.until(`(${headers(chat)}).some((h) => h.key === ${J(second)} && h.name === 'Nadia')`, 10_000);
      await sleep(200);
      if (which === "channel") {
        await app.until(toastSays("Name saved"), 5_000);
        await app.run(`[...document.querySelectorAll('.u-toast-item:not([data-leaving])')].filter((x) => x.textContent.includes('Name saved'))[0].querySelectorAll('button').forEach((b) => b.textContent.trim() === 'Undo' && b.click())`);
      } else cmd(app.hub, "assistant.audit.undo", { entry: rows(app.hub, "audit_entry").sort((a, b) => b.at - a.at)[0].id });
      await app.until(`(${headers(chat)}).some((h) => h.key === ${J(second)} && h.name === 'Someone' && h.button === 'Name Someone')`, 10_000);
      await sleep(200);
      assert.deepEqual(await openFields(app, chat), []);

      step("the chat left while a name is being saved: a refusal is still said");
      await press(app, trigger(second));
      await app.until(focusIn(field(second)), 5_000);
      await type(app, "Nadia");
      await app.run(`(() => { window.__answer = () => new Promise((ok) => (window.__say = ok)); return true; })()`);
      await key(app, "Enter");
      await app.until(`document.querySelector('.sn-e')?.getAttribute('aria-busy') === 'true'`, 5_000);
      if (which === "approved") await app.run(`[...document.querySelectorAll('.asx .adp .aviewh [data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === 'Settings').click()`);
      else await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
      await app.until(`document.querySelectorAll(${J(chat.run)}).length === 0`, 10_000);
      assert.equal(await app.run(toastSays(REFUSAL)), false);
      await app.run(`(() => { __say({ ok: false, reason: ${J(REFUSAL)} }); window.__answer = null; return true; })()`);
      await app.until(toastSays(REFUSAL), 5_000);
      await chat.open(app, gym, REST.length);
      assert.deepEqual(await openFields(app, chat), []);

      if (which === "channel") {
        step("at the chat's foot: a name opened and let go of, and it still follows what comes in");
        const FOOT = `(() => { const t = document.querySelector('.s10k .trx'); return Math.round(t.scrollHeight - t.scrollTop - t.clientHeight); })()`;
        await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 500, deviceScaleFactor: 0, mobile: false });
        await app.until(`(() => { const t = document.querySelector('.s10k .trx'); return t.scrollHeight > t.clientHeight + 100; })()`, 5_000);
        await app.run(`(() => { const t = document.querySelector('.s10k .trx'); t.scrollTop = t.scrollHeight; return true; })()`);
        await sleep(200);
        await saidOne(app, gym, "7123456704", "On my way");
        await app.until(`(${headers(chat)}).length === ${REST.length + 1}`, 15_000);
        await sleep(200);
        const last = (await app.run(headers(chat))).at(-1).key;
        await app.run(`document.querySelector(${J(trigger(last))}).click()`);
        await app.until(focusIn(field(last)), 5_000);
        await key(app, "Escape");
        await app.until(focusIn(trigger(last)), 5_000);
        await sleep(200);
        assert.ok((await app.run(FOOT)) <= 2, "at its foot");
        for (const n of [1, 2, 3]) await saidOne(app, gym, "7123456703", `See you all there, ${n}`);
        await app.until(`document.querySelector('.s10k .trx').textContent.includes('See you all there, 3')`, 15_000);
        await sleep(400);
        assert.ok((await app.run(FOOT)) <= 2, `still at its foot: ${await app.run(FOOT)}px off`);

        step("a long message comes in while a name is being typed at the foot: closed, the chat is back there, and follows the next");
        const open = async () => {
          await app.run(`document.querySelector(${J(trigger(last))}).click()`);
          await app.until(focusIn(field(last)), 5_000);
          await sleep(200);
        };
        const close = async () => {
          await key(app, "Escape");
          await app.until(focusIn(trigger(last)), 5_000);
          await sleep(300);
        };
        const comes = async (text) => {
          await saidOne(app, gym, "7123456703", text);
          await app.until(`document.querySelector('.s10k .trx').textContent.includes(${J(text)})`, 15_000);
          await sleep(300);
        };
        await open();
        await comes(`Before you come: ${"bring a towel, a lock for the locker and shoes that have not been outside. ".repeat(6)}See you`);
        const under = await app.run(FOOT);
        assert.ok(under > 96, `more than the two lines a field leaves: ${under}px`);
        await close();
        assert.ok((await app.run(FOOT)) <= 2, `closed, at its foot: ${await app.run(FOOT)}px off`);
        await comes("And the next one");
        assert.ok((await app.run(FOOT)) <= 2, `it follows: ${await app.run(FOOT)}px off`);

        step("scrolled up a little by hand meanwhile: closed, the chat stays where it was scrolled to");
        await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 700, deviceScaleFactor: 0, mobile: false });
        await sleep(300);
        await app.run(`(() => { const t = document.querySelector('.s10k .trx'); t.scrollTop = t.scrollHeight; return true; })()`);
        await sleep(200);
        await app.run(`document.querySelector(${J(trigger(last))}).click()`);
        await app.until(`!!document.querySelector(${J(field(last))})`, 5_000);
        await sleep(200);
        const at = await app.run(`(() => { const r = document.querySelector('.s10k .trx').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", ...at, deltaX: 0, deltaY: -85 });
        await sleep(400);
        const off = await app.run(FOOT);
        await key(app, "Escape");
        await app.until(`!document.querySelector('.sn-e')`, 5_000);
        await sleep(300);
        const kept = await app.run(FOOT);
        assert.ok(off >= 60 && kept > 48 && kept <= 96, `where the wheel left it, within what a field alone would leave: ${J({ off, kept })}`);
        await hover(app, null);

        step("Find goes to a message meanwhile: closed, the chat stays there, however much came in");
        await app.run(`(() => { const t = document.querySelector('.s10k .trx'); t.scrollTop = t.scrollHeight; return true; })()`);
        await sleep(200);
        await open();
        const long = (end) => `${"Bring a towel, a lock for the locker and shoes that have not been outside. ".repeat(40)}${end}`;
        // A screen of words on either side of it: the jump lands far from the field and from the foot.
        await comes(long("First of three"));
        await comes("The locker code is zebra");
        await comes(long("Second of three"));
        await app.run(`(document.querySelector('.s10k .cctools .tf-open').click(), true)`);
        await app.until(focusIn(".tf-in"), 5_000);
        await type(app, "zebra");
        await app.until(`/\\d/.test(document.querySelector('.s10k .tf-n')?.textContent ?? '')`, 15_000);
        const zebra = `(() => { const t = document.querySelector('.s10k .trx').getBoundingClientRect(); const b = [...document.querySelectorAll('.s10k .trx .bu')].find((e) => e.textContent.includes('zebra')).getBoundingClientRect(); return b.top >= t.top && b.bottom <= t.bottom; })()`;
        await app.until(zebra, 5_000);
        await sleep(600);
        await comes(long("Third of three"));
        const found = await app.run(FOOT);
        assert.ok(found > 200, `well short of the foot: ${found}px`);
        assert.deepEqual(await openFields(app, chat), [last]);
        await app.run(`(document.querySelector(${J(inRun(chat, last, ".sn-x"))}).click(), true)`);
        await app.until(`!document.querySelector('.sn-e')`, 5_000);
        await sleep(300);
        const stays = await app.run(FOOT);
        assert.ok(Math.abs(stays - found) <= 2 && (await app.run(zebra)), `where Find left it: ${J({ found, stays })}`);
        await app.run(`(document.querySelector('.s10k .tf-b[aria-label="Close Find"]').click(), true)`);
        await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
      }

      step("another chat and back: nothing left open");
      await press(app, trigger(second));
      await app.until(focusIn(field(second)), 5_000);
      await type(app, "Half a na");
      cmd(app.hub, "contact.add", { name: "Book club", addresses: [{ channel: "Telegram", address: "-100888", kind: "group_id" }] });
      const club = rows(app.hub, "contact").find((c) => c.name === "Book club").id;
      cmd(app.hub, "assistant.contact.set_tier", { contact: club, access: { tier: "trusted" } });
      const other = which === "approved" ? { kind: "assistant", tab: "approved", sel: club } : { kind: "chat", channel: "Telegram", contact: club };
      await app.run(`__pill.go({ project: null, screen: ${J(other)} })`);
      await app.until(`!document.querySelector('.sn-e') && document.querySelectorAll(${J(chat.run)}).length === 0`, 10_000);
      await chat.open(app, gym, REST.length);
      await sleep(200);
      assert.deepEqual(await openFields(app, chat), []);
      assert.doesNotMatch(await app.run(words), SENDER_IDS);

      if (which === "channel") {
        step("someone saved in the contacts reads as a name given here does");
        cmd(app.hub, "contact.add", { name: "Dana", addresses: [{ channel: "Telegram", address: "7123456705", kind: "user_id" }] });
        await saidOne(app, gym, "7123456705", "Is the pool open?");
        await app.until(`(${headers(chat)}).at(-1).name === 'Dana'`, 15_000);
        const by = await app.run(`(() => { const of = (n) => { const b = [...document.querySelectorAll('.s10k .rn>.by')].filter((e) => e.querySelector('[aria-hidden]')?.textContent.trim() === n).at(-1); const s = getComputedStyle(b); return { named: b.classList.contains('named'), weight: s.fontWeight, color: s.color, button: !!b.querySelector('.sn-b') }; }; return { contact: of('Dana'), given: of('Coach') }; })()`);
        assert.deepEqual([by.contact.named, by.contact.weight, by.contact.button], [true, "600", false], J(by));
        assert.deepEqual(by.contact, by.given);
        assert.doesNotMatch(await app.run(words), SENDER_IDS);
      }
    } finally {
      await app.close();
    }
  });
}

/** How a header's button or field is drawn, and what a finger reaches. */
const LOOK = (root) => `(() => {
  const lum = (c) => { const m = c.match(/[\\d.]+/g).map(Number); const [r, g, b] = (c.startsWith('color(') ? m.slice(0, 3) : m.slice(0, 3).map((v) => v / 255)).map((v) => v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
  const clear = (c) => c === 'transparent' || /, 0\\)$/.test(c) || /\\/ 0\\)$/.test(c);
  const ground = (e) => { while (e && clear(getComputedStyle(e).backgroundColor)) e = e.parentElement; return e ? getComputedStyle(e).backgroundColor : 'rgb(0, 0, 0)'; };
  const ratio = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p); return Math.round((x + 0.05) / (y + 0.05) * 100) / 100; };
  const root = document.querySelector(${J(root)});
  const out = {};
  for (const [name, sel] of [['button', '.sn-b'], ['field', '.sn-in'], ['save', '.sn-s'], ['cancel', '.sn-x']]) {
    const e = root.querySelector(sel); if (!e) continue;
    const s = getComputedStyle(e), r = e.getBoundingClientRect();
    const [x, y] = [r.left + r.width / 2, r.top + r.height / 2];
    const on = (px, py) => { const h = document.elementFromPoint(px, py); return !!h && (h === e || e.contains(h)); };
    // A finger's part is drawn inside its 44px by a border no one sees, its ground clipped to what is left.
    const inside = s.backgroundClip === 'padding-box' ? parseFloat(s.borderTopWidth) + parseFloat(s.borderBottomWidth) : 0;
    out[name] = { border: s.borderLeftWidth === '0px' && (s.borderTopWidth === '0px' || clear(s.borderTopColor)) ? 'none' : s.border, drawn: Math.round(r.height - inside), shadow: s.boxShadow, outline: s.outlineStyle, round: parseFloat(s.borderTopLeftRadius) >= (r.height - inside) / 2, size: s.fontSize, weight: s.fontWeight, h: Math.round(r.height), w: Math.round(r.width), left: r.left, right: r.right, reach: on(x, y - 21) && on(x, y + 21) && on(x - Math.min(21, r.width / 2 - 1), y) && on(x + Math.min(21, r.width / 2 - 1), y), text: ratio(s.color, ground(e)), step: ratio(ground(e), ground(e.parentElement)) };
  }
  const bubble = root.querySelector('.abub, .bu');
  const field = root.querySelector('.sn-in');
  if (field) {
    out.field.off = ratio(getComputedStyle(field).backgroundColor, getComputedStyle(bubble).backgroundColor);
    out.field.hint = ratio(getComputedStyle(field, '::placeholder').color, getComputedStyle(field).backgroundColor);
  }
  const time = root.querySelector(':scope>.atmh>time, :scope>.chts');
  out.time = time ? { seen: time.getClientRects().length > 0 && getComputedStyle(time).visibility === 'visible' && getComputedStyle(time).opacity !== '0' } : null;
  // How far the bubble stands under what is over the run: what opening the field moves.
  out.under = Math.round(bubble.getBoundingClientRect().top - root.previousElementSibling.getBoundingClientRect().bottom);
  return out;
})()`;
const NARROW = (chat) => `(() => { const s = document.querySelector(${J(chat.scroller)}); return [document.documentElement.scrollWidth - innerWidth, s.scrollWidth - s.clientWidth]; })()`;

test("how it is drawn: quiet capsules with no line round them, 44px to a finger, the lines where they were, nothing past a small phone's edge", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const gym = await seedSenders(app);
    await saidLater(app, gym);
    const widths = [];
    for (const f of FRAMES) {
      for (const mode of ["ink", "paper"]) {
        for (const which of ["approved", "channel"]) {
          const at = `${which} ${f.name} ${mode}`;
          step(at);
          const chat = CHATS[which];
          await frame(app, f, mode);
          await chat.open(app, gym, REST.length);
          const all = await app.run(headers(chat));
          const second = all[2].key;
          const root = `${chat.run}[data-key="${second}"]`;
          await app.run(`document.querySelector(${J(root)}).scrollIntoView({ block: 'center' })`);
          await sleep(150);
          const { button, under } = await app.run(LOOK(root));
          assert.deepEqual([button.border, button.shadow, button.outline, button.round], ["none", "none", "none", true], `${at}: ${J(button)}`);
          assert.ok(button.text >= 4.5, `${at}: Someone reads: ${J(button)}`);
          assert.ok(await app.run(`[...document.querySelectorAll(${J(`${chat.run} .sn-b>b`)})].every((b) => b.scrollWidth <= b.clientWidth)`), `${at}: no short name is cut`);
          if (f.finger) assert.ok(button.reach, `${at}: 44px to a finger: ${J(button)}`);
          // The name nobody gave is quieter than one somebody did, and the header is no taller for its button.
          const heads = await app.run(`(() => { const of = (k) => { const h = document.querySelector('${chat.run}[data-key="' + k + '"]>${chat.head}'); const b = h.querySelector('b') ?? h; return { h: Math.round(h.getBoundingClientRect().height * 10) / 10, color: getComputedStyle(b).color, weight: getComputedStyle(b).fontWeight, x: Math.round((h.querySelector('b') ?? h.querySelector('[aria-hidden]')).getBoundingClientRect().left) }; }; return [of(${J(second)}), of(${J(all[3].key)}), of(${J(all[0].key)})]; })()`);
          assert.equal(heads[0].h, heads[1].h, `${at}: as tall as a name's header: ${J(heads)}`);
          assert.equal(heads[0].x, heads[1].x, `${at}: on a name's edge: ${J(heads)}`);
          assert.notEqual(heads[0].color, heads[1].color, `${at}: quieter than a name`);
          assert.deepEqual(heads.map((h) => h.weight), ["500", "600", "600"], `${at}: Someone, a name given, one they gave themselves`);
          assert.equal(heads[2].color, heads[0].color, `${at}: a name they gave themselves is not vouched for`);
          const pencil = `getComputedStyle(document.querySelector(${J(`${root} .sn-b>.ic`)})).opacity`;
          assert.equal(await app.run(pencil), f.finger ? "1" : "0", `${at}: the pencil at rest`);
          if (!f.finger) {
            // A mouse on the name: the pencil comes, and nothing moves for it.
            assert.equal(await app.run(`matchMedia('(hover: hover) and (pointer: fine)').matches`), true, `${at}: a mouse that hovers`);
            const place = `(() => { const r = (e) => { const b = e.getBoundingClientRect(); return [b.left, b.top, b.width, b.height].map((v) => Math.round(v * 10) / 10); }; const root = document.querySelector(${J(root)}); const n = root.querySelector('.sn-b>b').getBoundingClientRect(); return { run: r(root), head: r(root.querySelector(${J(`:scope>${chat.head}`)})), bubble: r(root.querySelector('.abub, .bu')), name: [n.left, n.top].map((v) => Math.round(v * 10) / 10) }; })()`;
            const gap = `(() => { const t = document.querySelector(${J(root)}).querySelector(':scope>.atmh>time'); return t && Math.round(t.getBoundingClientRect().left - document.querySelector(${J(`${root} .sn-b>b`)}).getBoundingClientRect().right); })()`;
            const before = await app.run(place);
            if (which === "approved") assert.equal(await app.run(gap), 8, `${at}: no hole before the time`);
            await hover(app, `${root} .sn-b>b`);
            await app.until(`${pencil} === '1'`, 5_000);
            await sleep(150);
            assert.deepEqual(await app.run(place), before, `${at}: nothing moves on hover`);
            assert.equal(await app.run(`document.querySelector(${J(`${root} .sn-b`)}).matches(':hover')`), true);
            if (which === "approved") assert.equal(await app.run(`getComputedStyle(document.querySelector(${J(`${root}>.atmh>time`)})).visibility`), "hidden", `${at}: the pencil in the time's place`);
            const clear = await app.run(`(() => { const root = document.querySelector(${J(root)}); return Math.round((root.querySelector('.abub, .bu').getBoundingClientRect().top - root.querySelector('.sn-b').getBoundingClientRect().bottom) * 10) / 10; })()`);
            assert.ok(clear >= 2, `${at}: its ground clear of the bubble: ${clear}px`);
            await hover(app, null);
            await app.until(`${pencil} === '0'`, 5_000);
          }
          if (which === "channel") {
            const gaps = await app.run(`[...document.querySelectorAll('.s10k .cccol>.rn+.rn:not([data-cont])')].map((r) => Math.round(r.getBoundingClientRect().top - r.previousElementSibling.getBoundingClientRect().bottom))`);
            const want = (await app.run(`matchMedia('(any-hover: hover)').matches`)) ? 18 : 14;
            assert.ok(gaps.length >= 6 && gaps.every((g) => g === want), `${at}: ${want}px over each name: ${J(gaps)}`);
          }
          await press(app, `${root} .sn-b`);
          await app.until(focusIn(`${root} input.sn-in`), 5_000);
          await sleep(200);
          const empty = await app.run(LOOK(root));
          assert.ok(empty.save.text >= 4.5, `${at}: Save reads while it is off: ${J(empty.save)}`);
          assert.ok(empty.field.hint >= 4.5, `${at}: the field's hint reads: ${J(empty.field)}`);
          assert.ok(empty.field.off >= 1.08, `${at}: the field is not another bubble: ${J(empty.field)}`);
          if (which === "approved" || !f.finger) assert.equal(empty.time?.seen, false, `${at}: no time while they are named`);
          if (!f.finger) assert.ok(empty.under - under <= 12, `${at}: opens by 12px at most: ${under} to ${empty.under}`);
          widths.push([at, empty.field.w]);
          const hint = (dir) => app.run(`(() => { document.documentElement.dir = ${J(dir)}; const a = getComputedStyle(document.querySelector(${J(`${root} input.sn-in`)})).textAlign; document.documentElement.removeAttribute('dir'); return a; })()`);
          assert.deepEqual([await hint("ltr"), await hint("rtl")], ["left", "right"], `${at}: the hint starts where the page's lines do`);
          await type(app, "Nadia from the climbing wall on Tuesdays");
          await sleep(150);
          const look = await app.run(LOOK(root));
          for (const part of ["field", "save", "cancel"]) {
            assert.deepEqual([look[part].border, look[part].shadow, look[part].outline, look[part].round], ["none", "none", "none", true], `${at} ${part}: ${J(look[part])}`);
            assert.ok(look[part].left >= 0 && look[part].right <= f.width, `${at} ${part}: on the screen: ${J(look[part])}`);
            assert.ok(look[part].text >= 4.5, `${at} ${part} reads: ${J(look[part])}`);
            if (f.finger) assert.ok(look[part].h >= 44 && look[part].w >= 44, `${at} ${part}: 44px: ${J(look[part])}`);
          }
          if (f.finger) assert.deepEqual([look.field.drawn, look.save.drawn], [36, 36], `${at}: drawn 36px in their 44: ${J(look)}`);
          assert.deepEqual([look.field.size, look.field.weight], ["13px", "600"], `${at}: typed as a name is drawn: ${J(look.field)}`);
          assert.ok(look.field.step >= 1.08, `${at}: the field steps off what it is on: ${J(look.field)}`);
          assert.ok(look.field.text >= 10, `${at}: a name typed is in the first text colour: ${J(look.field)}`);
          assert.ok(look.field.w >= 120, `${at}: room to type: ${J(look.field)}`);
          assert.ok((await app.run(NARROW(chat))).every((n) => n <= 1), `${at}: nothing runs past the edge`);
          await key(app, "Escape");
          await app.until(`!document.querySelector('.sn-e')`, 5_000);
          if (f.finger) {
            await tap(app, `${root} .sn-b`);
            await app.until(focusIn(`${root} input.sn-in`), 5_000);
            await tap(app, `${root} .sn-x`, { still: true });
            await app.until(focusIn(`${root} .sn-b`), 5_000);
            assert.match(await app.run(`getComputedStyle(document.activeElement).backgroundColor`), /, 0\)$/, `${at}: no capsule left lit after a tap on Cancel`);
          }
        }
        const [a, b] = widths.slice(-2);
        assert.equal(a[1], b[1], `one width in both chats: ${J([a, b])}`);
      }
    }
  } finally {
    await app.close();
  }
});

test("a request from an address with no name: a phone says the whole of it over the choices; a wide screen says it once", async (t) => {
  const EMAIL = "notifications-long-alias@sub.company-domain.example.com";
  const REQUEST = `arq_01JDAS${"12".padStart(20, "0")}`;
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    for (const f of FRAMES) {
      for (const mode of ["ink", "paper"]) {
        const at = `${f.name} ${mode}`;
        await frame(app, f, mode);
        await app.run(`__pill.assistant.fixture({ longEmail: true, opaque: true })`);
        const go = (sel) => app.run(`__pill.go({ project: null, screen: ${J({ kind: "assistant", tab: "requests", sel })} })`);
        await go(REQUEST);
        await app.until(`document.querySelector('.asx .adp>.adh h2')?.textContent === ${J(EMAIL)}`, 15_000);
        const phone = f.width <= 600;
        assert.equal(await app.run(`document.querySelector('.asx').classList.contains('aphn')`), phone, `${at}: its own layout`);
        const said = await app.run(`(() => {
          const meta = document.querySelector('.asx .adp>.adh .ameta');
          const span = [...meta.children].find((e) => e.textContent.trim() === ${J(EMAIL)});
          const act = document.querySelector('.asx [data-act=approve]')?.getBoundingClientRect() ?? null;
          const pane = document.querySelector('.asx .adp');
          const box = span && (() => { const r = document.createRange(); r.selectNodeContents(span); const b = [...r.getClientRects()]; return { left: Math.min(...b.map((x) => x.left)), right: Math.max(...b.map((x) => x.right)), top: Math.min(...b.map((x) => x.top)), bottom: Math.max(...b.map((x) => x.bottom)) }; })();
          const seen = box && document.elementFromPoint((box.left + box.right) / 2, box.bottom - 4);
          const lum = (c) => { const [r, g, b] = c.match(/[\\d.]+/g).slice(0, 3).map((v) => (v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
          const [hi, lo] = span ? [lum(getComputedStyle(span).color), lum(getComputedStyle(document.body).backgroundColor)].sort((a, b) => b - a) : [0, 0];
          return { first: meta.firstElementChild.textContent.trim(), read: Math.round((hi + 0.05) / (lo + 0.05) * 10) / 10, times: [...meta.children].filter((e) => e.textContent.includes('@')).length, box, approve: act && act.top, hit: !!seen && meta.contains(seen), over: [document.documentElement.scrollWidth - innerWidth, pane.scrollWidth - pane.clientWidth] };
        })()`);
        assert.ok(said.over.every((n) => n <= 1), `${at}: nothing runs past the edge: ${J(said)}`);
        if (phone) {
          assert.equal(said.times, 1, `${at}: the address is said: ${J(said)}`);
          assert.equal(said.first, EMAIL, `${at}: the address first: ${J(said)}`);
          assert.ok(said.read >= 10, `${at}: in the first text colour: ${J(said)}`);
          assert.ok(said.hit && said.box.left >= 0 && said.box.right <= f.width && said.approve !== null && said.box.bottom <= said.approve, `${at}: the whole of it, over Approve: ${J(said)}`);
          // A short number is whole in the bar: not said again under it.
          await go(`arq_01JDAS${"1".padStart(20, "0")}`);
          await app.until(`document.querySelector('.asx .adp>.adh h2')?.textContent === '+44 7700 900418'`, 10_000);
          assert.deepEqual(await app.run(`[document.querySelector('.asx .adp>.adh .ameta').textContent.includes('7700'), (() => { const t = document.querySelector('.asx .amh .amt'); return t.textContent.trim() + (t.firstElementChild.scrollWidth > t.firstElementChild.clientWidth ? ' cut' : ''); })()]`), [false, "+44 7700 900418"], `${at}: a short number once`);
          // One known only by a provider's own id says none of it.
          await go(`arq_01JDAS${"10".padStart(20, "0")}`);
          await app.until(`document.querySelector('.asx .adp>.adh h2') && document.querySelector('.asx .adp>.adh h2').textContent !== ${J(EMAIL)}`, 10_000);
          assert.doesNotMatch(await app.run(words), /7123456789/, `${at}: no provider's id`);
        } else assert.equal(said.times, 0, `${at}: the heading says it already: ${J(said)}`);
      }
    }
  } finally {
    await app.close();
  }
});

test("a phone's keys: the field stays in the chat's sight as they come up, with no slide and in small steps; closed over them, by Cancel or Save, the chat follows what comes in once they go", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  const VV = 508;
  try {
    const gym = await seedSenders(app);
    await saidLater(app, gym);
    // Long enough that the first header on the screen, at the chat's foot, is a keyboard's height from it.
    for (const n of [1, 2, 3, 4]) await saidOne(app, gym, n % 2 ? "7123456704" : "7123456702", `Message ${n}`);
    const chat = CHATS.channel;
    const phone = FRAMES.find((f) => f.name === "phone");
    for (const how of ["less motion", "small steps", "less motion, a message meanwhile"]) {
      step(how);
      const steps = how === "small steps";
      const meanwhile = how.endsWith("a message meanwhile");
      await app.send("Emulation.setEmulatedMedia", { features: steps ? [] : [{ name: "prefers-reduced-motion", value: "reduce" }] });
      const close = steps ? "Save" : "Cancel";
      // Save: a screen 16px shorter, for a header cut by the chat's top. The field's 16px of room and the height it gives
      // back then leave the chat more than the 48px from its foot that still count as there.
      await frame(app, close === "Save" ? { ...phone, height: phone.height - 16 } : phone, "ink");
      await chat.open(app, gym, REST.length + 4);
      await sleep(400);
      const at = await app.run(`(() => { const t = document.querySelector('.s10k .trx'); const box = t.getBoundingClientRect(); const b = [...t.querySelectorAll('.sn-b')].find((e) => e.getBoundingClientRect().${close === "Save" ? "bottom" : "top"} > box.top + 4); return { foot: Math.round(t.scrollHeight - t.scrollTop - t.clientHeight), key: b.closest('.rn').dataset.key, top: Math.round(b.getBoundingClientRect().top - box.top), down: Math.round(box.bottom - b.getBoundingClientRect().bottom) }; })()`);
      assert.ok(at.foot <= 2, `the chat opens at its foot: ${J(at)}`);
      assert.ok(at.down > 844 - VV, `a header the keys would leave above the screen: ${J(at)}`);
      const field = inRun(chat, at.key, "input.sn-in");
      await tap(app, inRun(chat, at.key, ".sn-b"), { still: true });
      await app.until(focusIn(field), 5_000);
      for (const h of steps ? [810, 776, 742, 708, 674, 640, 606, 572, 538, VV] : [VV]) await app.run(`(${keyboardUp(h)}, new Promise((r) => requestAnimationFrame(() => r(true))))`);
      await app.until(`document.documentElement.style.getPropertyValue('--app-h') === '${VV}px'`, 5_000);
      await sleep(900);
      const seen = await app.run(`(() => { const t = document.querySelector('.s10k .trx').getBoundingClientRect(); const i = document.querySelector(${J(field)}).getBoundingClientRect(); return { trx: [Math.round(t.top), Math.round(t.bottom)], field: [Math.round(i.top), Math.round(i.bottom)] }; })()`);
      assert.ok(seen.trx[1] <= VV && seen.field[0] >= seen.trx[0] && seen.field[1] <= seen.trx[1], `${how}: the field in sight over the keys: ${J(seen)}`);
      if (meanwhile) {
        await saidOne(app, gym, "7123456703", "While a name is typed");
        await app.until(`document.querySelector('.s10k .trx').textContent.includes('While a name is typed')`, 15_000);
        await sleep(300);
      }
      // Closed over the keys, the chat a keyboard's height short of its foot; the keys go, and it is there with no scroll.
      const FOOT = `(() => { const t = document.querySelector('.s10k .trx'); return Math.round(t.scrollHeight - t.scrollTop - t.clientHeight); })()`;
      if (close === "Save") {
        // Refused first: the line that says why comes and goes under the field too.
        assert.ok(at.top < -4, `a header cut by the chat's top: ${J(at)}`);
        await app.run(WATCH);
        await app.run(refuseNext);
        await type(app, "Nadia");
        await tap(app, inRun(chat, at.key, ".sn-s"), { still: true });
        await app.until(`!!document.querySelector('.sn-why')?.textContent`, 10_000);
        await sleep(200);
        // Pressed again by a finger that rolls: a touch that moved, over a chat that did not, is no scroll by hand.
        await app.run(`document.querySelector(${J(inRun(chat, at.key, ".sn-s"))}).dispatchEvent(new Event('touchmove', { bubbles: true }))`);
      }
      await tap(app, inRun(chat, at.key, close === "Save" ? ".sn-s" : ".sn-x"), { still: true });
      await app.until(`!document.querySelector('.sn-e')`, 10_000);
      await sleep(200);
      const short = await app.run(FOOT);
      assert.ok(short > 100, `${close}: closed with the keys up, short of the foot: ${short}px`);
      await app.run(keyboardDown);
      await app.until(`!document.documentElement.style.getPropertyValue('--app-h')`, 5_000);
      await sleep(400);
      const down = await app.run(FOOT);
      assert.ok(down <= 2, `${close}: at its foot once the keys are down: ${down}px off it`);
      const after = `After ${close}, ${how}`;
      await saidOne(app, gym, "7123456703", after);
      await app.until(`document.querySelector('.s10k .trx').textContent.includes(${J(after)})`, 15_000);
      await sleep(400);
      const off = await app.run(FOOT);
      assert.ok(off <= 2, `${close}: the chat follows what comes in: ${off}px off its foot`);
    }
  } finally {
    await app.close();
  }
});

// A chat longer than either screen reads at a time (200 of a thread's pieces), whose every page starts inside a run of
// the first Someone, with the second Someone's run right after it.
const SOMEONE_A = "7123456702";
const SOMEONE_B = "7123456704";
const LONG = (() => {
  const others = (n, what) => Array.from({ length: n }, (_, i) => [i % 2 ? "7123456703" : "7123456701", `${what} ${i + 1}`]);
  const straddle = (what) => [...Array.from({ length: 10 }, (_, i) => [SOMEONE_A, `${what} ${i + 1}`]), [SOMEONE_B, `${what}, and mine`]];
  // From the newest back, with the marks of the turns they are written in (`saidMany`, about five a page): 200 pieces
  // end inside "Second", 200 more inside "First".
  return [...others(30, "Oldest"), ...straddle("First"), ...others(185, "Middle"), ...straddle("Second"), ...others(190, "Newest")];
})();
/** The field being typed in: what it holds, the caret, whether it has the focus, its run, and how far under the scroller's top it stands. */
const TYPING = (chat) => `(() => { const i = document.querySelectorAll(${J(`${chat.scroller} input.sn-in`)}); if (i.length !== 1) return { open: i.length }; const e = i[0]; return { open: 1, value: e.value, caret: [e.selectionStart, e.selectionEnd], focus: document.activeElement === e, key: e.closest('[data-key]').dataset.key, top: e.getBoundingClientRect().top - document.querySelector(${J(chat.scroller)}).getBoundingClientRect().top }; })()`;
const caretAt = (n) => `(document.activeElement.setSelectionRange(${n}, ${n}), true)`;
const said = (chat, text) => `[...document.querySelectorAll(${J(`${chat.scroller} :is(.bu,.abub)`)})].some((b) => b.textContent.trim() === ${J(text)})`;
/** The key of the run that holds these words, whose header is a button. */
const keyWith = (chat, text) => `[...document.querySelectorAll(${J(chat.run)})].find((r) => r.querySelector('.sn-b') && [...r.querySelectorAll('.bu,.abub')].some((b) => b.textContent.trim() === ${J(text)}))?.dataset.key ?? null`;

test("channel: older messages landing above a name being typed, or joining its run, leave its field, its words, its caret and the focus where they were", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  const chat = CHATS.channel;
  try {
    const gym = await seedSenders(app);
    await saidMany(app, gym, LONG);
    // Each page of older messages held back until it is let go (`__let`).
    await app.run(`(() => { const p = __pill.the(); const watch = p.watchThread.bind(p); window.__held = []; p.watchThread = (...a) => { const w = watch(...a); const more = w.more.bind(w); w.more = (n) => void __held.push(() => more(n)); return w; }; window.__let = () => { const all = __held.splice(0); all.forEach((f) => f()); return all.length; }; return true; })()`);
    await chat.open(app, gym, 50);
    await app.until(said(chat, "Newest 190"), 15_000);
    await sleep(400);
    const top = async () => {
      await app.run(`(document.querySelector('.s10k .trx').scrollTop = 0, true)`);
      await app.until(`__held.length > 0`, 10_000);
      await sleep(200);
    };
    const open = async (k) => {
      // Where it is: never brought to the middle, as `press` does.
      await app.run(`(document.querySelector(${J(inRun(chat, k, ".sn-b"))}).click(), true)`);
      await app.until(focusIn(inRun(chat, k, "input.sn-in")), 5_000);
      await type(app, "Nadia");
      await app.run(caretAt(2));
      await sleep(200);
      return app.run(TYPING(chat));
    };
    /** The page held back let go: its messages over what was shown, up to `first`. */
    const older = async (first) => {
      const h = await app.run(`document.querySelector('.s10k .trx').scrollHeight`);
      assert.ok((await app.run(`__let()`)) > 0);
      await app.until(said(chat, first), 15_000);
      await sleep(500);
      assert.ok((await app.run(`document.querySelector('.s10k .trx').scrollHeight`)) > h + 2_000, "a page of them");
    };

    step("older ones above: the field moves 1px at most");
    await top();
    assert.equal(await app.run(said(chat, "Second 1")), false, "the page starts inside the run");
    const mine = await app.run(keyWith(chat, "Second, and mine"));
    let was = await open(mine);
    await older("Second 1");
    let now = await app.run(TYPING(chat));
    assert.ok(Math.abs(now.top - was.top) <= 1, `the field stays put: ${J({ was, now })}`);
    assert.deepEqual({ ...now, top: 0 }, { open: 1, value: "Nadia", caret: [2, 2], focus: true, key: mine, top: 0 });
    await key(app, "Escape");
    await app.until(`!document.querySelector('.sn-e')`, 5_000);

    step("a name at the very top of the chat: its field is whole on screen");
    await app.run(`(() => { const t = document.querySelector('.s10k .trx'); t.scrollTop += document.querySelector(${J(inRun(chat, mine, ".sn-b"))}).getBoundingClientRect().top - t.getBoundingClientRect().top; return true; })()`);
    await sleep(200);
    now = await open(mine);
    assert.ok(now.top >= -0.5 && now.top <= 24, `not cut by the top: ${J(now)}`);
    await key(app, "Escape");
    await app.until(`!document.querySelector('.sn-e')`, 5_000);

    step("older ones that join its own run: the same field, over all of it");
    await top();
    const half = await app.run(`[...document.querySelectorAll('.s10k .rn')][0].dataset.key`);
    was = await open(half);
    assert.equal(was.key, half);
    await older("First 1");
    now = await app.run(TYPING(chat));
    assert.ok(Math.abs(now.top - was.top) <= 1, `the field stays put: ${J({ was, now })}`);
    assert.deepEqual({ ...now, key: "", top: 0 }, { open: 1, value: "Nadia", caret: [2, 2], focus: true, key: "", top: 0 });
    assert.notEqual(now.key, half, "under another key");
    assert.equal(await app.run(`[...document.querySelector(${J(`${chat.run}[data-key="${now.key}"]`)}).querySelectorAll('.bu')].map((b) => b.textContent.trim()).join()`), Array.from({ length: 10 }, (_, i) => `First ${i + 1}`).join());

    step("saved from there: all of theirs take the name, and the focus stays on the run");
    await key(app, "Enter");
    await app.until(`!document.querySelector('.sn-e') && (${headers(chat)}).some((h) => h.key === ${J(now.key)} && h.name === 'Nadia')`, 10_000);
    assert.equal(nameOf(app, gym, SOMEONE_A), "Nadia");
    await app.until(`document.activeElement?.dataset?.key === ${J(now.key)}`, 5_000);
  } finally {
    await app.close();
  }
});

test("approved: the chat shows what comes in while a name is being typed, and earlier ones as they are read, with the field, its words, its caret and the focus as they were", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  const chat = CHATS.approved;
  try {
    const gym = await seedSenders(app);
    await saidMany(app, gym, LONG);
    await chat.open(app, gym, 50);
    await app.until(said(chat, "Newest 190"), 15_000);
    const count = () => app.run(`document.querySelectorAll('.asx .athr .atm').length`);
    const typing = { open: 1, value: "Nadia", caret: [2, 2], focus: true };
    const as = async () => {
      const { open, value, caret, focus } = await app.run(TYPING(chat));
      return { open, value, caret, focus };
    };
    /** The same with the focus elsewhere: its caret is then wherever the browser puts it, never set (that can take the focus). */
    const unfocused = async () => {
      const { open, value, focus } = await as();
      return { open, value, focus };
    };
    const comes = async (text) => {
      await saidOne(app, gym, "7123456703", text);
      await app.until(said(chat, text), 15_000);
      await sleep(300);
    };
    const earlier = async (first) => {
      await app.run(`([...document.querySelectorAll('.asx .amore')].find((b) => b.textContent.trim() === 'Earlier messages').click(), true)`);
      await app.until(said(chat, first), 15_000);
      await sleep(300);
    };

    step("a message comes in: shown at once, the field as it was");
    const half = await app.run(`document.querySelector('.asx .athr .atm').dataset.key`);
    assert.equal(await app.run(said(chat, "Second 1")), false, "the page starts inside the run");
    await press(app, inRun(chat, half, ".sn-b"));
    await app.until(focusIn(inRun(chat, half, "input.sn-in")), 5_000);
    await type(app, "Nadia");
    await app.run(caretAt(2));
    const before = await count();
    await comes("Live one");
    assert.deepEqual(await as(), typing);
    assert.equal(await count(), before + 1, "nothing read before is gone");

    step("earlier ones that join its run: the same field, over the run's first message now");
    await earlier("Second 1");
    assert.deepEqual(await as(), typing);
    assert.notEqual((await app.run(TYPING(chat))).key, half);
    assert.equal(await app.run(`(() => { const li = document.querySelector('.asx .athr input.sn-in').closest('li'); return li.querySelector('.abub').textContent.trim(); })()`), "Second 1");

    step("the next one in: the earlier ones read in stay");
    const whole = await count();
    assert.ok(whole > before + 150, `a page more: ${J({ before, whole })}`);
    await comes("Live two");
    assert.deepEqual([await count(), await app.run(said(chat, "Second 1")), await as()], [whole + 1, true, typing]);

    step("the focus moved elsewhere meanwhile: it is not taken back as the field is drawn again");
    await app.run(`([...document.querySelectorAll('.asx .athh .btn')].find((b) => b.textContent.trim() === 'Open chat').focus(), true)`);
    await earlier("First 1");
    assert.deepEqual(await unfocused(), { open: 1, value: "Nadia", focus: false });
    assert.equal(await app.run(`document.activeElement.textContent.trim()`), "Open chat");
    assert.equal(await app.run(said(chat, "Oldest 1")), true, "to the chat's start");

    step("read to its start: what comes in next brings no Earlier messages back");
    await app.until(`![...document.querySelectorAll('.asx .amore')].some((b) => b.textContent.trim() === 'Earlier messages')`, 5_000);
    await comes("Live three");
    assert.equal(await app.run(`[...document.querySelectorAll('.asx .amore')].some((b) => b.textContent.trim() === 'Earlier messages')`), false);
    assert.deepEqual(await unfocused(), { open: 1, value: "Nadia", focus: false });

    step("saved: all of theirs, and the chat goes on");
    await app.run(`(document.querySelector('.asx .athr input.sn-in').focus(), true)`);
    await key(app, "Enter");
    await app.until(`!document.querySelector('.sn-e')`, 10_000);
    assert.equal(nameOf(app, gym, SOMEONE_A), "Nadia");
    await comes("Live four");
    assert.doesNotMatch(await app.run(words), SENDER_IDS);
  } finally {
    await app.close();
  }
});

/** The group's channel chat, a name typed in it and scrolled one way or another meanwhile: what the two tests below share. */
async function scrolledWhileTyped(app) {
  const chat = CHATS.channel;
  const gym = await seedSenders(app);
  await saidLater(app, gym);
  await chat.open(app, gym, REST.length);
  const TRX = `document.querySelector('.s10k .trx')`;
  const FOOT = `(() => { const t = ${TRX}; return Math.round(t.scrollHeight - t.scrollTop - t.clientHeight); })()`;
  let last = (await app.run(headers(chat))).at(-1).key;
  let field = inRun(chat, last, "input.sn-in");
  let n = 0;
  const FIELD = `document.querySelector('.s10k .trx input.sn-in')`;
  /**
   * A name opened at the foot, then a message longer than the screen: how much the chat grew by. `anew`: that of
   * someone who writes just before, so the field is at the foot too (typed in, it is brought into sight from there).
   */
  const open = async (anew = true) => {
    if (anew) {
      await saidOne(app, gym, SOMEONE_B, `Me again, ${n}`);
      await app.until(`!!(${keyWith(chat, `Me again, ${n}`)})`, 15_000);
      last = await app.run(keyWith(chat, `Me again, ${n}`));
      field = inRun(chat, last, "input.sn-in");
    }
    await app.run(`(${TRX}.scrollTop = ${TRX}.scrollHeight, true)`);
    await sleep(200);
    assert.ok((await app.run(FOOT)) <= 2, "at its foot");
    const h = await app.run(`${TRX}.scrollHeight`);
    await app.run(`(document.querySelector(${J(inRun(chat, last, ".sn-b"))}).click(), true)`);
    await app.until(focusIn(field), 5_000);
    const end = `The end of it, ${++n}`;
    await saidOne(app, gym, "7123456703", `${"Bring a towel, a lock for the locker and shoes that have not been outside. ".repeat(60)}${end}`);
    await app.until(`${TRX}.textContent.includes(${J(end)})`, 15_000);
    await sleep(300);
    return (await app.run(`${TRX}.scrollHeight`)) - h;
  };
  /** Brought this far off the foot by the page itself, as the shell brings a field into sight. */
  const bring = async (off) => {
    await app.run(`(() => { const t = ${TRX}; t.scrollTop = t.scrollHeight - t.clientHeight - ${off}; return true; })()`);
    // Past the time a move may still be a hand's.
    await sleep(600);
  };
  const close = async () => {
    await app.run(`(document.querySelector(${J(inRun(chat, last, ".sn-x"))}).click(), true)`);
    await app.until(`!document.querySelector('.sn-e')`, 5_000);
    await sleep(400);
    return app.run(FOOT);
  };
  /** Where a hand left it, still near enough for the foot to take it back, and where it is once the name is closed. */
  const stays = async (how, grew, was) => {
    await sleep(500);
    const off = await app.run(FOOT);
    assert.ok(Math.abs(off - was) > 8, `${how}: it scrolled: ${J({ was, off })}`);
    assert.ok(off > 60 && off <= 96 + grew, `${how}: as near as what came in: ${J({ off, grew })}`);
    const kept = await close();
    assert.ok(Math.abs(kept - off) <= 40, `${how}: where it was scrolled to: ${J({ off, kept })}`);
  };
  return { TRX, FOOT, FIELD, open, bring, close, stays };
}

test("channel: scrolled by the keys while a name is being typed, and a long message came in: closed, the chat stays there; keys typed in the field, or a move nobody's hand made, and it goes back to its foot", async (t) => {
  const app = await openApp({ width: 1440, height: 700, hover: true, signal: t.signal });
  try {
    const { TRX, FOOT, FIELD, open, bring, close, stays } = await scrolledWhileTyped(app);
    const onChat = `(${TRX}.focus({ preventScroll: true }), true)`;
    const inField = `(${FIELD}.focus({ preventScroll: true }), true)`;

    step("Home, in a chat that all but fits its screen");
    const tall = async (height) => {
      await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height, deviceScaleFactor: 0, mobile: false });
      await sleep(400);
      return app.run(`(() => { const t = ${TRX}; return t.scrollHeight - t.clientHeight; })()`);
    };
    const spare = await tall(450);
    assert.ok(spare > 60, `more than fits: ${spare}px`);
    const left = await tall(450 + spare - 60);
    assert.ok(left > 8 && left <= 96, `all but fits: ${left}px`);
    let grew = await open(false);
    let was = await app.run(FOOT);
    await app.run(onChat);
    await key(app, "Home");
    await stays("Home", grew, was);
    assert.equal(await app.run(`${TRX}.scrollTop`), 0);
    await tall(700);

    for (const [name, where, from] of [["PageUp", inField, 200], ["PageDown", inField, 1_000], ["ArrowUp", onChat, 300], ["ArrowDown", onChat, 300], ["PageUp", onChat, 200], ["Space", onChat, 1_000]]) {
      step(`${name}, ${where === inField ? "from the field" : "on the chat"}`);
      grew = await open();
      await bring(from);
      was = await app.run(FOOT);
      await app.run(where);
      await key(app, name);
      await stays(name, grew, was);
    }

    step("typed in the field: Space, Home, End and the arrows are its own, and the page's own move is no hand's");
    grew = await open();
    await bring(300);
    await app.run(inField);
    const went = [["", await app.run(FOOT)]];
    for (const k of ["Space", "Home", "End", "ArrowUp", "ArrowDown"]) {
      await key(app, k);
      // The page's own move right after each: none of them is taken for the hand behind it.
      await app.run(`(${TRX}.scrollTop -= 20, true)`);
      await sleep(100);
      went.push([k, await app.run(FOOT)]);
    }
    assert.equal(await app.run(`${FIELD}.value`), " ");
    const back = await close();
    assert.ok(back <= 2, `back at its foot: ${J({ grew, went, back })}`);

    step("a key at the chat's end that moves nothing is no scroll");
    await open();
    await bring(0);
    await app.run(onChat);
    await key(app, "PageDown");
    await sleep(600);
    await bring(300);
    assert.equal(Math.max(2, await close()), 2, "back at its foot");
  } finally {
    await app.close();
  }
});

test("channel: dragged by its scrollbar while a name is being typed, and a long message came in: closed, the chat stays there; only pressed, and it goes back to its foot", async (t) => {
  const app = await openApp({ width: 1440, height: 700, hover: true, signal: t.signal });
  try {
    const { TRX, FOOT, open, bring, close, stays } = await scrolledWhileTyped(app);
    /** The scrollbar's thumb: its middle, and how far the chat goes for each px of it. */
    const thumb = () => app.run(`(() => { const t = ${TRX}; const r = t.getBoundingClientRect(); const h = Math.max(20, r.height * t.clientHeight / t.scrollHeight); const top = r.top + (r.height - h) * t.scrollTop / (t.scrollHeight - t.clientHeight); return { bar: t.offsetWidth - t.clientWidth, x: r.right - 4, y: top + h / 2, per: (t.scrollHeight - t.clientHeight) / (r.height - h) }; })()`);
    const mouse = (type, at, buttons) => app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: type === "mouseMoved" && !buttons ? "none" : "left", buttons, ...(type === "mouseMoved" ? {} : { clickCount: 1 }) });
    for (const how of ["dragged after a rest", "dragged and let go of at once"]) {
      step(`the scrollbar ${how}`);
      const grew = await open();
      await bring(300);
      const was = await app.run(FOOT);
      const at = await thumb();
      assert.ok(at.bar > 0, `a scrollbar to take hold of: ${J(at)}`);
      await app.run(`(() => { window.__mouse = []; for (const k of ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'mousemove', 'scroll']) addEventListener(k, (e) => __mouse.push(k + (e.target === ${TRX} ? '' : '?')), true); return true; })()`);
      await mouse("mouseMoved", at, 0);
      await mouse("mousePressed", at, 1);
      if (how === "dragged after a rest") await sleep(700);
      const to = { x: at.x, y: at.y - 200 / at.per };
      await mouse("mouseMoved", { x: at.x, y: (at.y + to.y) / 2 }, 1);
      await mouse("mouseMoved", to, 1);
      await mouse("mouseReleased", to, 0);
      await stays(`${how} ${J([at, await app.run(`__mouse.join()`)])}`, grew, was);
      await hover(app, null);
    }

    step("a press on the scrollbar that moves nothing, let go of: a later move is nobody's");
    await open();
    await bring(300);
    const at = await thumb();
    await mouse("mousePressed", at, 1);
    await mouse("mouseReleased", at, 0);
    await hover(app, null);
    await sleep(600);
    await bring(400);
    assert.equal(Math.max(2, await close()), 2, "back at its foot");
  } finally {
    await app.close();
  }
});

test("approved: what comes in is read of its thread alone; a read that fails is asked again, or as the line comes back; a message gone from the hub goes; what is being typed stays through it all", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  const chat = CHATS.approved;
  try {
    const gym = await seedSenders(app);
    await saidMany(app, gym, LONG);
    await app.run(READS);
    await chat.open(app, gym, 50);
    await app.until(said(chat, "Newest 190"), 15_000);
    const thread = rows(app.hub, "thread").find((x) => x.origin?.kind === "channel" && x.origin.contact === gym).id;
    const EVERY = { limit: 50 };
    const ALONE = { limit: 50, before: { [thread]: Number.MAX_SAFE_INTEGER } };
    const reads = async () => (await app.run(`__reads.splice(0)`)).map(({ limit, before }) => ({ limit, ...(before ? { before } : {}) }));
    assert.deepEqual((await reads())[0], { limit: 200 }, "as it opens, whole");
    const typing = { open: 1, value: "Nadia", caret: [2, 2], focus: true };
    const still = async (what) => {
      const { open, value, caret, focus } = await app.run(TYPING(chat));
      assert.deepEqual({ open, value, caret, focus }, typing, what);
      assert.equal(await app.run(said(chat, "Second 1")), true, `${what}: the earlier ones stay`);
    };
    await app.run(`([...document.querySelectorAll('.asx .amore')].find((b) => b.textContent.trim() === 'Earlier messages').click(), true)`);
    await app.until(said(chat, "Second 1"), 15_000);
    const mine = await app.run(keyWith(chat, "Second, and mine"));
    await press(app, inRun(chat, mine, ".sn-b"));
    await app.until(focusIn(inRun(chat, mine, "input.sn-in")), 5_000);
    await type(app, "Nadia");
    await app.run(caretAt(2));
    await sleep(600);
    await reads();

    step("one comes in: that thread alone is read, and little of it");
    await saidOne(app, gym, "7123456703", "Live one");
    await app.until(said(chat, "Live one"), 15_000);
    await sleep(600);
    const alone = await reads();
    assert.ok(alone.length >= 1 && alone.every((r) => J(r) === J(ALONE)), J(alone));
    await still("a live read");

    step("two reads fail: asked again, of every thread, until one comes through");
    await app.run(`(window.__fail = 2, true)`);
    await saidOne(app, gym, "7123456703", "Live two");
    await app.until(`__fail === 0`, 15_000);
    await app.until(said(chat, "Live two"), 15_000);
    await still("tried again");
    assert.deepEqual((await reads()).at(-1), EVERY);

    step("the line down: nothing is asked again until it is back");
    await app.run(`(window.__fail = Infinity, __line(false), true)`);
    await saidOne(app, gym, "7123456703", "Live three");
    await app.until(`__reads.length > 0`, 15_000);
    await sleep(1_500);
    await reads();
    await sleep(3_000);
    assert.deepEqual(await reads(), [], "no try while it is down");
    assert.equal(await app.run(said(chat, "Live three")), false);
    await still("down");
    await app.run(`(window.__fail = 0, __line(true), true)`);
    await app.until(said(chat, "Live three"), 5_000);
    assert.deepEqual((await reads())[0], EVERY);
    await still("back");

    step("a message the hub no longer has goes with the next one in; the older ones stay");
    await app.run(`(window.__gone = "Live two", true)`);
    await saidOne(app, gym, "7123456703", "Live four");
    await app.until(said(chat, "Live four"), 15_000);
    assert.deepEqual([await app.run(said(chat, "Live two")), await app.run(said(chat, "Live three")), await app.run(said(chat, "Newest 1"))], [false, true, true]);
    await still("one gone");
    await sleep(600);
    await reads();

    step("more came in than a live read holds before one came through: read back to all of it, none left behind Earlier messages");
    await app.run(`(window.__fail = Infinity, __line(false), true)`);
    await saidOne(app, gym, "7123456703", "Live far back");
    await saidMany(app, gym, Array.from({ length: 120 }, (_, i) => ["7123456701", `Burst ${i + 1}`]));
    await app.until(`__reads.length > 0`, 15_000);
    await sleep(1_500);
    assert.equal(await app.run(said(chat, "Live far back")), false);
    await reads();
    await app.run(`(window.__fail = 0, __line(true), true)`);
    await app.until(said(chat, "Burst 120"), 10_000);
    await app.until(said(chat, "Live far back"), 5_000);
    assert.deepEqual([await app.run(said(chat, "Burst 1")), await app.run(said(chat, "Live four"))], [true, true]);
    assert.deepEqual((await reads()).slice(0, 2), [EVERY, { ...ALONE, limit: 200 }]);
    await still("read back");

    step("the first read of a chat fails, with nothing on screen: it opens by itself");
    await key(app, "Escape");
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`document.querySelectorAll(${J(chat.run)}).length === 0`, 10_000);
    await app.run(`(window.__fail = 1, true)`);
    await chat.open(app, gym, 50);
    assert.equal(await app.run(`__fail`), 0);
    assert.deepEqual((await reads()).slice(0, 2), [{ limit: 200 }, { limit: 200 }]);
  } finally {
    await app.close();
  }
});
