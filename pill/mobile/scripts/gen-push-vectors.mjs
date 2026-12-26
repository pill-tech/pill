#!/usr/bin/env node
// Writes test-vectors/push-e2e-vectors.json: the `pill.push.v1` envelopes every implementation (the web client's
// `platform/pushCrypto.ts`, iOS `PushCrypto.swift`, Android `PushCrypto.kt`, and the hub) must open byte for byte.
//
// Built with `node:crypto` (OpenSSL) on purpose, never with the WebCrypto code it checks, so a slip in one is caught
// by the other. Every key and nonce is derived from a fixed label, so running it again writes the same file:
//
//   node scripts/gen-push-vectors.mjs          # rewrite the file
//   node scripts/gen-push-vectors.mjs --check  # fail when the file on disk differs

import { createCipheriv, createHash, createPrivateKey, createPublicKey, diffieHellman, hkdfSync } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const OUT = resolve(dirname(fileURLToPath(import.meta.url)), "../test-vectors/push-e2e-vectors.json");

const b64u = (b) => Buffer.from(b).toString("base64url");
const hex = (b) => Buffer.from(b).toString("hex");
const sha256 = (...parts) => createHash("sha256").update(Buffer.concat(parts.map((p) => Buffer.from(p)))).digest();
const seed = (label) => sha256(`pill.push.test.${label}`);

const PKCS8_X25519 = Buffer.from("302e020100300506032b656e04220420", "hex");
const SPKI_X25519 = Buffer.from("302a300506032b656e032100", "hex");
const privKey = (raw) => createPrivateKey({ key: Buffer.concat([PKCS8_X25519, raw]), format: "der", type: "pkcs8" });
const pubKey = (raw) => createPublicKey({ key: Buffer.concat([SPKI_X25519, raw]), format: "der", type: "spki" });
const pubOf = (raw) => createPublicKey(privKey(raw)).export({ format: "der", type: "spki" }).subarray(SPKI_X25519.length);

const keyId = (devicePub) => hex(sha256("pill.push.keyid.v1\0", devicePub).subarray(0, 8));
const infoOf = (hubId, deviceId) => Buffer.concat([Buffer.from("pill.push.v1\0"), Buffer.from(hubId, "ascii"), Buffer.from("\0"), Buffer.from(deviceId, "ascii")]);

/**
 * Seals as a hub does. `msb` sets bit 255 of the ephemeral key on the wire: RFC 7748 has every X25519 ignore it, so
 * the device's agreement must give the same secret, while the salt and the header carry the key exactly as sent.
 */
function seal({ deviceSk, ephSk, nonce, hubId, deviceId, plaintext, msb = false }) {
  const devicePk = pubOf(deviceSk);
  const ephPk = Buffer.from(pubOf(ephSk));
  if (msb) ephPk[31] |= 0x80;
  const shared = diffieHellman({ privateKey: privKey(ephSk), publicKey: pubKey(devicePk) });
  // The device's side, with the key as sent: OpenSSL masks the top bit, as every implementation must.
  const opened = diffieHellman({ privateKey: privKey(deviceSk), publicKey: pubKey(ephPk) });
  if (!opened.equals(shared)) throw new Error("X25519 did not mask bit 255");
  const salt = sha256(ephPk, devicePk);
  const info = infoOf(hubId, deviceId);
  const key = Buffer.from(hkdfSync("sha256", shared, salt, info, 32));
  const cipher = createCipheriv("aes-256-gcm", key, nonce);
  cipher.setAAD(info);
  const body = Buffer.concat([cipher.update(Buffer.from(plaintext, "utf8")), cipher.final(), cipher.getAuthTag()]);
  const envelope = Buffer.concat([Buffer.from([0x01]), ephPk, nonce, body]);
  return { devicePk, ephPk, shared, salt, info, key, envelope };
}

const HUB = "abcdefghijklmnopqrstuvwxyz234567";
const DEVICE = "dev_01M9V5TESTDEVICE00000000";

