// The platform bridge (`src/platform/`): the `pill.push.v1` envelope against the shared vectors
// (`pill/mobile/test-vectors/push-e2e-vectors.json`, which iOS and Android check too), the payload parser, `pill://`
// and pairing links, platform detection, and the web, native and desktop bridges over mock environments.
//
//   node --test src/platform/platform.test.mjs      (in pill/client/app, after `npm ci`)

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { asEnglish } from "../../test/i18n-english.mjs";
import { loadMany } from "../../test/ts.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const MOBILE = resolve(HERE, "../../../../mobile");
const VECTORS = JSON.parse(readFileSync(resolve(MOBILE, "test-vectors/push-e2e-vectors.json"), "utf8"));

const [crypto, links, platform, native, web] = await loadMany(["platform/pushCrypto", "platform/deepLink", "platform/index", "platform/native", "platform/web"]);

const rejectsWith = async (promise, reason) => {
  await assert.rejects(promise, (e) => {
    assert.equal(e.name, "PushCryptoError", `${e.name}: ${e.message}`);
    assert.equal(e.reason, reason, `expected ${reason}, got ${e.reason} (${e.message})`);
    return true;
  });
};

// ------------------------------------------------------------------------------------------------- vectors

test("the vectors file is what the generator writes", () => {
  const out = execFileSync(process.execPath, [resolve(MOBILE, "scripts/gen-push-vectors.mjs"), "--check"], { encoding: "utf8" });
  assert.match(out, /current/);
  assert.equal(VECTORS.scheme, "pill.push.v1");
  assert.ok(VECTORS.vectors.length >= 3 && VECTORS.invalid.length >= 10 && VECTORS.payloads.length >= 10);
});

for (const v of VECTORS.vectors) {
  test(`vector ${v.name}: keys, key id, info and envelope match byte for byte`, async () => {
    assert.equal(await crypto.pushPublicKeyOf(v.device_sk), v.device_pk);
    assert.equal(await crypto.computePushKeyId(v.device_pk), v.push_key_id);
    assert.equal(crypto.toHex(crypto.pushInfo(v.hub_id, v.device_id)), v.info_hex);
    if (v.reseal) {
      assert.equal(await crypto.pushPublicKeyOf(v.eph_sk), v.eph_pk);
      const sealed = await crypto.sealPush({ devicePk: v.device_pk, hubId: v.hub_id, deviceId: v.device_id, plaintext: v.plaintext, ephSk: v.eph_sk, nonce: v.nonce });
      assert.equal(sealed, v.ct);
    } else {
      // Opens only: a wire key with bit 255 set (no private key has it), or an envelope past the 2800 a hub seals.
      const raw = crypto.fromBase64Url(v.eph_pk);
      assert.ok((raw[31] & 0x80) !== 0 || crypto.fromBase64Url(v.ct).length > crypto.MAX_SEALED_ENVELOPE, v.name);
    }
    const env = crypto.fromBase64Url(v.ct);
    assert.equal(env[0], 1);
    assert.equal(crypto.toBase64Url(env.subarray(1, 33)), v.eph_pk);
    assert.equal(crypto.toBase64Url(env.subarray(33, 45)), v.nonce);
  });

  test(`vector ${v.name}: opens to the exact plaintext and parses`, async () => {
    const plain = await crypto.openPush({ deviceSk: v.device_sk, hubId: v.hub_id, deviceId: v.device_id, ct: v.ct });
    assert.equal(plain, v.plaintext);
    const payload = await crypto.decryptPushPayload({ deviceSk: v.device_sk, hubId: v.hub_id, deviceId: v.device_id, ct: v.ct });
    const raw = JSON.parse(v.plaintext);
    assert.equal(payload.id, raw.id);
    assert.equal(payload.kind, raw.kind);
    assert.equal(payload.deep_link, raw.deep_link ?? null);
    assert.equal(payload.collapse_id, raw.collapse_id ?? null);
    assert.equal(payload.badge, raw.badge ?? null);
    assert.deepEqual(payload.quick_approve, raw.quick_approve ?? null);
  });
}

for (const v of VECTORS.invalid) {
  test(`invalid envelope ${v.name} is refused (${v.reason})`, async () => {
    await rejectsWith(crypto.openPush({ deviceSk: v.device_sk, hubId: v.hub_id, deviceId: v.device_id, ct: v.ct }), v.reason);
  });
}

for (const p of VECTORS.payloads) {
  test(`payload ${p.name} parses to exactly what every device reads`, () => {
    assert.deepEqual(crypto.parsePushPayload(p.json), p.expect);
  });
}

// ------------------------------------------------------------------------------------------- the envelope

test("a fresh key pair seals and opens; every changed byte and every other key is refused", async () => {
  const device = await crypto.generatePushKeyPair();
  const other = await crypto.generatePushKeyPair();
  const msg = JSON.stringify({ v: 1, id: "ntf_round", kind: "agent_ping", title: "Hi", body: "x".repeat(500) });
  const ct = await crypto.sealPush({ devicePk: device.pk, hubId: "hub-a", deviceId: "dev-a", plaintext: msg });
  assert.equal(await crypto.openPush({ deviceSk: device.sk, hubId: "hub-a", deviceId: "dev-a", ct }), msg);
  // Two seals of the same message differ (fresh ephemeral key and nonce).
  assert.notEqual(await crypto.sealPush({ devicePk: device.pk, hubId: "hub-a", deviceId: "dev-a", plaintext: msg }), ct);
  await rejectsWith(crypto.openPush({ deviceSk: other.sk, hubId: "hub-a", deviceId: "dev-a", ct }), "aead");
  const bytes = crypto.fromBase64Url(ct);
  for (const at of [1, 20, 32, 33, 44, 45, 60, bytes.length - 17, bytes.length - 1]) {
    const bad = new Uint8Array(bytes);
    bad[at] ^= 0x80;
    await rejectsWith(crypto.openPush({ deviceSk: device.sk, hubId: "hub-a", deviceId: "dev-a", ct: crypto.toBase64Url(bad) }), "aead");
  }
});

test("a key agreement with a low-order point is refused, never used as a zero key", async () => {
  const device = await crypto.generatePushKeyPair();
  // 0 and 1 are low-order points on Curve25519: X25519 with either gives all zeros.
  for (const point of [new Uint8Array(32), Uint8Array.from({ length: 32 }, (_, i) => (i === 0 ? 1 : 0))]) {
    const env = new Uint8Array(61);
    env[0] = 1;
    env.set(point, 1);
    await rejectsWith(crypto.openPush({ deviceSk: device.sk, hubId: "h", deviceId: "d", ct: crypto.toBase64Url(env) }), "zero_shared");
  }
  await rejectsWith(crypto.sealPush({ devicePk: crypto.toBase64Url(new Uint8Array(32)), hubId: "h", deviceId: "d", plaintext: "{}" }), "zero_shared");
});

// ------------------------------------------------------------- without X25519 in WebCrypto (older engines)

// Android System WebView before 133, Safari before 17 and Firefox before 130 know no X25519: WebCrypto answers
// `NotSupportedError`, and the envelope's key agreement comes from `sync/src/pill_link/curve25519.ts` instead.
const ALGORITHM_AT = { importKey: 2, generateKey: 0, deriveBits: 0, exportKey: -1 };
let refusedX25519 = 0;

const algorithmName = (method, args) => {
  const alg = ALGORITHM_AT[method] < 0 ? args[1]?.algorithm : args[ALGORITHM_AT[method]];
  return String(typeof alg === "string" ? alg : (alg?.name ?? "")).toUpperCase();
};

/** Runs `fn` with WebCrypto refusing X25519 as `error` (`NotSupportedError`, as Chromium does), then puts it back. */
async function withoutX25519(fn, error = "NotSupportedError") {
  const subtle = globalThis.crypto.subtle;
  for (const method of Object.keys(ALGORITHM_AT)) {
    const real = subtle[method].bind(subtle);
    Object.defineProperty(subtle, method, {
      configurable: true,
      writable: true,
      value: (...args) => {
        if (algorithmName(method, args) === "X25519") {
          refusedX25519++;
          return Promise.reject(new DOMException("Algorithm: Unrecognized name", error));
        }
        return real(...args);
      },
    });
  }
  refusedX25519 = 0;
  try {
    return await fn();
  } finally {
    for (const method of Object.keys(ALGORITHM_AT)) delete subtle[method];
    assert.equal(Object.hasOwn(subtle, "importKey"), false, "WebCrypto put back");
  }
}

test("without X25519 in WebCrypto, every vector still matches byte for byte (keys, seal and open)", async () => {
  await withoutX25519(async () => {
    for (const v of VECTORS.vectors) {
      assert.equal(await crypto.pushPublicKeyOf(v.device_sk), v.device_pk, v.name);
      if (v.reseal) {
        assert.equal(await crypto.pushPublicKeyOf(v.eph_sk), v.eph_pk, v.name);
        const sealed = await crypto.sealPush({ devicePk: v.device_pk, hubId: v.hub_id, deviceId: v.device_id, plaintext: v.plaintext, ephSk: v.eph_sk, nonce: v.nonce });
        assert.equal(sealed, v.ct, v.name);
      }
      assert.equal(await crypto.openPush({ deviceSk: v.device_sk, hubId: v.hub_id, deviceId: v.device_id, ct: v.ct }), v.plaintext, v.name);
      const payload = await crypto.decryptPushPayload({ deviceSk: v.device_sk, hubId: v.hub_id, deviceId: v.device_id, ct: v.ct });
      assert.equal(payload.id, JSON.parse(v.plaintext).id, v.name);
    }
    for (const v of VECTORS.invalid) {
      await rejectsWith(crypto.openPush({ deviceSk: v.device_sk, hubId: v.hub_id, deviceId: v.device_id, ct: v.ct }), v.reason);
    }
    // The fallback was what ran: WebCrypto was asked for X25519, and refused.
    assert.ok(refusedX25519 > 0);
  });
});

test("keys and envelopes made with and without X25519 in WebCrypto open on the other", async () => {
  const msg = JSON.stringify({ v: 1, id: "ntf_fallback", kind: "agent_ping", title: "Hi", body: "y".repeat(300) });
  // A device on an older WebView, a hub (or newer device) with WebCrypto's X25519, and back.
  const older = await withoutX25519(() => crypto.generatePushKeyPair());
  assert.equal(await crypto.pushPublicKeyOf(older.sk), older.pk);
  const sealedNative = await crypto.sealPush({ devicePk: older.pk, hubId: "hub-a", deviceId: "dev-a", plaintext: msg });
  assert.equal(await withoutX25519(() => crypto.openPush({ deviceSk: older.sk, hubId: "hub-a", deviceId: "dev-a", ct: sealedNative })), msg);

  const newer = await crypto.generatePushKeyPair();
  assert.equal(await withoutX25519(() => crypto.pushPublicKeyOf(newer.sk)), newer.pk);
  const sealedOld = await withoutX25519(() => crypto.sealPush({ devicePk: newer.pk, hubId: "hub-a", deviceId: "dev-a", plaintext: msg }));
  assert.equal(await crypto.openPush({ deviceSk: newer.sk, hubId: "hub-a", deviceId: "dev-a", ct: sealedOld }), msg);
  assert.equal((await crypto.decryptPushPayload({ deviceSk: newer.sk, hubId: "hub-a", deviceId: "dev-a", ct: sealedOld })).id, "ntf_fallback");

  await withoutX25519(async () => {
    // Another key, another hub or device, or a changed byte: refused as with WebCrypto.
    await rejectsWith(crypto.openPush({ deviceSk: newer.sk, hubId: "hub-a", deviceId: "dev-a", ct: sealedNative }), "aead");
    await rejectsWith(crypto.openPush({ deviceSk: older.sk, hubId: "hub-b", deviceId: "dev-a", ct: sealedNative }), "aead");
    const bytes = crypto.fromBase64Url(sealedNative);
    for (const at of [1, 33, 45, bytes.length - 1]) {
      const bad = new Uint8Array(bytes);
      bad[at] ^= 0x80;
      await rejectsWith(crypto.openPush({ deviceSk: older.sk, hubId: "hub-a", deviceId: "dev-a", ct: crypto.toBase64Url(bad) }), "aead");
    }
    // A low-order point gives all zeros: refused, never used as a key, on either side.
    await rejectsWith(crypto.sealPush({ devicePk: crypto.toBase64Url(new Uint8Array(32)), hubId: "h", deviceId: "d", plaintext: "{}" }), "zero_shared");
    const env = new Uint8Array(61);
    env[0] = 1;
    await rejectsWith(crypto.openPush({ deviceSk: older.sk, hubId: "h", deviceId: "d", ct: crypto.toBase64Url(env) }), "zero_shared");
  });
});

test("only NotSupportedError falls back: WebCrypto's other X25519 errors still refuse the key", async () => {
  const v = VECTORS.vectors[0];
  for (const error of ["DataError", "OperationError", "SyntaxError"]) {
    await withoutX25519(async () => {
      await rejectsWith(crypto.pushPublicKeyOf(v.device_sk), "key");
      await rejectsWith(crypto.openPush({ deviceSk: v.device_sk, hubId: v.hub_id, deviceId: v.device_id, ct: v.ct }), "key");
      await rejectsWith(crypto.sealPush({ devicePk: v.device_pk, hubId: v.hub_id, deviceId: v.device_id, plaintext: "{}" }), "key");
    }, error);
  }
  // With WebCrypto whole again, the same calls work.
  assert.equal(await crypto.pushPublicKeyOf(v.device_sk), v.device_pk);
});

// ------------------------------------------------------------- secret bytes wiped once used

// The same module again, with `curve25519.ts`'s X25519 watched: every scalar it is handed (where WebCrypto lacks X25519,
// the fallback's own copy of the private key) and every shared secret it gives back.
const CURVE = "../../../sync/src/pill_link/curve25519.js";
const [watchedCrypto] = await loadMany(["platform/pushCrypto"], {
  [CURVE]: `import { isAlgorithmUnsupported, x25519 as realX25519, x25519PublicKey as realX25519PublicKey } from "${CURVE}";
const x25519 = (s, u) => { globalThis.__pillPushHeld.scalars.push(s); const out = realX25519(s, u); globalThis.__pillPushHeld.shared.push(out); return out; };
const x25519PublicKey = (s) => { globalThis.__pillPushHeld.scalars.push(s); return realX25519PublicKey(s); };`,
});

/**
 * Runs `fn` keeping the secret bytes WebCrypto is handed (the PKCS#8 wrapper; the raw HKDF input, which is the shared
 * secret; the raw AES-GCM key HKDF gave) and getRandomValues' 32-byte draws, then puts both back.
 */
async function watchingSecrets(fn) {
  const subtle = globalThis.crypto.subtle;
  const seen = { pkcs8: [], hkdf: [], aes: [], drawn: [] };
  const own = Object.getOwnPropertyDescriptor(subtle, "importKey");
  const importKey = subtle.importKey;
  Object.defineProperty(subtle, "importKey", {
    configurable: true,
    writable: true,
    value: (...args) => {
      if (args[0] === "pkcs8") seen.pkcs8.push(args[1]);
      const alg = algorithmName("importKey", args);
      if (args[0] === "raw" && alg === "HKDF") seen.hkdf.push(args[1]);
      if (args[0] === "raw" && alg === "AES-GCM") seen.aes.push(args[1]);
      return importKey.apply(subtle, args);
    },
  });
  const realRandom = globalThis.crypto.getRandomValues.bind(globalThis.crypto);
  Object.defineProperty(globalThis.crypto, "getRandomValues", {
    configurable: true,
    writable: true,
    value: (array) => {
      const out = realRandom(array);
      if (out instanceof Uint8Array && out.length === 32) seen.drawn.push(out);
      return out;
    },
  });
  try {
    await fn();
  } finally {
    delete globalThis.crypto.getRandomValues;
    if (own) Object.defineProperty(subtle, "importKey", own);
    else delete subtle.importKey;
  }
  return seen;
}

test("secret bytes are wiped once used: the key's copies, the shared secret, the PKCS#8 wrapper, HKDF's key, fresh keys", async () => {
  const v = VECTORS.vectors.find((x) => x.reseal);
  const msg = JSON.stringify({ v: 1, id: "ntf_wipe", kind: "agent_ping", title: "Hi" });
  const zero = (bytes) => bytes.every((x) => x === 0);
  // Seal and open, twice each, reach HKDF and AES-GCM (the refused key stops before): each such buffer is wiped.
  const derived = (seen) => {
    assert.equal(seen.hkdf.length, 4, "the shared secret went to HKDF");
    for (const b of seen.hkdf) assert.ok(zero(b), "the shared secret is wiped once HKDF holds it");
    assert.equal(seen.aes.length, 4, "HKDF's output went to AES-GCM");
    for (const b of seen.aes) assert.ok(zero(b), "the AES-GCM key's bytes are wiped once WebCrypto holds them");
  };
  const held = { scalars: [], shared: [] };
  const everyCall = async () => {
    assert.equal(await watchedCrypto.pushPublicKeyOf(v.device_sk), v.device_pk);
    const sealed = await watchedCrypto.sealPush({ devicePk: v.device_pk, hubId: v.hub_id, deviceId: v.device_id, plaintext: v.plaintext, ephSk: v.eph_sk, nonce: v.nonce });
    assert.equal(sealed, v.ct, "the wire format is unchanged");
    assert.equal(await watchedCrypto.openPush({ deviceSk: v.device_sk, hubId: v.hub_id, deviceId: v.device_id, ct: v.ct }), v.plaintext);
    const pair = await watchedCrypto.generatePushKeyPair();
    const fresh = await watchedCrypto.sealPush({ devicePk: pair.pk, hubId: "hub-a", deviceId: "dev-a", plaintext: msg });
    assert.equal(await watchedCrypto.openPush({ deviceSk: pair.sk, hubId: "hub-a", deviceId: "dev-a", ct: fresh }), msg);
    // A refused key is wiped as well.
    await rejectsWith(watchedCrypto.openPush({ deviceSk: v.device_sk, hubId: "h", deviceId: "d", ct: watchedCrypto.toBase64Url(Object.assign(new Uint8Array(61), { 0: 1 })) }), "zero_shared");
  };
  globalThis.__pillPushHeld = held;
  try {
    // Without X25519 in WebCrypto: the key is held as bytes for curve25519.ts, and wiped by `forget` once each call is
    // done (taking `forget` out fails here), as is every shared secret and every buffer of our own.
    const older = await withoutX25519(() => watchingSecrets(everyCall));
    assert.ok(refusedX25519 > 0, "WebCrypto was asked for X25519, and refused");
    assert.ok(held.scalars.length >= 8, `the fallback ran (${held.scalars.length} scalars)`);
    for (const s of held.scalars) assert.ok(zero(s), "the fallback's copy of the private key is wiped");
    assert.ok(held.shared.length >= 5);
    for (const s of held.shared) assert.ok(zero(s), "the shared secret is wiped");
    assert.ok(older.pkcs8.length >= 6, "WebCrypto was asked first");
    for (const b of older.pkcs8) assert.ok(zero(b), "the PKCS#8 wrapper is wiped");
    assert.ok(older.drawn.length >= 2);
    for (const b of older.drawn) assert.ok(zero(b), "a freshly drawn key is wiped once used");
    derived(older);

    // With X25519 in WebCrypto: nothing reaches curve25519.ts, and the wrapper, fresh draws and derived keys are wiped all the same.
    held.scalars.length = 0;
    held.shared.length = 0;
    const newer = await watchingSecrets(everyCall);
    assert.equal(held.scalars.length, 0);
    assert.ok(newer.pkcs8.length >= 6);
    for (const b of newer.pkcs8) assert.ok(zero(b), "the PKCS#8 wrapper is wiped");
    assert.ok(newer.drawn.length >= 2);
    for (const b of newer.drawn) assert.ok(zero(b), "a freshly drawn key is wiped once used");
    // WebCrypto's own X25519 gave the shared secret here: watched only as HKDF's input.
    derived(newer);
  } finally {
    delete globalThis.__pillPushHeld;
  }
  assert.equal(Object.hasOwn(globalThis.crypto.subtle, "importKey"), false, "WebCrypto put back");
  assert.equal(Object.hasOwn(globalThis.crypto, "getRandomValues"), false, "getRandomValues put back");
});

