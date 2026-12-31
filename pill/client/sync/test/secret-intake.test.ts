// The `pill.link/secret` form's line (VC-3): a link read and checked before anything is dialled; one ask on a line of
// its own, answered and closed; a refusal said as the hub's words; and nothing of the value kept anywhere but the one
// frame sent. The hub is stood in by a socket class that answers as `feed.rs` does.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

import { type SecretIntakeOptions, SecretIntakeError, SecretLinkError, getSecretSpec, secretLinkOf, secretRelayToConfirm, submitCardShare, submitSecret, submitVaultPasswordSetup, submitVaultUnlock, verifiedSecretLink } from "../src/secretIntake.js";
import { base64urlEncode, hubIdFromKey } from "../src/pill_link/tunnel.js";
import { PILL } from "./hub.js";

const KEY = "A".repeat(42) + "Q";
const HUB = "abcdefghijklmnopqrstuvwxyz234567";
const TOKEN = "sit_" + "0123456789abcdef".repeat(4);

test("a link is read and checked before anything is dialled", () => {
  const link = secretLinkOf({ relay: "https://pill.link", hub: HUB, k: KEY, t: TOKEN });
  assert.deepEqual(link, { mode: "relay", relayUrl: "https://pill.link", hubId: HUB, hubKey: KEY, token: TOKEN });
  assert.equal(secretRelayToConfirm(link), null, "pill.link goes on unasked");
  const other = secretLinkOf({ relay: "https://relay.example.org/", hub: HUB, k: KEY, t: TOKEN });
  assert.deepEqual(secretRelayToConfirm(other), { relay: "https://relay.example.org", hub: HUB }, "any other relay is confirmed first");
  assert.throws(() => secretLinkOf({ relay: "http://relay.example.org", hub: HUB, k: KEY, t: TOKEN }), SecretLinkError);
  assert.throws(() => secretLinkOf({ relay: "https://u:p@pill.link", hub: HUB, k: KEY, t: TOKEN }), SecretLinkError);
  assert.throws(() => secretLinkOf({ relay: "https://pill.link", hub: "UPPER", k: KEY, t: TOKEN }), SecretLinkError);
  assert.throws(() => secretLinkOf({ relay: "https://pill.link", hub: HUB, k: "short", t: TOKEN }), SecretLinkError);
  assert.throws(() => secretLinkOf({ relay: "https://pill.link", hub: HUB, k: KEY, t: "" }), SecretLinkError);
  // Only an intake token as the hub mints it: `sit_` and 64 lowercase hex.
  for (const t of ["pd_0123456789abcdef", "sit_0123456789abcdef", "sit_" + "0123456789ABCDEF".repeat(4), TOKEN + "0"]) assert.throws(() => secretLinkOf({ relay: "https://pill.link", hub: HUB, k: KEY, t }), SecretLinkError, t);
  assert.deepEqual(secretLinkOf({ relay: "http://127.0.0.1:8787", hub: HUB, k: KEY, t: TOKEN }).mode, "relay", "plain http on this machine");
  const direct = secretLinkOf({ k: "hpk_0123456789abcdef0123", t: TOKEN, origin: "https://hub.example.com" });
  assert.deepEqual(direct, { mode: "direct", feedUrl: "wss://hub.example.com/", hubKey: "hpk_0123456789abcdef0123", token: TOKEN });
  assert.throws(() => secretLinkOf({ k: "hpk_0123456789abcdef0123", t: TOKEN, origin: "http://hub.example.com" }), SecretLinkError);
});

/** A socket class standing in for the hub: it records what it was sent and answers with `reply`. */
function standIn(reply: (sent: Record<string, unknown>) => Record<string, unknown> | null) {
  const log = { sent: [] as Record<string, unknown>[], closed: 0, urls: [] as string[] };
  class Hub {
    binaryType = "arraybuffer";
    onopen: (() => void) | null = null;
    onmessage: ((e: { data: ArrayBuffer }) => void) | null = null;
    onerror: (() => void) | null = null;
    onclose: (() => void) | null = null;
    constructor(url: string) {
      log.urls.push(url);
      setTimeout(() => this.onopen?.(), 1);
    }
    send(bytes: Uint8Array) {
      assert.deepEqual([bytes[0], bytes[1]], [1, 0]);
      const frame = JSON.parse(new TextDecoder().decode(bytes.subarray(2))) as Record<string, unknown>;
      log.sent.push(frame);
      const answer = reply(frame);
      if (!answer) return;
      const body = new TextEncoder().encode(JSON.stringify(answer));
      const msg = new Uint8Array(body.length + 2);
      msg.set([1, 0]);
      msg.set(body, 2);
      setTimeout(() => this.onmessage?.({ data: msg.buffer }), 1);
    }
    close() {
      log.closed++;
      setTimeout(() => this.onclose?.(), 1);
    }
  }
  return { Socket: Hub as unknown as typeof WebSocket, log };
}

const LINK = secretLinkOf({ relay: "https://pill.link", hub: HUB, k: KEY, t: TOKEN });

