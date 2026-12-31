# pill.link browser client, vendored

`tunnel.ts` and `chacha20poly1305.ts` come from
[`pill-tech/pill-link`](https://github.com/pill-tech/pill-link) `web/src/`
at commit `77ad9c1` (identical to `836470f`), unchanged but for six things.
First, `tunnel.ts` imports `./chacha20poly1305.js` (not `.ts`), as this package's
`NodeNext` build expects. Second, `Initiator.finish` throws a
`HubKeyMismatchError` (a `TunnelError` with code 4001) when the hub's
signature does not match its key, so `../relay.ts` tells a host posing as
the hub from a way that did not answer by type, not by the message's words.
That one is to go upstream with `accept_direct`
(`pill/vendor/pill-link/README.md`). Third, Ed25519 is checked strict, as
pill-link's relay (`cf/src/auth.ts`, its R on-curve check from `3d5c0a6`)
and its web client (`web/src/tunnel.ts`, `9bf8870`) and ed25519-dalek's
`verify_strict`: `isUsablePoint`, `isOnCurve` and `isCanonicalScalar` are
ported from there, `decodeHubKey` refuses a small-order, non-canonical
(y >= p) or off-curve key, and `Initiator.finish` refuses a reply whose R
is such a point or whose S is not below L, as a `HubKeyMismatchError`,
before WebCrypto is asked (`test/ed25519-strict.test.ts` proves it with a
lax `crypto.subtle.verify` that is never called). Upstream builds them
with `noUncheckedIndexedAccess`, as this package does, so they build with
the rest of `src/` under its own `tsconfig.json`. They have no dependencies:
SHA-256 and HKDF come from WebCrypto, and X25519 and Ed25519 from WebCrypto
first, else from `./curve25519.ts` (the fourth change, below).

Fourth, `curve25519.ts` (now upstream too; how this copy differs is below): X25519 (RFC 7748) and
strict Ed25519 verification (RFC 8032, as ed25519-dalek's `verify_strict`:
canonical, on-curve, not small-order A and R, S below L, the cofactorless
equation) in plain TypeScript on BigInt, with SHA-512 from WebCrypto.
`Initiator` asks WebCrypto first and turns to it only when WebCrypto refuses
the algorithm as unknown (`NotSupportedError`, `isAlgorithmUnsupported`):
Chromium before 133 (X25519) or 137 (Ed25519), as Android System WebView on
many phones, Safari before 17 and Firefox before 130. Any other WebCrypto
error, and a signature that does not verify, still fail as before. Without
WebCrypto X25519 the ephemeral secret is held as bytes, wiped once `finish()`
is done, or once the attempt ends without it (`Initiator.dispose`, which
`connectOnce` always calls); an `Initiator` finishes once
(`test/curve25519-fallback.test.ts`). The app's `platform/pushCrypto.ts` is
`curve25519.ts`'s second consumer, through its deep relative import
(`../../../sync/src/pill_link/curve25519.js`), `isAlgorithmUnsupported` and all.
So `curve25519.ts` matches upstream's (`5125eb7`) but for its comments and
`isAlgorithmUnsupported`, which upstream defines in `tunnel.ts`: here
`tunnel.ts` imports it from `./curve25519.js` and re-exports it
(`export { isAlgorithmUnsupported }`). Syncing `tunnel.ts` from upstream, drop
upstream's own definition and keep that import and re-export, so no second
copy comes back (tsc would not catch one).

Fifth, `tunnel.ts` copies what it sends once, not twice (not upstream yet;
keep it when syncing). `Sealer.seal` and `sealAsync` build a frame's
plaintext with `framed()` (the kind byte, then the data, in one buffer) in
place of `concat(new Uint8Array([kind]), data)`, and `PillLinkTunnel.send`
seals from the caller's bytes with no `.slice()` first. That is safe only
while `sealAsync` copies its data before it returns, as `framed()` does:
the caller may write over its bytes once `send` is back
(`test/relay-v2.test.ts` holds both versions to it).

Sixth, `tunnel.ts` speaks version 3 (`PLK3`) and carries hellos in the
WebSocket upgrade, neither of which upstream's web client does (its Rust side
has both, and pins version 3 in `vectors-v3.json`). `TunnelOptions.carry` and
`TunnelOptions.early` ask for them, and `TunnelOptions.told` says how it went;
with none of them given, a dial is as it was. The key
`early` seals to is one the hub's welcome gave (`relay_early_key`); `../relay.ts`
keeps it, and what else is known of a relay (`RelayHint`).
`test/relay-early.test.ts` checks all of it.

`../relay.ts` builds on them: pairing links, and a WebSocket-shaped transport
over a tunnel for `Line`, `Engine` and `pair`. The tests in
`test/relay.test.ts` (version 1), `test/pill-link-v2-vectors.test.ts`
(version 2) and `test/relay-early.test.ts` (version 3) check this copy against
`vectors.json`, `vectors-v2.json` and `vectors-v3.json` in
`pill/vendor/pill-link/web/test/`, the files the Rust side is pinned to. The wire format is `pill/vendor/pill-link/docs/protocol.md`.