test("a salt digest that fails leaves no shared secret behind: the salt is taken before the key agreement", async () => {
  const v = VECTORS.vectors.find((x) => x.reseal);
  const zero = (bytes) => bytes.every((x) => x === 0);
  const held = { scalars: [], shared: [] };
  const subtle = globalThis.crypto.subtle;
  let digests = 0;
  Object.defineProperty(subtle, "digest", {
    configurable: true,
    writable: true,
    value: () => {
      digests++;
      return Promise.reject(new DOMException("digest failed", "OperationError"));
    },
  });
  globalThis.__pillPushHeld = held;
  try {
    await withoutX25519(async () => {
      const seal = watchedCrypto.sealPush({ devicePk: v.device_pk, hubId: v.hub_id, deviceId: v.device_id, plaintext: v.plaintext, ephSk: v.eph_sk, nonce: v.nonce });
      await assert.rejects(seal, { name: "OperationError" });
      await assert.rejects(watchedCrypto.openPush({ deviceSk: v.device_sk, hubId: v.hub_id, deviceId: v.device_id, ct: v.ct }), { name: "OperationError" });
    });
    assert.equal(digests, 2, "each call failed on its salt");
    assert.ok(held.scalars.length >= 2, "the fallback ran");
    for (const s of held.scalars) assert.ok(zero(s), "the fallback's copy of the private key is wiped");
    // Agreeing before the salt (and then failing on it) would leave the shared secret here, never wiped.
    for (const s of held.shared) assert.ok(zero(s), "no shared secret is left unwiped");
  } finally {
    delete globalThis.__pillPushHeld;
    delete subtle.digest;
  }
  assert.equal(Object.hasOwn(subtle, "digest"), false, "WebCrypto put back");
});

test("base64url is read strictly", () => {
  assert.deepEqual([...crypto.fromBase64Url("AQID")], [1, 2, 3]);
  assert.deepEqual([...crypto.fromBase64Url("-_8")], [0xfb, 0xff]);
  assert.equal(crypto.fromBase64Url("").length, 0);
  for (const bad of ["AQI=", "AQ==", "+/8", "A", "AB", "AQ I", "AQ\n", "ÀQID"]) {
    assert.throws(() => crypto.fromBase64Url(bad), (e) => e.reason === "encoding", bad);
  }
});

test("the key derivation's context is printable ASCII only", () => {
  assert.equal(crypto.toHex(crypto.pushInfo("h", "d")), Buffer.from("pill.push.v1\0h\0d").toString("hex"));
  for (const [hub, dev] of [["", "d"], ["h", ""], ["a b", "d"], ["h", "d\0x"], ["é", "d"], ["x".repeat(129), "d"]]) {
    assert.throws(() => crypto.pushInfo(hub, dev), (e) => e.reason === "context");
  }
});

test("envelopes of the wrong size or version are refused before any key work", async () => {
  const sk = VECTORS.vectors[0].device_sk;
  await rejectsWith(crypto.openPush({ deviceSk: sk, hubId: "h", deviceId: "d", ct: crypto.toBase64Url(new Uint8Array(60)) }), "length");
  await rejectsWith(crypto.openPush({ deviceSk: sk, hubId: "h", deviceId: "d", ct: crypto.toBase64Url(new Uint8Array(3073)) }), "length");
  const v0 = new Uint8Array(61);
  await rejectsWith(crypto.openPush({ deviceSk: sk, hubId: "h", deviceId: "d", ct: crypto.toBase64Url(v0) }), "version");
  // A private key of 16 bytes, well-formed base64url: the wrong size.
  await rejectsWith(crypto.openPush({ deviceSk: "A".repeat(22), hubId: "h", deviceId: "d", ct: VECTORS.vectors[0].ct }), "key");
  await rejectsWith(crypto.openPush({ deviceSk: "short", hubId: "h", deviceId: "d", ct: VECTORS.vectors[0].ct }), "encoding");
  // A hub seals at most 2800 bytes (the provider's 4 KiB with room for the relay's JSON); a device opens up to 3072.
  const pk = VECTORS.vectors[0].device_pk;
  const sized = (n) => JSON.stringify({ v: 1, id: "ntf_big", kind: "agent_ping", body: "x".repeat(n) });
  const overhead = 1 + 32 + 12 + 16 + sized(0).length;
  const fits = await crypto.sealPush({ devicePk: pk, hubId: "h", deviceId: "d", plaintext: sized(2800 - overhead) });
  assert.equal(crypto.fromBase64Url(fits).length, 2800);
  await rejectsWith(crypto.sealPush({ devicePk: pk, hubId: "h", deviceId: "d", plaintext: sized(2801 - overhead) }), "length");
  // Every shared vector is under the sealing ceiling.
  for (const v of VECTORS.vectors.filter((x) => x.reseal)) assert.ok(crypto.fromBase64Url(v.ct).length <= crypto.MAX_SEALED_ENVELOPE, v.name);
  // The vectors pin both ends: an envelope of exactly 3072 bytes opens, and bit 255 of the ephemeral key is ignored.
  assert.ok(VECTORS.vectors.some((x) => crypto.fromBase64Url(x.ct).length === crypto.MAX_ENVELOPE));
  assert.ok(VECTORS.vectors.some((x) => (crypto.fromBase64Url(x.eph_pk)[31] & 0x80) !== 0));
});

test("a payload that is not UTF-8 is refused", async () => {
  // Sealed by hand around bytes that are not UTF-8: the same steps as `sealPush`, with node:crypto.
  const nodeCrypto = await import("node:crypto");
  const v = VECTORS.vectors[0];
  const key = Buffer.from(v.aead_key_hex, "hex");
  const nonce = Buffer.from(v.nonce, "base64url");
  const info = Buffer.from(v.info_hex, "hex");
  const c = nodeCrypto.createCipheriv("aes-256-gcm", key, nonce);
  c.setAAD(info);
  const body = Buffer.concat([c.update(Buffer.from([0xff, 0xfe, 0x7b])), c.final(), c.getAuthTag()]);
  const env = Buffer.concat([Buffer.from([1]), Buffer.from(v.eph_pk, "base64url"), nonce, body]);
  await rejectsWith(crypto.openPush({ deviceSk: v.device_sk, hubId: v.hub_id, deviceId: v.device_id, ct: env.toString("base64url") }), "utf8");
});

test("kept strings are well formed: lone surrogates become U+FFFD, pairs stay", () => {
  assert.equal(crypto.wellFormed("a\ud800b"), "a\ufffdb");
  assert.equal(crypto.wellFormed("\udc00\ud800"), "\ufffd\ufffd");
  assert.equal(crypto.wellFormed("\ud83d\ude80 ok"), "\u{1F680} ok");
  assert.equal(crypto.wellFormed("end\ud83d"), "end\ufffd");
  assert.equal(crypto.wellFormed(""), "");
});

test("link schemes and kinds fold ASCII letters only", () => {
  assert.equal(links.asciiLower("PILL://Inbox"), "pill://inbox");
  assert.equal(links.asciiLower("\u212a\u0130\u0131"), "\u212a\u0130\u0131");
  assert.equal(links.parseDeepLink("pill://tas\u212a/x"), null);
  assert.equal(links.parseDeepLink("p\u0130ll://inbox/x"), null);
  assert.equal(links.isNotificationLink("p\u0131ll://inbox/x"), false);
  assert.equal(links.isNotificationLink("PILL://INBOX/x"), true);
});

test("payload booleans and fractions are not numbers the parser keeps", () => {
  assert.equal(crypto.parsePushPayload('{"v":true,"id":"a","kind":"agent_ping"}'), null);
  assert.equal(crypto.parsePushPayload('{"v":1.5,"id":"a","kind":"agent_ping"}'), null);
  assert.equal(crypto.parsePushPayload('{"v":1,"id":"a","kind":"agent_ping","badge":true}').badge, null);
  assert.equal(crypto.parsePushPayload('{"v":1,"id":"a","kind":"agent_ping","badge":2.5}').badge, null);
  assert.equal(crypto.parsePushPayload('{"v":1,"id":"a","kind":"agent_ping","badge":100000}').badge, null);
  assert.equal(crypto.parsePushPayload('{"v":1,"id":"a","kind":"agent_ping","collapse_id":""}').collapse_id, null);
  assert.equal(crypto.parsePushPayload(`{"v":1,"id":"a","kind":"agent_ping","collapse_id":"${"c".repeat(65)}"}`).collapse_id, null);
  assert.equal(crypto.parsePushPayload('{"v":1,"id":"a","kind":"agent_ping","deep_link":" pill://inbox/x"}').deep_link, null);
});

test("push kinds: every category's the hub sends (`NotificationCategory::kind`), Agent activity among them, and dismiss", async () => {
  const types = await loadMany(["platform/types"]).then(([t]) => t);
  assert.deepEqual([...types.PUSH_KINDS], ["inbox_notice", "inbox_ask_blocking", "inbox_ask_nonblocking", "thread_done", "discussion_done", "agent_activity", "task_done", "agent_ping", "in_app_assistant", "update_available", "dismiss"]);
  // Held to the record's own list: `kind()` in `pill_proto::notifications`, its body alone (other `=> "…"` arms, a
  // sound's wire word, follow it in the file).
  const rust = readFileSync(resolve(HERE, "../../../../crates/proto/src/notifications.rs"), "utf8");
  const from = rust.indexOf("pub fn kind(self)");
  const body = rust.slice(from, rust.indexOf("\n    }\n", from));
  const said = [...body.matchAll(/=> "([a-z_]+)"/g)].map((m) => m[1]);
  // Every kind the hub sends is read here, in its order, and no other.
  assert.deepEqual([...said, "dismiss"], [...types.PUSH_KINDS]);
  const parsed = crypto.parsePushPayload('{"v":1,"id":"ntf_a","kind":"agent_activity","title":"Launch plan","deep_link":"pill://discussion/thr_2?project=prj_1"}');
  assert.equal(parsed.kind, "agent_activity");
  assert.equal(parsed.deep_link, "pill://discussion/thr_2?project=prj_1");
  assert.equal(parsed.quick_approve, null, "never a lock-screen answer");
});

// ------------------------------------------------------------------------------------------------- links

test("pill:// links are read strictly", () => {
  const ok = [
    ["pill://inbox/ask_01M9", { kind: "inbox", id: "ask_01M9" }],
    ["PILL://Inbox/ask_1/", { kind: "inbox", id: "ask_1" }],
    ["pill://thread/thr_1?project=prj_1", { kind: "thread", id: "thr_1", project: "prj_1" }],
    ["pill://discussion/thr_2", { kind: "discussion", id: "thr_2" }],
    ["pill://task/itm_1?outcome=out_1&project=prj_1", { kind: "task", id: "itm_1", project: "prj_1", outcome: "out_1" }],
    ["pill://settings/updates", { kind: "updates" }],
    ["pill://share", { kind: "share" }],
  ];
  for (const [raw, want] of ok) assert.deepEqual(links.parseDeepLink(raw), want, raw);
  const bad = [
    "pill://inbox/",
    "pill://inbox/../etc",
    "pill://inbox/a/b",
    "pill://inbox/a#x",
    "pill://inbox/a?x=1",
    "pill://inbox/a?project=../p",
    "pill://inbox/a?project=a&project=b",
    "pill://thread/a?outcome=out_1",
    "pill://inbox/%2e%2e",
    "pill://inbox/_a",
    `pill://inbox/${"a".repeat(129)}`,
    "pill://settings/x",
    "pill://share?x=1",
    "pill://share/x",
    "pill:inbox/a",
    "javascript:alert(1)//pill://inbox/a",
    "pill://inbox/a b",
    "https://example.com/inbox/a",
    "",
    42,
  ];
  for (const raw of bad) assert.equal(links.parseDeepLink(raw), null, String(raw));
});

// The widgets' links (Wave N7b), from the vectors iOS and Android read too (`test-vectors/widget-vectors.json`): each
// read the one way, taken to the one screen, built back the same, and never one a notification may carry.
const WIDGET = JSON.parse(readFileSync(resolve(MOBILE, "test-vectors/widget-vectors.json"), "utf8"));

test("widget links: the vectors read, open and build back as iOS and Android read them", () => {
  assert.ok(WIDGET.links.length >= 40);
  for (const v of WIDGET.links) {
    const t = links.parseDeepLink(v.raw);
    assert.deepEqual(t, v.target, v.raw);
    assert.equal(links.isNotificationLink(v.raw), v.notification, `notification: ${v.raw}`);
    if (!t) continue;
    assert.equal(links.hashFor(t), v.hash, `hash: ${v.raw}`);
    if (t.kind !== "pair") assert.deepEqual(links.parseDeepLink(links.buildDeepLink(t)), t, `round trip: ${v.raw}`);
  }
});

test("widget links: only what a notification may open is ever a notification link; unsafe ids are never built", () => {
  for (const raw of ["pill://inbox", "pill://home", "pill://project/prj_1", "pill://new", "pill://new?project=prj_1"]) {
    assert.ok(links.parseDeepLink(raw), raw);
    assert.equal(links.isNotificationLink(raw), false, raw);
  }
  assert.equal(links.buildDeepLink({ kind: "inboxList" }), "pill://inbox");
  assert.equal(links.buildDeepLink({ kind: "home" }), "pill://home");
  assert.throws(() => links.buildDeepLink({ kind: "project", id: "../x" }));
  assert.throws(() => links.buildDeepLink({ kind: "new", project: "a b" }));
  assert.equal(links.parseDeepLink("pill://debug-widgets-preview?theme=dark&state=busy&colors=pill"), null, "the native DEBUG preview is never the web app's");
});

test("widget links: no bare pill://dictate; a widget's Dictate is pill://intent/dictate, never a widget or notification link", () => {
  for (const raw of ["pill://dictate", "pill://dictate?project=prj_1", "PILL://DICTATE", "pill://dictate/", "pill://Dictate?project=prj_1"]) {
    assert.equal(links.parseDeepLink(raw), null, raw);
    assert.equal(links.isNotificationLink(raw), false, raw);
  }
  assert.equal(links.hashFor({ kind: "dictate" }), null);
  for (const raw of ["pill://intent/dictate", "pill://intent/dictate?project=prj_1"]) {
    const t = links.parseDeepLink(raw);
    assert.equal(t?.kind, "intent", raw);
    assert.equal(links.hashFor(t), null, "handled by the app (openIntent), never an address");
    assert.equal(links.isNotificationLink(raw), false, raw);
  }
});

const KEY = "A".repeat(42) + "Q";
const HUB = "abcdefghijklmnopqrstuvwxyz234567";

test("pairing links: pill://pair, pill.link and its redirect, each to the one form the pairing screen reads", () => {
  const want = { kind: "pair", link: `https://pill.link/pair/${HUB}#k=${KEY}&t=pd_tok` };
  assert.deepEqual(links.parseDeepLink(`pill://pair?relay=${encodeURIComponent("https://pill.link")}&hub=${HUB}#k=${KEY}&t=pd_tok`), want);
  assert.deepEqual(links.parseDeepLink(`https://pill.link/pair/${HUB}#k=${KEY}&t=pd_tok`), want);
  assert.deepEqual(links.parseDeepLink(`https://pill.link/connect?relay=https://pill.link&hub=${HUB}#k=${KEY}&t=pd_tok`), want);
  assert.deepEqual(links.parseDeepLink(`pill://pair?relay=https://relay.example.com/base&hub=${HUB}#k=${KEY}&t=t1`), {
    kind: "pair",
    link: `https://relay.example.com/pair/${HUB}#k=${KEY}&t=t1`,
  });
  assert.deepEqual(links.parseDeepLink(`pill://pair?relay=http://127.0.0.1:8787&hub=${HUB}#k=${KEY}&t=t1`), {
    kind: "pair",
    link: `http://127.0.0.1:8787/pair/${HUB}#k=${KEY}&t=t1`,
  });
  const bad = [
    `pill://pair?relay=http://relay.example.com&hub=${HUB}#k=${KEY}&t=t`,
    `pill://pair?relay=https://u:p@relay.example.com&hub=${HUB}#k=${KEY}&t=t`,
    `pill://pair?relay=javascript:alert(1)&hub=${HUB}#k=${KEY}&t=t`,
    `pill://pair?relay=https://pill.link&hub=UPPERCASE00000000000000000000000#k=${KEY}&t=t`,
    `pill://pair?relay=https://pill.link&hub=${HUB}#k=hpk_direct&t=t`,
    `pill://pair?relay=https://pill.link&hub=${HUB}#k=${KEY}`,
    `pill://pair?relay=https://pill.link&hub=${HUB}#k=${KEY}&t=bad<token>`,
    `pill://pair?relay=https://pill.link&relay=https://evil.example&hub=${HUB}#k=${KEY}&t=t`,
    `https://pill.link/pair/${HUB}`,
    `https://pill.link:8443/pair/${HUB}#k=${KEY}&t=t`,
    `https://evil.example/pair/${HUB}#k=${KEY}&t=t`,
    `https://pill.link.evil.example/pair/${HUB}#k=${KEY}&t=t`,
    `https://pill.link/pair/${HUB}?x=1#k=${KEY}&t=t`,
  ];
  for (const raw of bad) assert.equal(links.parseDeepLink(raw), null, raw);
});

test("a QR code's text pairs only when it is a pairing link", () => {
  assert.deepEqual(links.parsePairingText(`  https://hub.example.com/#k=hpk_0123456789abcdef0123&t=pd_x  `), {
    kind: "pair",
    link: "https://hub.example.com/#k=hpk_0123456789abcdef0123&t=pd_x",
  });
  assert.deepEqual(links.parsePairingText(`http://localhost:7300/#k=hpk_abc&t=pd_x`), { kind: "pair", link: "http://localhost:7300/#k=hpk_abc&t=pd_x" });
  // A Tailscale address over plain http: WireGuard carries it encrypted.
  assert.deepEqual(links.parsePairingText(`http://100.64.0.10:7420/#k=hpk_abc&t=pd_x`), { kind: "pair", link: "http://100.64.0.10:7420/#k=hpk_abc&t=pd_x" });
  assert.equal(links.parsePairingText(`http://[fd7a:115c:a1e0::1]:7420/#k=hpk_abc&t=pd_x`)?.kind, "pair");
  assert.equal(links.parsePairingText(`https://pill.link/pair/${HUB}#k=${KEY}&t=t`).kind, "pair");
  for (const bad of [
    "http://hub.example.com/#k=hpk_abc&t=pd_x",
    "http://100.128.0.1:7420/#k=hpk_abc&t=pd_x",
    "http://100.63.255.255:7420/#k=hpk_abc&t=pd_x",
    "http://[fd7a:115c:a1e1::1]:7420/#k=hpk_abc&t=pd_x",
    "http://192.168.1.20:7420/#k=hpk_abc&t=pd_x",
    "https://hub.example.com/#k=not_a_key&t=pd_x",
    "https://hub.example.com/",
    "pill://inbox/ask_1",
    "javascript:alert(1)#k=hpk_a&t=b",
    "WIFI:S:home;T:WPA;P:secret;;",
  ]) {
    assert.equal(links.parsePairingText(bad), null, bad);
  }
});

