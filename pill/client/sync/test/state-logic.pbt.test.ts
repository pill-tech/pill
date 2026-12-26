// Property tests (anomalyco/tear, `@anomaly/tear/pbt` under `node:test`) of the sync client's pure state logic: lists
// over the copy (`lists.ts`), the ways to a hub (`routes.ts`), when a part of an ask is asked (`when.ts`), saved resets
// (`resets.ts`) and what a command draws before the hub answers (`predict.ts`). Each rule holds for every input drawn:
// a list kept through any run of puts and deletes is the one built afresh from the same rows; a way to the same feed
// is the same way however it is written; conditions keep their algebra, never read a private value, and a graph of
// them always settles; the reset queue lists every live reset in its documented order whatever order it is given in;
// and no predictor throws, mutates what it reads, or draws a secret. A failure shrinks to a minimal input and prints
// a `PBT_REPLAY=tpbt2_…` command that reruns it alone. No hub, no stand-in, no browser: `npm run test:pbt`.

import assert from "node:assert/strict";

import { gen, property } from "@anomaly/tear/pbt";
import type { Gen } from "@anomaly/tear/pbt";
import { propTest } from "@anomaly/tear/pbt/node";

import type { Json, Row } from "../src/frames.js";
import { List, comparer, matches, specKey } from "../src/lists.js";
import type { ListSpec } from "../src/lists.js";
import { PREDICT, drawnValue, keepsSecret, noteDrawn } from "../src/predict.js";
import type { Context } from "../src/predict.js";
import { EXPIRING_SOON_MS, bankedTotal, queueOf, resetOf, resetsOf, stateOf, verdictOf } from "../src/resets.js";
import type { Queued } from "../src/resets.js";
import {
  ROUTE_ORDER,
  directRoute,
  e2eUrlOf,
  feedOf,
  isE2eKey,
  isHubKey,
  isLoopbackHost,
  mixedContentBlocked,
  needsE2e,
  rankOf,
  relayRoute,
  routesOf,
  wayOf,
} from "../src/routes.js";
import type { Route, RouteKind } from "../src/routes.js";
import { activePartIds, evalWhen, whenParts } from "../src/when.js";
import type { PartRow, Value, When } from "../src/when.js";

// ------------------------------------------------------------------ helpers

/** One of `xs`, shrinking to the first. */
const from = <T>(xs: readonly T[]): Gen<T> => gen.int({ min: 0, max: xs.length - 1 }).map((i) => xs[i]!);
/** `g`'s value, or left out (`undefined`). */
const maybe = <T>(g: Gen<T>): Gen<T | undefined> => gen.option(g, { nil: undefined });

const isPlain = (v: unknown): v is Record<string, unknown> => !!v && typeof v === "object" && !Array.isArray(v);

/** A row of the fields given, those drawn as `undefined` left out (as JSON would leave them). */
function withFields(fields: Record<string, Json | undefined>): Row {
  const out: Row = {};
  for (const [k, v] of Object.entries(fields)) if (v !== undefined) out[k] = v;
  return out;
}

/** `xs` in another order, by drawn sort keys (ties keep their place): the same items, shuffled without `Math.random`. */
function permute<T>(xs: readonly T[], keys: readonly number[]): T[] {
  return xs
    .map((x, i) => ({ x, i, k: keys[i % Math.max(1, keys.length)] ?? 0 }))
    .sort((a, b) => a.k - b.k || a.i - b.i)
    .map((e) => e.x);
}
const shuffleKeys = gen.array(gen.int({ min: 0, max: 9 }), { minLength: 1, maxLength: 8 });

/** Field names the code under test reads, so random objects hit real paths. */
const FIELDS = [
  "id", "kind", "thread", "ask", "project", "message", "to", "text", "title", "rev", "order", "part", "value", "answers",
  "note", "note_files", "note_refs", "through", "cadence", "skip_when_inactive", "minutes", "default_excluded",
  "interests", "mode", "projects", "projectless", "enabled", "categories", "quiet_hours", "device", "clear", "at_once",
  "role", "push", "can_notify", "agent_pings_enabled", "secret", "saved", "options", "model", "harness", "effort",
  "mentions", "state", "parts", "spec", "when", "answer", "required", "rank", "queued", "by", "member", "at", "local",
  "cmd", "settings", "memory", "notification_prefs", "ui_prefs", "revoked", "sent_with", "left", "expires_at", "usable",
  "advice", "all", "any", "not", "selected", "equals", "any_of", "answered", "non_empty", "name", "on", "found",
];
const SCALARS: Json[] = [null, true, false, 0, 1, 5, -1, 1.5, "", " ", "x", "t1", "a1", "q1", "q2", "p1", "m1", "d1", "r1", "o1", "given", "secret", "open", "item", "every_1h", "only"];
/** Any JSON value, small. */
const json: Gen<Json> = gen.recursive(
  from(SCALARS),
  (self) =>
    gen.oneOf(
      self,
      gen.array(self, { maxLength: 3 }).map((xs): Json => xs),
      gen.dictionary(from(FIELDS), self, { maxLength: 4 }).map((o): Json => o),
    ),
  { maxDepth: 3 },
);
/** Any JSON object, small. */
const jsonObject: Gen<Row> = gen.dictionary(from(FIELDS), json, { maxLength: 5 });

/** Whether `v` is JSON as a row carries it: no `undefined`, no function, no non-finite number. */
function assertJson(v: unknown, at: string): void {
  if (v === null || typeof v === "string" || typeof v === "boolean") return;
  if (typeof v === "number") {
    assert.ok(Number.isFinite(v), `${at}: ${v} is not a JSON number`);
    return;
  }
  if (Array.isArray(v)) {
    v.forEach((x, i) => assertJson(x, `${at}[${i}]`));
    return;
  }
  if (!isPlain(v)) assert.fail(`${at}: ${typeof v} is not JSON`);
  for (const [k, x] of Object.entries(v)) assertJson(x, `${at}.${k}`);
}

// ------------------------------------------------------------------ lists.ts

const LIST_VALUES: Json[] = [null, false, true, 0, 1, 2, "", "a", "b", [1], { x: 1 }];
const listValue = from(LIST_VALUES);
/** What a `where` asks for: fewer values than rows hold, so rows often match. */
const wantValue = from<Json>([null, 1, "a", true, { x: 1 }]);
const nestValue: Gen<Json> = gen.oneOf(
  listValue,
  gen.tuple(maybe(listValue), maybe(listValue)).map(([x, y]): Json => withFields({ x, y })),
);
const listRow: Gen<Row> = gen
  .tuple(maybe(listValue), maybe(listValue), maybe(listValue), maybe(nestValue))
  .map(([p, n, s, nest]) => withFields({ p, n, s, nest }));
const LIST_PATHS = ["p", "n", "s", "nest", "nest.x", "nest.y"];
const listSpec: Gen<ListSpec> = gen
  .tuple(
    gen.oneOf(gen.constant(undefined), gen.constant(undefined), gen.dictionary(from(LIST_PATHS), wantValue, { minLength: 1, maxLength: 2 })),
    maybe(gen.array(gen.tuple(from(LIST_PATHS), maybe(gen.bool())), { minLength: 1, maxLength: 3 })),
    maybe(gen.int({ min: 0, max: 5 })),
  )
  .map(([where, order, limit]) => {
    const spec: ListSpec = { kind: "row" };
    if (where) spec.where = where;
    if (order) spec.order = order.map(([field, desc]) => (desc === undefined ? { field } : { field, desc }));
    if (limit !== undefined) spec.limit = limit;
    return spec;
  });
const LIST_KEYS = ["k0", "k1", "k2", "k3", "k4", "k5"];
const listRows: Gen<Map<string, Row>> = gen.array(gen.tuple(from(LIST_KEYS), listRow), { maxLength: 6 }).map((rows) => new Map(rows));
/** Batches of changes: a row put (new or changed) or, `undefined`, gone. */
const listBatches = gen.array(gen.array(gen.tuple(from(LIST_KEYS), maybe(listRow)), { minLength: 1, maxLength: 3 }), { minLength: 1, maxLength: 8 });

propTest(
  "List.update: kept through any run of puts, changes and deletes, a list is the one built afresh from the same rows",
  property(listSpec, listRows, listBatches, (spec, start, batches, cx) => {
    const rows = new Map(start);
    const list = new List(spec, rows.entries());
    for (const batch of batches) {
      const before = [...list.keys];
      for (const [key, row] of batch) {
        if (row) rows.set(key, row);
        else rows.delete(key);
      }
      const moved = list.update(batch);
      const fresh = new List(spec, rows.entries());
      assert.deepEqual(list.keys, fresh.keys, "incremental keys equal a fresh build over the same rows");
      const changed = before.length !== list.keys.length || before.some((k, i) => k !== list.keys[i]);
      assert.equal(moved, changed, "update says it moved exactly when membership or order changed");
      if (changed) cx.collect("moved");
      for (const key of LIST_KEYS) assert.equal(list.has(key), list.keys.includes(key), `has(${key})`);
      for (const key of list.keys) assert.equal(list.row(key), rows.get(key), `row(${key}) is the latest row put`);
    }
  }),
);

propTest(
  "List: members are exactly the matching rows, in comparer order, cut to the limit, whatever order the rows come in",
  property(listSpec, listRows, shuffleKeys, (spec, rows, keys) => {
    const list = new List(spec, rows.entries());
    const { limit, ...unlimited } = spec;
    const all = new List(unlimited, rows.entries()).keys;
    const matching = [...rows].filter(([, row]) => matches(spec, row)).map(([key]) => key);
    assert.deepEqual([...all].sort(), [...matching].sort(), "every matching row, and only those");
    assert.deepEqual(list.keys, limit === undefined ? all : all.slice(0, limit), "the limit takes the first of the order");
    const cmp = comparer(spec);
    for (let i = 1; i < all.length; i++) {
      const a = all[i - 1]!;
      const b = all[i]!;
      assert.ok(cmp([a, rows.get(a)!], [b, rows.get(b)!]) < 0, `${a} sorts strictly before ${b}`);
    }
    assert.deepEqual(new List(spec, permute([...rows], keys)).keys, list.keys, "the order rows come in does not matter");
  }),
);

propTest(
  "comparer: a strict order (irreflexive, antisymmetric) over rows, asc or desc on any field",
  property(listSpec, listRow, listRow, (spec, r1, r2) => {
    const cmp = comparer(spec);
    assert.equal(cmp(["k0", r1], ["k0", r1]), 0);
    const ab = Math.sign(cmp(["k0", r1], ["k1", r2]));
    const ba = Math.sign(cmp(["k1", r2], ["k0", r1]));
    assert.equal(ab, -ba);
    assert.notEqual(ab, 0, "distinct keys never tie");
  }),
);