test("the spec: one get_spec on a line of its own, answered and closed", async () => {
  const spec = JSON.parse(readFileSync(resolve(PILL, "client/sync/frames/hub-secret_intake_reply-spec.json"), "utf8"));
  const { Socket, log } = standIn(() => spec);
  const got = await getSecretSpec(LINK, { socketClass: Socket });
  assert.equal(got.secret_kind, "card");
  assert.equal(got.name, "TRAVEL_CARD");
  assert.deepEqual(log.sent, [{ t: "secret_intake", token: TOKEN, hub_key: KEY, op: "get_spec" }]);
  assert.equal(log.closed, 1);
  assert.deepEqual(log.urls, [`https://pill.link/secret/${HUB}`]);
});

test("a submit sends the payload once and gets back where it was kept, never the value", async () => {
  const kept = JSON.parse(readFileSync(resolve(PILL, "client/sync/frames/hub-secret_intake_reply-kept.json"), "utf8"));
  const { Socket, log } = standIn(() => kept);
  const payload = { v: 1 as const, kind: "card" as const, cardholder: "A Member", number: "4242424242424242", exp_month: 12, exp_year: 2028, cvv: "123" };
  const got = await submitSecret(LINK, { label: "Travel card", payload }, { socketClass: Socket });
  assert.deepEqual(got.meta, { brand: "visa", cardholder: "A Member", exp_month: 12, exp_year: 2028, last4: "4242" });
  assert.equal(log.sent.length, 1);
  assert.equal(log.sent[0]!.op, "submit");
  assert.equal(log.sent[0]!.label, "Travel card");
  assert.deepEqual(log.sent[0]!.payload, payload);
  assert.equal(log.closed, 1);
});

test("a refusal is the hub's words, refused; a line that never answers is not reached", async () => {
  const { Socket } = standIn(() => ({ t: "secret_intake_reply", ok: false, error: "the link expired" }));
  await assert.rejects(getSecretSpec(LINK, { socketClass: Socket }), (e: unknown) => e instanceof SecretIntakeError && e.refused && e.message === "the link expired");
  const { Socket: Silent } = standIn(() => null);
  await assert.rejects(getSecretSpec(LINK, { socketClass: Silent, within: 30 }), (e: unknown) => e instanceof SecretIntakeError && !e.refused);
});

test("a line the hub closes with a `bye` is a refusal in its words, with no form: never a hub not reached", async () => {
  // As `feed.rs` says them, before a link is looked up: the form's `vaultRefusal` tells by the words that it is still good.
  const byes = [
    { t: "bye", why: "other", reason: "too many secret forms at once: try again in a moment" },
    { t: "bye", why: "hello", reason: "no hello came in time" },
  ];
  for (const bye of byes)
    for (const ask of [
      (o: SecretIntakeOptions) => getSecretSpec(LINK, o),
      (o: SecretIntakeOptions) => submitVaultUnlock(LINK, { password: "correct horse" }, o),
      (o: SecretIntakeOptions) => submitCardShare(LINK, { choice: "decline" }, o),
    ]) {
      const { Socket, log } = standIn(() => bye);
      await assert.rejects(ask({ socketClass: Socket }), (e: unknown) => e instanceof SecretIntakeError && e.refused && e.message === bye.reason && e.spec === null);
      assert.equal(log.closed, 1);
    }
});

test("the intake keeps nothing: no storage, no console, no outbox", () => {
  const text = readFileSync(resolve(PILL, "client/sync/src/secretIntake.ts"), "utf8").replace(/^\s*\/\/.*$/gm, "");
  for (const bad of ["localStorage", "sessionStorage", "indexedDB", "console.", "IdbDisk", "disk.js", "outbox"]) assert.ok(!text.includes(bad), `secretIntake.ts names ${bad}`);
});

test("a link's hub is bound to its key before anything is shown or dialled (Review 1 P2-4)", async () => {
  const pair = (await crypto.subtle.generateKey({ name: "Ed25519" }, true, ["sign", "verify"])) as CryptoKeyPair;
  const k = base64urlEncode(new Uint8Array(await crypto.subtle.exportKey("raw", pair.publicKey)));
  const hub = await hubIdFromKey(k);
  const ok = await verifiedSecretLink({ relay: "https://relay.example.org", hub, k, t: TOKEN });
  assert.equal(ok.mode === "relay" && ok.hubId, hub);
  // The member's own hub id beside another hub's key: refused, never confirmed or dialled.
  const other = hub === HUB ? "a".repeat(32) : HUB;
  await assert.rejects(verifiedSecretLink({ relay: "https://relay.example.org", hub: other, k, t: TOKEN }), (e: unknown) => e instanceof SecretLinkError && /another hub/.test(e.message));
  // A key that is no usable Ed25519 point: refused as malformed.
  await assert.rejects(verifiedSecretLink({ relay: "https://pill.link", hub, k: "A".repeat(43), t: TOKEN }), SecretLinkError);
});

// ---- The Vault password on a link (VP-2) ----

const UNLOCK_SPEC = { title: "Pay for hosting", what: "Hosting renewal", requester: "Billing", name: "TRAVEL_CARD", secret_kind: "card", fields: [], expires_at: 1, mode: "vault_unlock", action: "card_fill", target: "Hetzner" };