test("links are built back, and only notification links may sit in a notification", () => {
  assert.equal(links.buildDeepLink({ kind: "inbox", id: "ask_1" }), "pill://inbox/ask_1");
  assert.equal(links.buildDeepLink({ kind: "task", id: "itm_1", project: "prj_1", outcome: "out_1" }), "pill://task/itm_1?project=prj_1&outcome=out_1");
  assert.equal(links.buildDeepLink({ kind: "share" }), "pill://share");
  for (const t of [{ kind: "thread", id: "thr_9", project: "prj_2" }, { kind: "discussion", id: "d_1" }, { kind: "task", id: "i", outcome: "o" }]) {
    assert.deepEqual(links.parseDeepLink(links.buildDeepLink(t)), t);
  }
  assert.throws(() => links.buildDeepLink({ kind: "inbox", id: "../x" }));
  assert.equal(links.isNotificationLink("pill://inbox/ask_1"), true);
  assert.equal(links.isNotificationLink("pill://share"), false);
  assert.equal(links.isNotificationLink(`https://pill.link/pair/${HUB}#k=${KEY}&t=t`), false);
  assert.equal(links.isNotificationLink(`pill://pair?relay=https://pill.link&hub=${HUB}#k=${KEY}&t=t`), false);
});

test("a link opens the app's own address", () => {
  assert.equal(links.hashFor({ kind: "inbox", id: "ask_1" }), "#/inbox/ask_1");
  assert.equal(links.hashFor({ kind: "thread", id: "thr_1" }), "#/t/thr_1");
  assert.equal(links.hashFor({ kind: "discussion", id: "thr_2", project: "prj_1" }), "#/p/prj_1/t/thr_2");
  assert.equal(links.hashFor({ kind: "task", id: "itm_1", project: "prj_1", outcome: "out_1" }), "#/p/prj_1/o/out_1/i/itm_1");
  assert.equal(links.hashFor({ kind: "task", id: "itm_1" }), null);
  assert.equal(links.hashFor({ kind: "share" }), null);
});

// ------------------------------------------------------------------------------------------- detection

test("the platform is read from the shells' globals, and only mobile is connect-only", () => {
  const cap = (p) => ({ isNativePlatform: () => true, getPlatform: () => p });
  assert.equal(platform.detectPlatform({}), "web");
  assert.equal(platform.detectPlatform({ Capacitor: cap("ios") }), "ios");
  assert.equal(platform.detectPlatform({ Capacitor: cap("android") }), "android");
  assert.equal(platform.detectPlatform({ Capacitor: { isNativePlatform: () => false, getPlatform: () => "web" } }), "web");
  assert.equal(platform.detectPlatform({ Capacitor: { isNativePlatform: () => { throw new Error("x"); } } }), "web");
  assert.equal(platform.detectPlatform({ Capacitor: cap("windows") }), "web");
  assert.equal(platform.detectPlatform({ __PILL_DESKTOP__: {} }), "desktop");
  assert.equal(platform.detectPlatform({ __TAURI_INTERNALS__: {} }), "desktop");
  assert.equal(platform.isConnectOnly("ios"), true);
  assert.equal(platform.isConnectOnly("android"), true);
  assert.equal(platform.isConnectOnly("web"), false);
  assert.equal(platform.isConnectOnly("desktop"), false);
  assert.equal(platform.createPlatform({ Capacitor: cap("ios") }).connectOnly, true);
  assert.equal(platform.createPlatform({}).connectOnly, false);
  // In Node (no Capacitor, no desktop): the web.
  platform.resetPlatform();
  assert.equal(platform.getPlatform().kind, "web");
  assert.equal(platform.getPlatform(), platform.getPlatform());
  assert.equal(platform.isConnectOnly(), false);
});

// ------------------------------------------------------------------------------------------- native bridge

function mockPlugin(answers = {}) {
  const calls = [];
  const listeners = new Map();
  const removed = [];
  const plugin = {
    addListener(event, fn) {
      listeners.set(event, fn);
      return Promise.resolve({ remove: () => removed.push(event) });
    },
  };
  for (const [name, answer] of Object.entries(answers)) {
    plugin[name] = async (args) => {
      calls.push([name, args]);
      if (answer instanceof Error) throw answer;
      return typeof answer === "function" ? answer(args) : answer;
    };
  }
  return { plugin, calls, listeners, removed };
}

test("Android alone gives the page its way to a plain hub, and only a whole answer is believed", async () => {
  const token = "ab".repeat(32);
  const way = (kind, answer) => native.createNativeBridge(kind, mockPlugin({ hubBridgeInfo: answer }).plugin).plainWay;
  assert.deepEqual(await way("android", { port: 40123, token })(), { port: 40123, token });
  for (const bad of [{}, { port: 0, token }, { port: 65536, token }, { port: 1.5, token }, { port: "40123", token }, { port: 40123, token: "ab" }, { port: 40123, token: token.toUpperCase() }, { port: 40123, token: `${token}/` }, { port: 40123 }, new Error("no")]) {
    assert.equal(await way("android", bad)(), null, JSON.stringify(bad));
  }
  // iOS asks a hub itself (App Transport Security names the ranges), and so did an Android app from before the bridge.
  assert.equal(way("ios", { port: 40123, token }), undefined);
  assert.equal(native.createNativeBridge("android", mockPlugin({}).plugin).plainWay, undefined);
  // Before any hub is asked, and handed to the engine's worker, whose sockets are its own.
  const main = readFileSync(resolve(HERE, "../main.tsx"), "utf8");
  const config = main.slice(main.indexOf("async function config()"));
  const at = (what) => {
    const i = config.indexOf(what);
    assert.ok(i > 0, what);
    return i;
  };
  assert.ok(at("openedLink()") < at("plainWay?.()") && at("plainWay?.()") < at("await askOwn("), "after the link leaves the address, before a hub is asked");
  assert.match(main, /const askOwn = \(\) => ask\(location\.origin,/);
  assert.match(readFileSync(resolve(HERE, "../sync.ts"), "utf8"), /\.\.\.\(plainWay \? \{ plainWay \} : \{\}\)/);
});

test("the native bridge calls PillNative and believes only well-formed answers", async () => {
  const v = VECTORS.vectors[0];
  const { plugin, calls } = mockPlugin({
    vaultGet: ({ key }) => ({ value: key === "hub.token" ? "tok" : null }),
    vaultSet: {},
    vaultDelete: {},
    pushPermission: ({ request }) => ({ state: request ? "granted" : "prompt" }),
    pushRegister: { provider: "apns", token: "ab12", environment: "sandbox", pushPub: v.device_pk, pushKeyId: v.push_key_id },
    quickAnswersTake: { answers: [{ askId: "ask_1", value: "yes", at: 1 }, { askId: "../x", value: "yes", at: 2 }, { askId: "ask_2", value: "", at: 3 }, null, { askId: "ask_3", value: "no", at: "x" }] },
    biometricsAvailable: { kind: "face" },
    biometricsAuthenticate: { ok: true },
    qrScan: { text: "https://hub.example.com/#k=hpk_a&t=b" },
    getPendingShare: { share: { text: "hello", url: 5 } },
    keyboardInset: { height: 301.6 },
    voiceRequestPermission: { state: "denied" },
    appUrlOpen: { url: "pill://inbox/ask_9" },
    notifyLocal: { shown: true },
    shareOut: { completed: true },
  });
  const b = native.createNativeBridge("ios", plugin);
  assert.equal(b.kind, "ios");
  assert.equal(b.connectOnly, true);
  assert.equal(await b.vault.get("hub.token"), "tok");
  assert.equal(await b.vault.set("hub.token", "x"), true);
  // The push key, the lock-screen queue and the shared item are the native side's alone.
  for (const key of ["push.sk", "qa.queue", "share.pending", "BAD KEY"]) {
    assert.equal(await b.vault.get(key), null);
    assert.equal(await b.vault.set(key, "x"), false);
    assert.equal(await b.vault.delete(key), false);
  }
  assert.deepEqual(
    calls.filter(([n]) => n.startsWith("vault")).map(([n, a]) => [n, a.key]),
    [["vaultGet", "hub.token"], ["vaultSet", "hub.token"]],
  );
  assert.equal(await b.push.permission(), "prompt");
  assert.equal(await b.push.permission(true), "granted");
  assert.deepEqual(await b.push.register(v.hub_id, v.device_id), { provider: "apns", token: "ab12", environment: "sandbox", pushPub: v.device_pk, pushKeyId: v.push_key_id });
  assert.deepEqual(calls.find(([n]) => n === "pushRegister")[1], { hubId: v.hub_id, deviceId: v.device_id });
  assert.equal(await b.push.register("bad hub", "d"), null);
  assert.deepEqual(await b.push.takeQuickAnswers(), [{ askId: "ask_1", value: "yes", at: 1 }]);
  assert.equal(await b.biometrics.available(), "face");
  assert.equal(await b.biometrics.authenticate("Unlock Pill"), true);
  assert.equal(await b.scanQr(), "https://hub.example.com/#k=hpk_a&t=b");
  assert.deepEqual(await b.share.pending(), { text: "hello" });
  assert.equal(await b.share.out({ text: "hi" }), true);
  assert.equal(await b.share.out({}), false);
  assert.equal(await b.keyboard.inset(), 302);
  assert.equal(await b.voice.requestPermission(), "denied");
  assert.deepEqual(await b.links.launch(), { kind: "inbox", id: "ask_9" });
  assert.equal(await b.push.notifyLocal({ title: "t", body: "b", deepLink: "javascript:x" }), true);
  assert.equal(calls.find(([n]) => n === "notifyLocal")[1].deepLink, undefined);
  // A pairing link or the share inbox never rides on a notification.
  await b.push.notifyLocal({ title: "t", body: "b", deepLink: `https://pill.link/pair/${HUB}#k=${KEY}&t=t` });
  await b.push.notifyLocal({ title: "t", body: "b", deepLink: "pill://share" });
  await b.push.notifyLocal({ title: "t", body: "b", deepLink: "pill://thread/thr_1" });
  assert.deepEqual(calls.filter(([n]) => n === "notifyLocal").slice(1).map(([, a]) => a.deepLink), [undefined, undefined, "pill://thread/thr_1"]);
});

test("a QR scan says why the camera could not be used; a cancel says nothing; the device says whether it is secure", async () => {
  const coded = (code, words = "x") => Object.assign(new Error(words), { code });
  for (const [code, reason, words] of [["DENIED", "denied"], ["PERMISSION_DENIED", "denied"], ["UNAVAILABLE", "unavailable"], ["BUSY", "busy"], ["WEIRD", "error"], ["UNAVAILABLE", "error", "No view to present from"]]) {
    const b = native.createNativeBridge("ios", mockPlugin({ qrScan: coded(code, words) }).plugin);
    await assert.rejects(b.scanQr(), (e) => {
      assert.ok(e instanceof platform.QrScanError, e.name);
      assert.equal(e.reason, reason, code);
      return true;
    });
  }
  assert.equal(await native.createNativeBridge("ios", mockPlugin({ qrScan: { text: null } }).plugin).scanQr(), null, "cancelled");
  assert.equal(await native.createNativeBridge("android", mockPlugin({ biometricsAvailable: { kind: "none", secure: true } }).plugin).biometrics.deviceSecure(), true);
  assert.equal(await native.createNativeBridge("ios", mockPlugin({ biometricsAvailable: { kind: "none", secure: false } }).plugin).biometrics.deviceSecure(), false);
  // An older shell that says nothing of it, or a failing one: secure, so the App lock stays shut.
  assert.equal(await native.createNativeBridge("ios", mockPlugin({ biometricsAvailable: { kind: "face" } }).plugin).biometrics.deviceSecure(), true);
  assert.equal(await native.createNativeBridge("ios", mockPlugin({ biometricsAvailable: new Error("x") }).plugin).biometrics.deviceSecure(), true);
});

test("a push registration whose key id is not its key's is refused", async () => {
  const v = VECTORS.vectors[0];
  const wrong = { provider: "fcm", token: "t", environment: "production", pushPub: v.device_pk, pushKeyId: "0000000000000000" };
  assert.equal(await native.checkRegistration(wrong), null);
  assert.deepEqual(await native.checkRegistration({ ...wrong, pushKeyId: v.push_key_id }), { ...wrong, pushKeyId: v.push_key_id, environment: null });
  assert.equal(await native.checkRegistration({ ...wrong, provider: "webpush", pushKeyId: v.push_key_id }), null);
  assert.equal(await native.checkRegistration({ ...wrong, pushPub: "short", pushKeyId: v.push_key_id }), null);
  assert.equal(await native.checkRegistration(null), null);
});

test("the native bridge says no, never throws, when the plugin is missing or fails", async () => {
  for (const plugin of [null, mockPlugin({ vaultGet: new Error("x"), pushPermission: new Error("x"), qrScan: new Error("cancelled"), quickAnswersTake: new Error("x"), pushRegister: new Error("x") }).plugin]) {
    const b = native.createNativeBridge("android", plugin);
    assert.equal(await b.vault.get("a"), null);
    assert.equal(await b.vault.set("a", "b"), false);
    assert.equal(await b.push.permission(true), "denied");
    assert.equal(await b.push.register("h", "d"), null);
    assert.deepEqual(await b.push.takeQuickAnswers(), []);
    assert.equal(await b.scanQr(), null);
    assert.equal(await b.biometrics.available(), "none");
    assert.equal(await b.biometrics.authenticate("x"), false);
    assert.equal(await b.keyboard.inset(), 0);
    assert.equal(await b.links.launch(), null);
    await b.haptics.impact();
    await b.haptics.notify("success");
    const off = b.keyboard.onInset(() => {});
    off();
  }
});

test("native events reach their listeners until taken off", async () => {
  const { plugin, listeners, removed } = mockPlugin({});
  const b = native.createNativeBridge("android", plugin);
  const opened = [];
  const heights = [];
  let resumed = 0;
  const offOpen = b.links.onOpen((t) => opened.push(t));
  const offInset = b.keyboard.onInset((h) => heights.push(h));
  const offResume = b.onResume(() => resumed++);
  let rotated = 0;
  const offToken = b.push.onTokenChange(() => rotated++);
  await new Promise((r) => setTimeout(r, 0));
  listeners.get("pushToken")({ token: "secret-token-never-handed-to-the-page" });
  assert.equal(rotated, 1);
  offToken();
  listeners.get("appUrlOpen")({ url: "pill://thread/thr_1" });
  listeners.get("appUrlOpen")({ url: "https://evil.example/" });
  listeners.get("appUrlOpen")(null);
  listeners.get("keyboardInset")({ height: 280 });
  listeners.get("keyboardInset")({ height: -3 });
  listeners.get("resume")({});
  assert.deepEqual(opened, [{ kind: "thread", id: "thr_1" }]);
  assert.deepEqual(heights, [280, 0]);
  assert.equal(resumed, 1);
  offOpen();
  offInset();
  offResume();
  assert.deepEqual(removed.sort(), ["appUrlOpen", "keyboardInset", "pushToken", "resume"]);
  listeners.get("appUrlOpen")({ url: "pill://thread/thr_2" });
  assert.equal(opened.length, 1);
});

test("a native resume says how the app came back; one that does not say (an app from before) is back from the background", async () => {
  for (const kind of ["ios", "android"]) {
    const { plugin, listeners } = mockPlugin({});
    const b = native.createNativeBridge(kind, plugin);
    const got = [];
    b.onResume((info) => got.push(info));
    await new Promise((r) => setTimeout(r, 0));
    for (const d of [{ fromBackground: true }, { fromBackground: false }, {}, null, undefined]) listeners.get("resume")(d);
    assert.deepEqual(got, [true, false, true, true, true].map((fromBackground) => ({ fromBackground })), kind);
  }
});

test("the native keyboard's animation length reaches the listener when said, and is left out when not (#22178)", async () => {
  const { plugin, listeners } = mockPlugin({});
  const b = native.createNativeBridge("ios", plugin);
  const seen = [];
  const off = b.keyboard.onInset((h, meta) => seen.push([h, meta]));
  await new Promise((r) => setTimeout(r, 0));
  const fire = listeners.get("keyboardInset");
  fire({ height: 336.4, duration: 250 });
  fire({ height: 0, duration: 0 });
  fire({ height: 336, duration: 249.6 });
  // A change with no animation (a hardware keyboard, Android 8-10), or an older build: the height alone, as before.
  fire({ height: 280 });
  for (const duration of [-1, Number.NaN, "250", null]) fire({ height: 100, duration });
  assert.deepEqual(seen, [
    [336, { duration: 250 }],
    [0, { duration: 0 }],
    [336, { duration: 250 }],
    [280, undefined],
    [100, undefined],
    [100, undefined],
    [100, undefined],
    [100, undefined],
  ]);
  off();
});

test("the native iOS app's word that the foot is a bar (an iPad's Shortcuts Bar) reaches the listener; a keyboard's is left out", async () => {
  const { plugin, listeners } = mockPlugin({});
  const b = native.createNativeBridge("ios", plugin);
  const seen = [];
  const off = b.keyboard.onInset((h, meta) => seen.push([h, meta]));
  await new Promise((r) => setTimeout(r, 0));
  const fire = listeners.get("keyboardInset");
  fire({ height: 89, duration: 0, bar: true });
  fire({ height: 89, bar: true });
  // The whole keyboard (bar: false), or a build that never says: the height alone.
  fire({ height: 280, bar: false });
  fire({ height: 280 });
  assert.deepEqual(seen, [
    [89, { duration: 0, bar: true }],
    [89, { bar: true }],
    [280, undefined],
    [280, undefined],
  ]);
  off();
});

test("Wave C2: the Android app's keyboard length reaches the listener as iOS's does, and is left out when not said", async () => {
  const { plugin, listeners } = mockPlugin({});
  const b = native.createNativeBridge("android", plugin);
  const seen = [];
  const off = b.keyboard.onInset((h, meta) => seen.push([h, meta]));
  await new Promise((r) => setTimeout(r, 0));
  const fire = listeners.get("keyboardInset");
  // onStart: where the keys go and how long they take; onEnd, when the rest differs: 0; a change not animated: none.
  fire({ height: 300.4, duration: 220 });
  fire({ height: 296, duration: 0 });
  fire({ height: 0, duration: 199.6 });
  fire({ height: 312 });
  assert.deepEqual(seen, [
    [300, { duration: 220 }],
    [296, { duration: 0 }],
    [0, { duration: 200 }],
    [312, undefined],
  ]);
  off();
});

test("PillNative is found through registerPlugin, or Plugins", () => {
  const p = {};
  assert.equal(native.pillNativeOf({ registerPlugin: (n) => (n === "PillNative" ? p : null) }), p);
  assert.equal(native.pillNativeOf({ Plugins: { PillNative: p } }), p);
  assert.equal(native.pillNativeOf({ registerPlugin: () => { throw new Error("x"); } }), null);
  assert.equal(native.pillNativeOf(undefined), null);
});

// ----------------------------------------------------------------------------------------------- web bridge

function mockWeb({ permission = "default", share, answer = "granted" } = {}) {
  const store = new Map();
  const shown = [];
  const docListeners = new Set();
  const vvListeners = new Set();
  class FakeNotification {
    static permission = permission;
    static async requestPermission() {
      FakeNotification.permission = answer;
      return answer;
    }
    constructor(title, options) {
      this.onclick = null;
      shown.push({ title, options, n: this });
    }
    close() {}
  }
  const env = {
    localStorage: { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v), removeItem: (k) => store.delete(k) },
    Notification: FakeNotification,
    navigator: share ? { share } : {},
    visualViewport: { height: 500, offsetTop: 0, addEventListener: (_, f) => vvListeners.add(f), removeEventListener: (_, f) => vvListeners.delete(f) },
    innerHeight: 800,
    document: { visibilityState: "visible", addEventListener: (_, f) => docListeners.add(f), removeEventListener: (_, f) => docListeners.delete(f) },
    location: { hash: "" },
    focus() {},
  };
  return { env, store, shown, docListeners, vvListeners };
}