propTest(
  "matches: a dotted `where` reads inside a row as a flat field holding that value would; fields join with and",
  property(maybe(nestValue), wantValue, from(["x", "y"]), listValue, wantValue, (nest, want, sub, q, wantQ) => {
    const row = withFields({ nest, q });
    const inner = isPlain(nest) ? (nest as Row)[sub] : undefined;
    const flat = withFields({ f: inner });
    const dotted = matches({ kind: "r", where: { [`nest.${sub}`]: want } }, row);
    assert.equal(dotted, matches({ kind: "r", where: { f: want } }, flat), "dotted path reads as the flat field");
    const onQ = matches({ kind: "r", where: { q: wantQ } }, row);
    assert.equal(matches({ kind: "r", where: { [`nest.${sub}`]: want, q: wantQ } }, row), dotted && onQ, "conjunction");
    assert.ok(matches({ kind: "r", where: { [`nest.${sub}`]: want } }, { nest: { [sub]: want } }), "a value equals itself");
    assert.ok(matches({ kind: "r" }, row), "no where: everything");
  }),
);

propTest(
  "List: ordering by a dotted path is ordering by a flat field holding that value, asc and desc",
  property(gen.array(gen.tuple(from(LIST_KEYS), maybe(nestValue)), { maxLength: 6 }), gen.bool(), from(["x", "y"]), (entries, desc, sub) => {
    const nested = new Map(entries.map(([k, nest]): [string, Row] => [k, withFields({ nest })]));
    const flat = new Map(entries.map(([k, nest]): [string, Row] => [k, withFields({ f: isPlain(nest) ? (nest as Row)[sub] : undefined })]));
    assert.deepEqual(
      new List({ kind: "r", order: [{ field: `nest.${sub}`, desc }] }, nested).keys,
      new List({ kind: "r", order: [{ field: "f", desc }] }, flat).keys,
    );
  }),
);

propTest(
  "specKey: deterministic and blind to the spec's field order; a different kind, limit, order or where value is another key; one key, one list",
  property(listSpec, listSpec, listRows, (a, b, rows) => {
    const key = specKey(a);
    assert.equal(specKey(structuredClone(a)), key);
    const backwards: Partial<ListSpec> = {};
    if (a.limit !== undefined) backwards.limit = a.limit;
    if (a.order) backwards.order = a.order;
    if (a.where) backwards.where = a.where;
    backwards.kind = a.kind;
    assert.equal(specKey(backwards as ListSpec), key, "the spec's own fields in another order");
    if (specKey(b) === key) assert.deepEqual(new List(b, rows.entries()).keys, new List(a, rows.entries()).keys, "one key never names two lists");
    assert.notEqual(specKey({ ...a, kind: `${a.kind}2` }), key);
    assert.notEqual(specKey({ ...a, limit: (a.limit ?? 0) + 1 }), key);
    assert.notEqual(specKey({ ...a, order: [...(a.order ?? []), { field: "s", desc: true }] }), key);
    for (const [path, want] of Object.entries(a.where ?? {})) {
      assert.notEqual(specKey({ ...a, where: { ...a.where, [path]: JSON.stringify(want) } }), key, `where.${path} changed`);
    }
    // The where's own keys in another order select the same rows (specKey itself is not asked to agree: see report).
    const flipped = Object.fromEntries(Object.entries(a.where ?? {}).reverse());
    for (const [, row] of rows) assert.equal(matches({ ...a, where: flipped }, row), matches(a, row));
  }),
);

// ------------------------------------------------------------------ routes.ts

type DirectKind = Exclude<RouteKind, "relay">;
const DIRECT_KINDS: readonly DirectKind[] = ["local", "lan", "tailscale", "custom"];
const directKind = from(DIRECT_KINDS);
const TWIN: Record<string, string> = { http: "ws", ws: "http", https: "wss", wss: "https" };
const HOSTS = [
  "127.0.0.1", "127.8.9.10", "localhost", "LocalHost", "[::1]", "192.168.1.20", "10.0.0.7", "172.20.0.1", "[fd12::1]",
  "hub.example.com", "Hub.Example.COM", "mbp.tail1234.ts.net",
];
const address = gen.record({
  scheme: from(["http", "https", "ws", "wss"]),
  host: from(HOSTS),
  port: from(["", ":80", ":443", ":7420"]),
  path: from(["", "/", "/a", "/a/", "/a/b"]),
  tail: from(["", "?x=1", "#h", "?x=1#h"]),
});
type Address = { scheme: string; host: string; port: string; path: string; tail: string };
const urlOf = (a: Address) => `${a.scheme}://${a.host}${a.port}${a.path}${a.tail}`;
/** The same address written another way: the twin scheme, the host in capitals, a trailing slash, another query. */
const twinOf = (a: Address) => `${TWIN[a.scheme]!}://${a.host.toUpperCase()}${a.port}${a.path === "" || a.path.endsWith("/") ? a.path : `${a.path}/`}?y=2#z`;
const E2E_A = "A".repeat(43);
const E2E_B = `${"B".repeat(42)}A`;

propTest(
  "directRoute: a canonical feed (ws/wss, ending `/`, no query), idempotent, its own way, and the same way however the address is written",
  property(address, directKind, directKind, gen.bool(), (a, kind, otherKind, primary) => {
    const r = directRoute(kind, urlOf(a), primary);
    const secure = a.scheme === "https" || a.scheme === "wss";
    assert.ok(r.url.startsWith(secure ? "wss://" : "ws://"), r.url);
    assert.ok(r.url.endsWith("/") && !r.url.includes("?") && !r.url.includes("#"), r.url);
    assert.equal(r.kind, kind);
    assert.equal(r.id, `${kind}:${r.url}`);
    assert.equal("primary" in r, primary);
    assert.equal(r.relay, undefined);
    assert.equal(feedOf(r.url), r.url, "feedOf is idempotent");
    assert.deepEqual(directRoute(kind, r.url, primary), r, "a route from its own feed is itself");
    assert.equal(wayOf(r), r.url);
    assert.equal(e2eUrlOf(r.url), `${r.url}e2e`, "the e2e stream sits beside the feed, same scheme");
    assert.equal(wayOf(directRoute(otherKind, twinOf(a))), wayOf(r), "one feed, one way, whatever the kind or spelling");
    for (const scheme of ["ftp", "file", "mailto"]) assert.throws(() => directRoute(kind, `${scheme}://${a.host}/`), `${scheme}: not a hub address`);
  }),
);

propTest(
  "needsE2e: a LAN way always, a typed-in way unless it is this machine, a plain way to another machine; never a relay",
  property(address, directKind, maybe(gen.bool()), (a, kind, e2e) => {
    const plainRoute = directRoute(kind, urlOf(a));
    const r: Route = e2e === undefined ? plainRoute : { ...plainRoute, e2e };
    const loopback = isLoopbackHost(new URL(r.url).hostname);
    const plain = r.url.startsWith("ws://");
    const want = kind === "lan" ? true : e2e === true ? !loopback : plain && !loopback;
    assert.equal(needsE2e(r), want);
    if (loopback && kind !== "lan") assert.equal(needsE2e(r), false, "this machine never goes through /e2e");
    assert.equal(needsE2e({ ...r, kind: "relay" }), false, "a relay proves the hub end to end already");
    assert.equal(mixedContentBlocked(r, true), plain && !loopback, "a plain way to another machine is mixed content");
    assert.equal(mixedContentBlocked(r, false), false);
  }),
);

propTest(
  "relayRoute: trailing slashes trimmed, named by its line, never e2e nor blocked; one way per relay origin and hub key",
  property(
    from(["https://pill.link", "https://relay.example.com:8443", "http://127.0.0.1:9000"]),
    from(["", "/", "//"]),
    maybe(from(["hub_1", ""])),
    from([E2E_A, E2E_B]),
    gen.bool(),
    (base, slashes, hubId, hubKey, primary) => {
      const r = relayRoute(`${base}${slashes}`, hubKey, hubId, primary);
      assert.equal(r.kind, "relay");
      assert.deepEqual(r.relay, { relayUrl: base, hubKey });
      assert.equal(r.url, `${base}/pair/${hubId || "hub"}`);
      assert.equal(r.id, `relay:${r.url}`);
      assert.equal("primary" in r, primary);
      assert.equal(needsE2e(r), false);
      assert.equal(needsE2e({ ...r, e2e: true }), false);
      assert.equal(mixedContentBlocked(r, true), false);
      assert.ok(wayOf(r).startsWith("relay|"), "never a direct way's");
      assert.equal(wayOf(relayRoute(`${base.toUpperCase()}/other/path/`, hubKey, "hub_2")), wayOf(r), "same relay origin and key: same way");
      assert.notEqual(wayOf(relayRoute(base, hubKey === E2E_A ? E2E_B : E2E_A, hubId)), wayOf(r), "another hub: another way");
    },
  ),
);

propTest(
  "isLoopbackHost: 127.0.0.0/8, localhost and ::1 in any case or bracketing (and as a URL spells them); nothing else",
  property(gen.int({ min: 0, max: 255 }), gen.int({ min: 0, max: 255 }), gen.int({ min: 0, max: 255 }), gen.int({ min: 0, max: 255 }), gen.int({ min: 256, max: 999 }), (a, b, c, first, big) => {
    assert.ok(isLoopbackHost(`127.${a}.${b}.${c}`));
    assert.ok(isLoopbackHost(new URL(`ws://127.${a}.${b}.${c}:7420/`).hostname));
    assert.equal(isLoopbackHost(`${first}.${a}.${b}.${c}`), first === 127);
    assert.ok(!isLoopbackHost(`127.${a}.${b}.${big}`));
    assert.ok(!isLoopbackHost(`127.${big}.${b}.${c}`));
    assert.ok(!isLoopbackHost(`127.${a}.${b}`));
    assert.ok(!isLoopbackHost(`127.${a}.${b}.${c}.1`));
    for (const host of ["localhost", "LOCALHOST", "LocalHost", "::1", "[::1]"]) assert.ok(isLoopbackHost(host), host);
    for (const spelled of ["127.1", "2130706433", "[0:0:0:0:0:0:0:1]", "LOCALHOST"]) assert.ok(isLoopbackHost(new URL(`ws://${spelled}/`).hostname), spelled);
    for (const host of ["localhost.", "a.localhost", "::2", "0.0.0.0", "", "localhost:80", "128.0.0.1"]) assert.ok(!isLoopbackHost(host), host);
  }),
);

