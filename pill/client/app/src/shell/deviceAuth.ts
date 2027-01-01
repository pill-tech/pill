// A browser signed in to a hub that offers `web_token_hardening` keeps no token of it in `localStorage`
// (`@pill/sync` `deviceAuth.ts` says what it holds instead, `browserKeys.ts` what that is worth). Here it is moved off the
// one it kept: at once when it pairs (`sealFresh`), and a while after its line is up when it was signed in before
// (`watchHarden`).
//
// Nothing is taken out of `localStorage`, nor any key let go of, before what stands in its place was tried: a key read
// back and kept by the hub, a session that gave an access token. Whatever fails leaves the browser signed in as it was,
// to be tried again later, and ever less often (`Tries`): a browser that keeps no cookies will keep none in a minute.
// The phone's shell and the desktop app keep their token in the system's own store, and are left as they are.

import { WEB_TOKEN_HARDENING, askSession, canKeepKeys, dropKeys, dropKeysBut, dropKeysWhere, keysOf, newDeviceKey, openToken, originOf, randomHex, readKeys, sealToken, writeKeys } from "@pill/sync/browserKeys";
import type { Status } from "@pill/sync";
import type { AuthWay, DeviceAuth, KeyRecord } from "@pill/sync/browserKeys";
import type { Config } from "../home/pair";
import type { HubConfig } from "../hubConfig";
import { HUB_KEY, authIn, isMark, markOf } from "./link";

/**
 * How long a line is up before a browser signed in before gives its plain token up. An update that fails is rolled back
 * within its first moments, and the app of the hub before it reads no config without a token.
 */
export const HARDEN_AFTER_MS = 60_000;

/** Whether this page is a browser's own: neither the phone's shell nor the desktop app, which keep their token elsewhere. */
export function keepsInBrowser(connectOnly: boolean, w: object = globalThis): boolean {
  return !connectOnly && !("__pillTakeDeviceToken" in w) && !("__TAURI_INTERNALS__" in w);
}

const freshAuth = (device: string): DeviceAuth => ({ v: 1, id: randomHex(16), bind: randomHex(32), device });

/** This page's origin where the hub of `c` serves it, or null: only there is its session a cookie of this page's. */
function ownOrigin(c: Pick<Config, "url" | "mode">, origin: string): string | null {
  return c.mode !== "relay" && originOf(c.url) === origin ? origin : null;
}

/** What trying for a way in came to: `refused` where asking again soon would come to the same, `later` where it may not. */
type Came = "done" | "refused" | "later";

/** A session for the device of `token`, tried once: refused where the hub gives none, or the browser keeps no cookie. */
async function newSession(origin: string, bind: string, token: string): Promise<Came> {
  const begun = await askSession(origin, "start", bind, token);
  if (!begun.ok) return begun.status !== undefined && begun.status >= 400 && begun.status <= 403 ? "refused" : "later";
  const held = await askSession(origin, "token", bind);
  return held.ok ? "done" : held.gone ? "refused" : "later";
}

/** Keeps `record`, and reads it back: whether it opens to `token` again. */
async function keptWell(record: KeyRecord, token: string): Promise<boolean> {
  try {
    await writeKeys(record);
    return (await openToken(await readKeys(record.id))) === token;
  } catch {
    return false;
  }
}

/**
 * A pairing just made, as it is to be kept: without its token where the hub said it takes a browser without one
 * (`hardens`), so it is never written down plain. Its key is made once its line is up (`watchHarden`).
 */
export async function sealFresh(got: Config, inBrowser: boolean, origin: string = location.origin): Promise<Config> {
  const { hardens, ...plain } = got;
  if (!hardens || !inBrowser || !plain.device) return plain;
  const auth = freshAuth(plain.device);
  try {
    if (canKeepKeys() && (await keptWell({ id: auth.id, device: auth.device, ...(await sealToken(auth.id, plain.token)) }, plain.token))) auth.sealed = true;
  } catch {
    /* no key to seal it with: a session may still do */
  }
  const own = ownOrigin(plain, origin);
  if (own && (await newSession(own, auth.bind, plain.token)) === "done") auth.session = { origin: own };
  return auth.sealed || auth.session ? { ...plain, auth, token: markOf(auth) } : plain;
}