test("the web bridge keeps its vault apart and says no to what the web cannot do", async () => {
  const { env, store } = mockWeb();
  const b = web.createWebBridge(env);
  assert.equal(b.kind, "web");
  assert.equal(b.connectOnly, false);
  assert.equal(await b.vault.set("hub.token", "x"), true);
  assert.equal(store.get("pill.platform.vault.hub.token"), "x");
  assert.equal(await b.vault.get("hub.token"), "x");
  assert.equal(await b.vault.delete("hub.token"), true);
  assert.equal(await b.vault.get("hub.token"), null);
  assert.equal(await b.vault.set("Bad Key", "x"), false);
  assert.equal(await b.push.register("h", "d"), null);
  assert.deepEqual(await b.push.takeQuickAnswers(), []);
  assert.equal(await b.biometrics.available(), "none");
  assert.equal(await b.scanQr(), null);
  assert.equal(await b.share.pending(), null);
  assert.equal(await b.links.launch(), null);
  // Storage switched off: a "no", not a throw.
  const off = web.createWebBridge({ get localStorage() { throw new Error("SecurityError"); } });
  assert.equal(await off.vault.get("a"), null);
  assert.equal(await off.vault.set("a", "b"), false);
  assert.equal(await web.createWebBridge({}).push.permission(true), "denied");
});

test("web notifications ask once, show when allowed, and open their link", async () => {
  const { env, shown } = mockWeb();
  const b = web.createWebBridge(env);
  assert.equal(await b.push.notifyLocal({ title: "t", body: "b" }), false);
  assert.equal(await b.push.permission(), "prompt");
  assert.equal(await b.push.permission(true), "granted");
  assert.equal(await b.push.notifyLocal({ title: "Ask", body: "Approve?", deepLink: "pill://inbox/ask_1", tag: "ask:1" }), true);
  assert.equal(shown[0].title, "Ask");
  assert.deepEqual(shown[0].options, { body: "Approve?", tag: "ask:1" });
  shown[0].n.onclick();
  assert.equal(env.location.hash, "#/inbox/ask_1");
  // A pairing link is no notification link: clicking goes nowhere.
  env.location.hash = "";
  assert.equal(await b.push.notifyLocal({ title: "Pair", body: "x", deepLink: `https://pill.link/pair/${HUB}#k=${KEY}&t=t` }), true);
  shown[1].n.onclick();
  assert.equal(env.location.hash, "");
  const denied = mockWeb({ permission: "denied" });
  assert.equal(await web.createWebBridge(denied.env).push.permission(true), "denied");
});

test("the web share sheet reports a cancel as nothing shared", async () => {
  let got = null;
  const ok = web.createWebBridge(mockWeb({ share: async (d) => void (got = d) }).env);
  assert.equal(await ok.share.out({ url: "https://example.com", title: "" }), true);
  assert.deepEqual(got, { url: "https://example.com" });
  const cancel = web.createWebBridge(mockWeb({ share: async () => { throw Object.assign(new Error("x"), { name: "AbortError" }); } }).env);
  assert.equal(await cancel.share.out({ text: "x" }), false);
  assert.equal(await web.createWebBridge(mockWeb().env).share.out({ text: "x" }), false);
});

test("the keyboard inset is what the visual viewport lost, and resume fires on a shown tab", async () => {
  const { env, vvListeners, docListeners } = mockWeb();
  const b = web.createWebBridge(env);
  assert.equal(await b.keyboard.inset(), 300);
  assert.equal(web.keyboardInsetOf({ visualViewport: { height: 900, offsetTop: 0 }, innerHeight: 800 }), 0);
  assert.equal(web.keyboardInsetOf({}), 0);
  const seen = [];
  const off = b.keyboard.onInset((h) => seen.push(h));
  for (const f of vvListeners) f();
  for (const f of vvListeners) f();
  assert.deepEqual(seen, [300]);
  off();
  assert.equal(vvListeners.size, 0);
  let resumed = 0;
  const offResume = b.onResume(() => resumed++);
  for (const f of docListeners) f();
  env.document.visibilityState = "hidden";
  for (const f of docListeners) f();
  assert.equal(resumed, 1);
  offResume();
  assert.equal(docListeners.size, 0);
});

test("a browser's return is always from the background: a shown tab, or a page back from the back-forward cache, each told once", () => {
  const { env, docListeners } = mockWeb();
  const win = new Map();
  env.addEventListener = (t, f) => win.set(t, f);
  env.removeEventListener = (t, f) => win.get(t) === f && win.delete(t);
  const got = [];
  const off = web.createWebBridge(env).onResume((info) => got.push(info));
  const see = (v) => {
    env.document.visibilityState = v;
    for (const f of docListeners) f();
  };
  see("hidden");
  see("visible");
  assert.deepEqual(got, [{ fromBackground: true }]);
  // A page's own load is no return.
  win.get("pagehide")();
  win.get("pageshow")({ persisted: false });
  assert.equal(got.length, 1);
  // Restored: `pageshow` alone (iOS), or with `visibilitychange` beside it (Chrome): one return.
  win.get("pageshow")({ persisted: true });
  assert.deepEqual(got.at(-1), { fromBackground: true });
  assert.equal(got.length, 2);
  see("hidden");
  see("visible");
  win.get("pageshow")({ persisted: true });
  assert.equal(got.length, 3);
  off();
  assert.equal(docListeners.size, 0);
  assert.equal(win.size, 0);
});

test("a page put away says so once, by `visibilitychange`, `pagehide` or both, and again only after it was shown", () => {
  const { env, docListeners } = mockWeb();
  const win = new Map();
  env.addEventListener = (t, f) => win.set(t, f);
  env.removeEventListener = (t, f) => win.get(t) === f && win.delete(t);
  let away = 0;
  const b = web.createWebBridge(env);
  const off = b.onBackground(() => away++);
  const see = (v) => {
    env.document.visibilityState = v;
    for (const f of docListeners) f();
  };
  see("hidden");
  win.get("pagehide")();
  assert.equal(away, 1, "both said as a page is left: once");
  see("visible");
  assert.equal(away, 1, "shown is no word of it");
  // Left with `pagehide` alone, and back from the back-forward cache.
  win.get("pagehide")();
  assert.equal(away, 2);
  win.get("pageshow")({ persisted: true });
  win.get("pagehide")();
  assert.equal(away, 3);
  // Back with `focus` alone, and put away again.
  win.get("focus")();
  see("hidden");
  assert.equal(away, 4);
  win.get("focus")();
  win.get("pagehide")();
  assert.equal(away, 4, "a focus while hidden is no return");
  off();
  assert.equal(docListeners.size, 0);
  assert.equal(win.size, 0);
  assert.equal(native.createDesktopBridge(undefined, b).onBackground, b.onBackground, "the desktop app's is its page's");
  // No page at all.
  web.createWebBridge({}).onBackground(() => assert.fail("nothing to hear"))();
});

test("the iOS and Android apps say they were put away; an iOS app that cannot, as its grace in the back ends", async () => {
  for (const kind of ["ios", "android"]) {
    const { plugin, listeners, removed } = mockPlugin({});
    const page = new EventTarget();
    let away = 0;
    const off = native.createNativeBridge(kind, plugin, page).onBackground(() => away++);
    await new Promise((r) => setTimeout(r, 0));
    listeners.get("background")({});
    assert.equal(away, 1, kind);
    page.dispatchEvent(new Event("pillbackgroundexpiring"));
    assert.equal(away, 2, `${kind}: the grace's end, which older apps alone say`);
    // Woken in the back, maybe with the app in front: never a word that it was put away.
    page.dispatchEvent(new Event("pillsyncwake"));
    assert.equal(away, 2);
    off();
    assert.deepEqual(removed, ["background"]);
    page.dispatchEvent(new Event("pillbackgroundexpiring"));
    listeners.get("background")({});
    assert.equal(away, 2, `${kind}: let go of both`);
  }
});

// --------------------------------------------------------------------------------------------- desktop bridge

test("the desktop bridge uses the desktop's parts and the web's for the rest", async () => {
  const notified = [];
  const opened = [];
  let deepLinkFn = null;
  const desktop = {
    notify: async (n) => (notified.push(n), true),
    launchUrl: () => "pill://discussion/thr_5",
    onDeepLink: (fn) => ((deepLinkFn = fn), () => (deepLinkFn = null)),
  };
  const { env } = mockWeb();
  const b = platform.createPlatform({ ...env, __PILL_DESKTOP__: desktop });
  assert.equal(b.kind, "desktop");
  assert.equal(b.connectOnly, false);
  assert.equal(await b.push.notifyLocal({ title: "Done", body: "Thread finished" }), true);
  assert.deepEqual(notified, [{ title: "Done", body: "Thread finished" }]);
  assert.deepEqual(await b.links.launch(), { kind: "discussion", id: "thr_5" });
  const off = b.links.onOpen((t) => opened.push(t));
  deepLinkFn("pill://inbox/ask_2");
  deepLinkFn("file:///etc/passwd");
  assert.deepEqual(opened, [{ kind: "inbox", id: "ask_2" }]);
  off();
  assert.equal(deepLinkFn, null);
  // No vault of the desktop's own: the web's.
  assert.equal(await b.vault.set("k", "v"), true);
  assert.equal(await b.vault.get("k"), "v");
  // A Tauri web view with no `__PILL_DESKTOP__`: desktop, all web parts.
  const tauri = platform.createPlatform({ ...mockWeb().env, __TAURI_INTERNALS__: {} });
  assert.equal(tauri.kind, "desktop");
  assert.equal(await tauri.links.launch(), null);
  const failing = native.createDesktopBridge({ notify: () => { throw new Error("x"); } }, web.createWebBridge(mockWeb().env));
  assert.equal(await failing.push.notifyLocal({ title: "t", body: "b" }), false);
});

test("the desktop app hands a page to the member's browser itself only where it has put its own `window.open` in place", () => {
  const on = (over) => platform.createPlatform({ ...mockWeb().env, ...over }).opensOutside?.() === true;
  const [own, webView] = [() => null, function () {}.bind(null)];
  assert.equal(on({ __PILL_DESKTOP__: {}, open: own }), true);
  assert.equal(on({ __PILL_DESKTOP__: {}, open: webView }), false, "an app from before it");
  assert.equal(on({ __PILL_DESKTOP__: {}, open: undefined }), false);
  assert.equal(on({ open: own }), false, "a browser, whatever an extension did to it");
});

test("the desktop bridge over M4's __PILL_DESKTOP__: notifyShow, dismiss, badge, permission, focus, and taps held to the allow-list", async () => {
  const calls = [];
  let tapFn = null;
  let focusFn = null;
  let oldDeepLink = 0;
  const desktop = {
    notifyPermission: async () => "granted",
    notifyRequestPermission: async () => "denied",
    notifyShow: async (req) => void calls.push(["show", req]),
    notifyDismiss: async (id) => void calls.push(["dismiss", id]),
    setBadge: async (n) => void calls.push(["badge", n]),
    isFocused: async () => false,
    onFocusChange: (fn) => ((focusFn = fn), () => Promise.resolve((focusFn = null))),
    onNotificationTap: (fn) => ((tapFn = fn), () => Promise.resolve((tapFn = null))),
    notify: async () => (calls.push(["old notify"]), true),
    onDeepLink: () => (oldDeepLink++, () => {}),
  };
  const b = platform.createPlatform({ ...mockWeb().env, __PILL_DESKTOP__: desktop });
  assert.equal(await b.push.permission(), "granted");
  assert.equal(await b.push.permission(true), "denied");
  // notifyShow, not the older notify: the hub's id and collapse id kept, a blank title given the fallback.
  assert.equal(await b.push.notifyLocal({ id: "ntf_1", title: "  ", body: "Done", deepLink: "pill://thread/thr_1", tag: "thread:thr_1", sound: "none", badge: 2 }), true);
  assert.deepEqual(calls.shift(), ["show", { id: "ntf_1", title: crypto.FALLBACK_TITLE, body: "Done", deep_link: "pill://thread/thr_1", collapse_id: "thread:thr_1", sound: "none", badge: 2 }]);
  // A pairing link or the share inbox never rides in a notification; an id the shell refuses is made anew.
  await b.push.notifyLocal({ id: "bad id", title: "T", body: "", deepLink: "pill://pair?relay=https://pill.link&hub=abc#k=x&t=y", tag: "a/b" });
  const [, req] = calls.shift();
  assert.match(req.id, /^local-/);
  assert.equal(req.deep_link, undefined);
  assert.equal(req.collapse_id, undefined);
  await b.push.dismiss("ask:ask_1");
  await b.push.dismiss("no spaces allowed");
  await b.push.setBadge(3.7);
  assert.deepEqual(calls.splice(0), [["dismiss", "ask:ask_1"], ["badge", 3]]);
  // Focus from the window itself.
  assert.equal(await b.focus.isFocused(), false);
  const focus = [];
  const offFocus = b.focus.onChange((f) => focus.push(f));
  focusFn({ focused: true });
  focusFn({ focused: "yes" });
  focusFn(null);
  assert.deepEqual(focus, [true]);
  offFocus();
  // Taps: only an ask, thread, discussion or task link; never `pill://pair` or `pill://share`.
  const taps = [];
  const offTap = b.push.onTap((l) => taps.push(l));
  for (const link of ["pill://inbox/ask_2", "pill://pair?relay=https://pill.link&hub=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa#k=x&t=y", "pill://share", "https://evil.example/", null, "pill://task/itm_1?outcome=out_1"]) tapFn({ id: "n", deep_link: link });
  tapFn(undefined);
  assert.deepEqual(taps, ["pill://inbox/ask_2", "pill://task/itm_1?outcome=out_1"]);
  offTap();
  assert.equal(tapFn, null);
  // With `onNotificationTap`, taps never also come as `links.onOpen` (no double open).
  b.links.onOpen(() => {});
  assert.equal(oldDeepLink, 0);
  // An older shell: `notify` and `onDeepLink` alone, its links held to the same allow-list.
  let linkFn = null;
  const old = platform.createPlatform({ ...mockWeb().env, __PILL_DESKTOP__: { notify: async (n) => (calls.push(n), true), onDeepLink: (fn) => ((linkFn = fn), () => {}), launchUrl: () => "pill://share" } });
  assert.equal(old.focus, undefined);
  assert.equal(await old.push.notifyLocal({ title: "", body: "b" }), true);
  assert.equal(calls.shift().title, crypto.FALLBACK_TITLE);
  assert.equal(await old.links.launch(), null, "the share inbox is no launch link from the shell");
  const opened = [];
  old.links.onOpen((t) => opened.push(t));
  linkFn("pill://share");
  linkFn("pill://pair?relay=https://pill.link&hub=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa#k=x&t=y");
  linkFn("pill://discussion/thr_9");
  assert.deepEqual(opened, [{ kind: "discussion", id: "thr_9" }]);
  // A shell whose calls fail: every method still resolves.
  const broken = native.createDesktopBridge({ notifyShow: () => Promise.reject(new Error("x")), notifyDismiss: () => { throw new Error("x"); }, setBadge: () => Promise.reject(new Error("x")), notifyPermission: () => { throw new Error("x"); } }, web.createWebBridge(mockWeb().env));
  assert.equal(await broken.push.notifyLocal({ title: "t", body: "b" }), false);
  await broken.push.dismiss("c");
  await broken.push.setBadge(1);
  assert.equal(await broken.push.permission(), "denied");
});