propTest(
  "isHubKey / isE2eKey: `hpk_` + 20 lowercase hex; 32 bytes as unpadded base64url, canonical last character only",
  property(gen.array(gen.int({ min: 0, max: 15 }), { minLength: 20, maxLength: 20 }), gen.bytes({ minLength: 32, maxLength: 32 }), gen.int({ min: 0, max: 63 }), (digits, bytes, at) => {
    const hex = digits.map((d) => d.toString(16)).join("");
    assert.ok(isHubKey(`hpk_${hex}`));
    assert.ok(!isHubKey(`hpk_${hex}0`) && !isHubKey(`hpk_${hex.slice(1)}`) && !isHubKey(`HPK_${hex}`) && !isHubKey(hex as unknown));
    if (/[a-f]/.test(hex)) assert.ok(!isHubKey(`hpk_${hex.toUpperCase()}`));
    for (const junk of [null, 5, ["hpk_"], { key: hex }]) assert.ok(!isHubKey(junk) && !isE2eKey(junk));
    const key = Buffer.from(bytes).toString("base64url");
    assert.equal(key.length, 43);
    assert.ok(isE2eKey(key), key);
    assert.ok(!isE2eKey(key.slice(1)) && !isE2eKey(`${key}A`) && !isE2eKey(Buffer.from(bytes).toString("base64")));
    const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    const other = `${key.slice(0, 42)}${alphabet[at]!}`;
    const canonical = Buffer.from(other, "base64url").toString("base64url") === other;
    assert.equal(isE2eKey(other), canonical, `${other}: accepted only when 32 bytes encode to it`);
  }),
);

type Slot = { value: Json; good: boolean } | undefined;
const GOOD_BASES = [" http://192.168.1.20:7420 ", "https://hub.example.com", "ws://127.0.0.1:7420/", "wss://mbp.tail1234.ts.net/x"];
const BAD_BASES: Json[] = ["", "   ", "ftp://x/", "not a url", 5, null];
const slot: Gen<Slot> = gen.oneOf(
  from(GOOD_BASES).map((value): Slot => ({ value, good: true })),
  from(BAD_BASES).map((value): Slot => ({ value, good: false })),
  gen.constant(undefined),
);
const onFlag = from<Json | undefined>([undefined, true, false, null, "yes"]);
const nonBlank = (v: Json | undefined): v is string => typeof v === "string" && v.trim() !== "";

propTest(
  "routesOf: one way per kind, best first, each canonical; offered exactly when its address is good and it is on",
  property(
    gen.tuple(slot, slot, slot, slot, gen.bool()),
    gen.tuple(onFlag, onFlag, onFlag, onFlag),
    gen.tuple(from<Json | undefined>([undefined, "hub_1", " hub_1 ", "", "  ", 5]), from<Json | undefined>([undefined, E2E_A, ` ${E2E_A} `, "", 9]), from<Json | undefined>([undefined, "https://pill.link", "https://relay.example.com/", "  ", 7])),
    gen.bool(),
    ([local, lan, tail, custom, lanJunk], [lanOn, tailOn, relayOn, available], [hubId, hubKey, relayUrl], withLocal) => {
      const c: Row = {};
      if (local) c.local = local.value;
      c.lan = lanJunk ? "lan" : withFields({ on: lanOn, found: lan?.value });
      c.tailscale = withFields({ on: tailOn, found: tail?.value });
      if (custom) c.custom = custom.value;
      c.relay = withFields({ on: relayOn, available, hub_id: hubId, hub_key: hubKey, url: relayUrl });
      const out = routesOf(c, { local: withLocal });

      const input: Record<RouteKind, Slot> = { local, lan: lanJunk ? undefined : lan, tailscale: tail, custom, relay: undefined };
      const present: Record<RouteKind, boolean> = {
        local: withLocal && !!local?.good,
        lan: !lanJunk && lanOn !== false && !!lan?.good,
        tailscale: tailOn !== false && !!tail?.good,
        custom: !!custom?.good,
        relay: relayOn === true && available !== false && nonBlank(hubId) && nonBlank(hubKey),
      };
      assert.deepEqual(out.map((r) => r.kind), ROUTE_ORDER.filter((k) => present[k]), "best first, one per kind");
      for (const r of out) {
        if (r.kind === "relay") {
          if (!nonBlank(hubKey) || !nonBlank(hubId)) assert.fail("a relay way with no hub key or id");
          assert.deepEqual(r, relayRoute(nonBlank(relayUrl) ? relayUrl.trim() : "https://pill.link", hubKey.trim(), hubId.trim()));
        } else {
          assert.deepEqual(r, directRoute(r.kind, String(input[r.kind]!.value).trim()), `${r.kind} is canonical`);
        }
      }
    },
  ),
);

propTest(
  "routesOf: any connection row at all is read without throwing, as canonical ways sorted by tier",
  property(json, gen.bool(), (connection, local) => {
    const out = routesOf(connection as unknown as Row, { local });
    assert.equal(new Set(out.map((r) => r.kind)).size, out.length);
    for (let i = 1; i < out.length; i++) assert.ok(rankOf(out[i - 1]!.kind) <= rankOf(out[i]!.kind));
    for (const r of out) if (r.kind !== "relay") assert.deepEqual(directRoute(r.kind, r.url), r);
  }),
);

// ------------------------------------------------------------------ when.ts

const PARTS = ["p0", "p1", "p2", "p3", "p4"];
const WORDS = ["a", "b", " a ", "yes", "default", ""];
const word = from(WORDS);

/** Conditions over parts drawn from `part`, a few levels deep. */
function whenOf(part: Gen<string>): Gen<When> {
  const leaf: Gen<When> = gen.oneOf(
    gen.tuple(part, word).map(([p, option]): When => ({ selected: { part: p, option } })),
    gen.tuple(part, word).map(([p, value]): When => ({ equals: { part: p, value } })),
    gen.tuple(part, gen.array(word, { maxLength: 3 })).map(([p, values]): When => ({ any_of: { part: p, values } })),
    part.map((p): When => ({ answered: { part: p } })),
    part.map((p): When => ({ non_empty: { part: p } })),
  );
  return gen.recursive(
    leaf,
    (self) =>
      gen.oneOf(
        gen.array(self, { minLength: 1, maxLength: 3 }).map((all): When => ({ all })),
        gen.array(self, { minLength: 1, maxLength: 3 }).map((any): When => ({ any })),
        self.map((w): When => ({ not: w })),
      ),
    { maxDepth: 3 },
  );
}
const whenG = whenOf(from(PARTS.slice(0, 4)));

const valueG: Gen<Value> = gen.oneOf(
  from<Value>([{ kind: "yes" }, { kind: "no" }, { kind: "always" }, { kind: "given" }, { kind: "given", stored: ["x"] }, { kind: "model" }, { kind: "model", model: null }]),
  word.map((text): Value => ({ kind: "text", text })),
  gen.array(word, { maxLength: 3 }).map((options): Value => ({ kind: "chosen", options })),
  gen.array(from(["att_1", "a"]), { maxLength: 2 }).map((files): Value => ({ kind: "files", files })),
  word.map((model): Value => ({ kind: "model", model: { model } })),
);
/** Each of p0..p3 answered or not. */
const answersG = gen.tuple(maybe(valueG), maybe(valueG), maybe(valueG), maybe(valueG));
type Answers = readonly (Value | undefined)[];
const lookOf = (answers: Answers) => (p: string): Value | null => answers[PARTS.indexOf(p)] ?? null;

/** Every part a condition's leaves name. */
function leafParts(w: When, out = new Set<string>()): Set<string> {
  if ("all" in w) for (const x of w.all) leafParts(x, out);
  else if ("any" in w) for (const x of w.any) leafParts(x, out);
  else if ("not" in w) leafParts(w.not, out);
  else if ("selected" in w) out.add(w.selected.part);
  else if ("equals" in w) out.add(w.equals.part);
  else if ("any_of" in w) out.add(w.any_of.part);
  else if ("answered" in w) out.add(w.answered.part);
  else out.add(w.non_empty.part);
  return out;
}

/** The same condition with each part it names renamed. */
function renamed(w: When, f: (part: string) => string): When {
  if ("all" in w) return { all: w.all.map((x) => renamed(x, f)) };
  if ("any" in w) return { any: w.any.map((x) => renamed(x, f)) };
  if ("not" in w) return { not: renamed(w.not, f) };
  if ("selected" in w) return { selected: { ...w.selected, part: f(w.selected.part) } };
  if ("equals" in w) return { equals: { ...w.equals, part: f(w.equals.part) } };
  if ("any_of" in w) return { any_of: { ...w.any_of, part: f(w.any_of.part) } };
  if ("answered" in w) return { answered: { part: f(w.answered.part) } };
  return { non_empty: { part: f(w.non_empty.part) } };
}

propTest(
  "evalWhen: `not` negates and `not(not(x))` is x, for any condition, well-formed or not",
  property(gen.oneOf(whenG.map((w): unknown => w), json.map((j): unknown => j)), answersG, (w, answers) => {
    const look = lookOf(answers);
    const x = evalWhen(w, look);
    assert.equal(typeof x, "boolean");
    assert.equal(evalWhen({ not: w }, look), !x);
    assert.equal(evalWhen({ not: { not: w } }, look), x);
  }),
);

propTest(
  "evalWhen: `all` is every and `any` is some of a non-empty list, and De Morgan's laws hold between them",
  property(gen.array(whenG, { minLength: 1, maxLength: 3 }), answersG, (xs, answers) => {
    const look = lookOf(answers);
    const each = xs.map((x) => evalWhen(x, look));
    assert.equal(evalWhen({ all: xs }, look), each.every(Boolean));
    assert.equal(evalWhen({ any: xs }, look), each.some(Boolean));
    const nots = xs.map((x): When => ({ not: x }));
    assert.equal(evalWhen({ not: { all: xs } }, look), evalWhen({ any: nots }, look));
    assert.equal(evalWhen({ not: { any: xs } }, look), evalWhen({ all: nots }, look));
  }),
);

propTest(
  "evalWhen: a private value (`given`) or uploaded files never match `equals`, `any_of` or `selected`, yet read as answered",
  property(
    from<Value>([{ kind: "given" }, { kind: "given", stored: ["a"] }, { kind: "files", files: [] }, { kind: "files", files: ["a"] }, { kind: "files", files: ["yes", "default"] }]),
    word,
    gen.array(word, { maxLength: 3 }),
    (v, w, ws) => {
      const look = (p: string): Value | null => (p === "p0" ? v : null);
      const leaves: When[] = [{ equals: { part: "p0", value: w } }, { any_of: { part: "p0", values: ws } }, { selected: { part: "p0", option: w } }];
      for (const leaf of leaves) {
        assert.equal(evalWhen(leaf, look), false, JSON.stringify(leaf));
        assert.equal(evalWhen({ not: leaf }, look), true);
      }
      assert.equal(evalWhen({ answered: { part: "p0" } }, look), true);
      assert.equal(evalWhen({ non_empty: { part: "p0" } }, look), v.kind === "given" || (Array.isArray(v.files) && v.files.length > 0));
    },
  ),
);

propTest(
  "whenParts: each part a condition names, once; evalWhen reads no other part's answer",
  property(whenG, answersG, (w, answers) => {
    const parts = whenParts(w);
    assert.equal(new Set(parts).size, parts.length, "each once");
    assert.deepEqual(new Set(parts), leafParts(w));
    const read: string[] = [];
    const look = lookOf(answers);
    evalWhen(w, (p) => {
      read.push(p);
      return look(p);
    });
    for (const p of read) assert.ok(parts.includes(p), `read ${p}, not among ${parts.join(",")}`);
  }),
);