/** What moving a browser off its token reaches: the config kept (while it is this screen's), and the engine. */
export interface HardenWith {
  read(): HubConfig | null;
  /** Writes the config back; false where it could not. */
  write(c: HubConfig): boolean;
  /** Has the hub keep a key, which it does with the device's own token alone. */
  addDeviceKey(publicKey: string, token: string): Promise<{ name: string; hub: string } | null>;
  setAuth(auth: DeviceAuth): void;
  /** The device, as the hub's welcome named it. */
  device(): string | null;
  /** The ways in that no longer work, as the engine says. */
  lost(): readonly AuthWay[];
  /** What the engine was last given. */
  given(): DeviceAuth | null;
  origin?: string;
}

/**
 * One tab at a time where the browser can say so: two would each make a key, and the hub keeps one a device. The wait
 * for the lock has no end of its own, on purpose: nothing of signing in or out waits on it, each step taken with it held
 * ends by itself (the hub's answers, the browser's store), and one given up would only have to be queued for again.
 */
function alone<T>(fn: () => Promise<T>): Promise<T> {
  const locks = (globalThis as { navigator?: { locks?: { request(name: string, fn: () => Promise<T>): Promise<T> } } }).navigator?.locks;
  return locks ? locks.request("pill-auth", fn) : fn();
}

/** What is still to do for `c`: nothing of it plain, a key where one may be kept, a session on the hub's own page. */
function owed(c: HubConfig, lost: readonly AuthWay[], origin: string) {
  const auth = authIn(c);
  return {
    plain: !isMark(c.token),
    key: canKeepKeys() && (!auth?.key || lost.includes("key")),
    session: !!ownOrigin(c, origin) && (!auth?.session || lost.includes("session")),
  };
}

const HOUR = 3_600_000;
const DAY = 24 * HOUR;

/**
 * When each way in is next tried for, one page's: at once the first time, then `after` from the last and twice as long
 * each time, an hour at most; a day after one that was refused. A page loaded again starts afresh.
 */
export class Tries {
  private readonly at = { key: -Infinity, session: -Infinity };
  private readonly wait: { key: number; session: number };

  constructor(after = HARDEN_AFTER_MS) {
    this.wait = { key: after, session: after };
  }

  when(way: "key" | "session"): number {
    return this.at[way];
  }

  due(way: "key" | "session"): boolean {
    return Date.now() >= this.at[way];
  }

  tried(way: "key" | "session", came: Came): void {
    this.at[way] = Date.now() + (came === "refused" ? DAY : this.wait[way]);
    this.wait[way] = Math.min(this.wait[way] * 2, HOUR);
  }
}

/** Moves this browser off its plain token, and mends what it lost of what stands in for it. Whether anything changed. */
export function harden(w: HardenWith, tries: Tries = new Tries()): Promise<boolean> {
  return alone(() => hardenNow(w, tries));
}

/** A record of a key the hub keeps for the device, by the name it gave it. */
type Made = KeyRecord & Required<Pick<KeyRecord, "sign" | "key">>;

/**
 * A key the hub keeps for `device` now, in a record of its own beside the one of `auth`, which stays as it is until the
 * config names the new one: neither a key the hub did not take nor a config that could not be written costs the browser
 * what it had. Newer than `after`, the one it is to replace.
 */
async function newKey(w: HardenWith, device: string, token: string, after: number): Promise<Made | "refused" | "later"> {
  const id = randomHex(16);
  let made: Made | null = null;
  try {
    const { sign, publicKey } = await newDeviceKey();
    const record = { id, device, at: Math.max(Date.now(), after + 1), sign, ...(await sealToken(id, token)) };
    // Before the hub hears of it: a browser whose store keeps nothing would have the hub hold a key nobody has.
    if (!(await keptWell(record, token))) return "refused";
    const key = await w.addDeviceKey(publicKey, token);
    if (!key) return "later";
    made = { ...record, key: { name: key.name, hub: key.hub } };
    // With the hub's name for it, so it is found again (`unnamed`); without, the config about to be written says it.
    await writeKeys(made).catch(() => undefined);
    return made;
  } catch {
    return "refused";
  } finally {
    if (!made) await dropKeys(id).catch(() => undefined);
  }
}