test("IM-3 the desktop bridge v2: the subtle sound and a reply field (with its hub) go to it, a v1 shell gets neither; replies are held by the shell until the hub has them", async () => {
  const [qr] = await loadMany(["platform/quickReply"]);
  const HUB = "a".repeat(32);
  const shows = [];
  let wake = null;
  let unlistened = 0;
  // The shell's own hold (`notifyQuickReplies` / `notifyQuickRepliesDone`), as `desktop/src/notify.rs` keeps it.
  let shell = [];
  const reads = [];
  const desktop = {
    version: 2,
    notifyShow: async (req) => void shows.push(req),
    onNotificationReply: (fn) => ((wake = fn), () => Promise.resolve((unlistened++, (wake = null)))),
    notifyQuickReplies: async (hubId) => {
      reads.push(hubId);
      shell = shell.filter((r) => r?.hub_id === hubId);
      return shell.slice();
    },
    notifyQuickRepliesDone: async (ids) => void (shell = shell.filter((r) => r && !ids.includes(r.client_msg_id))),
  };
  const b = platform.createPlatform({ ...mockWeb().env, __PILL_DESKTOP__: desktop });
  const reply = { channel: "In-app", reply_label: "Reply", placeholder: "Message Robin" };
  // The body is the hub's for this device (private: "New message"), passed as it came; the hub rides with the field.
  assert.equal(await b.push.notifyLocal({ id: "ntf_1", title: "Robin", body: "New message", tag: "in_app:thr_a", sound: "subtle", quickReply: reply, hubId: HUB }), true);
  assert.deepEqual(shows.shift(), { id: "ntf_1", title: "Robin", body: "New message", collapse_id: "in_app:thr_a", sound: "subtle", quick_reply: { ...reply, hub_id: HUB } });
  // A channel no reply may name, or no hub to send it to: no field.
  await b.push.notifyLocal({ id: "ntf_2", title: "Robin", body: "x", quickReply: { ...reply, channel: "In-app\n" }, hubId: HUB });
  assert.equal(shows.shift().quick_reply, undefined);
  await b.push.notifyLocal({ id: "ntf_2", title: "Robin", body: "x", quickReply: reply });
  assert.equal(shows.shift().quick_reply, undefined);
  await b.push.notifyLocal({ id: "ntf_2", title: "Robin", body: "x", quickReply: reply, hubId: "a b" });
  assert.equal(shows.shift().quick_reply, undefined);
  // A version 1 shell refuses a sound it does not know and drops the field: the subtle sound plays its own.
  const v1 = [];
  const old = platform.createPlatform({ ...mockWeb().env, __PILL_DESKTOP__: { notifyShow: async (req) => void v1.push(req) } });
  await old.push.notifyLocal({ id: "ntf_3", title: "Robin", body: "b", sound: "subtle", quickReply: reply, hubId: HUB });
  assert.deepEqual(v1.shift(), { id: "ntf_3", title: "Robin", body: "b", sound: "default" });
  assert.equal(old.push.onQuickReply, undefined, "no reply where the shell says none");
  assert.equal(old.push.quickReplies, undefined);
  // A shell that wakes the page but holds nothing (an early version 2 build): no reply offered either.
  const half = platform.createPlatform({ ...mockWeb().env, __PILL_DESKTOP__: { version: 2, notifyShow: async () => {}, onNotificationReply: () => () => {} } });
  assert.equal(half.push.quickReplies, undefined);
  // Typed before any page listened (Pill launched by the reply, a reload, pairing): the shell held them, read now.
  const held = (c, text, hub = HUB) => ({ client_msg_id: `qr${c.repeat(32)}`, id: "ntf_1", channel: "In-app", hub_id: hub, text, at: 5 });
  shell = [held("a", "On my way"), held("b", "  "), held("c", "for B", "b".repeat(32)), { ...held("d", "x"), channel: "" }, null, held("f", "\uFEFF"), held("e", "Second")];
  const first = await b.push.quickReplies(HUB);
  assert.deepEqual(first, [
    { clientMsgId: `qr${"a".repeat(32)}`, channel: "In-app", text: "On my way", at: 5, hubId: HUB },
    { clientMsgId: `qr${"e".repeat(32)}`, channel: "In-app", text: "Second", at: 5, hubId: HUB },
  ]);
  assert.deepEqual(reads, [HUB]);
  assert.equal(shell.some((r) => r?.hub_id === "b".repeat(32)), false, "another hub's let go of by the shell");
  // Refused by the checks here (only white space as the page reads it, U+FEFF included; no channel): never sent, so
  // let go of at the read rather than left taking a place in the shell until it is a week old or Pill quits.
  assert.deepEqual(shell.map((r) => r?.client_msg_id), [`qr${"a".repeat(32)}`, `qr${"e".repeat(32)}`]);
  assert.equal((await b.push.quickReplies(HUB)).length, 2, "read, not taken");
  // The page is woken as one is typed, and reads the shell again.
  let told = 0;
  const off = b.push.onQuickReply(() => told++);
  wake({});
  wake(null);
  assert.equal(told, 2);
  await b.push.quickRepliesDone({ sent: [first[0].clientMsgId, "bad id!"], refused: [] });
  assert.deepEqual((await b.push.quickReplies(HUB)).map((r) => r.text), ["Second"]);
  await b.push.quickRepliesDone({ sent: [], refused: [first[1].clientMsgId] });
  assert.deepEqual(await b.push.quickReplies(HUB), []);
  assert.deepEqual(await b.push.quickReplies("bad hub id"), [], "never asked for a hub that is not one");
  off();
  assert.equal(unlistened, 1);
  // A shell that fails to answer: null (not read, unlike none waiting), never a throw.
  desktop.notifyQuickReplies = async () => { throw new Error("gone"); };
  assert.equal(await b.push.quickReplies(HUB), null);
  desktop.notifyQuickReplies = async () => "not a list";
  assert.equal(await b.push.quickReplies(HUB), null);
  // Read again, and none held: none (`[]`), told apart from not read.
  desktop.notifyQuickReplies = async () => [];
  assert.deepEqual(await b.push.quickReplies(HUB), []);
  assert.equal(qr.replyCommandId(first[0].clientMsgId), `qr_${first[0].clientMsgId}`);
});

test("IM-3 the native bridge reads lock-screen replies without taking them, lets go of those done, and hears each typed", async () => {
  const id = (c) => `qr${c.repeat(32)}`;
  const hubId = "hub_a";
  const { plugin, calls, listeners } = mockPlugin({
    quickRepliesRead: { replies: [
      { clientMsgId: id("a"), channel: "In-app", text: "On my way", at: 5, hubId },
      { clientMsgId: id("a"), channel: "In-app", text: "twice", at: 6, hubId },
      { clientMsgId: "short", channel: "In-app", text: "x", at: 1, hubId },
      { clientMsgId: id("b"), channel: "In-app\n", text: "x", at: 1, hubId },
      { clientMsgId: id("c"), channel: "In-app", text: " \n ", at: 1, hubId },
      { clientMsgId: id("d"), channel: "In-app", text: "x", at: "1", hubId },
      null,
      // No hub, or another hub's (the app lets go of them; checked again here): never given.
      { clientMsgId: id("f"), channel: "In-app", text: "no hub", at: 1 },
      { clientMsgId: id("g"), channel: "In-app", text: "for B", at: 1, hubId: "hub_b" },
      { clientMsgId: id("h"), channel: "In-app", text: "bad hub", at: 1, hubId: "a b" },
      { clientMsgId: id("e"), channel: "In-app", text: "Line one\nline two", at: 7, hubId },
    ] },
    quickRepliesDone: {},
  });
  const b = native.createNativeBridge("ios", plugin);
  assert.deepEqual(await b.push.quickReplies(hubId), [
    { clientMsgId: id("a"), channel: "In-app", text: "On my way", at: 5, hubId },
    { clientMsgId: id("e"), channel: "In-app", text: "Line one\nline two", at: 7, hubId },
  ]);
  // Those the checks here refuse are never sent: let go of at the read, as refused (malformed, white space only, no
  // hub or a bad one); a kept id twice, an id that is no id and another hub's (the app's to let go of) are not named.
  const done = () => calls.filter(([n]) => n === "quickRepliesDone").map(([, a]) => a);
  assert.deepEqual(done(), [{ sent: [], refused: [id("b"), id("c"), id("d"), id("f"), id("h")] }]);
  await b.push.quickRepliesDone({ sent: [id("a"), "bad id!"], refused: [id("e")] });
  assert.deepEqual(done().at(-1), { sent: [id("a")], refused: [id("e")] });
  let heard = 0;
  b.push.onQuickReply(() => heard++);
  await new Promise((r) => setTimeout(r, 0));
  listeners.get("quickReply")({});
  assert.equal(heard, 1);
  // An older app without the methods: not read (null, never none), and done says nothing.
  const older = native.createNativeBridge("android", mockPlugin({}).plugin);
  assert.equal(await older.push.quickReplies(hubId), null);
  await older.push.quickRepliesDone({ sent: [id("a")], refused: [] });
  // A read the app refuses (Android's Keystore failed), or an answer with no list: null, never a throw.
  const failing = native.createNativeBridge("android", mockPlugin({ quickRepliesRead: new Error("KEYSTORE") }).plugin);
  assert.equal(await failing.push.quickReplies(hubId), null);
  const listless = native.createNativeBridge("ios", mockPlugin({ quickRepliesRead: {} }).plugin);
  assert.equal(await listless.push.quickReplies(hubId), null);
  // None waiting, read: none (`[]`).
  const empty = native.createNativeBridge("ios", mockPlugin({ quickRepliesRead: { replies: [] } }).plugin);
  assert.deepEqual(await empty.push.quickReplies(hubId), []);
});

test("IM-3 quick reply bounds: the channel named exactly, words worth sending, an id of its own, sent under a command id of its own", async () => {
  const [qr] = await loadMany(["platform/quickReply"]);
  assert.equal(qr.replyChannel("In-app"), "In-app");
  assert.equal(qr.replyChannel(" a "), " a ");
  assert.equal(qr.replyChannel("c".repeat(64)), "c".repeat(64));
  assert.equal(qr.replyChannel("\u{1F680}".repeat(32)), "\u{1F680}".repeat(32));
  for (const bad of ["", " ", "   ", "In-app\n", "a\u007f", "a\u0085b", "c".repeat(65), "\u{1F680}".repeat(33), 7, null]) assert.equal(qr.replyChannel(bad), null, JSON.stringify(bad));
  assert.equal(qr.replyTextOk("hi"), true);
  assert.equal(qr.replyTextOk("x".repeat(4000)), true);
  assert.equal(qr.replyTextOk("x".repeat(4001)), false);
  assert.equal(qr.replyTextOk(" \n\t"), false);
  assert.equal(qr.replyTextOk(5), false);
  const a = qr.newClientMsgId();
  assert.match(a, /^qr[0-9a-f]{32}$/);
  assert.ok(qr.CLIENT_MSG_ID.test(a));
  assert.notEqual(a, qr.newClientMsgId());
  assert.equal(qr.replyCommandId(a), `qr_${a}`);
  assert.deepEqual(qr.checkReplies(null), []);
  assert.deepEqual(qr.checkReplies({ replies: "x" }), []);
  const many = { replies: Array.from({ length: 60 }, (_, i) => ({ clientMsgId: `qr${String(i).padStart(32, "0")}`, channel: "In-app", text: `m${i}`, at: i, hubId: "hub_a" })) };
  assert.equal(qr.checkReplies(many).length, 50);
  // One that does not say its hub (or names one that is no id) could go to whichever hub is paired: dropped.
  const one = { clientMsgId: qr.newClientMsgId(), channel: "In-app", text: "hi", at: 1 };
  assert.deepEqual(qr.checkReplies({ replies: [one] }), []);
  assert.deepEqual(qr.checkReplies({ replies: [{ ...one, hubId: "" }, { ...one, hubId: "a\u0000" }, { ...one, hubId: "h".repeat(129) }, { ...one, hubId: 7 }] }), []);
  assert.deepEqual(qr.checkReplies({ replies: [{ ...one, hubId: "hub_a" }] }), [{ ...one, hubId: "hub_a" }]);
});

test("only a browser or the desktop app probes its own origin for a hub", () => {
  assert.equal(platform.shouldProbeOwnOrigin("ios"), false);
  assert.equal(platform.shouldProbeOwnOrigin("android"), false);
  assert.equal(platform.shouldProbeOwnOrigin("web"), true);
  assert.equal(platform.shouldProbeOwnOrigin("desktop"), true);
});

test("the native bridge sets the app's appearance, says whether it follows the device, ignores other modes, and never throws", async () => {
  for (const kind of ["ios", "android"]) {
    const { plugin, calls } = mockPlugin({ setAppearance: {} });
    const b = native.createNativeBridge(kind, plugin);
    await b.appearance.setMode("paper");
    await b.appearance.setMode("ink", false);
    await b.appearance.setMode("paper", true);
    await b.appearance.setMode("ink", "yes");
    await b.appearance.setMode("dark", true);
    await b.appearance.setMode(undefined);
    await b.appearance.setMode("ink", true, "#1E1E2E", { ink: "#1E1E2E", paper: "#EFF1F5" });
    await b.appearance.setMode("ink", false, "red", { ink: "#1E1E2E", paper: "#FFF" });
    assert.deepEqual(calls, [
      ["setAppearance", { mode: "paper", followsSystem: false }],
      ["setAppearance", { mode: "ink", followsSystem: false }],
      ["setAppearance", { mode: "paper", followsSystem: true }],
      ["setAppearance", { mode: "ink", followsSystem: false }],
      ["setAppearance", { mode: "ink", followsSystem: true, ground: "#1E1E2E", inkGround: "#1E1E2E", paperGround: "#EFF1F5" }],
      ["setAppearance", { mode: "ink", followsSystem: false, inkGround: "#1E1E2E" }],
    ]);
  }
  const throwing = {
    setAppearance: () => {
      throw new Error("boom");
    },
  };
  for (const p of [null, {}, mockPlugin({ setAppearance: new Error("mode must be ink or paper") }).plugin, throwing]) {
    const b = native.createNativeBridge("android", p);
    assert.equal(await b.appearance.setMode("paper", true), undefined);
    assert.equal(await b.appearance.setMode("ink"), undefined);
  }
});

/**
 * `theme.ts` in the iOS app, over a phone whose web view reads the phone's own scheme until the app pins a style
 * (`setAppearance` with `followsSystem: false`), as `overrideUserInterfaceStyle` does, and again once it is unpinned.
 * Unpinning fires no `change`, the worst WebKit may do. `pinned` is the style the app wears from its launch, before
 * the page has said: the one the page last gave (`MainViewController.savedAppearance`), Dark before it ever has. Each
 * phone loads `theme.ts` afresh.
 */
async function themeOnPhone({ dark, held = null, search = "", pinned = null }) {
  const state = { phoneLight: !dark, pin: pinned };
  const listeners = [];
  const scheme = {
    get matches() {
      return state.pin ? state.pin === "light" : state.phoneLight;
    },
    addEventListener: (_type, fn) => listeners.push(fn),
  };
  const calls = [];
  const bridge = native.createNativeBridge("ios", {
    async setAppearance(args) {
      calls.push(args);
      state.pin = args.followsSystem ? null : args.mode === "paper" ? "light" : "dark";
      return {};
    },
  });
  const store = new Map(held ? [["pill.theme", held]] : []);
  const html = { dataset: {} };
  const globals = {
    window: { matchMedia: () => scheme },
    localStorage: { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, String(v)) },
    location: { search },
    document: { documentElement: html },
    __pillTestBridge: { kind: "ios", appearance: bridge.appearance },
  };
  const saved = Object.keys(globals).map((k) => [k, Object.getOwnPropertyDescriptor(globalThis, k)]);
  for (const [k, value] of Object.entries(globals)) Object.defineProperty(globalThis, k, { value, configurable: true, writable: true });
  const [theme] = await loadMany(["theme"], { "./platform": "const getPlatform = () => globalThis.__pillTestBridge; const isConnectOnly = () => true;" });
  const settle = async () => {
    for (let i = 0; i < 5; i++) await new Promise((r) => setTimeout(r, 0));
  };
  await settle();
  return {
    theme,
    calls,
    settle,
    shown: () => html.dataset.mode,
    flip(toDark) {
      const before = scheme.matches;
      state.phoneLight = !toDark;
      if (scheme.matches !== before) for (const fn of listeners) fn({ matches: scheme.matches });
    },
    restore() {
      for (const [k, d] of saved) {
        if (d) Object.defineProperty(globalThis, k, d);
        else delete globalThis[k];
      }
    },
  };
}

test("the app's chrome follows the theme: Dark and Light pin it, System and only System follows the phone", async (t) => {
  const cases = [
    { held: "dark", dark: false, mode: "ink", follows: false },
    { held: "light", dark: true, mode: "paper", follows: false },
    { held: null, dark: false, mode: "ink", follows: false },
    { held: "system", dark: true, mode: "ink", follows: true },
    { held: "system", dark: false, mode: "paper", follows: true },
    { held: "system", dark: true, search: "?mode=paper", mode: "paper", follows: false },
  ];
  for (const c of cases) {
    await t.test(`${c.held ?? "nothing chosen"} on a ${c.dark ? "Dark" : "Light"} phone${c.search ? ` (${c.search})` : ""}`, async () => {
      const p = await themeOnPhone(c);
      try {
        assert.equal(p.shown(), c.mode);
        assert.equal(p.theme.mode(), c.mode);
        assert.deepEqual(p.calls, [{ mode: c.mode, followsSystem: c.follows }]);
        // A flip of the phone moves a page only when it follows the phone.
        p.flip(!c.dark);
        await p.settle();
        const after = c.follows ? (c.dark ? "paper" : "ink") : c.mode;
        assert.equal(p.shown(), after);
        assert.equal(p.theme.mode(), after);
        assert.deepEqual(p.calls.at(-1), { mode: after, followsSystem: c.follows });
        if (!c.follows) assert.equal(p.calls.length, 1);
      } finally {
        p.restore();
      }
    });
  }
});

test("switching to System takes up the phone's own scheme once the app stops pinning it", async () => {
  for (const [from, dark, start, end] of [["light", true, "paper", "ink"], ["dark", false, "ink", "paper"]]) {
    const p = await themeOnPhone({ held: from, dark });
    try {
      assert.equal(p.shown(), start);
      p.theme.setTheme("system");
      await p.settle();
      assert.equal(p.shown(), end, `${from} → System on a ${dark ? "Dark" : "Light"} phone`);
      assert.equal(p.theme.mode(), end);
      assert.equal(p.theme.theme(), "system");
      assert.deepEqual(p.calls, [
        { mode: start, followsSystem: false },
        { mode: start, followsSystem: true },
        { mode: end, followsSystem: true },
      ]);
      // And back to an explicit choice: pinned again, whatever the phone does.
      p.theme.setTheme(from);
      await p.settle();
      assert.equal(p.shown(), start);
      assert.deepEqual(p.calls.at(-1), { mode: start, followsSystem: false });
      const n = p.calls.length;
      p.flip(!dark);
      await p.settle();
      assert.equal(p.shown(), start);
      assert.equal(p.calls.length, n);
    } finally {
      p.restore();
    }
  }
});

test("cold launch: the static launch screen and a first-ever launch wear Dark with light status-bar icons; later cold launches restore the kept theme", () => {
  const app = resolve(MOBILE, "ios/App/App");
  const plist = readFileSync(resolve(app, "Info.plist"), "utf8");
  // `UIStatusBarStyleLightContent` is asserted in test/mobile-bg-sync-swipe.test.mjs.
  assert.match(plist, /<key>UIViewControllerBasedStatusBarAppearance<\/key>\s*<true\/>/);
  assert.match(readFileSync(resolve(app, "Base.lproj/LaunchScreen.storyboard"), "utf8"), /name="LaunchBackground"/);
  // The theme kept for the next launch is in `UserDefaults`, a required-reason API: the privacy manifest says why.
  const privacy = readFileSync(resolve(app, "PrivacyInfo.xcprivacy"), "utf8");
  assert.match(
    privacy,
    /<string>NSPrivacyAccessedAPICategoryUserDefaults<\/string>\s*<key>NSPrivacyAccessedAPITypeReasons<\/key>\s*<array>\s*<string>CA92\.1<\/string>/,
  );
});

test("a cold launch starts on the theme the page last gave, and the page settles where it would have unpinned", async (t) => {
  const cases = [
    // What a phone kept, on a phone the other way round: the kept pin holds, one call, no flip.
    { name: "Light kept on a Dark phone", held: "light", dark: true, pinned: "light", calls: [["paper", false]], end: "paper" },
    { name: "Dark kept on a Light phone", held: "dark", dark: false, pinned: "dark", calls: [["ink", false]], end: "ink" },
    // The upgrade case is the primary `pinned` regression guard; the explicit-theme cases (Light kept, Dark kept,
    // first launch) document the persisted-pin contract alongside the matrix cases above.
    // Upgrading from a build that kept nothing: the Dark default is pinned at launch, then lifted, and the page
    // takes up the phone's Light.
    { name: "System on a Light phone, nothing kept (upgrade)", held: "system", dark: false, pinned: "dark", calls: [["ink", true], ["paper", true]], end: "paper" },
    { name: "first launch on a Light phone", held: null, dark: false, pinned: "dark", calls: [["ink", false]], end: "ink" },
  ];
  for (const c of cases) {
    await t.test(c.name, async () => {
      const p = await themeOnPhone(c);
      try {
        assert.deepEqual(p.calls.map((x) => [x.mode, x.followsSystem]), c.calls);
        assert.equal(p.shown(), c.end);
        assert.equal(p.theme.mode(), c.end);
      } finally {
        p.restore();
      }
    });
  }
});