propTest(
  "evalWhen / whenParts / activePartIds: anything at all is read without throwing, and every graph settles",
  property(json, gen.array(gen.tuple(maybe(gen.oneOf(whenOf(from(PARTS)).map((w): unknown => w), json.map((j): unknown => j))), maybe(json)), { maxLength: 5 }), answersG, (junk, specs, answers) => {
    assert.equal(typeof evalWhen(junk, lookOf(answers)), "boolean");
    const parts = whenParts(junk);
    assert.ok(parts.every((p) => typeof p === "string") && new Set(parts).size === parts.length);
    // Any graph, cycles and parts that read themselves included.
    const rows: PartRow[] = specs.map(([when, answer], i) => ({ id: `p${i}`, when, answer }));
    const on = activePartIds(rows);
    for (const id of on) assert.ok(rows.some((p) => p.id === id));
    for (const p of rows) if (!isPlain(p.when)) assert.ok(on.has(String(p.id)), `${String(p.id)} has no condition: always asked`);
    assert.deepEqual([...activePartIds(rows)], [...on], "deterministic");
  }),
);

/** A part's answer as `activePartIds` reads it. */
const answerOf = (p: PartRow): Value | null => (isPlain(p.answer) && isPlain(p.answer.value) ? (p.answer.value as Value) : null);

propTest(
  "activePartIds: with no cycle, the parts asked are the one fixpoint (asked iff its condition holds of the parts asked), in any listed order",
  property(gen.array(gen.tuple(maybe(whenOf(from(PARTS))), maybe(valueG)), { minLength: 1, maxLength: 5 }), shuffleKeys, (specs, keys) => {
    // Part i reads only parts listed before it (or parts the ask does not have): no cycle.
    const parts: PartRow[] = specs.map(([w, v], i) => ({
      id: `p${i}`,
      ...(w ? { when: renamed(w, (q) => (Number(q.slice(1)) < i ? q : `gone_${q}`)) } : {}),
      ...(v ? { answer: { value: v } } : {}),
    }));
    const on = activePartIds(parts);
    const byId = new Map(parts.map((p) => [String(p.id), p]));
    for (const p of parts) {
      const holds = !isPlain(p.when) || evalWhen(p.when, (q) => (on.has(q) && byId.has(q) ? answerOf(byId.get(q)!) : null));
      assert.equal(on.has(String(p.id)), holds, `${String(p.id)}: asked iff its condition holds of the parts asked`);
    }
    assert.deepEqual([...activePartIds(permute(parts, keys))].sort(), [...on].sort(), "the order parts are listed in does not matter");
  }),
);

propTest(
  "activePartIds: in a cycle the part reached again reads as not asked, so the result follows the declared order (as `when.rs` does)",
  property(valueG, valueG, gen.bool(), (va, vb, swap) => {
    // A is asked until B is answered, B until A is: both answered, whichever is listed second is the one asked.
    const a: PartRow = { id: "A", when: { not: { answered: { part: "B" } } }, answer: { value: va } };
    const b: PartRow = { id: "B", when: { not: { answered: { part: "A" } } }, answer: { value: vb } };
    const listed = swap ? [b, a] : [a, b];
    assert.deepEqual([...activePartIds(listed)], [String(listed[1]!.id)]);
    // Neither answered: both are asked, in either order.
    const bare = listed.map((p): PartRow => ({ id: p.id, when: p.when }));
    assert.deepEqual([...activePartIds(bare)].sort(), ["A", "B"]);
    // A part that reads itself reads itself as not asked.
    assert.ok(activePartIds([{ id: "S", when: { not: { answered: { part: "S" } } }, answer: { value: va } }]).has("S"));
    assert.ok(!activePartIds([{ id: "S", when: { answered: { part: "S" } }, answer: { value: va } }]).has("S"));
  }),
);

// ------------------------------------------------------------------ resets.ts

const NOW = 1_800_000_000_000;
const H = 3_600_000;
/** How far from now: whole hours, and the boundaries (now, the hour, `EXPIRING_SOON_MS`) to the millisecond. */
const offset: Gen<number> = gen.oneOf(
  gen.int({ min: -3, max: 120 }).map((h) => h * H),
  from([0, 1, -1, H, H + 1, EXPIRING_SOON_MS - 1, EXPIRING_SOON_MS, EXPIRING_SOON_MS + 1]),
);
const adviceG: Gen<Json> = gen.oneOf(
  from<Json>([null, { kind: "hold" }, { kind: "hold", covered: true }, { kind: "unlock" }, "soon", { kind: "other" }]),
  gen.tuple(offset, gen.int({ min: 0, max: 10 })).map(([at, r]): Json => ({ kind: "expiring", at: NOW + at, restores: r / 10 })),
  gen.tuple(offset, gen.int({ min: 0, max: 10 }), gen.int({ min: 0, max: 12 })).map(([at, r, hours]): Json => ({ kind: "spend", at: NOW + at, restores: r / 10, hours })),
);
const resetIn = gen.tuple(
  from<Json>([0, 1, 2, 3, -1, "2", null, 0.5]),
  maybe(offset),
  gen.bool(),
  from<Json>([null, "usage_below_threshold", "requires_limit", "cooldown", "paused", "not_started", { other: "why" }]),
  maybe(gen.int({ min: -2, max: 2 })),
  adviceG,
  from(["all", "gemini"]),
);
const accountsG: Gen<Row[]> = gen
  .array(gen.tuple(from<Json>(["a", "b", "B", "", 7]), gen.array(resetIn, { maxLength: 4 })), { maxLength: 4 })
  .map((accounts) =>
    accounts.map(([name, resets], ai): Row => ({
      name,
      saved_resets: resets.map(([left, expires, usable, reason, cooldown, advice, scope], ri) =>
        withFields({
          id: `r${ai}_${ri}`,
          label: "Reset",
          clears: "seven_day",
          scope,
          left,
          usable,
          ineligible_reason: reason,
          advice,
          expires_at: expires === undefined ? undefined : NOW + expires,
          cooldown_until: cooldown === undefined ? undefined : NOW + cooldown * H,
        }),
      ),
    })),
  );
const nowG = from([NOW, NOW + 1, NOW - H, NOW + H]);
const savedOf = (a: Row): Row[] => (Array.isArray(a.saved_resets) ? (a.saved_resets as Row[]) : []);
const tagOf = (q: Queued) => `${q.account}/${q.reset.id}`;
/** The four groups `queueOf`'s doc names, first to last: spend now; lapsing soon (or to unlock); spent later by plan; the rest. */
function groupOf(q: Queued, now: number): number {
  const a = q.reset.advice;
  if (a?.kind === "spend" && a.at <= now + H) return 0;
  if (a?.kind === "unlock" || (q.reset.expires_at !== null && q.reset.expires_at - now <= EXPIRING_SOON_MS)) return 1;
  if (a?.kind === "spend" || a?.kind === "expiring") return 2;
  return 3;
}

propTest(
  "resetOf: any row at all reads as a well-typed SavedReset (left never negative nor NaN, times finite or null)",
  property(jsonObject, (r) => {
    const s = resetOf(r);
    for (const f of [s.id, s.label, s.clears, s.scope]) assert.equal(typeof f, "string");
    assert.ok(s.clears_windows.every((x) => typeof x === "string") && s.models.every((x) => typeof x === "string"));
    assert.ok(s.left >= 0 && !Number.isNaN(s.left), `left ${s.left}`);
    for (const t of [s.starts_at, s.expires_at, s.min_usage_to_claim, s.cooldown_until]) assert.ok(t === null || Number.isFinite(t));
    for (const f of [s.restarts_week, s.usable, s.when_best]) assert.equal(typeof f, "boolean");
    assert.ok(s.advice === null || ["spend", "hold", "expiring", "unlock"].includes(s.advice.kind));
  }),
);

propTest(
  "resetsOf / bankedTotal: only live resets (some left, not lapsed) count; totals add up across accounts and the queue, and only fall as time passes",
  property(accountsG, nowG, from([0, 1, H, EXPIRING_SOON_MS, 200 * H]), (accounts, now, later) => {
    let total = 0;
    for (const a of accounts) {
      const live = resetsOf(a, now);
      assert.deepEqual(live, savedOf(a).map(resetOf).filter((r) => r.left > 0 && (r.expires_at === null || r.expires_at > now)));
      const sum = live.reduce((n, r) => n + r.left, 0);
      assert.equal(bankedTotal([a], now), sum);
      total += sum;
      const ids = live.map((r) => r.id);
      const after = resetsOf(a, now + later).map((r) => r.id);
      assert.deepEqual(ids.filter((id) => after.includes(id)), after, "later: a subset, in the same order");
    }
    assert.equal(bankedTotal(accounts, now), total);
    assert.equal(bankedTotal([...accounts, ...accounts], now), 2 * total);
    assert.ok(bankedTotal(accounts, now + later) <= total);
    assert.equal(queueOf(accounts, now).reduce((n, q) => n + q.reset.left, 0), total, "the queue holds every reset counted");
  }),
);

propTest(
  "queueOf: every live reset once, in the documented groups then first to lapse then account; the same whatever order accounts and resets come in",
  property(accountsG, nowG, shuffleKeys, shuffleKeys, (accounts, now, k1, k2, cx) => {
    const queue = queueOf(accounts, now);
    const live = accounts.flatMap((a) => resetsOf(a, now).map((r) => `${typeof a.name === "string" ? a.name : ""}/${r.id}`));
    assert.deepEqual(queue.map(tagOf).sort(), live.sort(), "a permutation of the live resets");
    for (let i = 1; i < queue.length; i++) {
      const p = queue[i - 1]!;
      const q = queue[i]!;
      const [gp, gq] = [groupOf(p, now), groupOf(q, now)];
      assert.ok(gp <= gq, `${tagOf(p)} (group ${gp}) before ${tagOf(q)} (group ${gq})`);
      if (gp !== gq) continue;
      const [ep, eq] = [p.reset.expires_at ?? Infinity, q.reset.expires_at ?? Infinity];
      assert.ok(ep <= eq, `${tagOf(p)} lapses no later than ${tagOf(q)}`);
      if (ep === eq) assert.ok(p.account.localeCompare(q.account) <= 0, `${p.account} before ${q.account}`);
    }
    const shuffled = permute(accounts, k1).map((a): Row => ({ ...a, saved_resets: permute(savedOf(a), k2) }));
    const again = queueOf(shuffled, now);
    const sig = (q: Queued) => `${groupOf(q, now)}|${q.account}|${q.reset.expires_at}`;
    assert.deepEqual(again.map(sig), queue.map(sig), "the order of what the sort compares is the same");
    const tied = new Set(queue.map(sig)).size < queue.length;
    cx.collect(tied ? "ties" : "no ties");
    if (!tied) assert.deepEqual(again.map(tagOf), queue.map(tagOf), "with no ties, the very same queue");
  }),
);