/**
 * A key the hub took in place of the one `auth` names, whose config was then not written (its storage full, the page
 * gone): taken up as it is, rather than have the hub keep yet another. Only ever a newer one, so none is gone back to.
 */
async function unnamed(auth: DeviceAuth, after: number): Promise<Made | null> {
  const held = await keysOf(auth.device).catch((): KeyRecord[] => []);
  return held.find((r): r is Made => r.id !== auth.id && !!r.sign && !!r.key && (r.at ?? 0) > after) ?? null;
}

async function hardenNow(w: HardenWith, tries: Tries): Promise<boolean> {
  const origin = w.origin ?? location.origin;
  const device = w.device();
  let c = w.read();
  if (!c || !device) return false;
  const held = authIn(c);
  // Another tab mended it meanwhile: the engine is told, and is to try that first.
  const given = w.given();
  if (held && given && JSON.stringify(held) !== JSON.stringify(given) && isMark(c.token)) {
    w.setAuth(held);
    return true;
  }
  const lost = w.lost();
  const todo = owed(c, lost, origin);
  const now = { key: todo.key && tries.due("key"), session: todo.session && tries.due("session") };
  if (!now.key && !now.session && !(todo.plain && (held?.key || held?.session))) return false;
  // What two tabs must agree on is written first, the token still beside it: whichever wrote last, both read the same.
  if (!held) {
    if (!w.write({ ...c, auth: freshAuth(device) })) return false;
    c = w.read();
  }
  const auth = authIn(c);
  if (!c || !auth || auth.device !== device) return false;
  const next: DeviceAuth = { ...auth };
  // What the browser holds, null where that is nothing, and undefined where it cannot say just now.
  const record = canKeepKeys() ? await readKeys(auth.id).catch(() => undefined) : null;
  const token = isMark(c.token) ? await openToken(record).catch(() => null) : c.token;
  if (record !== undefined && !record?.sealed) delete next.sealed;

  let made: Made | null = null;
  if (now.key) {
    const after = record?.at ?? 0;
    const got = (await unnamed(auth, after)) ?? (token ? await newKey(w, device, token, after) : record === undefined ? "later" : "refused");
    if (typeof got === "object") made = got;
    tries.tried("key", typeof got === "object" ? "done" : got);
    // No longer any use, and with no token no other is to be had.
    if (got === "refused" && !token && lost.includes("key")) delete next.key;
  }
  let mended = false;
  const own = ownOrigin(c, origin);
  if (own && now.session) {
    const came = token ? await newSession(own, next.bind, token) : record === undefined ? "later" : "refused";
    tries.tried("session", came);
    if (came === "done") {
      next.session = { origin: own };
      mended = true;
    } else if (came === "refused") delete next.session;
  }
  // One of the two is to be there before the plain token goes: sealed alone, it is only the way back.
  if (!made && !next.key && !next.session) return false;
  // The config as it is now, while it names what this began from: another tab may have signed out, or mended it.
  const ours = () => {
    const now = w.read();
    return now && authIn(now)?.id === auth.id ? now : null;
  };
  if (made) {
    next.id = made.id;
    next.key = made.key;
    if (made.sealed) next.sealed = true;
    else delete next.sealed;
  } else if (token && canKeepKeys() && record !== undefined && !record?.sealed && ours()) {
    const kept = await sealToken(auth.id, token)
      .then((sealed) => keptWell({ ...record, id: auth.id, device, ...sealed }, token))
      .catch(() => false);
    if (kept) next.sealed = true;
  }
  if (authIn(w.read())?.device !== device) {
    // Signed out meanwhile, or no longer to be read: what was written just now is not kept, and nothing else is touched.
    const wrote = made?.id ?? (record === null ? auth.id : null);
    if (wrote) await dropKeys(wrote).catch(() => undefined);
    return false;
  }
  // As it reads back, field for field: what the engine was given is told from what is kept by comparing the two.
  const settled = authIn({ auth: next })!;
  if (todo.plain || JSON.stringify(settled) !== JSON.stringify(auth)) {
    // Read afresh: the ways may have been changed meanwhile, or the browser signed out.
    const kept = ours();
    if (!kept || !w.write({ ...kept, device, auth: settled, token: markOf(settled) })) return false;
  } else if (!mended) return false;
  // What was lost of it is tried again from here on.
  w.setAuth(settled);
  // Only now that the config names the new one, and is kept.
  if (made) await dropKeysWhere((r) => r.id !== settled.id && (r.id === auth.id || r.device === device)).catch(() => undefined);
  return true;
}