const CASES = [
  {
    name: "ask_blocking_quick_approve",
    hubId: HUB,
    deviceId: DEVICE,
    payload: {
      v: 1,
      id: "ntf_01M9V5TEST0000000000000001",
      kind: "inbox_ask_blocking",
      title: "Approve the release?",
      body: "Publish the signed build to the internal track.",
      project_id: "prj_01M9V5TESTPROJECT000000000",
      project_name: "Example",
      deep_link: "pill://inbox/ask_01M9V5TESTASK00000000000001",
      collapse_id: "ask:ask_01M9V5TESTASK00000000000001",
      badge: 3,
      sound: "default",
      quick_approve: {
        ask_id: "ask_01M9V5TESTASK00000000000001",
        approve_label: "Approve",
        decline_label: "Decline",
        approve_value: "yes",
        decline_value: "no",
      },
    },
  },
  {
    name: "thread_done_unicode",
    hubId: HUB,
    deviceId: DEVICE,
    payload: {
      v: 1,
      id: "ntf_01M9V5TEST0000000000000002",
      kind: "thread_done",
      title: "Thread finished ✓",
      body: "Résumé ready — 3 files changed 🚀",
      deep_link: "pill://thread/thr_01M9V5TESTTHREAD0000000000",
      collapse_id: "thread:thr_01M9V5TESTTHREAD0000000000",
      sound: "none",
    },
  },
  {
    name: "dismiss",
    hubId: "zyxwvutsrqponmlkjihgfedcba765432",
    deviceId: "dev_example_two",
    payload: { v: 1, id: "ntf_01M9V5TEST0000000000000003", kind: "dismiss", collapse_id: "ask:ask_01M9V5TESTASK00000000000001", badge: 0 },
  },
];

// The largest envelope a device opens (3072 bytes): sealed here, past the 2800 a hub may seal, so it opens only.
const BIG = { v: 1, id: "ntf_01M9V5TEST0000000000000005", kind: "agent_ping", title: "Big", body: "" };
BIG.body = "x".repeat(3072 - 61 - JSON.stringify(BIG).length);
CASES.push(
  {
    name: "eph_pk_msb_set",
    hubId: HUB,
    deviceId: DEVICE,
    msb: true,
    payload: { v: 1, id: "ntf_01M9V5TEST0000000000000004", kind: "inbox_notice", title: "Masked", body: "Bit 255 of the ephemeral key is set on the wire." },
  },
  { name: "max_envelope_3072", hubId: HUB, deviceId: DEVICE, payload: BIG },
  // The assistant's In-app message as the hub sends a device with private previews and the subtle sound: its title,
  // "New message" for its words, and a lock-screen reply on the In-app channel. Last, so the vectors above keep their
  // seeds.
  {
    name: "in_app_assistant_quick_reply",
    hubId: HUB,
    deviceId: DEVICE,
    payload: {
      v: 1,
      id: "ntf_01M9V5TEST0000000000000006",
      kind: "in_app_assistant",
      title: "Robin",
      body: "New message",
      deep_link: "pill://thread/thr_01M9V5TESTASSISTANT0000000",
      collapse_id: "in_app:thr_01M9V5TESTASSISTANT0000000",
      badge: 2,
      sound: "subtle",
      quick_reply: { channel: "In-app", reply_label: "Reply", placeholder: "Message Robin" },
    },
  },
);

const vectors = CASES.map((c, i) => {
  const deviceSk = seed(`device_sk.${i}`);
  const ephSk = seed(`eph_sk.${i}`);
  const nonce = seed(`nonce.${i}`).subarray(0, 12);
  const plaintext = JSON.stringify(c.payload);
  const s = seal({ deviceSk, ephSk, nonce, hubId: c.hubId, deviceId: c.deviceId, plaintext, msb: !!c.msb });
  if (c.name === "max_envelope_3072" && s.envelope.length !== 3072) throw new Error(`max envelope is ${s.envelope.length}`);
  return {
    name: c.name,
    // Whether sealing again with `eph_sk` and `nonce` gives `ct`: not for a key with bit 255 set (no private key has
    // that public key), nor past the 2800 bytes a hub seals.
    reseal: !c.msb && s.envelope.length <= 2800,
    device_sk: b64u(deviceSk),
    device_pk: b64u(s.devicePk),
    push_key_id: keyId(s.devicePk),
    eph_sk: b64u(ephSk),
    eph_pk: b64u(s.ephPk),
    nonce: b64u(nonce),
    hub_id: c.hubId,
    device_id: c.deviceId,
    shared_hex: hex(s.shared),
    salt_hex: hex(s.salt),
    info_hex: hex(s.info),
    aead_key_hex: hex(s.key),
    plaintext,
    ct: b64u(s.envelope),
  };
});