propTest(
  "verdictOf: none with nothing banked; spend iff the queue's head is to spend now and ready; else unlock, later, banked or hold, as the queue says",
  property(accountsG, nowG, (accounts, now, cx) => {
    const v = verdictOf(accounts, now);
    cx.collect(v.kind);
    const queue = queueOf(accounts, now);
    const count = bankedTotal(accounts, now);
    if (queue.length === 0) {
      assert.deepEqual(v, { kind: "none" });
      return;
    }
    const head = queue[0]!;
    const ha = head.reset.advice;
    const spendNow = ha?.kind === "spend" && ha.at <= now + H && stateOf(head.reset, now).kind === "ready";
    assert.equal(v.kind === "spend", spendNow);
    if (v.kind === "spend") {
      if (ha?.kind !== "spend") assert.fail("spend without a spend advice");
      assert.deepEqual(v, { kind: "spend", account: head.account, scope: head.reset.scope, restores: ha.restores, hours: ha.hours });
      return;
    }
    const lapsing = queue.findIndex((q) => stateOf(q.reset, now).kind === "below_threshold" && q.reset.expires_at !== null && q.reset.expires_at - now <= EXPIRING_SOON_MS);
    assert.equal(v.kind === "unlock", lapsing >= 0);
    if (v.kind === "unlock") {
      const q = queue[lapsing]!;
      assert.deepEqual(v, { kind: "unlock", account: q.account, scope: q.reset.scope, expiresIn: q.reset.expires_at! - now });
      assert.ok(v.expiresIn !== null && v.expiresIn > 0 && v.expiresIn <= EXPIRING_SOON_MS, `expiresIn ${v.expiresIn}`);
      return;
    }
    const later = queue.find((q) => q.reset.advice?.kind === "spend");
    assert.equal(v.kind === "later", later !== undefined);
    if (v.kind === "later") {
      const a = later!.reset.advice;
      if (a?.kind !== "spend") assert.fail("later without a spend advice");
      assert.deepEqual(v, { kind: "later", account: later!.account, scope: later!.reset.scope, at: a.at });
      return;
    }
    assert.deepEqual(v, { kind: queue.some((q) => q.reset.advice === null) ? "banked" : "hold", count });
  }),
);

propTest(
  "stateOf: a running cooldown wins; a usable reset with no reason is ready; ready only if usable, unavailable only if not",
  property(accountsG, nowG, (accounts, now) => {
    for (const r of accounts.flatMap(savedOf).map(resetOf)) {
      const s = stateOf(r, now);
      if (r.cooldown_until !== null && r.cooldown_until > now) assert.deepEqual(s, { kind: "cooldown", until: r.cooldown_until });
      else if (r.usable && r.ineligible_reason === null) assert.deepEqual(s, { kind: "ready" });
      if (s.kind === "ready") assert.ok(r.usable);
      if (s.kind === "unavailable") assert.ok(!r.usable);
    }
  }),
);

// ------------------------------------------------------------------ predict.ts

const MEMBER = "m1";
const MARK = "SECRET-7f3a";
const pword = from(["hi", " hi ", "", "x"]);
const THREADS = from(["t1", "t2"]);
const ANSWER_VALUES: Json[] = [
  { kind: "yes" }, { kind: "no" }, { kind: "given" }, { kind: "given", saved: "vault" }, { kind: "text", text: " words " },
  { kind: "chosen", options: ["a"] }, { kind: "model" }, { kind: "model", model: { model: " m ", harness: " ", effort: "high" } }, null, "x", 3,
];
const answerValue: Gen<Json> = gen.oneOf(from(ANSWER_VALUES), json);

const OWN_COLORS: Json = { ground: "#101112", panel: "#181A1B", control: "#222426", text: "#F0F0F0", text_muted: "#9A9A9A" };
const OWN_THEME: Json = { id: "mine", name: "Mine", dark: OWN_COLORS, light: OWN_COLORS };