test("an unlock sends the password, or the recovery key said to be one, or a no with neither", async () => {
  const kept = { t: "secret_intake_reply", ok: true, kept: { name: "TRAVEL_CARD", kind: "card", unlocked_until: 14_400_000 } };
  const { Socket, log } = standIn((sent) => (sent.deny ? { ...kept, kept: { name: "TRAVEL_CARD", kind: "card", denied: true } } : kept));
  const base = { t: "secret_intake", token: TOKEN, hub_key: KEY, op: "submit" };
  assert.equal((await submitVaultUnlock(LINK, { password: "correct horse" }, { socketClass: Socket })).unlocked_until, 14_400_000);
  await submitVaultUnlock(LINK, { recovery_key: "PRK1-AAAA" }, { socketClass: Socket });
  assert.equal((await submitVaultUnlock(LINK, { deny: true }, { socketClass: Socket })).denied, true);
  assert.deepEqual(log.sent, [
    { ...base, payload: "correct horse" },
    { ...base, payload: "PRK1-AAAA", use_recovery_key: true },
    { ...base, payload: "", deny: true },
  ]);
});

test("a wrong password says how many tries are left, and the next one is a new line with the same token", async () => {
  let left = 3;
  const { Socket, log } = standIn((sent) => {
    if (sent.payload === "right") return { t: "secret_intake_reply", ok: true, kept: { name: "TRAVEL_CARD", kind: "card", unlocked_until: 1 } };
    left -= 1;
    return { t: "secret_intake_reply", ok: false, error: "that is not the Vault password", ...(left ? { spec: { ...UNLOCK_SPEC, attempts_remaining: left } } : {}) };
  });
  const wrong = (tries: number | null) => (e: unknown) => e instanceof SecretIntakeError && e.refused && (e.spec?.attempts_remaining ?? null) === tries;
  await assert.rejects(submitVaultUnlock(LINK, { password: "wrong" }, { socketClass: Socket }), wrong(2));
  await assert.rejects(submitVaultUnlock(LINK, { password: "wrong" }, { socketClass: Socket }), wrong(1));
  assert.equal((await submitVaultUnlock(LINK, { password: "right" }, { socketClass: Socket })).name, "TRAVEL_CARD");
  assert.equal(log.urls.length, 3, "a line for each try");
  assert.equal(log.closed, 3, "each closed");
  assert.deepEqual(new Set(log.sent.map((f) => f.token)), new Set([TOKEN]));
  // The last wrong one spends the link: nothing to try again with.
  left = 1;
  await assert.rejects(submitVaultUnlock(LINK, { password: "wrong" }, { socketClass: Socket }), wrong(null));
});

test("a setup gives back the recovery key, and one without it is not taken as done", async () => {
  const reply = (kept: Record<string, unknown>) => standIn(() => ({ t: "secret_intake_reply", ok: true, kept: { name: "vault-password", kind: "generic", ...kept } }));
  const done = reply({ recovery_key: "PRK1-ABCD" });
  assert.deepEqual(await submitVaultPasswordSetup(LINK, "correct horse", { socketClass: done.Socket }), { recoveryKey: "PRK1-ABCD" });
  assert.deepEqual(done.log.sent, [{ t: "secret_intake", token: TOKEN, hub_key: KEY, op: "submit", payload: "correct horse" }]);
  await assert.rejects(submitVaultPasswordSetup(LINK, "correct horse", { socketClass: reply({}).Socket }), SecretIntakeError);
});

test("a card's share is answered with its choice, a password only where one was typed, and is good again where the hub says so", async () => {
  const kept = { name: "card-share", kind: "generic", label: "Payroll", meta: { choice: "allow_once", password_set: true } };
  const { Socket, log } = standIn(() => ({ t: "secret_intake_reply", ok: true, kept }));
  assert.deepEqual(await submitCardShare(LINK, { choice: "allow_once", password: "open sesame" }, { socketClass: Socket }), kept);
  await submitCardShare(LINK, { choice: "decline", password: "" }, { socketClass: Socket });
  const base = { t: "secret_intake", token: TOKEN, hub_key: KEY, op: "submit" };
  assert.deepEqual(log.sent, [{ ...base, payload: { choice: "allow_once", password: "open sesame" } }, { ...base, payload: { choice: "decline" } }]);
  const spec = { title: "Approve a public link", mode: "card_approve", card: { title: "Payroll" } };
  const again = standIn(() => ({ t: "secret_intake_reply", ok: false, spec, error: "a card's password is at least 6 characters" }));
  await assert.rejects(submitCardShare(LINK, { choice: "allow_once", password: "short" }, { socketClass: again.Socket }), (e: unknown) => e instanceof SecretIntakeError && e.refused && e.spec?.card?.title === "Payroll");
  const over = standIn(() => ({ t: "secret_intake_reply", ok: false, error: "This approval request has already been handled or expired." }));
  await assert.rejects(submitCardShare(LINK, { choice: "decline" }, { socketClass: over.Socket }), (e: unknown) => e instanceof SecretIntakeError && e.refused && e.spec === null);
});