// Envelopes every implementation must refuse, each built from vector 0 (opened with its device key, hub and device).
const base = vectors[0];
const env = Buffer.from(base.ct, "base64url");
const flip = (buf, at) => {
  const b = Buffer.from(buf);
  b[at] ^= 0x01;
  return b;
};
// Curve25519's low-order points and their non-canonical forms (libsodium's list): X25519 with any of them is all zeros.
const P = 2n ** 255n - 19n;
const le32 = (n) => Buffer.from(n.toString(16).padStart(64, "0"), "hex").reverse();
const LOW_ORDER = {
  zero: 0n,
  one: 1n,
  order8_a: 325606250916557431795983626356110631294008115727848805560023387167927233504n,
  order8_b: 39382357235489614581723060781553021112529911719440698176882885853963445705823n,
  p_minus_1: P - 1n,
  p: P,
  p_plus_1: P + 1n,
  zero_msb_set: 2n ** 255n,
};
const withEph = (point) => Buffer.concat([Buffer.from([0x01]), le32(point), env.subarray(33)]);
// Base64url whose last character carries bits past the bytes it encodes: the same bytes, written non-canonically.
const strayBits = (() => {
  const v = vectors.find((x) => Buffer.from(x.ct, "base64url").length % 3 !== 0);
  const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
  const last = alphabet.indexOf(v.ct.at(-1));
  return { v, ct: v.ct.slice(0, -1) + alphabet[last | 1] };
})();
const invalid = [
  { name: "tag_flipped", ct: b64u(flip(env, env.length - 1)), reason: "aead" },
  { name: "ciphertext_flipped", ct: b64u(flip(env, 50)), reason: "aead" },
  { name: "nonce_flipped", ct: b64u(flip(env, 40)), reason: "aead" },
  { name: "eph_pk_flipped", ct: b64u(flip(env, 5)), reason: "aead" },
  { name: "version_2", ct: b64u(Buffer.concat([Buffer.from([0x02]), env.subarray(1)])), reason: "version" },
  { name: "truncated", ct: b64u(env.subarray(0, 60)), reason: "length" },
  { name: "oversize", ct: b64u(Buffer.concat([env, Buffer.alloc(3073 - env.length)])), reason: "length" },
  ...Object.entries(LOW_ORDER).map(([name, point]) => ({ name: `low_order_eph_pk_${name}`, ct: b64u(withEph(point)), reason: "zero_shared" })),
  { name: "wrong_hub_id", ct: base.ct, hub_id: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", reason: "aead" },
  { name: "wrong_device_id", ct: base.ct, device_id: "dev_other", reason: "aead" },
  { name: "padded_base64", ct: `${base.ct}=`, reason: "encoding" },
  { name: "standard_base64_chars", ct: base.ct.replace(/-/g, "+").replace(/_/g, "/").replace(/^(.)/, "+"), reason: "encoding" },
  { name: "stray_bits_tail", ct: strayBits.ct, device_sk: strayBits.v.device_sk, hub_id: strayBits.v.hub_id, device_id: strayBits.v.device_id, reason: "encoding" },
  { name: "context_hub_id_with_space", ct: base.ct, hub_id: "hub with space", reason: "context" },
  { name: "context_device_id_empty", ct: base.ct, device_id: "", reason: "context" },
].map((v) => ({ device_sk: base.device_sk, hub_id: base.hub_id, device_id: base.device_id, ...v }));

// What the parser keeps of a payload with only `v`, `id` and `kind`; a case overrides the fields it pins.
const kept = (id, kind, over = {}) => ({
  v: 1,
  id,
  kind,
  title: null,
  body: null,
  project_id: null,
  project_name: null,
  deep_link: null,
  collapse_id: null,
  badge: null,
  sound: "default",
  quick_approve: null,
  quick_reply: null,
  ...over,
});
const QA = { ask_id: "ask_x", approve_label: "Approve", decline_label: "Decline", approve_value: "yes", decline_value: "no" };
const QR = { channel: "In-app", reply_label: "Reply", placeholder: "Message" };

// Decrypted payloads and what the shared parser keeps of them: `null` means refused whole. The parse is JSON as
// `JSON.parse` reads it (a later duplicate key wins, numbers are doubles, `\u` escapes are read in keys and values),
// with one change: a lone surrogate in a kept string becomes U+FFFD, since Swift strings cannot hold one.
const payloads = [
  { name: "minimal", json: '{"v":1,"id":"ntf_a","kind":"agent_ping"}', expect: { v: 1, id: "ntf_a", kind: "agent_ping", title: null, body: null, project_id: null, project_name: null, deep_link: null, collapse_id: null, badge: null, sound: "default", quick_approve: null, quick_reply: null } },
  { name: "wrong_version", json: '{"v":2,"id":"ntf_a","kind":"agent_ping"}', expect: null },
  // Agent activity as the hub sends it: quiet, collapsed per thread, opening the discussion.
  {
    name: "agent_activity_quiet",
    json: JSON.stringify({ v: 1, id: "ntf_g", kind: "agent_activity", title: "Plan the launch", body: "Done.", deep_link: "pill://discussion/thr_g", collapse_id: "thread:thr_g", sound: "none" }),
    expect: kept("ntf_g", "agent_activity", { title: "Plan the launch", body: "Done.", deep_link: "pill://discussion/thr_g", collapse_id: "thread:thr_g", sound: "none" }),
  },
  { name: "unknown_kind", json: '{"v":1,"id":"ntf_a","kind":"launch_missiles"}', expect: null },
  { name: "bad_id", json: '{"v":1,"id":"ntf a/../","kind":"task_done"}', expect: null },
  { name: "not_object", json: "[1,2,3]", expect: null },
  { name: "not_json", json: "{nope", expect: null },
  {
    name: "sanitized_fields",
    json: JSON.stringify({ v: 1, id: "ntf_b", kind: "inbox_notice", title: 7, body: "Hi", deep_link: "javascript:alert(1)", badge: -2, sound: "loud", extra: true }),
    expect: { v: 1, id: "ntf_b", kind: "inbox_notice", title: null, body: "Hi", project_id: null, project_name: null, deep_link: null, collapse_id: null, badge: null, sound: "default", quick_approve: null, quick_reply: null },
  },
  {
    name: "pair_link_not_allowed_in_push",
    json: JSON.stringify({ v: 1, id: "ntf_c", kind: "inbox_notice", deep_link: "pill://pair?relay=https%3A%2F%2Fevil.example&hub=abc#k=x&t=y" }),
    expect: { v: 1, id: "ntf_c", kind: "inbox_notice", title: null, body: null, project_id: null, project_name: null, deep_link: null, collapse_id: null, badge: null, sound: "default", quick_approve: null, quick_reply: null },
  },
  {
    name: "quick_approve_only_on_asks",
    json: JSON.stringify({ v: 1, id: "ntf_d", kind: "thread_done", quick_approve: { ask_id: "ask_x" } }),
    expect: { v: 1, id: "ntf_d", kind: "thread_done", title: null, body: null, project_id: null, project_name: null, deep_link: null, collapse_id: null, badge: null, sound: "default", quick_approve: null, quick_reply: null },
  },
  {
    name: "quick_approve_defaults",
    json: JSON.stringify({ v: 1, id: "ntf_e", kind: "inbox_ask_nonblocking", deep_link: "pill://inbox/ask_x", quick_approve: { ask_id: "ask_x" } }),
    expect: {
      v: 1,
      id: "ntf_e",
      kind: "inbox_ask_nonblocking",
      title: null,
      body: null,
      project_id: null,
      project_name: null,
      deep_link: "pill://inbox/ask_x",
      collapse_id: null,
      badge: null,
      sound: "default",
      quick_approve: { ask_id: "ask_x", approve_label: "Approve", decline_label: "Decline", approve_value: "yes", decline_value: "no" },
      quick_reply: null,
    },
  },
  {
    name: "quick_approve_bad_ask_id",
    json: JSON.stringify({ v: 1, id: "ntf_f", kind: "inbox_ask_blocking", quick_approve: { ask_id: "../x" } }),
    expect: { v: 1, id: "ntf_f", kind: "inbox_ask_blocking", title: null, body: null, project_id: null, project_name: null, deep_link: null, collapse_id: null, badge: null, sound: "default", quick_approve: null, quick_reply: null },
  },
  // Numbers are doubles: 1.0 is 1, 3.0 is an integer badge, 1e400 is infinite (no version, no badge).
  { name: "v_written_as_float", json: '{"v":1.0,"id":"a","kind":"agent_ping"}', expect: kept("a", "agent_ping") },
  { name: "v_exponent", json: '{"v":1e0,"id":"a","kind":"agent_ping"}', expect: kept("a", "agent_ping") },
  { name: "v_infinite", json: '{"v":1e400,"id":"a","kind":"agent_ping"}', expect: null },
  { name: "badge_written_as_float", json: '{"v":1,"id":"a","kind":"agent_ping","badge":3.0}', expect: kept("a", "agent_ping", { badge: 3 }) },
  { name: "badge_infinite", json: '{"v":1,"id":"a","kind":"agent_ping","badge":1e400}', expect: kept("a", "agent_ping") },
  { name: "badge_fraction", json: '{"v":1,"id":"a","kind":"agent_ping","badge":2.5}', expect: kept("a", "agent_ping") },
  { name: "badge_boolean", json: '{"v":1,"id":"a","kind":"agent_ping","badge":true}', expect: kept("a", "agent_ping") },
  { name: "v_boolean", json: '{"v":true,"id":"a","kind":"agent_ping"}', expect: null },
  { name: "v_string", json: '{"v":"1","id":"a","kind":"agent_ping"}', expect: null },
  { name: "leading_zero_number", json: '{"v":1,"id":"a","kind":"agent_ping","badge":03}', expect: null },
  { name: "trailing_garbage", json: '{"v":1,"id":"a","kind":"agent_ping"} x', expect: null },
  { name: "surrounding_whitespace", json: ' \n\t{"v":1,"id":"a","kind":"agent_ping"}\r\n ', expect: kept("a", "agent_ping") },
  // A later duplicate key wins, as in `JSON.parse`.
  { name: "duplicate_keys", json: '{"v":1,"id":"a","kind":"agent_ping","title":"one","title":"two"}', expect: kept("a", "agent_ping", { title: "two" }) },
  { name: "duplicate_v_last_wins", json: '{"v":2,"v":1,"id":"a","kind":"agent_ping"}', expect: kept("a", "agent_ping") },
  { name: "escaped_key", json: '{"v":1,"id":"a","kind":"agent_ping","\\u0074itle":"esc"}', expect: kept("a", "agent_ping", { title: "esc" }) },
  { name: "empty_title_kept", json: '{"v":1,"id":"a","kind":"agent_ping","title":""}', expect: kept("a", "agent_ping", { title: "" }) },
  // Lone surrogates become U+FFFD; a valid pair stays.
  { name: "lone_high_surrogate", json: '{"v":1,"id":"a","kind":"agent_ping","body":"\\ud800x"}', expect: kept("a", "agent_ping", { body: "\ufffdx" }) },
  { name: "reversed_surrogates", json: '{"v":1,"id":"a","kind":"agent_ping","title":"\\udc00\\ud800"}', expect: kept("a", "agent_ping", { title: "\ufffd\ufffd" }) },
  { name: "escaped_surrogate_pair", json: '{"v":1,"id":"a","kind":"agent_ping","body":"\\ud83d\\ude80"}', expect: kept("a", "agent_ping", { body: "\u{1F680}" }) },
  // `collapse_id` is at most 64 UTF-16 code units (APNs' limit is 64 bytes, checked by the hub when it sends).
  { name: "collapse_id_64_non_ascii", json: JSON.stringify({ v: 1, id: "a", kind: "agent_ping", collapse_id: "é".repeat(64) }), expect: kept("a", "agent_ping", { collapse_id: "é".repeat(64) }) },
  { name: "collapse_id_64_units_astral", json: JSON.stringify({ v: 1, id: "a", kind: "agent_ping", collapse_id: "\u{1F680}".repeat(32) }), expect: kept("a", "agent_ping", { collapse_id: "\u{1F680}".repeat(32) }) },
  { name: "collapse_id_66_units_astral", json: JSON.stringify({ v: 1, id: "a", kind: "agent_ping", collapse_id: "\u{1F680}".repeat(33) }), expect: kept("a", "agent_ping") },
  { name: "collapse_id_65", json: JSON.stringify({ v: 1, id: "a", kind: "agent_ping", collapse_id: "c".repeat(65) }), expect: kept("a", "agent_ping") },
  // Notification links: the scheme and kind are ASCII case-insensitive, nothing else is.
  { name: "deep_link_upper_case", json: '{"v":1,"id":"a","kind":"inbox_notice","deep_link":"PILL://INBOX/x"}', expect: kept("a", "inbox_notice", { deep_link: "PILL://INBOX/x" }) },
  { name: "deep_link_dotless_i", json: '{"v":1,"id":"a","kind":"inbox_notice","deep_link":"p\u0131ll://inbox/x"}', expect: kept("a", "inbox_notice") },
  { name: "deep_link_dotted_capital_i", json: '{"v":1,"id":"a","kind":"inbox_notice","deep_link":"p\u0130ll://inbox/x"}', expect: kept("a", "inbox_notice") },
  { name: "deep_link_kelvin_sign", json: '{"v":1,"id":"a","kind":"inbox_notice","deep_link":"pill://tas\u212a/x"}', expect: kept("a", "inbox_notice") },
  { name: "deep_link_surrounding_space", json: '{"v":1,"id":"a","kind":"inbox_notice","deep_link":" pill://inbox/x"}', expect: kept("a", "inbox_notice") },
  // Lock-screen labels are at most 64 UTF-16 units (else the default label); values at most 1024 (else no actions).
  {
    name: "quick_approve_label_bounds",
    json: JSON.stringify({ v: 1, id: "a", kind: "inbox_ask_blocking", quick_approve: { ask_id: "ask_x", approve_label: "A".repeat(64), decline_label: "D".repeat(65) } }),
    expect: kept("a", "inbox_ask_blocking", { quick_approve: { ...QA, approve_label: "A".repeat(64) } }),
  },
  {
    name: "quick_approve_value_1024",
    json: JSON.stringify({ v: 1, id: "a", kind: "inbox_ask_blocking", quick_approve: { ask_id: "ask_x", approve_value: "v".repeat(1024) } }),
    expect: kept("a", "inbox_ask_blocking", { quick_approve: { ...QA, approve_value: "v".repeat(1024) } }),
  },
  {
    name: "quick_approve_value_too_long",
    json: JSON.stringify({ v: 1, id: "a", kind: "inbox_ask_blocking", quick_approve: { ask_id: "ask_x", decline_value: "v".repeat(1025) } }),
    expect: kept("a", "inbox_ask_blocking"),
  },
  // The assistant's In-app message: its own kind, the subtle sound, and a lock-screen reply on the In-app channel.
  {
    name: "in_app_assistant_quick_reply",
    json: JSON.stringify({ v: 1, id: "ntf_i", kind: "in_app_assistant", title: "Robin", body: "Your table is booked", deep_link: "pill://thread/thr_i", collapse_id: "in_app:thr_i", badge: 2, sound: "subtle", quick_reply: { channel: "In-app", reply_label: "Reply", placeholder: "Message Robin" } }),
    expect: kept("ntf_i", "in_app_assistant", { title: "Robin", body: "Your table is booked", deep_link: "pill://thread/thr_i", collapse_id: "in_app:thr_i", badge: 2, sound: "subtle", quick_reply: { channel: "In-app", reply_label: "Reply", placeholder: "Message Robin" } }),
  },
  // A release found: its own kind, opening Settings' Updates, and no other page of Settings.
  {
    name: "update_available",
    json: JSON.stringify({ v: 1, id: "ntf_u", kind: "update_available", title: "Pill 0.3.0 available", body: "Calmer threads", deep_link: "pill://settings/updates", collapse_id: "fleet:update", sound: "default" }),
    expect: kept("ntf_u", "update_available", { title: "Pill 0.3.0 available", body: "Calmer threads", deep_link: "pill://settings/updates", collapse_id: "fleet:update" }),
  },
  { name: "deep_link_other_setting", json: JSON.stringify({ v: 1, id: "a", kind: "update_available", deep_link: "pill://settings/vault" }), expect: kept("a", "update_available") },
  // A sound this version does not know plays the device's own; `subtle` is kept on any kind.
  { name: "sound_subtle_any_kind", json: '{"v":1,"id":"a","kind":"inbox_ask_blocking","sound":"subtle"}', expect: kept("a", "inbox_ask_blocking", { sound: "subtle" }) },
  { name: "sound_subtle_wrong_case", json: '{"v":1,"id":"a","kind":"agent_ping","sound":"Subtle"}', expect: kept("a", "agent_ping") },
  // A reply only on the assistant's In-app message, never on another kind (an ask answers with its own buttons).
  {
    name: "quick_reply_only_on_in_app_assistant",
    json: JSON.stringify({ v: 1, id: "a", kind: "thread_done", quick_reply: { channel: "In-app" } }),
    expect: kept("a", "thread_done"),
  },
  // Labels: non-empty and at most 64 units (the placeholder 128), else the default; the channel's name is needed, at
  // most 64 units on one line, else no reply at all (a name cut short would be another channel).
  {
    name: "quick_reply_defaults",
    json: JSON.stringify({ v: 1, id: "a", kind: "in_app_assistant", quick_reply: { channel: "In-app", reply_label: "", placeholder: 7 } }),
    expect: kept("a", "in_app_assistant", { quick_reply: QR }),
  },
  {
    name: "quick_reply_label_bounds",
    json: JSON.stringify({ v: 1, id: "a", kind: "in_app_assistant", quick_reply: { channel: "c".repeat(64), reply_label: "R".repeat(65), placeholder: "P".repeat(128) } }),
    expect: kept("a", "in_app_assistant", { quick_reply: { channel: "c".repeat(64), reply_label: "Reply", placeholder: "P".repeat(128) } }),
  },
  {
    name: "quick_reply_placeholder_too_long",
    json: JSON.stringify({ v: 1, id: "a", kind: "in_app_assistant", quick_reply: { channel: "In-app", placeholder: "P".repeat(129) } }),
    expect: kept("a", "in_app_assistant", { quick_reply: QR }),
  },
  { name: "quick_reply_channel_too_long", json: JSON.stringify({ v: 1, id: "a", kind: "in_app_assistant", quick_reply: { channel: "c".repeat(65) } }), expect: kept("a", "in_app_assistant") },
  { name: "quick_reply_channel_missing", json: JSON.stringify({ v: 1, id: "a", kind: "in_app_assistant", quick_reply: { reply_label: "Reply" } }), expect: kept("a", "in_app_assistant") },
  { name: "quick_reply_channel_blank", json: JSON.stringify({ v: 1, id: "a", kind: "in_app_assistant", quick_reply: { channel: " " } }), expect: kept("a", "in_app_assistant") },
  { name: "quick_reply_channel_newline", json: JSON.stringify({ v: 1, id: "a", kind: "in_app_assistant", quick_reply: { channel: "In-app\nx" } }), expect: kept("a", "in_app_assistant") },
  { name: "quick_reply_not_object", json: JSON.stringify({ v: 1, id: "a", kind: "in_app_assistant", quick_reply: "In-app" }), expect: kept("a", "in_app_assistant") },
];

const doc = {
  scheme: "pill.push.v1",
  note: "Generated by scripts/gen-push-vectors.mjs with node:crypto. Binary fields are unpadded base64url unless suffixed _hex. Every implementation must open `vectors` to exactly `plaintext` (and, where `reseal` is true, seal `plaintext` with `eph_sk` and `nonce` to exactly `ct`), refuse every `invalid` envelope for its `reason`, and parse `payloads` to exactly `expect` (null = refused).",
  vectors,
  invalid,
  payloads,
};
const text = `${JSON.stringify(doc, null, 2)}\n`;

if (process.argv.includes("--check")) {
  const now = readFileSync(OUT, "utf8");
  if (now !== text) {
    console.error("push-e2e-vectors.json is out of date: run node scripts/gen-push-vectors.mjs");
    process.exit(1);
  }
  console.log("push-e2e-vectors.json is current");
} else {
  writeFileSync(OUT, text);
  console.log(`wrote ${OUT}`);
}