/** Arguments each predictor takes, as the app sends them (and a few the hub refuses). */
const VALID: Record<string, Gen<Json>> = {
  "thread.create": gen.tuple(from(["t9", "t1", ""]), pword, from<Json>([null, "p1"])).map(([id, title, project]): Json => ({ id, title, project })),
  "thread.send": gen.tuple(THREADS, pword).map(([thread, text]): Json => ({ thread, text })),
  "thread.queued_move": gen.tuple(THREADS, from(["q1", "q2", "q3", "q9"]), gen.int({ min: -1, max: 4 })).map(([thread, message, to]): Json => ({ thread, message, to })),
  "thread.rename": gen.tuple(THREADS, pword).map(([thread, title]): Json => ({ thread, title })),
  "outcome.reorder": gen.tuple(from(["p1", "p2"]), gen.uniqueArray(from(["o1", "o2", "o3", "o9"]), { maxLength: 4 })).map(([project, order]): Json => ({ project, order })),
  "thread.seen": gen.tuple(THREADS, gen.int({ min: 0, max: 9 })).map(([thread, rev]): Json => ({ thread, rev })),
  "ask.answer": gen.tuple(from(["a1", "a2"]), from(["q1", "q2", "q3"]), answerValue, maybe(pword)).map(([ask, part, value, note]): Json => withFields({ ask, part, value, note })),
  "ask.withdraw": from(["a1", "a2"]).map((ask): Json => ({ ask })),
  "ask.answer_many": gen
    .array(gen.tuple(from(["a1", "a2"]), from(["q1", "q2", "q3"]), answerValue), { maxLength: 3 })
    .map((xs): Json => ({ answers: xs.map(([ask, part, value]) => ({ ask, part, value })) })),
  "member.set_ui_prefs": gen
    .tuple(maybe(gen.bool()), maybe(gen.bool()), maybe(gen.bool()), maybe(from<Json>(["nord", "pill", "custom:mine", "No", null])), maybe(from<Json>(["moss", "#a1b2c3", "default", "red;", null])), maybe(from<Json>([[], [OWN_THEME], [OWN_THEME, OWN_THEME], null])), json)
    .map(([hide_settled_threads, hide_settled_outcomes, answers_only, theme, accent, custom_themes, code_font]): Json => withFields({ hide_settled_threads, hide_settled_outcomes, answers_only, appearance: withFields({ theme, accent, custom_themes, ...(theme === undefined ? { code_font } : {}) }) })),
  "hub.queued_sent": gen.tuple(THREADS, from(["q1", "q2"])).map(([thread, message]): Json => ({ thread, message })),
  "wiki.review_schedule_set": gen
    .tuple(from(["p1", "p2"]), maybe(from(["off", "every_1h", "every_week", "hourly"])), maybe(gen.bool()))
    .map(([project, cadence, skip_when_inactive]): Json => withFields({ project, cadence, skip_when_inactive })),
  "project.set_hive_heartbeat": gen
    .tuple(from(["p1", "p2", "p9"]), maybe(from<Json>([0, 4, 5, 60, 10080, 10081, null])), maybe(gen.bool()))
    .map(([project, minutes, skip_when_inactive]): Json => withFields({ project, minutes, skip_when_inactive })),
  "project.set_stuck_if_silent": gen.tuple(from(["p1", "p2"]), from<Json>([null, 0, 1, 30])).map(([project, minutes]): Json => ({ project, minutes })),
  "project.set_memory_filters": gen
    .tuple(
      from(["p1", "p2"]),
      maybe(gen.bool()),
      maybe(gen.tuple(from(["all", "only", "except"]), gen.uniqueArray(from(["p1", "p2", "p9"]), { maxLength: 3 }), gen.bool()).map(([mode, projects, projectless]): Json => ({ mode, projects, projectless }))),
    )
    .map(([project, default_excluded, interests]): Json => withFields({ project, default_excluded, interests })),
  "member.set_notification_prefs": gen
    .tuple(
      maybe(gen.bool()),
      maybe(gen.dictionary(from(["inbox_notices", "task_done", "agent_pings", "in_app_assistant"]), gen.bool(), { maxLength: 2 })),
      maybe(gen.tuple(gen.int({ min: 0, max: 1500 }), gen.int({ min: 0, max: 1500 }), gen.bool(), gen.bool()).map(([start_minute, end_minute, enabled, allow_in_app_assistant]): Json => ({ start_minute, end_minute, enabled, allow_in_app_assistant }))),
      maybe(from<Json>(["inbox_and_assistant", "assistant_only", "inbox_only", "nope"])),
      maybe(from<Json>(["full", "private", "nope"])),
      maybe(from<Json>(["default", "subtle", "silent", "loud"])),
      maybe(gen.dictionary(from(["in_app_assistant", "thread_done", "nope"]), from<Json>(["subtle", "silent", null, "loud"]), { maxLength: 2 })),
      maybe(gen.dictionary(from(["d1", "d2"]), from<Json>([null, { badge_source: "assistant_only", categories: { in_app_assistant: true } }, { sound: "subtle", category_sounds: { in_app_assistant: "silent" } }, { preview_privacy: "nope" }]), { maxLength: 2 })),
    )
    .map(([enabled, categories, quiet_hours, badge_source, preview_privacy, sound, category_sounds, device_overrides]): Json => withFields({ enabled, categories, quiet_hours, badge_source, preview_privacy, sound, category_sounds, device_overrides })),
  "member.mark_in_app_read": from<Json>([0, 5, 1_000_000, 9_000_000, -1, 1.5, "x"]).map((read_at): Json => ({ read_at })),
  "project.set_notifications": gen.tuple(from(["p1", "p2"]), maybe(gen.bool()), maybe(gen.bool())).map(([project, can_notify, agent_pings_enabled]): Json => withFields({ project, can_notify, agent_pings_enabled })),
  "device.set_push_meta": gen.tuple(from(["d1", "d9"]), maybe(gen.bool()), maybe(gen.bool())).map(([device, enabled, clear]): Json => withFields({ device, enabled, clear })),
  "role.update": gen
    .tuple(from(["r1", "r9", "rh"]), maybe(from<Json>([1, 2, 0, null])), maybe(from<Json>([["at_once"], ["text"], []])), maybe(pword), maybe(gen.bool()))
    .map(([role, at_once, clear, name, auto_dispatch]): Json => withFields({ role, at_once, clear, name, auto_dispatch })),
  // OPT-2: Settings drawn at once.
  "workspace.set_timezone": from<Json>(["auto", " AUTO ", "UTC", "Europe/Paris", ""]).map((timezone): Json => ({ timezone })),
  "workspace.set_auto_settle": from<Json>([null, 0, 60_000, 3_600_000]).map((after_ms): Json => ({ after_ms })),
  "workspace.set_asks_first": from<Json>(["nothing", "commands", "sometimes"]).map((asks_first): Json => ({ asks_first })),
  "workspace.set_drafts_window": from<Json>([0, 120_000, -1, 86_400_001]).map((window): Json => ({ window })),
  "workspace.set_read_aloud": gen.tuple(maybe(from<Json>(["Ava", " ", null])), maybe(from<Json>([0.4, 1, 1.5, 2])), maybe(gen.bool())).map(([voice, rate, listen_after]): Json => withFields({ voice, rate, listen_after })),
  "workspace.name_assistant": pword.map((name): Json => ({ name })),
  "workspace.set_assistant_picture": from<Json>([null, `sha256:${"a".repeat(64)}`, `sha256:${"B".repeat(64)}`, "sha256:00", 7]).map((picture): Json => ({ picture })),
  "workspace.set_connection": gen.tuple(maybe(gen.bool()), maybe(gen.bool()), maybe(gen.bool())).map(([tailscale, lan, relay]): Json => withFields({ tailscale, lan, relay })),
  "workspace.set_target": from<Json>([null, "", "sandbox:auto"]).map((target): Json => ({ target })),
  "member.rename": gen.tuple(from([MEMBER, "m9"]), pword).map(([member, name]): Json => ({ member, name })),
  "rule.edit": gen.tuple(from(["ru1", "ru9"]), maybe(pword), maybe(gen.bool())).map(([rule, text, priv]): Json => withFields({ rule, text, private: priv })),
  "rule.remove": from(["ru1", "ru9"]).map((rule): Json => ({ rule })),
  "place.update": gen
    .tuple(from(["pl1", "pl2", "pl9"]), maybe(from<Json>([0, 1, 3])), maybe(from<Json>(["on", "off", "paused"])), maybe(from<Json>([" ", "ams3"])))
    .map(([place, at_once, state, region]): Json => withFields({ place, at_once, state, region })),
  "node.pause": from(["n1", "n9"]).map((node): Json => ({ node })),
  "node.resume": from(["n1", "n9"]).map((node): Json => ({ node })),
  "node.turn_off": from(["n1", "n9"]).map((node): Json => ({ node })),
  "node.disable_on_hub": from<Json>(["pause", "off", "stop"]).map((mode): Json => ({ mode })),
  "harness.set": gen.tuple(from(["h1", "h9"]), gen.dictionary(from(["a", "b", " "]), from<Json>(["", "x", 1]), { maxLength: 2 })).map(([harness, settings]): Json => ({ harness, settings })),
  "account.turn_on": from(["A", "Z"]).map((account): Json => ({ account })),
  "account.turn_off": from(["A", "Z"]).map((account): Json => ({ account })),
  "account.spend_when_best": gen.tuple(from(["A", "Z"]), maybe(from<Json>(["r1", "r9", ""])), maybe(from<Json>(["w", " "])), maybe(gen.bool())).map(([account, reset_id, clears, on]): Json => withFields({ account, reset_id, clears, on })),
  "channel.style_set": gen.tuple(from(["c1", "c9"]), maybe(gen.tuple(from(["texting", "custom", "loud"]), maybe(from<Json>(["", " Short. "]))).map(([preset, instructions]): Json => withFields({ preset, instructions })))).map(([channel, style]): Json => withFields({ channel, style })),
  "contact.remove": from(["k1", "k9"]).map((contact): Json => ({ contact })),
  "dictation.vocab_add": gen.tuple(from(["Pill", "hive", " Boat ", ""]), maybe(gen.array(from(["pil", "", "boat"]), { maxLength: 3 })), maybe(from(["Pill", "Nope"]))).map(([term, aliases, was]): Json => withFields({ term, aliases, was })),
  "dictation.vocab_remove": from(["pill", "HIVE", "nope"]).map((term): Json => ({ term })),
  // The short-dictation setting too: whole thresholds in and out of 1 to 500, and values of the wrong type.
  "dictation.set_cleanup": gen
    .tuple(gen.bool(), from<Json>([null, "HIGH", "", "max"]), gen.bool(), maybe(from<Json>([true, false, "no", null])), maybe(from<Json>([1, 40, 500, 0, 501, 2.5, -3, "40", null])))
    .map(([enabled, effort, reset_prompt, skip_short, short_max_words]): Json => withFields({ enabled, effort, reset_prompt, skip_short, short_max_words })),
  "source.remove": from(["/p", "/q"]).map((path): Json => ({ node: "n1", path })),
  // OPT-1: the daily actions drawn at once.
  "thread.archive": THREADS.map((thread): Json => ({ thread })),
  "thread.unarchive": THREADS.map((thread): Json => ({ thread })),
  "thread.snooze": gen.tuple(THREADS, from<Json>([null, 2_000_000, 1.5, "x"])).map(([thread, until]): Json => ({ thread, until })),
  "thread.pin": gen.tuple(THREADS, from<Json>([true, false, "on"])).map(([thread, on]): Json => ({ thread, on })),
  "thread.set_auto_settle": gen.tuple(THREADS, from<Json>([true, false, null, "no"])).map(([thread, auto_settle]): Json => ({ thread, auto_settle })),
  "thread.reorder": gen.tuple(from<Json>([null, "p1"]), gen.array(from(["t1", "t2", "t9"]), { maxLength: 3 })).map(([project, order]): Json => ({ project, order })),
  "thread.move": gen.tuple(THREADS, from<Json>([null, "p1", "p2", "p9"])).map(([thread, project]): Json => ({ thread, project })),
  "thread.remove": gen.tuple(THREADS, from<Json>([null, true, false, "yes"])).map(([thread, only]): Json => (only === null ? { thread } : { thread, only_if_empty: only })),
  "thread.queued_cancel": gen.tuple(THREADS, from(["q1", "q2", "q9"])).map(([thread, message]): Json => ({ thread, message })),
  "thread.queued_edit": gen.tuple(THREADS, from(["q1", "q9"]), pword).map(([thread, message, text]): Json => ({ thread, message, text })),
  "thread.set_target": gen.tuple(THREADS, from<Json>([null, "sandbox:auto", "", 3])).map(([thread, target]): Json => ({ thread, target })),
  "notice.dismiss": from(["n1", "n9"]).map((notice): Json => ({ notice })),
  "member.seen": gen.tuple(from<Json>(["needs_you", "what_changed", "x"]), gen.int({ min: -1, max: 9 })).map(([list, rev]): Json => ({ list, rev })),
  "member.whats_new_seen": from<Json>(["1.2.3", "v1.2.4-rc.1+b", "1.2", "1.2.3-rc.01", 7]).map((version): Json => ({ version })),
  "project.rank": gen.tuple(from(["p1", "p9"]), from<Json>(["V00000", "V0000a", "bad", "V00010"])).map(([project, rank]): Json => ({ project, rank })),
  "project.rename": gen.tuple(from(["p1", "p9"]), pword).map(([project, name]): Json => ({ project, name })),
  "project.set_description": gen.tuple(from(["p1", "p2"]), maybe(from<Json>([" Shop ", "", "a\u0007b", null]))).map(([project, description]): Json => withFields({ project, description })),
  "project.set_icon": gen.tuple(from(["p1", "p2"]), maybe(from<Json>([{ kind: "glyph", glyph: "star" }, { kind: "glyph", glyph: "nope" }, null]))).map(([project, icon]): Json => withFields({ project, icon })),
  "project.pause": gen.tuple(from(["p1", "p2"]), from<Json>(["", "later", 3])).map(([project, reason]): Json => ({ project, reason })),
  "project.resume": from(["p1", "p2"]).map((project): Json => ({ project })),
  "project.set_target": gen.tuple(from(["p1", "p2"]), from<Json>([null, "sandbox:auto", ""])).map(([project, target]): Json => ({ project, target })),
  "project.set_places": gen.tuple(from(["p1", "p2"]), maybe(from<Json>([[{ place: "pl1", on: true }], [{ place: "pl9", on: true }], "x"]))).map(([project, threads]): Json => withFields({ project, threads })),
  "outcome.rename": gen.tuple(from(["o1", "o9"]), pword).map(([outcome, title]): Json => ({ outcome, title })),
  "outcome.park": gen.tuple(from(["o1", "o2"]), maybe(from<Json>([5_000_000, "x"]))).map(([outcome, wake]): Json => withFields({ outcome, wake })),
  "outcome.resume": from(["o1", "o2"]).map((outcome): Json => ({ outcome })),
  "outcome.close": from(["o1", "o2", "o3"]).map((outcome): Json => ({ outcome })),
  "item.hold": gen.tuple(from(["i1", "i9"]), from<Json>([{ kind: "member", member: MEMBER }, { kind: "agent", role: "r1" }, { kind: "time", until: 9_000_000 }, { kind: "none" }, { kind: "x" }])).map(([item, holder]): Json => ({ item, holder })),
  "item.park": gen.tuple(from(["i1", "i9"]), maybe(from<Json>([9_000_000, "x"]))).map(([item, until]): Json => withFields({ item, until })),
  "item.move": gen.tuple(from(["i1", "i9"]), from(["o1", "o2", "o9"])).map(([item, outcome]): Json => ({ item, outcome })),
  "item.close": gen.tuple(from(["i1", "i9"]), from<Json>([{ kind: "manual", note: "done" }, { kind: "manual", note: " " }, "done"])).map(([item, proof]): Json => ({ item, proof })),
  "item.drop": gen.tuple(from(["i1", "i9"]), pword).map(([item, note]): Json => ({ item, note })),
  "sidebar_page.archive": from(["v1", "v9"]).map((page): Json => ({ page })),
  "sidebar_page.unarchive": from(["v1", "v9"]).map((page): Json => ({ page })),
  "sidebar_page.delete": from(["v1", "v9"]).map((page): Json => ({ page })),
  "sidebar_page.update_meta": gen
    .tuple(from(["v1", "v2", "v9"]), maybe(pword), maybe(from<Json>(["table", "nope"])), maybe(from<Json>(["v1", "v2", "v9"])), maybe(gen.bool()))
    .map(([page, title, icon, before, home]): Json => withFields({ page, title, icon, before, home })),
  "wiki.pin": gen.tuple(from(["rules", "guide", "nope"]), gen.bool()).map(([slug, pinned]): Json => ({ project: "p1", slug, pinned })),
  "wiki.archive": from(["rules", "guide", " guide "]).map((slug): Json => ({ project: "p1", slug })),
  "wiki.unarchive": from(["rules", "guide"]).map((slug): Json => ({ project: "p1", slug })),
  "wiki.verify": gen.tuple(from(["guide", "nope"]), maybe(from<Json>([1, 2]))).map(([slug, version]): Json => withFields({ project: "p1", slug, version })),
  "wiki.flag_stale": gen.tuple(from(["guide", "nope"]), pword).map(([slug, reason]): Json => ({ project: "p1", slug, reason })),
  "routine.turn_on": from(["rt1", "rt2", "rt9"]).map((routine): Json => ({ routine })),
  "routine.turn_off": from(["rt1", "rt2", "rt9"]).map((routine): Json => ({ routine })),
  "routine.test": from(["rt1", "rt2", "rt9"]).map((routine): Json => ({ routine })),
  "routine.remove": from(["rt1", "rt2", "rt9"]).map((routine): Json => ({ routine })),
  "queue.cancel": from<Json>([{ kind: "thread", thread: "t1" }, { kind: "job", job: "j9" }, "x"]).map((who): Json => ({ who })),
  "queue.run_next": from<Json>([{ kind: "thread", thread: "t1" }, { kind: "job", job: "j9" }, "x"]).map((who): Json => ({ who })),
};

