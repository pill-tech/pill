// Who wrote in a group, over their messages, on a line that knows people by its own ids (Telegram's numeric `user_id`,
// WhatsApp's `user:…`), in both chats: the Assistant's (Approved.tsx) and the channel's (ChannelChat.tsx). The id is
// never the name shown, the header's hover or what a screen reader hears (#23889); a username still is. On a real hub
// (group-senders-seed.mjs); the words alone are group-chat.test.mjs's.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openAppWithRoom as openApp } from "./browser.mjs";
import { SENDER_IDS, seedSenders } from "./group-senders-seed.mjs";

const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
/** Each header: what it shows, its hover, and what a screen reader hears of it. */
const headers = (sel) => `[...document.querySelectorAll(${J(sel)})].map((b) => {
  const eye = b.cloneNode(true), ear = b.cloneNode(true);
  for (const e of eye.querySelectorAll('.sr')) e.remove();
  for (const e of ear.querySelectorAll('[aria-hidden=true]')) e.remove();
  return [eye.textContent, b.getAttribute('title') ?? '', ear.textContent];
})`;
/** An id in the words, or in a hover or a name for a screen reader, anywhere under `sel`. */
const words = (sel) => `(() => { const s = document.querySelector(${J(sel)}); return [s.textContent, ...[...s.querySelectorAll('[title], [aria-label]')].flatMap((e) => [e.getAttribute('title') ?? '', e.getAttribute('aria-label') ?? ''])].join('\\n'); })()`;
const SAID = [
  ["~Rami", "", "Rami (unverified)"],
  ["Someone", "", "Someone"],
  // Another person nothing names: a header of their own.
  ["Someone", "", "Someone"],
  ["Coach", "", "Coach"],
  ["~Kai", "@kai", "Kai (unverified, @kai)"],
  ["~Lena", "", "Lena (unverified)"],
];

test("a group's message headers never hold a provider's id, in the Assistant's chat and the channel's", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const gym = await seedSenders(app);

    step("the Assistant's chat with the group");
    await app.run(`__pill.go({ project: null, screen: ${J({ kind: "assistant", tab: "approved", sel: gym })} })`);
    await app.until(`document.querySelector('.asx .adp .adh h2')?.textContent === 'Gym'`, 20_000);
    await app.run(`[...document.querySelectorAll('.asx .adp .aviewh [data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === 'Chat').click()`);
    await app.until(`document.querySelectorAll('.asx .athr .atm:not(.ame) .atmh b').length >= ${SAID.length}`, 30_000);
    assert.deepEqual(await app.run(headers(".asx .athr .atm:not(.ame) .atmh b")), SAID);
    assert.doesNotMatch(await app.run(words(".asx .athr")), SENDER_IDS);

    step("the channel's chat with the group");
    await app.run(`__pill.go({ project: null, screen: ${J({ kind: "chat", channel: "Telegram", contact: gym })} })`);
    await app.until(`document.querySelectorAll('.s10k .rn[data-from=them] .by').length >= ${SAID.length}`, 30_000);
    assert.deepEqual(await app.run(headers(".s10k .rn[data-from=them] .by")), SAID);
    assert.doesNotMatch(await app.run(words(".s10k")), SENDER_IDS);
  } finally {
    await app.close();
  }
});