/**
 * Has `harden` run when there is something to do, as the engine's status comes: a browser signed in with a plain token
 * once its line was up for `after`, any other at once; and again, while the line is up, when a way it did not get is next
 * to be tried for (`Tries`).
 */
export function watchHarden(w: HardenWith, after = HARDEN_AFTER_MS): (s: Status) => void {
  const tries = new Tries(after);
  let timer: ReturnType<typeof setTimeout> | null = null;
  let up = false;
  let going = false;
  /** When there is next something to do, and whether the plain token is part of it; null: nothing. */
  const next = (): { at: number; plain: boolean } | null => {
    const c = w.read();
    if (!c) return null;
    const auth = authIn(c);
    const todo = owed(c, w.lost(), w.origin ?? location.origin);
    const at = Math.min(todo.key ? tries.when("key") : Infinity, todo.session ? tries.when("session") : Infinity, todo.plain && (auth?.key || auth?.session) ? -Infinity : Infinity);
    return at === Infinity ? null : { at, plain: todo.plain };
  };
  /** `again`: only for something later on, as what is due now was just tried, or could not be. */
  const arm = (again: boolean) => {
    if (timer || going || !up) return;
    const due = next();
    if (!due || (again && due.at <= Date.now())) return;
    timer = setTimeout(() => {
      timer = null;
      going = true;
      void harden(w, tries)
        .catch(() => false)
        .then(() => ((going = false), arm(true)));
    }, Math.max(due.plain ? after : 0, due.at - Date.now()));
  };
  return (s) => {
    // Open as its hello goes, a line dialled again still shows the last one's features: the engine gives no hub the token
    // before its welcome, and a try refused then would only put the next one off. Nor is one made as another hub is found
    // to have answered: said while the line is still open, just before it stops.
    const phase = s.sync?.phase;
    const greeting = phase === "connecting" || phase === "reconnecting" || phase === "offline";
    up = s.line === "open" && !greeting && !s.hubKeyChanged && !s.signedOut && !!s.device && !!s.features?.includes(WEB_TOKEN_HARDENING);
    if (up) return arm(false);
    if (timer) clearTimeout(timer);
    timer = null;
  };
}

/** How old a record of keys is before one that no config names is let go of: longer than any pairing takes to be kept. */
const STRAY_AFTER_MS = HOUR;

/**
 * As a browser's page starts: lets go of the keys of any device but the one kept now, which a sign-out cut short left.
 * Nothing where the kept config, or the ways in it, do not read: they may be a newer app's.
 */
export function sweepKeys(store: Pick<Storage, "getItem"> = localStorage, now = Date.now()): Promise<void> {
  if (!canKeepKeys()) return Promise.resolve();
  return alone(async () => {
    const raw = store.getItem(HUB_KEY);
    const c = raw ? (JSON.parse(raw) as { auth?: unknown } | null) : null;
    const auth = authIn(c);
    if (c?.auth && !auth) return;
    await dropKeysBut(auth, now - STRAY_AFTER_MS);
  }).catch(() => undefined);
}