/** The kind of row each predictor draws. */
const KIND_OF: Record<string, string> = {
  "thread.create": "thread", "thread.send": "thread", "thread.queued_move": "thread", "thread.rename": "thread", "hub.queued_sent": "thread",
  "outcome.reorder": "outcome", "thread.seen": "seen", "ask.answer": "ask", "ask.withdraw": "ask", "ask.answer_many": "ask",
  "member.set_ui_prefs": "member", "member.set_notification_prefs": "member", "wiki.review_schedule_set": "wiki_review_schedule",
  "project.set_hive_heartbeat": "project", "project.set_stuck_if_silent": "project", "project.set_memory_filters": "project",
  "project.set_notifications": "project", "device.set_push_meta": "device", "role.update": "role",
  "thread.archive": "thread", "thread.unarchive": "thread", "thread.snooze": "thread", "thread.pin": "thread", "thread.set_auto_settle": "thread", "thread.reorder": "thread",
  "thread.move": "thread", "thread.remove": "thread", "thread.queued_cancel": "thread", "thread.queued_edit": "thread", "thread.set_target": "thread",
  "notice.dismiss": "notice", "member.seen": "seen", "member.whats_new_seen": "member", "member.mark_in_app_read": "member",
  "project.rank": "project", "project.rename": "project", "project.set_description": "project", "project.set_icon": "project",
  "project.pause": "project", "project.resume": "project", "project.set_target": "project", "project.set_places": "project",
  "outcome.rename": "outcome", "outcome.park": "outcome", "outcome.resume": "outcome", "outcome.close": "outcome",
  "item.hold": "item", "item.park": "item", "item.move": "item", "item.close": "item", "item.drop": "item",
  "sidebar_page.archive": "sidebar_page", "sidebar_page.unarchive": "sidebar_page", "sidebar_page.delete": "sidebar_page", "sidebar_page.update_meta": "sidebar_page",
  "wiki.pin": "wiki_page", "wiki.archive": "wiki_page", "wiki.unarchive": "wiki_page", "wiki.verify": "wiki_page", "wiki.flag_stale": "wiki_page",
  "routine.turn_on": "routine", "routine.turn_off": "routine", "routine.test": "routine", "routine.remove": "routine",
  "queue.cancel": "queue_entry", "queue.run_next": "queue_entry",
  // OPT-2 (the node predictors draw a node and the hub's place, so they name no one kind).
  "workspace.set_timezone": "workspace", "workspace.set_auto_settle": "workspace", "workspace.set_asks_first": "workspace",
  "workspace.set_drafts_window": "workspace", "workspace.set_read_aloud": "workspace", "workspace.name_assistant": "workspace",
  "workspace.set_assistant_picture": "workspace",
  "workspace.pause_hub": "workspace", "workspace.resume_hub": "workspace", "workspace.set_connection": "workspace", "workspace.set_target": "workspace",
  "member.rename": "member", "rule.edit": "rule", "rule.remove": "rule", "place.update": "place", "harness.set": "harness",
  "account.turn_on": "account", "account.turn_off": "account", "account.spend_when_best": "account", "channel.style_set": "channel",
  "contact.remove": "contact", "dictation.set_cleanup": "dictation", "dictation.vocab_add": "dictation", "dictation.vocab_remove": "dictation",
  "source.remove": "source",
};

/**
 * The predictors that take a row out of the copy, as the hub does (`Gone`): an ask answered or withdrawn, a task closed
 * or dropped, a notice dismissed, and a thread, View, routine or queue entry removed.
 */
const LEAVES: Record<string, string> = {
  "ask.answer": "ask", "ask.withdraw": "ask", "ask.answer_many": "ask", "thread.remove": "thread", "notice.dismiss": "notice",
  "item.close": "item", "item.drop": "item", "sidebar_page.delete": "sidebar_page", "routine.remove": "routine", "queue.cancel": "queue_entry",
  "contact.remove": "contact", "source.remove": "source",
};

const queuedMsg: Gen<Row> = gen
  .tuple(from(["q1", "q2", "q3", "folded-1"]), pword, from([MEMBER, "m2"]), gen.int({ min: 0, max: 5 }), gen.bool(), maybe(from(["cmd_1", "cmd_2"])))
  .map(([id, text, member, at, local, cmd]) => withFields({ id, text, by: { kind: "member", member }, at: 1_000_000 + at * 30_000, local, cmd }));
const askPart: Gen<Row> = gen
  .tuple(
    from(["q1", "q2", "q3"]),
    from<Json>([{ kind: "secret", name: "API_KEY" }, { kind: "text" }, null, "x"]),
    maybe(gen.oneOf(whenOf(from(["q1", "q2", "q3"])).map((w) => w as unknown as Json), json)),
    maybe(answerValue.map((value): Json => ({ value }))),
    maybe(gen.bool()),
  )
  .map(([id, spec, when, answer, required]) => withFields({ id, spec, when, answer, required }));
/** The copy a predictor reads: rows of each kind it looks for, their fields drawn, the shapes the hub writes kept. */
const storeG: Gen<Map<string, Row>> = gen
  .tuple(
    gen.array(queuedMsg, { maxLength: 4 }),
    maybe(gen.dictionary(from(["q1", "q2", "q3"]), from(["cmd_1", "cmd_2", "cmd_9"]), { maxLength: 2 })),
    from(["open", "closed"]),
    gen.array(askPart, { maxLength: 3 }),
    gen.tuple(json, json),
    jsonObject,
    gen.tuple(json, json),
    gen.array(gen.tuple(from(["p1", "p2"]), from<Json>(["a", "b", "c", null])), { minLength: 3, maxLength: 3 }),
    maybe(jsonObject),
  )
  .map(([queued, sentWith, state, parts, [settings1, settings2], member, [push, atOnce], outcomes, schedule]) => {
    const rows = new Map<string, Row>();
    rows.set("thread:t1", withFields({ id: "t1", state: "running", queued, sent_with: sentWith }));
    rows.set("ask:a1", { id: "a1", state, parts });
    rows.set("project:p1", { id: "p1", settings: settings1 });
    rows.set("project:p2", { id: "p2", settings: settings2 });
    rows.set(`member:${MEMBER}`, { ...member, id: MEMBER });
    rows.set("device:d1", { id: "d1", push });
    rows.set("role:r1", { id: "r1", at_once: atOnce, name: "Tester", text: "", scope: { kind: "project", project: "p1" } });
    outcomes.forEach(([project, rank], i) => rows.set(`outcome:o${i + 1}`, { id: `o${i + 1}`, project, rank }));
    if (schedule) rows.set("wiki_review_schedule:p1", { ...schedule, project: "p1" });
    // OPT-1: what the daily actions read.
    rows.set("thread:t2", { id: "t2", state: state === "open" ? "archived" : "asleep", project: "p1", rank: "V00000", pinned: true, queued: [], snoozed_until: 1_500_000 });
    rows.set("project:p1", { ...rows.get("project:p1")!, state: "active", rank: "V00000", name: "Shop", icon: null, pause: null });
    rows.set("project:p2", { ...rows.get("project:p2")!, state: state === "open" ? "paused" : "archived", rank: "V00001", name: "Ops", icon: null, pause: null });
    rows.set("role:rh", { id: "rh", project_role: "hive", scope: { kind: "project", project: "p1" } });
    rows.set("place:pl1", { id: "pl1", kind: "node" });
    rows.set("item:i1", { id: "i1", project: outcomes[0]![0], outcome: "o1", state: state === "open" ? "open" : "later", rank: "V00000", holder: { kind: "none" }, claim: null, closes_on: { kind: "manual" }, wake_due: null });
    rows.set("notice:n1", { id: "n1", past: false });
    rows.set("sidebar_page:v1", { id: "v1", project: "p1", slug: "board", title: "Board", icon: "table", rank: "V00000", status: state === "open" ? "pinned" : "archived" });
    rows.set("sidebar_page:v2", { id: "v2", project: "p1", slug: "bugs", title: "Bugs", icon: "bug", rank: "V00001", status: "draft" });
    rows.set("wiki_page:w1", { id: "w1", project: "p1", slug: "rules", pinned: true, archived: false, version: 1 });
    rows.set("wiki_page:w2", { id: "w2", project: "p1", slug: "guide", pinned: false, archived: state !== "open", version: 2, stale_reason: "old", needs_review: true });
    rows.set("routine:rt1", { id: "rt1", state: state === "open" ? "off" : "on", when: { kind: "every", interval: 60_000 }, does: { kind: "file" } });
    rows.set("routine:rt2", { id: "rt2", state: "off", when: { kind: "watch" }, does: { kind: "script" } });
    rows.set("queue_entry:thread:t1", { who: { kind: "thread", thread: "t1" }, run_next: null });
    // OPT-2: what the Settings predictors read.
    rows.set("workspace:workspace", { name: "W", timezone: "UTC", local_node: "n1", hub_state: state === "open" ? "running" : "paused", read_aloud: { rate: 1, listen_after: true }, connection: { tailscale: { on: true }, relay: { on: false, available: true, hub_id: "h", hub_key: "k" }, prefer_tailnet: true } });
    rows.set("rule:ru1", { id: "ru1", text: "Be kind.", state: state === "open" ? "active" : "removed", origin: { member: MEMBER, words: "Be kind.", at: 1, said_in: null, thread: "t1" } });
    rows.set("node:n1", { id: "n1", state: state === "open" ? "running" : "paused" });
    rows.set("place:pl2", { id: "pl2", kind: "node", where: "here", state: "on", at_once: 2, region: "fra1" });
    rows.set("harness:h1", { name: "h1", settings: { a: "x" } });
    rows.set("account:A", { name: "A", kind: "sign_in", credential: "", state: state === "open" ? "off" : "ok", saved_resets: [{ id: "r1", clears: "w", left: 1, when_best: false }] });
    rows.set("channel:c1", { name: "c1", style: { preset: "casual" } });
    rows.set("contact:k1", { id: "k1" });
    rows.set("dictation:dictation", { cleanup: { enabled: state === "open", harness: "h1", model: "m1", effort: "high", prompt: "" }, vocab: [{ term: "Pill", aliases: ["pil"] }, { term: "Hive" }] });
    rows.set("model:m1", { name: "m1", efforts: ["low", "high"] });
    rows.set("source:n1:/p", { node: "n1", path: "/p" });
    // Each at a revision of the hub's, so a predictor that would make one of its own is caught (`writeLane.ts`).
    for (const [place, row] of rows) if (!Object.hasOwn(row, "rev")) rows.set(place, { ...row, rev: 7, created_rev: 1 });
    return rows;
  });