// ------------------------------------------------------------------------------------------------- saving a file

const SAVE_ID = "7d3c1f0a-2b4e-4c6d-8e9f-0a1b2c3d4e5f";
const STREAM = `https://pill.example/files/stream/${"c".repeat(64)}`;

test("the hub's file address is the only one the app is asked to fetch", () => {
  assert.equal(native.isStreamFileUrl(STREAM), true);
  assert.equal(native.isStreamFileUrl(`http://127.0.0.1:7777/files/stream/${"0".repeat(64)}`), true);
  assert.equal(native.isStreamFileUrl(`https://hub.tail/hub/files/stream/${"a".repeat(64)}`), true, "a hub under a path");
  for (const bad of [
    "https://pill.example/files/stream/",
    "https://pill.example/files/stream/XYZ",
    "https://pill.example/files/other/abc",
    `https://pill.example/files/stream/${"a".repeat(64)}?x=1`,
    `https://pill.example/files/stream/${"a".repeat(64)}#x`,
    `https://user:pw@pill.example/files/stream/${"a".repeat(64)}`,
    `file:///files/stream/${"a".repeat(64)}`,
    `javascript:alert(1)//files/stream/${"a".repeat(64)}`,
    `blob:https://pill.example/files/stream/${"a".repeat(64)}`,
    "not a url",
    5,
  ])
    assert.equal(native.isStreamFileUrl(bad), false, String(bad));
});

test("the native bridge saves files only when the app has all five methods, and only from the hub's address", async () => {
  const { plugin, calls, listeners } = mockPlugin({
    fileSaveFromUrl: { completed: true, destination: "downloads" },
    fileSaveBegin: { id: SAVE_ID },
    fileSaveChunk: {},
    fileSaveFinish: { completed: true },
    fileSaveAbort: {},
  });
  const b = native.createNativeBridge("android", plugin);
  assert.equal(b.files.nativeSave, true);
  let ready = 0;
  assert.deepEqual(await b.files.saveFromUrl({ url: STREAM, name: "../x/\u202Ereport.pdf", mime: "application/pdf", onReady: () => ready++ }), { outcome: "saved" });
  assert.deepEqual(calls, [["fileSaveFromUrl", { url: STREAM, name: "report.pdf", mime: "application/pdf" }]], "the name cleaned before it goes");
  assert.ok(listeners.has("fileSaveReady"), "listens for the sheet while it runs");
  listeners.get("fileSaveReady")({});
  // Never asked to fetch anything else.
  calls.length = 0;
  for (const url of ["https://evil.example/x.pdf", "blob:https://localhost/1", "data:text/plain,hi", `${STREAM}?a=1`])
    assert.deepEqual(await b.files.saveFromUrl({ url, name: "a" }), { outcome: "failed" }, url);
  assert.deepEqual(calls, []);
  // A held file, in pieces.
  assert.deepEqual(await b.files.saveBlob({ blob: new Blob(["hello"]), name: "a.txt", mime: "text/plain" }), { outcome: "shared" });
  assert.deepEqual(calls.map(([m]) => m), ["fileSaveBegin", "fileSaveChunk", "fileSaveFinish"]);
  assert.deepEqual(calls[1][1], { id: SAVE_ID, data: Buffer.from("hello").toString("base64") });
  // The file's own type for a share sheet goes along when there is one to say, either way.
  calls.length = 0;
  await b.files.saveFromUrl({ url: STREAM, name: "a.xlsm", mime: "application/octet-stream", shareMime: "application/zip" });
  await b.files.saveBlob({ blob: new Blob(["x"]), name: "a.xlsm", mime: "application/octet-stream", shareMime: "application/zip" });
  assert.deepEqual([calls[0], calls[1]], [
    ["fileSaveFromUrl", { url: STREAM, name: "a.xlsm", mime: "application/octet-stream", shareMime: "application/zip" }],
    ["fileSaveBegin", { name: "a.xlsm", mime: "application/octet-stream", shareMime: "application/zip", size: 1 }],
  ]);

  // An app missing any one of them saves nothing natively.
  const { plugin: older } = mockPlugin({ fileSaveFromUrl: {}, fileSaveBegin: {}, fileSaveChunk: {}, fileSaveFinish: {} });
  const o = native.createNativeBridge("ios", older);
  assert.equal(o.files.nativeSave, false);
  assert.deepEqual(await o.files.saveFromUrl({ url: STREAM, name: "a" }), { outcome: "failed" });
  assert.equal(native.createNativeBridge("ios", null).files.nativeSave, false);
});

test("a native save's answer: Downloads is saved, the sheet is shared, a put-away sheet is a cancel, a rejection a failure", async () => {
  assert.deepEqual(native.fileSaveOutcome({ completed: true, destination: "downloads" }), { outcome: "saved" });
  assert.deepEqual(native.fileSaveOutcome({ completed: true, destination: "share" }), { outcome: "shared" });
  assert.deepEqual(native.fileSaveOutcome({ completed: true }), { outcome: "shared" });
  assert.deepEqual(native.fileSaveOutcome({ completed: false }), { outcome: "cancelled" });
  assert.deepEqual(native.fileSaveOutcome({}), { outcome: "cancelled" });
  assert.deepEqual(native.fileSaveOutcome(null), { outcome: "failed" });
  const { plugin } = mockPlugin({ fileSaveFromUrl: new Error("x"), fileSaveBegin: { id: "../../etc" }, fileSaveChunk: {}, fileSaveFinish: {}, fileSaveAbort: {} });
  const b = native.createNativeBridge("ios", plugin);
  assert.deepEqual(await b.files.saveFromUrl({ url: STREAM, name: "a" }), { outcome: "failed" });
  assert.deepEqual(await b.files.saveBlob({ blob: new Blob(["x"]), name: "a" }), { outcome: "failed" }, "an id the app never makes");
});

test("a piece refused, or a finish refused, aborts the native save", async () => {
  for (const which of ["fileSaveChunk", "fileSaveFinish"]) {
    const { plugin, calls } = mockPlugin({ fileSaveFromUrl: {}, fileSaveBegin: { id: SAVE_ID }, fileSaveChunk: {}, fileSaveFinish: { completed: true }, fileSaveAbort: {}, [which]: new Error("no") });
    const b = native.createNativeBridge("android", plugin);
    assert.deepEqual(await b.files.saveBlob({ blob: new Blob(["x".repeat(10)]), name: "a.txt" }), { outcome: "failed" }, which);
    assert.deepEqual(calls.at(-1), ["fileSaveAbort", { id: SAVE_ID }], which);
  }
});

test("a native save refused BUSY (a sheet already up) says so apart from any other failure", async () => {
  const busy = () => Object.assign(new Error("Another sheet is open"), { code: "BUSY" });
  assert.equal(native.isBusyRejection(busy()), true);
  assert.equal(native.isBusyRejection({ code: "BUSY", message: "x" }), true, "Capacitor's plain rejection object");
  for (const other of [new Error("x"), Object.assign(new Error("x"), { code: "UNAVAILABLE" }), { code: "busy" }, "BUSY", null, undefined])
    assert.equal(native.isBusyRejection(other), false, String(other?.code ?? other));

  const answers = { fileSaveFromUrl: busy(), fileSaveBegin: { id: SAVE_ID }, fileSaveChunk: {}, fileSaveFinish: busy(), fileSaveAbort: {} };
  let { plugin, calls } = mockPlugin(answers);
  let b = native.createNativeBridge("ios", plugin);
  assert.deepEqual(await b.files.saveFromUrl({ url: STREAM, name: "a.pdf" }), { outcome: "failed", busy: true });
  // A finish refused BUSY: the app has let go of the save already, so nothing is aborted.
  assert.deepEqual(await b.files.saveBlob({ blob: new Blob(["x"]), name: "a.txt" }), { outcome: "failed", busy: true });
  assert.deepEqual(calls.map(([m]) => m), ["fileSaveFromUrl", "fileSaveBegin", "fileSaveChunk", "fileSaveFinish"]);
  // A begin refused BUSY never sends a piece.
  ({ plugin, calls } = mockPlugin({ ...answers, fileSaveBegin: busy() }));
  b = native.createNativeBridge("ios", plugin);
  assert.deepEqual(await b.files.saveBlob({ blob: new Blob(["x"]), name: "a.txt" }), { outcome: "failed", busy: true });
  assert.deepEqual(calls.map(([m]) => m), ["fileSaveBegin"]);
  // Any other rejection stays a plain failure.
  ({ plugin } = mockPlugin({ ...answers, fileSaveFromUrl: Object.assign(new Error("x"), { code: "HTTP" }) }));
  b = native.createNativeBridge("ios", plugin);
  assert.deepEqual(await b.files.saveFromUrl({ url: STREAM, name: "a.pdf" }), { outcome: "failed" });
});

test("the web and the desktop app save files themselves, never natively", async () => {
  const w = web.createWebBridge(mockWeb().env);
  assert.equal(w.files.nativeSave, false);
  assert.deepEqual(await w.files.saveFromUrl({ url: STREAM, name: "a" }), { outcome: "failed" });
  assert.deepEqual(await w.files.saveBlob({ blob: new Blob(["x"]), name: "a" }), { outcome: "failed" });
  const d = platform.createPlatform({ ...mockWeb().env, __PILL_DESKTOP__: {} });
  assert.equal(d.files.nativeSave, false);
});

// ------------------------------------------------------------------- Wave N6: shares in and Shortcuts

const [handoff] = await loadMany(["platform/shareHandoff"]);
const UUID_A = "0f8fad5b-d9cb-469f-a165-70867728950e";
const UUID_B = "7c9e6679-7425-40de-944b-e07fc1f90ae7";
const UUID_C = "16fd2706-8baf-433b-82eb-8c7fada847da";

test("N6: Shortcuts' links are read strictly and never ride on a notification", () => {
  for (const [raw, want] of [
    ["pill://intent/ask", { kind: "intent", action: "ask" }],
    ["pill://intent/dictate", { kind: "intent", action: "dictate" }],
    ["pill://intent/inbox", { kind: "intent", action: "inbox" }],
    ["pill://intent/ask/", { kind: "intent", action: "ask" }],
    ["PILL://INTENT/ASK?project=prj_1", { kind: "intent", action: "ask", project: "prj_1" }],
    ["pill://intent/dictate?project=prj_1", { kind: "intent", action: "dictate", project: "prj_1" }],
  ]) {
    assert.deepEqual(links.parseDeepLink(raw), want, raw);
    assert.equal(links.isNotificationLink(raw), false, raw);
    assert.equal(links.hashFor(want), null, raw);
  }
  for (const raw of [
    "pill://intent",
    "pill://intent/",
    "pill://intent/open",
    "pill://intent/ask/x",
    "pill://intent/ask#k=1",
    "pill://intent/ask?prompt=hello",
    "pill://intent/ask?project=prj_1&prompt=x",
    "pill://intent/ask?project=../x",
    "pill://intent/ask?project=a&project=b",
    "pill://intent/inbox?project=prj_1",
  ]) assert.equal(links.parseDeepLink(raw), null, raw);
  assert.equal(links.buildDeepLink({ kind: "intent", action: "dictate", project: "prj_1" }), "pill://intent/dictate?project=prj_1");
  assert.equal(links.buildDeepLink({ kind: "intent", action: "inbox", project: "prj_1" }), "pill://intent/inbox");
  assert.throws(() => links.buildDeepLink({ kind: "intent", action: "ask", project: "../x" }));
  assert.equal(links.isNotificationLink("pill://share"), false);
});

const b64 = (text) => Buffer.from(text, "utf8").toString("base64");

test("N6: a share's staged files are read a piece at a time, checked, and always let go of", async () => {
  const body = "x".repeat(700 * 1024);
  const files = { [UUID_B]: Buffer.from(body, "utf8"), [UUID_C]: Buffer.from("%PDF-1", "utf8") };
  const { plugin, calls } = mockPlugin({
    getPendingShare: {
      share: {
        text: "look",
        destination: { kind: "project", id: "prj_1", name: "  Pill  " },
        batchId: UUID_A,
        files: [
          { id: UUID_B, name: "../notes/report.txt", mime: "text/plain", size: files[UUID_B].length },
          { id: "../../etc/passwd", name: "x", mime: "text/plain", size: 1 },
          { id: UUID_C, name: "deck.pdf", mime: "application/pdf", size: 6 },
        ],
      },
    },
    shareFileReadChunk: ({ batchId, id, offset, length }) => {
      assert.equal(batchId, UUID_A);
      assert.ok(length <= native.SHARE_CHUNK);
      const all = files[id];
      const part = all.subarray(offset, offset + length);
      return { data: part.toString("base64"), eof: offset + part.length >= all.length, size: all.length };
    },
    shareFileRelease: {},
  });
  const b = native.createNativeBridge("ios", plugin);
  const got = await b.share.pending();
  assert.equal(got.text, "look");
  assert.deepEqual(got.destination, { kind: "project", id: "prj_1", name: "Pill" });
  assert.deepEqual(got.files.map((f) => [f.name, f.type, f.size]), [["report.txt", "text/plain", body.length], ["deck.pdf", "application/pdf", 6]]);
  assert.equal(await got.files[0].text(), body);
  assert.equal(calls.filter(([n]) => n === "shareFileReadChunk" && n).filter(([, a]) => a.id === UUID_B).length, 2, "two pieces");
  assert.ok(!calls.some(([n, a]) => n === "shareFileReadChunk" && a.id.includes("..")), "a path never reaches the app");
  assert.deepEqual(calls.filter(([n]) => n === "shareFileRelease").map(([, a]) => a), [{ batchId: UUID_A }]);
});

test("N6: a staged file that lies about its size or fails is dropped (and counted), and the batch is still let go of", async () => {
  const { plugin, calls } = mockPlugin({
    getPendingShare: { share: { batchId: UUID_A, files: [{ id: UUID_B, name: "a.png", mime: "image/png", size: 3 }, { id: UUID_C, name: "b.png", mime: "image/png", size: 3 }] } },
    shareFileReadChunk: ({ id }) => {
      if (id === UUID_B) return { data: b64("abcdef"), eof: true, size: 6 };
      throw new Error("gone");
    },
    shareFileRelease: {},
  });
  assert.deepEqual(await native.createNativeBridge("android", plugin).share.pending(), { missingFiles: 2 }, "nothing left to hand over but saying so");
  assert.equal(calls.filter(([n]) => n === "shareFileRelease").length, 1);

  // Over the caps: an eleventh file, one over 50 MiB, and the batch past 100 MiB are never read.
  const many = Array.from({ length: 12 }, (_, i) => ({ id: `${String(i).padStart(8, "0")}-0000-4000-8000-000000000000`, name: `f${i}`, mime: "image/png", size: 1 }));
  many[1].size = native.SHARE_FILE_MOST + 1;
  const parsed = native.pendingShareOf({ batchId: UUID_A, files: many });
  assert.equal(parsed.files.length, native.SHARE_FILES_MOST - 1);
  const big = native.pendingShareOf({ batchId: UUID_A, files: [UUID_B, UUID_C, UUID_A].map((id) => ({ id, name: "x", mime: "x/y", size: 40 * 1024 * 1024 })) });
  assert.equal(big.files.length, 2, "the batch stops at 100 MiB");
  assert.equal(native.pendingShareOf({ files: [{ id: UUID_B, name: "x", mime: "x/y", size: 1 }] }), null, "no batch, no files");
  assert.equal(native.pendingShareOf({ batchId: UUID_A, files: [{ id: UUID_B, name: "x", mime: "evil", size: 1 }] }).files[0].mime, "application/octet-stream");
  assert.equal(native.destinationOf({ kind: "project", id: "../x" }), undefined);
  assert.deepEqual(native.destinationOf({ kind: "assistant", id: "x" }), { kind: "assistant" });
  assert.equal(native.bytesOfBase64("@@@"), null);
});

test("N6: the places offered natively are checked, and forgotten on sign-out", async () => {
  const { plugin, calls } = mockPlugin({ syncShareTargets: {} });
  const b = native.createNativeBridge("ios", plugin);
  const projects = [{ id: "prj_1", name: "  Pill " }, { id: "../x", name: "Bad" }, { id: "prj_1", name: "Again" }, { id: "prj_2", name: "   " }, { id: "prj_3", name: "y".repeat(300) }];
  await b.share.syncTargets({ assistantName: " Pill-E ", projects });
  await b.share.syncTargets(null);
  const sent = calls.filter(([n]) => n === "syncShareTargets").map(([, a]) => a);
  assert.deepEqual(sent[0], { assistantName: "Pill-E", projects: [{ id: "prj_1", name: "Pill" }, { id: "prj_3", name: "y".repeat(120) }] });
  assert.deepEqual(sent[1], { projects: [], clear: true });
  const lots = native.shareTargetsArgs({ projects: Array.from({ length: 250 }, (_, i) => ({ id: `prj_${i}`, name: `P${i}` })) });
  assert.equal(lots.projects.length, native.SHARE_TARGETS_MOST);
  assert.equal(typeof web.createWebBridge === "function" ? web.createWebBridge({}).share.syncTargets : undefined, undefined, "the web has no native share sheet");
});