const ctxG = gen.tuple(from(["cmd_1", "cmd_2", "cmd_3"]), from([MEMBER, ""]), gen.int({ min: 0, max: 4 }));
const contextOf = (rows: Map<string, Row>, [id, member, n]: [string, string, number]): Context => ({
  id,
  member,
  now: 1_000_000 + n * 30_000,
  get: (kind, key) => rows.get(`${kind}:${key}`),
  all: (kind) => [...rows].flatMap(([place, row]): Array<[string, Row]> => (place.startsWith(`${kind}:`) ? [[place.slice(kind.length + 1), row]] : [])),
});
const PREDICTORS = Object.keys(PREDICT);
const callG = from(PREDICTORS).flatMap((name) => gen.tuple(gen.constant(name), gen.oneOf(VALID[name] ?? json, json, jsonObject.map((o): Json => o))));

propTest(
  "PREDICT: every predictor, given valid or malformed args, draws well-formed edits of its own kind without throwing or touching what it read",
  property(callG, storeG, ctxG, ([name, args], rows, c, cx) => {
    cx.collect(name);
    const rowsBefore = structuredClone([...rows]);
    const argsBefore = structuredClone(args);
    const edits = PREDICT[name]!(args, contextOf(rows, c));
    assert.ok(Array.isArray(edits));
    const places = new Set<string>();
    for (const e of edits) {
      assert.ok(typeof e.kind === "string" && e.kind !== "", `${name}: kind`);
      assert.ok(typeof e.key === "string" && e.key !== "", `${name}: key`);
      if (KIND_OF[name]) assert.equal(e.kind, KIND_OF[name], `${name} draws ${KIND_OF[name]} rows`);
      if (e.row === null) assert.equal(e.kind, LEAVES[name], `${name}: only what the hub takes away leaves the copy`);
      else {
        assert.ok(isPlain(e.row), `${name}: a row is an object`);
        assertJson(e.row, `${name} ${e.kind}:${e.key}`);
      }
      const place = `${e.kind}:${e.key}`;
      const was = rows.get(place);
      // A thread made here (`thread.create`, its id the device's) is a new row: any by that id the hub has is the hub's to refuse.
      if (e.row !== null && was && name !== "thread.create") assert.deepEqual([e.row.rev, e.row.created_rev], [was.rev, was.created_rev], `${name}: ${place} keeps the hub's revision (never one of its own)`);
      assert.ok(!places.has(place), `${name}: ${place} drawn twice`);
      places.add(place);
    }
    if (edits.length) cx.collect("drew");
    assert.deepEqual([...rows], rowsBefore, `${name} left the copy as it was`);
    assert.deepEqual(args, argsBefore, `${name} left its args as they were`);
  }),
);

const secretField = from<Json>([MARK, { nested: MARK }, [MARK], `  ${MARK}  `, 7]);

propTest(
  "ask.answer / ask.answer_many: a given value's secret is never drawn, whatever the part and whatever else the value holds",
  property(gen.bool(), secretField, maybe(from<Json>(["vault-key", "", 4])), from(["q1", "q2", "q9"]), jsonObject, ctxG, (secretPart, secret, saved, part, extra, c) => {
    const ask: Row = {
      id: "a1",
      state: "open",
      parts: [{ id: "q1", spec: { kind: secretPart ? "secret" : "text", name: "API_KEY" }, required: true }, { id: "q2", spec: { kind: "text" } }],
    };
    const rows = new Map<string, Row>([["ask:a1", ask]]);
    const value = withFields({ ...extra, kind: "given", secret, saved });
    const ctx = contextOf(rows, c);
    const one = PREDICT["ask.answer"]!({ ask: "a1", part, value, note: "n" }, ctx);
    const many = PREDICT["ask.answer_many"]!({ answers: [{ ask: "a1", part, value }, { ask: "a1", part: "q2", value: { kind: "yes" } }] }, ctx);
    for (const edits of [one, many]) assert.ok(!JSON.stringify(edits).includes(MARK), JSON.stringify(edits));
    if ((secretPart && part === "q1") || typeof secret === "string") assert.deepEqual(one, [], "a secret is not drawn at all ahead of the hub");
  }),
);

const givenValue: Gen<Json> = gen
  .tuple(maybe(secretField), maybe(from<Json>(["vault-key", "", 3])), maybe(from<Json>([["att"], null])))
  .map(([secret, saved, stored]) => withFields({ kind: "given", secret, saved, stored }));
const modelValue: Gen<Json> = gen.oneOf(
  from<Json>([{ kind: "model" }, { kind: "model", model: null }, { kind: "model", model: "gpt" }]),
  gen
    .tuple(maybe(from<Json>([" m ", "", 5])), maybe(from<Json>([" codex ", "  ", 3])), maybe(from<Json>(["high", " ", null])))
    .map(([model, harness, effort]): Json => ({ kind: "model", model: withFields({ model, harness, effort }) })),
);
const partSpec = from<Json>([{ kind: "secret", name: "API_KEY" }, { kind: "secret" }, { kind: "secret", name: "" }, { kind: "text", name: "API_KEY" }, null, "secret"]);

propTest(
  "drawnValue: a given value draws as `given` (and, for a secret part, only the name it is kept under), a model trimmed, anything else as it is",
  property(partSpec, gen.oneOf(givenValue, modelValue, json), (spec, value) => {
    const out = drawnValue(value, withFields({ id: "q1", spec }));
    if (!isPlain(value) || (value.kind !== "given" && value.kind !== "model")) {
      assert.equal(out, value, "drawn as it is");
      return;
    }
    if (!isPlain(out)) assert.fail(`${JSON.stringify(out)} is not an object`);
    assert.equal(out.kind, value.kind);
    if (value.kind === "given") {
      assert.ok(!JSON.stringify(out).includes(MARK), "the secret itself never");
      const keys = Object.keys(out).sort();
      assert.ok(JSON.stringify(keys) === '["kind"]' || JSON.stringify(keys) === '["kept","kind"]', JSON.stringify(out));
      if ("kept" in out) {
        assert.ok(isPlain(spec) && spec.kind === "secret", "kept only for a secret part");
        const savedName = typeof value.saved === "string" && value.saved ? value.saved : null;
        assert.equal(out.kept, savedName ?? (isPlain(spec) ? spec.name : undefined));
        assert.ok(typeof out.kept === "string" && out.kept !== "");
      }
      return;
    }
    const m = value.model;
    if (!isPlain(m)) {
      assert.deepEqual(out, { kind: "model" });
      return;
    }
    const drawn = out.model;
    if (!isPlain(drawn)) assert.fail("a model picked draws its model");
    assert.equal(drawn.model, typeof m.model === "string" ? m.model.trim() : "");
    for (const f of ["harness", "effort"]) {
      const said: Json | undefined = m[f];
      assert.equal(drawn[f], typeof said === "string" && said.trim() !== "" ? said.trim() : undefined, f);
    }
    assert.ok(Object.keys(drawn).every((k) => ["model", "harness", "effort"].includes(k)));
  }),
);

propTest(
  "keepsSecret: only a given value, and then for a secret part or a secret pasted or saved one named",
  property(partSpec, gen.oneOf(givenValue, modelValue, json), from(["q1", "q2"]), (spec, value, part) => {
    const said = keepsSecret({ parts: [withFields({ id: "q1", spec })] }, { part, value });
    if (!isPlain(value) || value.kind !== "given") {
      assert.equal(said, false);
      return;
    }
    const secretPart = part === "q1" && isPlain(spec) && spec.kind === "secret";
    const named = (typeof value.secret === "string" && value.secret !== "") || (typeof value.saved === "string" && value.saved !== "");
    assert.equal(said, secretPart || named);
  }),
);

const noteArg: Gen<Row> = gen
  .tuple(
    maybe(from<Json>(["  hi ", "", "   ", "x", 5, null])),
    maybe(gen.oneOf(gen.array(from<Json>(["f1", "f2", "", 3, null]), { maxLength: 4 }).map((xs): Json => xs), json)),
    maybe(
      gen.oneOf(
        gen
          .array(
            gen.oneOf(
              gen
                .tuple(maybe(from<Json>(["item", "thread", "task", "", 4, "constructor", "toString", "__proto__"])), maybe(from<Json>(["i1", "i2", "", null])), maybe(from<Json>(["T", 3])))
                .map(([kind, id, title]): Json => withFields({ kind, id, title })),
              json,
            ),
            { maxLength: 4 },
          )
          .map((xs): Json => xs),
        json,
      ),
    ),
  )
  .map(([note, note_files, note_refs]) => withFields({ note, note_files, note_refs }));

propTest(
  "noteDrawn: the words trimmed, each file once, each reference once by kind and id (an item read as a task); nothing else, nothing empty",
  property(noteArg, (a) => {
    const out = noteDrawn(a);
    assert.ok(Object.keys(out).every((k) => ["note", "note_files", "note_refs"].includes(k)));
    const note = typeof a.note === "string" ? a.note.trim() : "";
    assert.equal(out.note, note || undefined);
    const files = Array.isArray(a.note_files) ? [...new Set(a.note_files.filter((f): f is string => typeof f === "string" && f !== ""))] : [];
    assert.deepEqual(out.note_files, files.length ? files : undefined);
    const wanted: string[] = [];
    for (const r of Array.isArray(a.note_refs) ? a.note_refs : []) {
      if (!isPlain(r) || typeof r.id !== "string" || !r.id || typeof r.kind !== "string" || !r.kind) continue;
      const place = `${r.kind === "item" ? "task" : r.kind}|${r.id}`;
      if (!wanted.includes(place)) wanted.push(place);
    }
    const refs = out.note_refs;
    if (!wanted.length) {
      assert.equal(refs, undefined);
      return;
    }
    if (!Array.isArray(refs)) assert.fail("note_refs drawn");
    assert.deepEqual(refs.map((r) => (isPlain(r) ? `${String(r.kind)}|${String(r.id)}` : "?")), wanted);
    for (const r of refs) {
      if (!isPlain(r)) assert.fail("a reference is an object");
      assert.deepEqual(Object.keys(r).sort(), ["id", "kind", "read_with", "title"]);
      assert.notEqual(r.kind, "item");
      // Found by this suite: `constructor` (or any prototype key) drew Object's own function as the kind.
      assert.equal(typeof r.kind, "string", "a reference's kind is text");
      assert.equal(typeof r.title, "string");
      assert.deepEqual(r.read_with, []);
    }
  }),
);