test("N6 round 2: a project's glyph goes to the native sheets only when they draw it, and never its hue", async () => {
  const { plugin, calls } = mockPlugin({ syncShareTargets: {} });
  const b = native.createNativeBridge("android", plugin);
  await b.share.syncTargets({
    projects: [
      { id: "prj_1", name: "Design System", glyph: "star" },
      { id: "prj_2", name: "Two", glyph: "rocket" },
      { id: "prj_3", name: "Three", glyph: 7 },
      { id: "prj_4", name: "Four" },
    ],
  });
  const sent = calls.filter(([n]) => n === "syncShareTargets").map(([, a]) => a)[0];
  assert.deepEqual(sent.projects, [{ id: "prj_1", name: "Design System", glyph: "star" }, { id: "prj_2", name: "Two" }, { id: "prj_3", name: "Three" }, { id: "prj_4", name: "Four" }]);
  assert.equal(native.SHARE_GLYPHS.length, 22);
  // The list is the app's own (`GLYPH_DRAWINGS`), name for name.
  const ui = readFileSync(resolve(HERE, "../ui.tsx"), "utf8");
  const block = ui.slice(ui.indexOf("export const GLYPH_DRAWINGS"), ui.indexOf("};", ui.indexOf("export const GLYPH_DRAWINGS")));
  assert.deepEqual([...native.SHARE_GLYPHS].sort(), [...block.matchAll(/^\s*([a-z]+): \[/gm)].map((m) => m[1]).sort());
  // The runtime reads the glyph off a glyph icon (its name only: no hue), and nothing off a picture.
  const runtime = readFileSync(resolve(HERE, "../shell/BridgeRuntime.tsx"), "utf8");
  assert.match(runtime, /projects: open\.map\(\(p\) => \(\{ id: p\.id, name: p\.name, \.\.\.shareIconOf\(p\.icon\) \}\)\)/);
  assert.match(runtime, /const i = shownIcon\(icon\) as/, "no capsule while capsules are off");
  assert.match(runtime, /i\.kind === "glyph" && typeof i\.glyph === "string" && i\.glyph \? \{ glyph: i\.glyph \} : \{\}/);
  const iconOf = runtime.slice(runtime.indexOf("function shareIconOf"), runtime.indexOf("\n}\n", runtime.indexOf("function shareIconOf")));
  assert.doesNotMatch(iconOf, /hue/);
});

test("a project's picture and capsule go to the native sheets checked, and whether the app kept them is said", async () => {
  const [a, b, c] = ["a", "b", "c"].map((x) => `sha256:${x.repeat(64)}`);
  const png = Buffer.from("89504e470d0a1a0a00", "hex").toString("base64");
  const args = native.shareTargetsArgs({
    projects: [
      { id: "prj_1", name: "One", picture: a },
      { id: "prj_2", name: "Two", picture: b },
      { id: "prj_3", name: "Three", picture: `sha256:${"A".repeat(64)}` },
      { id: "prj_4", name: "Four", picture: `${a}/../x` },
      { id: "prj_5", name: "Five", glyph: "capsule_moss" },
      { id: "prj_6", name: "Six", glyph: "capsule_rust" },
    ],
    // One that no project names, and one that is not base64, stay here.
    pictures: { [a]: png, [b]: "not base64!", [c]: png },
  });
  assert.deepEqual(args, {
    projects: [{ id: "prj_1", name: "One", picture: a }, { id: "prj_2", name: "Two", picture: b }, { id: "prj_3", name: "Three" }, { id: "prj_4", name: "Four" }, { id: "prj_5", name: "Five", glyph: "capsule_moss" }, { id: "prj_6", name: "Six" }],
    pictures: { [a]: png },
  });
  const of = (bytes) => native.shareTargetsArgs({ projects: [{ id: "prj_1", name: "One", picture: a }], pictures: { [a]: Buffer.alloc(bytes, 1).toString("base64") } }).pictures;
  assert.ok(of(64 * 1024)?.[a], "64 KiB goes");
  assert.equal(of(64 * 1024 + 3), undefined, "more does not");
  // The capsules are the app's own, in its order.
  const capsules = readFileSync(resolve(HERE, "../craft/capsules.ts"), "utf8");
  const ids = [.../export const CAPSULES = \[(.*)\] as const;/.exec(capsules)[1].matchAll(/"([a-z]+)"/g)].map((m) => `capsule_${m[1]}`);
  assert.deepEqual([...native.SHARE_CAPSULES], ids);
  assert.equal(ids.length, 8);
  const targets = { projects: [{ id: "prj_1", name: "One" }] };
  assert.equal(await native.createNativeBridge("ios", mockPlugin({ syncShareTargets: {} }).plugin).share.syncTargets(targets), true);
  const refuses = { ...mockPlugin({}).plugin, syncShareTargets: async () => { throw new Error("KEYCHAIN"); } };
  assert.equal(await native.createNativeBridge("ios", refuses).share.syncTargets(targets), false, "refused: not kept, and never thrown");
});

test("N6: a Shortcut's request is checked: its action, its words (Ask only), its place", async () => {
  const b = (intent) => native.createNativeBridge("ios", mockPlugin({ getPendingIntent: { intent } }).plugin).intents.pending();
  assert.deepEqual(await b({ action: "ask", prompt: "  hi  ", destination: { kind: "project", id: "prj_1" } }), { action: "ask", prompt: "hi", destination: { kind: "project", id: "prj_1" } });
  assert.deepEqual(await b({ action: "dictate", prompt: "ignored", destination: { kind: "assistant" } }), { action: "dictate", destination: { kind: "assistant" } });
  assert.deepEqual(await b({ action: "inbox", destination: { kind: "project", id: "prj_1" } }), { action: "inbox" });
  assert.equal(await b({ action: "delete" }), null);
  assert.equal(await b(null), null);
  assert.equal(await native.createNativeBridge("android", mockPlugin({}).plugin).intents.pending(), null, "no method: nothing");
  // Android hands over a widget's Dictate the same way (`getPendingIntent`, `IntentHandoff.kt`).
  const android = (intent) => native.createNativeBridge("android", mockPlugin({ getPendingIntent: { intent } }).plugin).intents.pending();
  assert.deepEqual(await android({ action: "dictate", destination: { kind: "project", id: "prj_1" } }), { action: "dictate", destination: { kind: "project", id: "prj_1" } });
  assert.deepEqual(await android({ action: "dictate", destination: { kind: "assistant" } }), { action: "dictate", destination: { kind: "assistant" } });
  assert.deepEqual(await android({ action: "dictate", destination: { kind: "project", id: "../x" } }), { action: "dictate" }, "an unsafe place is dropped");
  assert.equal(await android(null), null);
});

test("N6: hand-offs wait for their screen a short while, go only to their own place, and are taken once", () => {
  let t = 1_000;
  handoff.resetShareHandoffForTests(() => t);
  let heard = 0;
  const off = handoff.onShareHandoff(() => heard++);
  const f = new File(["a"], "a.txt");
  handoff.queueSharedFiles("prj_1", [f]);
  assert.equal(heard, 1);
  assert.equal(handoff.consumeSharedFiles(null), null, "Home is another place");
  assert.equal(handoff.consumeSharedFiles("prj_2"), null);
  assert.deepEqual(handoff.consumeSharedFiles("prj_1"), [f]);
  assert.equal(handoff.consumeSharedFiles("prj_1"), null, "once");
  handoff.queueSharedFiles(null, [f]);
  t += handoff.SHARE_HANDOFF_TTL_MS + 1;
  assert.equal(handoff.consumeSharedFiles(null), null, "too late: dropped");

  handoff.queueInAppDraft("  hello  ", [f]);
  assert.deepEqual(handoff.consumeInAppDraft(), { text: "hello", files: [f] });
  assert.equal(handoff.consumeInAppDraft(), null);
  handoff.queueInAppDraft("   ");
  assert.equal(handoff.consumeInAppDraft(), null, "nothing queued for nothing");

  handoff.queueDictationStart({ kind: "new", project: null });
  assert.equal(handoff.dictationWaiting({ kind: "in-app" }), false);
  assert.equal(handoff.dictationWaiting({ kind: "new", project: null }), true, "read without taking");
  assert.equal(handoff.consumeDictationStart({ kind: "new", project: null }), true);
  assert.equal(handoff.consumeDictationStart({ kind: "new", project: null }), false, "once");
  handoff.queueDictationStart({ kind: "in-app" });
  t += handoff.DICTATION_HANDOFF_TTL_MS + 1;
  assert.equal(handoff.consumeDictationStart({ kind: "in-app" }), false, "a minute at most");
  handoff.queueDictationStart({ kind: "in-app" });
  handoff.clearShareHandoffs();
  assert.equal(handoff.consumeDictationStart({ kind: "in-app" }), false, "signed out: forgotten");
  // The App lock engaging drops a queued dictation alone: a share's files and words still wait for their screen.
  handoff.queueDictationStart({ kind: "new", project: "prj_1" });
  handoff.queueSharedFiles("prj_1", [f]);
  handoff.queueInAppDraft("kept");
  handoff.clearDictationStart();
  assert.equal(handoff.dictationWaiting({ kind: "new", project: "prj_1" }), false, "dropped on lock");
  assert.equal(handoff.consumeDictationStart({ kind: "new", project: "prj_1" }), false, "never fires on unlock");
  assert.deepEqual(handoff.consumeSharedFiles("prj_1"), [f], "files kept");
  assert.deepEqual(handoff.consumeInAppDraft(), { text: "kept", files: [] }, "words kept");
  off();
  handoff.queueInAppDraft("x");
  assert.equal(heard, 9, "no longer told once let go");
  handoff.resetShareHandoffForTests();
});

/** The device's copy as `placeIntent` reads it: In-app on or off, projects known (or not yet), and a wake to call. */
function fakeReads({ inApp = true, projects = {} } = {}) {
  const r = { inApp: () => inApp, project: (id) => projects[id], wakes: [], listen: (_d, wake) => (r.wakes.push(wake), () => {}) };
  return r;
}

test("N7b: a widget's Dictate with no project lands on Home's new thread, a Shortcut's naming the Assistant in In-app", () => {
  handoff.resetShareHandoffForTests();
  const reads = fakeReads({ inApp: true });
  const opened = [];
  const open = (to, words) => opened.push([to, words]);
  // The widget's: no destination at all (`IntentHandoff.dictate` with no project), trusted, unlocked.
  handoff.placeIntent({ action: "dictate" }, true, () => false, reads, open);
  assert.deepEqual(opened.pop(), [{ kind: "new", project: null }, ""], "Home's new thread, even with In-app on");
  assert.equal(handoff.consumeDictationStart({ kind: "new", project: null }), true, "its mic queued there");
  // The Shortcut's (Siri, the Action Button): the Assistant, so its In-app chat while that is on.
  handoff.placeIntent({ action: "dictate", destination: { kind: "assistant" } }, true, () => false, reads, open);
  assert.deepEqual(opened.pop(), [{ kind: "in-app" }, ""]);
  assert.equal(handoff.consumeDictationStart({ kind: "in-app" }), true, "its mic queued in In-app");
  // An Ask's words go with it; a dictation from a bare link (untrusted) opens the composer alone.
  handoff.placeIntent({ action: "ask", prompt: "hi" }, true, () => true, reads, open);
  assert.deepEqual(opened.pop(), [{ kind: "new", project: null }, "hi"], "an Ask's prompt prefills even behind the lock");
  handoff.placeIntent({ action: "dictate" }, false, () => false, reads, open);
  assert.deepEqual(opened.pop(), [{ kind: "new", project: null }, ""]);
  assert.equal(handoff.dictationWaiting({ kind: "new", project: null }), false, "untrusted: no mic");
  handoff.resetShareHandoffForTests();
});

test("N7b: the App lock drops a dictation still finding its place: locked as it comes, at the end, or locked and opened between", () => {
  handoff.resetShareHandoffForTests();
  const here = { kind: "new", project: "prj_1" };
  const run = (lockedAt, between) => {
    const reads = fakeReads({ projects: {} });
    let locked = lockedAt === "arrival";
    const opened = [];
    handoff.placeIntent({ action: "dictate", destination: { kind: "project", id: "prj_1" } }, true, () => locked, reads, (to) => opened.push(to));
    assert.deepEqual(opened, [], "waits for its project to be known");
    between?.();
    if (lockedAt === "arrival") locked = false;
    if (lockedAt === "end") locked = true;
    reads.project = (id) => id;
    reads.wakes.at(-1)();
    assert.deepEqual(opened, [here], "still opens the composer");
    const queued = handoff.dictationWaiting(here);
    handoff.clearShareHandoffs();
    return queued;
  };
  assert.equal(run("never"), true, "unlocked throughout: the mic is queued");
  assert.equal(run("arrival"), false, "locked as it came, open by the end: no mic");
  assert.equal(run("end"), false, "locked as its place is known: no mic");
  // The 4 s race: the lock engages and is opened again while the project is still on its way.
  assert.equal(run("never", () => handoff.clearDictationStart()), false, "locked and unlocked in between: no mic");
  // A lease taken after the lock opened again is good.
  assert.equal(run("never"), true);
  const lease = handoff.dictationLease(() => false);
  assert.equal(lease(), true);
  handoff.clearDictationStart();
  assert.equal(lease(), false, "outdated by the lock engaging");
  handoff.resetShareHandoffForTests();
});

test("N6: a share lands where it asked, and its words are added to a draft, never over it", () => {
  const open = (id) => (id === "prj_1" ? id : null);
  assert.deepEqual(handoff.handoffPlaceFor({ kind: "assistant" }, true, open), { kind: "in-app" });
  assert.deepEqual(handoff.handoffPlaceFor({ kind: "assistant" }, false, open), { kind: "new", project: null }, "In-app off: Home");
  assert.deepEqual(handoff.handoffPlaceFor({ kind: "project", id: "prj_1" }, true, open), { kind: "new", project: "prj_1" });
  assert.deepEqual(handoff.handoffPlaceFor({ kind: "project", id: "prj_gone" }, true, open), { kind: "new", project: null }, "archived or unknown: Home");
  assert.deepEqual(handoff.handoffPlaceFor(undefined, true, open), { kind: "new", project: null }, "named nowhere: Home, as before");
  assert.equal(handoff.appendDraft("", "shared"), "shared");
  assert.equal(handoff.appendDraft("mine  \n", "shared"), "mine\n\nshared");
  assert.equal(handoff.appendDraft("mine", "  "), "mine");
});

// ------------------------------------------------------------------- Wave N6 Step 4: cold start, mounted composer

/** A copy that answers late: reads undefined until `arrive`, each arrival waking whoever listens. */
function lateCopy() {
  const wakes = new Set();
  const state = { inApp: undefined, projects: {}, released: 0, listened: [] };
  return {
    state,
    arrive(patch) {
      Object.assign(state, patch);
      for (const w of [...wakes]) w();
    },
    reads: {
      inApp: () => state.inApp,
      project: (id) => (id in state.projects ? state.projects[id] : undefined),
      listen(destination, wake) {
        state.listened.push(destination);
        wakes.add(wake);
        return () => {
          state.released++;
          wakes.delete(wake);
        };
      },
    },
  };
}
const tick = (ms) => new Promise((r) => setTimeout(r, ms));

test("N6 P2-1: a share opened cold waits for its project's row or the channels, and lands there, not at Home", async () => {
  handoff.resetShareHandoffForTests();
  // The project's row comes after the share: the new thread opens in that project.
  const c = lateCopy();
  const got = [];
  handoff.placeWhenKnown({ kind: "project", id: "prj_1" }, c.reads, (to) => got.push(to), 1_000);
  assert.deepEqual(got, [], "not known yet: never Home on a guess");
  c.arrive({ projects: { prj_1: "prj_1" } });
  assert.deepEqual(got, [{ kind: "new", project: "prj_1" }]);
  assert.equal(c.state.released, 1, "its watches let go of");
  c.arrive({ projects: { prj_1: "prj_1" } });
  assert.equal(got.length, 1, "told once");

  // The channels come after a share for the Assistant: In-app chat.
  const a = lateCopy();
  const toAssistant = [];
  handoff.placeWhenKnown({ kind: "assistant" }, a.reads, (to) => toAssistant.push(to), 1_000);
  a.arrive({ inApp: true });
  assert.deepEqual(toAssistant, [{ kind: "in-app" }]);

  // Known already: at once, nothing watched.
  const warm = lateCopy();
  warm.state.projects.prj_2 = null;
  const now = [];
  handoff.placeWhenKnown({ kind: "project", id: "prj_2" }, warm.reads, (to) => now.push(to));
  assert.deepEqual(now, [{ kind: "new", project: null }], "archived or gone, as the copy says: Home");
  assert.deepEqual(warm.state.listened, []);
  handoff.placeWhenKnown(undefined, warm.reads, (to) => now.push(to));
  assert.deepEqual(now[1], { kind: "new", project: null }, "named nowhere: Home at once");

  // Never comes: Home after the wait.
  const never = lateCopy();
  const late = [];
  handoff.placeWhenKnown({ kind: "project", id: "prj_3" }, never.reads, (to) => late.push(to), 20);
  await tick(40);
  assert.deepEqual(late, [{ kind: "new", project: null }], "bounded: Home");
  assert.equal(never.state.released, 1);
  assert.equal(handoff.DESTINATION_WAIT_MS, 4_000);
});

test("N6 P2-1: a newer share, a sign-out or the runtime stopping lets a waiting share go, never told", async () => {
  handoff.resetShareHandoffForTests();
  const c = lateCopy();
  const got = [];
  handoff.placeWhenKnown({ kind: "project", id: "prj_1" }, c.reads, (to) => got.push(["first", to]), 20);
  handoff.placeWhenKnown({ kind: "assistant" }, c.reads, (to) => got.push(["second", to]), 20);
  assert.equal(c.state.released, 1, "the first's watches let go of as the second came");
  c.arrive({ projects: { prj_1: "prj_1" }, inApp: false });
  assert.deepEqual(got, [["second", { kind: "new", project: null }]], "only the newest is told");

  const s = lateCopy();
  const signedOut = [];
  handoff.placeWhenKnown({ kind: "project", id: "prj_1" }, s.reads, (to) => signedOut.push(to), 20);
  handoff.clearShareHandoffs();
  s.arrive({ projects: { prj_1: "prj_1" } });
  const stopped = lateCopy();
  handoff.placeWhenKnown({ kind: "assistant" }, stopped.reads, (to) => signedOut.push(to), 20);
  handoff.cancelPlaceWait();
  await tick(40);
  assert.deepEqual(signedOut, [], "signed out or stopped: nothing opens");
  assert.equal(s.state.released + stopped.state.released, 2);
});

test("N6 P2-2: a share's words go to a new thread's field already drawn there; else to the draft it opens with", () => {
  handoff.resetShareHandoffForTests();
  assert.equal(handoff.giveSharedWords({ kind: "new", project: null }, "hello"), false, "no field drawn: the caller writes the draft");
  let at = { kind: "new", project: "prj_1" };
  let field = "mine";
  const off = handoff.takeSharedWordsHere(
    () => at,
    (words) => (field += handoff.appendedWords(field, words)),
  );
  assert.equal(handoff.giveSharedWords({ kind: "new", project: null }, "x"), false, "another place's field never takes them");
  assert.equal(handoff.giveSharedWords({ kind: "in-app" }, "x"), false);
  assert.equal(handoff.giveSharedWords({ kind: "new", project: "prj_1" }, "  shared  "), true);
  assert.equal(field, "mine\n\nshared", "added after a blank line, once");
  assert.equal(handoff.giveSharedWords({ kind: "new", project: "prj_1" }, "   "), false, "no words: nothing");
  at = null;
  assert.equal(handoff.giveSharedWords({ kind: "new", project: "prj_1" }, "x"), false, "the field left the new-thread screen");
  at = { kind: "new", project: "prj_1" };
  off();
  assert.equal(handoff.giveSharedWords({ kind: "new", project: "prj_1" }, "x"), false, "let go of");
  assert.equal(handoff.appendedWords("", " a "), "a");
  assert.equal(handoff.appendedWords("mine\n", "a"), "\na");
  assert.equal(handoff.appendedWords("mine\n\n", "a"), "a");
  assert.equal(handoff.appendedWords("mine", " "), "");
  // The runtime gives words to a drawn field first, and writes the draft only when none took them.
  const runtime = readFileSync(resolve(HERE, "../shell/BridgeRuntime.tsx"), "utf8");
  assert.match(runtime, /if \(words\.trim\(\) && !giveSharedWords\(to, words\)\) keepDraft\(key, appendDraft\(draftOf\(key\), words\)\);/);
  const editor = readFileSync(resolve(HERE, "../thread/RichEditor.tsx"), "utf8");
  assert.match(editor, /takeSharedWordsHere\(sharedWordsAt, takeSharedWords\)/);
  assert.match(editor, /if \(add\) ctl\.insert\(add, \{ at: "end" \}\);/, "an insertion the editor reports: the composer keeps it");
  handoff.resetShareHandoffForTests();
});

test("N6 P2-4: staged files that can't be read back are counted, so the share says so once", async () => {
  const { plugin, calls } = mockPlugin({
    getPendingShare: {
      share: {
        text: "look",
        destination: { kind: "project", id: "prj_1" },
        batchId: UUID_A,
        files: [
          { id: UUID_B, name: "a.txt", mime: "text/plain", size: 1 },
          { id: UUID_C, name: "b.txt", mime: "text/plain", size: 1 },
          { id: "../bad", name: "c.txt", mime: "text/plain", size: 1 },
        ],
      },
    },
    shareFileReadChunk: ({ id }) => {
      if (id === UUID_B) return { data: b64("a"), eof: true, size: 1 };
      throw new Error("gone");
    },
    shareFileRelease: {},
  });
  const got = await native.createNativeBridge("ios", plugin).share.pending();
  assert.equal(got.files.length, 1);
  assert.equal(got.missingFiles, 2, "one not read back, one refused");
  assert.equal(calls.filter(([n]) => n === "shareFileRelease").length, 1);
  // Every file gone and no words: still handed over, to say so where it was going.
  const gone = mockPlugin({
    getPendingShare: { share: { destination: { kind: "assistant" }, batchId: UUID_A, files: [{ id: UUID_B, name: "a.png", mime: "image/png", size: 3 }] } },
    shareFileReadChunk: () => {
      throw new Error("swept");
    },
    shareFileRelease: {},
  });
  assert.deepEqual(await native.createNativeBridge("android", gone.plugin).share.pending(), { destination: { kind: "assistant" }, missingFiles: 1 });
  const runtime = asEnglish(readFileSync(resolve(HERE, "../shell/BridgeRuntime.tsx"), "utf8"));
  assert.match(runtime, /if \(\(s\.missingFiles \?\? 0\) > 0\) toast\(\{ id: SHARE_MISSING_TOAST, text: "Some shared files couldn't be attached\.", tone: "neutral" \}\);/);
});

test("N6 M9 + M10: a paused In-app chat says its files weren't added; only the right mic starts a Shortcut's dictation", () => {
  const chat = asEnglish(readFileSync(resolve(HERE, "../chat/InAppChat.tsx"), "utf8"));
  assert.match(chat, /if \(got\.files\.length && paused\(\)\) toast\(\{ text: "In-app chat is paused\. Attachments weren't added\.", tone: "neutral" \}\);/);
  assert.match(chat, /<VoiceButton id=\{voice\.mic\} class="iac-mic" quiet handoff="in-app"/);
  assert.doesNotMatch(readFileSync(resolve(HERE, "../thread/SelectionMenu.tsx"), "utf8"), /handoff=/, "a selection's mic asks for no hand-off");
  const mic = readFileSync(resolve(HERE, "../dictation/VoiceButton.tsx"), "utf8");
  assert.match(mic, /if \(props\.handoff === "in-app"\) return at\.screen\.kind === "in-app" \? \{ kind: "in-app" \} : null;/, "In-app only for the In-app chat's own mic");
  assert.match(mic, /if \(at\.screen\.kind === "new"\) return \{ kind: "new", project: at\.project \?\? null \};\n\s+return null;/, "anywhere else (the In-app screen included): none");
});

test("the system's edit menu: said and heard through the app, refused by one from before it, and left out elsewhere", async () => {
  for (const kind of ["ios", "android"]) {
    const { plugin, calls, listeners, removed } = mockPlugin({ setSelectionActions: { supported: true } });
    const { selectionMenu } = native.createNativeBridge(kind, plugin);
    assert.equal(await selectionMenu.setActions({ cite: true, vocab: false }), true);
    assert.equal(await selectionMenu.setActions({ cite: "yes" }), true);
    assert.deepEqual(calls, [["setSelectionActions", { cite: true, vocab: false }], ["setSelectionActions", { cite: false, vocab: false }]]);
    const heard = [];
    const stop = selectionMenu.onAction((a) => heard.push(a));
    for (const d of [{ action: "cite" }, { action: "vocab" }, { action: "copy" }, {}, null]) listeners.get("selectionAction")(d);
    assert.deepEqual(heard, ["cite", "vocab"]);
    await null;
    stop();
    listeners.get("selectionAction")({ action: "cite" });
    assert.equal(heard.length, 2);
    assert.deepEqual(removed, ["selectionAction"]);
  }
  const unimplemented = Object.assign(new Error("not implemented on ios"), { code: "UNIMPLEMENTED" });
  for (const answer of [unimplemented, {}, { supported: "true" }]) assert.equal(await native.createNativeBridge("ios", mockPlugin({ setSelectionActions: answer }).plugin).selectionMenu.setActions({ cite: true, vocab: true }), false);
  for (const b of [native.createNativeBridge("ios", null), native.createNativeBridge("android", mockPlugin().plugin), web.createWebBridge({}), native.createDesktopBridge({}, web.createWebBridge({}))]) assert.equal(b.selectionMenu, undefined);
});

test("the licence texts an Android app carries: each whole, and what is not one left out", async () => {
  const good = { file: "THIRD_PARTY_NOTICES-app.txt", name: "App libraries", text: "Words\n" };
  const read = (answer) => native.createNativeBridge("android", mockPlugin({ buildNotices: answer }).plugin).notices();
  assert.deepEqual(await read({ notices: [good] }), [good]);
  for (const bad of [null, "x", {}, { ...good, file: "../NOTICE.txt" }, { ...good, file: "a/b.txt" }, { ...good, file: "NOTICE.md" }, { ...good, name: " " }, { ...good, text: "" }, { ...good, text: 1 }]) {
    assert.deepEqual(await read({ notices: [bad, good] }), [good], JSON.stringify(bad));
  }
  // foss has none; an app that answers something else, or refuses, has none to list.
  for (const answer of [{ notices: [] }, {}, { notices: "x" }]) assert.deepEqual(await read(answer), []);
  assert.deepEqual(await native.createNativeBridge("android", null).notices(), []);
  for (const code of ["UNIMPLEMENTED", undefined]) assert.deepEqual(await read(Object.assign(new Error("no"), { code })), [], String(code));
  // One that has them and could not read them says so, and is not taken for one with none.
  await assert.rejects(read(Object.assign(new Error("The notices could not be read"), { code: "UNREADABLE" })), { code: "UNREADABLE" });
  assert.equal(native.createNativeBridge("ios", mockPlugin({}).plugin).notices, undefined);
});

test("the device's clipboard by the app: a sensitive write said so; a read's words, none there and refused told apart; an older app's words alone", async () => {
  for (const kind of ["ios", "android"]) {
    const read = async (answer) => native.createNativeBridge(kind, mockPlugin({ clipboardWrite: { ok: true }, clipboardRead: answer }).plugin).clipboard.read();
    assert.deepEqual(await read({ status: "ok", text: "hi" }), { status: "ok", text: "hi" });
    for (const status of ["empty", "blocked"]) assert.deepEqual(await read({ status }), { status });
    assert.deepEqual([await read({ text: "hi" }), await read({ text: "" })], [{ status: "ok", text: "hi" }, { status: "ok", text: "" }], "an app from before it said how it went");
    for (const none of [new Error("no"), {}, { status: "ok" }]) assert.equal(await read(none), null);
    const { plugin, calls } = mockPlugin({ clipboardWrite: { ok: true }, clipboardRead: {} });
    const { clipboard } = native.createNativeBridge(kind, plugin);
    assert.deepEqual([await clipboard.write("a"), await clipboard.write("b", true)], [true, true]);
    assert.deepEqual(calls, [["clipboardWrite", { text: "a", sensitive: false }], ["clipboardWrite", { text: "b", sensitive: true }]]);
  }
});

test("the store's rating sheet by the app: asked for with nothing, and only the store's own yes is one", async () => {
  for (const kind of ["ios", "android"]) {
    const { plugin, calls } = mockPlugin({ requestReview: { requested: true } });
    assert.equal(await native.createNativeBridge(kind, plugin).review.request(), true);
    assert.equal(calls.length, 1);
    assert.equal(calls[0][0], "requestReview");
    assert.deepEqual(calls[0][1] ?? {}, {}, "nothing about the member goes with it");
    // foss, no scene in front, an older app, and answers that are none.
    for (const said of [{ requested: false }, {}, { requested: "true" }, new Error("no"), Object.assign(new Error("not implemented"), { code: "UNIMPLEMENTED" })])
      assert.equal(await native.createNativeBridge(kind, mockPlugin({ requestReview: said }).plugin).review.request(), false, String(said?.message ?? JSON.stringify(said)));
    assert.equal(native.createNativeBridge(kind, null).review, undefined);
    assert.equal(native.createNativeBridge(kind, mockPlugin({}).plugin).review, undefined);
  }
});

test("a sign-in that comes back by the app's own link: offered where the phone's app can take it, each answer checked", async () => {
  const PAGE = "https://auth.example.com/authorize?state=s";
  let answer;
  const asked = [];
  const plugin = { oauthLinkReady: async () => ({ ready: true }), oauthAuthSessionStart: async (r) => (asked.push(r), answer) };
  const phone = native.createNativeBridge("ios", plugin);
  assert.equal(await phone.oauthLink.ready(), true);
  for (const [said, read] of [
    [{ status: "caught", query: "code=a%2Fb&state=s&iss=https%3A%2F%2Fx" }, { status: "caught", query: "code=a%2Fb&state=s&iss=https%3A%2F%2Fx" }],
    [{ status: "cancelled" }, { status: "cancelled" }],
    [{ status: "error", detail: "another sheet is open" }, { status: "error" }],
    [{ status: "caught" }, { status: "error" }],
    [{ status: "caught", query: "code=c#x" }, { status: "error" }],
    [{ status: "caught", query: "code=c&state=s\r\n" }, { status: "error" }],
    [{ status: "caught", query: "x".repeat(8193) }, { status: "error" }],
    [null, { status: "error" }],
  ]) {
    answer = said;
    assert.deepEqual(await phone.oauthLink.open(PAGE), read, JSON.stringify(said)?.slice(0, 60));
  }
  assert.deepEqual(asked[0], { authorize_url: PAGE, callback_url: "https://app.pill.link/oauth/callback" });
  for (const said of [{ ready: false }, { ready: "true" }, {}, Object.assign(new Error("not implemented"), { code: "UNIMPLEMENTED" })]) {
    const b = native.createNativeBridge("android", { ...plugin, oauthLinkReady: async () => { if (said instanceof Error) throw said; return said; } });
    assert.equal(await b.oauthLink.ready(), false);
  }
  // An app from before it, a browser and the desktop: none.
  for (const none of [native.createNativeBridge("ios", null), native.createNativeBridge("android", { oauthAuthSessionStart: plugin.oauthAuthSessionStart }), web.createWebBridge({}), native.createDesktopBridge({}, web.createWebBridge({}))]) assert.equal(none.oauthLink, undefined);
});

test("a sign-in's return caught on the device: the desktop's own bridge, each answer checked; no catcher anywhere else", async () => {
  const req = { host: "localhost", port: 1455, path: "/auth/callback", state: "s", ttl_ms: 600_000 };
  const asked = [];
  let hear = null;
  let undone = 0;
  let answer = { status: "listening", id: "c1", port: 1455 };
  const desktop = {
    oauthCaptureStart: async (r) => (asked.push(r), answer),
    oauthCaptureCancel: async (id) => ({ cancelled: id === "c1" }),
    onOauthCapture: (fn) => ((hear = fn), () => void undone++),
  };
  // Under its real name: a page with another global has no catcher.
  const b = platform.createPlatform({ ...mockWeb().env, __PILL_DESKTOP__: desktop });
  assert.deepEqual(await platform.createPlatform({ ...mockWeb().env, __pillDesktop: desktop }).oauthCaptureStart(req), { status: "unavailable" });
  assert.deepEqual(await b.oauthCaptureStart(req), answer);
  assert.deepEqual(asked, [req]);
  for (const [said, read] of [
    [{ status: "port_in_use" }, { status: "port_in_use" }],
    [{ status: "error", detail: "too many" }, { status: "error", detail: "too many" }],
    [{ status: "listening", port: 1 }, { status: "error", detail: "" }],
    [{ status: "listening", id: "c", port: 70_000 }, { status: "error", detail: "" }],
    [null, { status: "error", detail: "" }],
  ]) {
    answer = said;
    assert.deepEqual(await b.oauthCaptureStart(req), read, JSON.stringify(said));
  }
  assert.deepEqual(await b.oauthCaptureCancel("c1"), { cancelled: true });
  assert.deepEqual(await b.oauthCaptureCancel("c2"), { cancelled: false });
  const got = [];
  const off = b.onOauthCapture((e) => got.push(e));
  hear({ id: "c1", kind: "caught", query: "code=c&state=s", extra: 1 });
  hear({ id: "c1", kind: "caught", query: "?code=c&state=s" });
  hear({ id: "c1", kind: "caught", query: "?" });
  hear({ id: "c1", kind: "caught" });
  hear({ id: "c1", kind: "caught", query: "x".repeat(8193) });
  hear({ id: "c1", kind: "timeout" });
  hear({ id: "c1", kind: "later" });
  hear({ kind: "caught", query: "code=c" });
  hear(null);
  assert.deepEqual(got, [{ id: "c1", kind: "caught", query: "code=c&state=s" }, { id: "c1", kind: "caught", query: "code=c&state=s" }, { id: "c1", kind: "error" }, { id: "c1", kind: "error" }, { id: "c1", kind: "error" }, { id: "c1", kind: "timeout" }]);
  off();
  assert.equal(undone, 1);
  // A shell from before it, one that refuses the window, a browser, and a phone's app without the method: a plain no.
  const refuses = { ...desktop, oauthCaptureStart: async () => Promise.reject("not allowed"), oauthCaptureCancel: async () => Promise.reject("x"), onOauthCapture: () => { throw new Error("x"); } };
  const webBridge = web.createWebBridge(mockWeb().env);
  for (const none of [native.createDesktopBridge({}, webBridge), native.createDesktopBridge(refuses, webBridge), webBridge, native.createNativeBridge("ios", null), native.createNativeBridge("android", { oauthCaptureStart: async () => Promise.reject(new Error("not implemented")) })]) {
    assert.deepEqual(await none.oauthCaptureStart(req), { status: "unavailable" });
    assert.deepEqual(await none.oauthCaptureCancel("c1"), { cancelled: false });
    none.onOauthCapture(() => assert.fail("nothing to hear"))();
  }
  // The phone's plugin, once it has the methods: the same shapes, its event `oauthCapture`.
  const events = {};
  const phone = native.createNativeBridge("ios", {
    oauthCaptureStart: async (r) => (assert.deepEqual(r, req), { status: "listening", id: "p1", port: 1455 }),
    oauthCaptureCancel: async ({ id }) => ({ cancelled: id === "p1" }),
    addListener: async (name, fn) => ((events[name] = fn), { remove() {} }),
  });
  assert.deepEqual(await phone.oauthCaptureStart(req), { status: "listening", id: "p1", port: 1455 });
  assert.deepEqual([phone, native.createNativeBridge("ios", null), b, webBridge].map((p) => p.oauthCaptureOpens === true), [true, false, false, false], "only a phone opens the page itself");
  assert.deepEqual(await phone.oauthCaptureCancel("p1"), { cancelled: true });
  const heard = [];
  phone.onOauthCapture((e) => heard.push(e));
  events.oauthCapture({ id: "p1", kind: "caught", query: "code=c" });
  assert.deepEqual(heard, [{ id: "p1", kind: "caught", query: "code=c" }]);
});

// ------------------------------------------------------------------------------------------- the signed UI update

const OTA_SAID = {
  enabled: true, channel: "redpill", nativeVersion: "1.0.2", bundledVersion: "1.0.2-redpill.1", activeVersion: "1.0.2-redpill.2", usingOta: true, checking: false,
  staged: { version: "1.0.2-redpill.3", commit: "abc", manifestSeq: 7, headline: "Faster", notes: "- One", publishedAt: 5 }, lastCheckedAt: 9, lastError: null, rolledBackFrom: null,
};

test("the signed UI update: each call reaches the app's own method, and its state is passed on whole", async () => {
  const { plugin, calls, listeners, removed } = mockPlugin({ otaGetState: OTA_SAID, otaCheckNow: OTA_SAID, otaApplyStaged: { applied: true }, otaConfirmBoot: { confirmed: true }, otaRollbackToBundled: { rolledBack: true } });
  const b = native.createNativeBridge("ios", plugin);
  assert.deepEqual(await b.otaGetState(), OTA_SAID);
  assert.deepEqual(await b.otaCheckNow(), OTA_SAID);
  assert.deepEqual(await b.otaApplyStaged(), { applied: true });
  assert.deepEqual(await b.otaConfirmBoot(), { confirmed: true });
  assert.deepEqual(await b.otaRollbackToBundled(), { rolledBack: true });
  assert.deepEqual(calls.map(([m]) => m), ["otaGetState", "otaCheckNow", "otaApplyStaged", "otaConfirmBoot", "otaRollbackToBundled"]);
  const heard = [];
  const off = b.onOtaStateChanged((s) => heard.push(s));
  listeners.get("otaStateChanged")(OTA_SAID);
  listeners.get("otaStateChanged")({ nonsense: 1 });
  assert.deepEqual(heard, [OTA_SAID], "a word that is no state is not passed on");
  await Promise.resolve();
  off();
  listeners.get("otaStateChanged")(OTA_SAID);
  assert.equal(heard.length, 1);
  assert.deepEqual(removed, ["otaStateChanged"]);
});

test("an app from before the signed UI update, the web and the desktop app take none, and never throw", async () => {
  const refuses = Object.fromEntries(["otaGetState", "otaCheckNow", "otaApplyStaged", "otaConfirmBoot", "otaRollbackToBundled"].map((m) => [m, new Error("UNIMPLEMENTED")]));
  const page = web.createWebBridge({});
  for (const b of [native.createNativeBridge("android", mockPlugin(refuses).plugin), native.createNativeBridge("ios", mockPlugin({}).plugin), native.createNativeBridge("ios", null), page, native.createDesktopBridge({}, page)]) {
    assert.deepEqual(await b.otaGetState(), web.otaOff());
    assert.deepEqual(await b.otaCheckNow(), web.otaOff());
    assert.deepEqual(await b.otaApplyStaged(), { applied: false });
    assert.deepEqual(await b.otaConfirmBoot(), { confirmed: false });
    assert.deepEqual(await b.otaRollbackToBundled(), { rolledBack: false });
    b.onOtaStateChanged(() => assert.fail("nothing to hear"))();
  }
});

test("a look the app refused still shows the state it is in; a staged update with no real version is none", async () => {
  const b = native.createNativeBridge("ios", mockPlugin({ otaCheckNow: new Error("offline"), otaGetState: { ...OTA_SAID, staged: { ...OTA_SAID.staged, version: "<b>" }, channel: "beta", lastError: "network" } }).plugin);
  const s = await b.otaCheckNow();
  assert.equal(s.activeVersion, "1.0.2-redpill.2");
  assert.equal(s.lastError, "network");
  assert.equal(s.staged, null);
  assert.equal(s.channel, null);
});
