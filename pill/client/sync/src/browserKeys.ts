// What a browser holds for its device beside what a page keeps in `localStorage`, and how a page asks the hub for its
// session (`deviceAuth.ts` says what all of it is for): the keys, their store, and `/session/…`. Nothing here knows the
// line, so a leaf of the app may use it.
//
// What `extractable: false` is worth: no script reads a key's bytes, so none is found in a copy of what the browser
// stores, nor sent anywhere as text. It does not hold a script that runs in the page back from using a key while it
// runs, nor from handing the key itself (a `CryptoKey` may be cloned) to another page open in this browser. Nor is the
// sealed token out of such a script's reach: it can have the browser open it (`openToken`), until that copy is retired.

/** The hub's word that it takes all this (`pill_proto::features::WEB_TOKEN_HARDENING_FEATURE`), as its welcome says it. */
export const WEB_TOKEN_HARDENING = "feat:web_token_hardening";

/** The database the browser's keys are kept in, one record a device but while its key is replaced (`KeyRecord`), and its store. */
export const AUTH_DATABASE = "pill-auth";
const STORE = "devices";

export type AuthWay = "session" | "key" | "token";

/** What the page keeps of its device's ways in, beside its hub (`pill.hub`'s `auth`): names, and never what opens anything. */
export interface DeviceAuth {
  v: 1;
  /** Names the record of keys (`KeyRecord`), and the device to the page's other tabs. */
  id: string;
  /** The page's half of a session: 64 hex digits, of no use without the cookie. */
  bind: string;
  /** The device, as the hub names it. */
  device: string;
  /** A session was given to the page at this origin. */
  session?: { origin: string };
  /** The hub kept this device's key: what it calls it, and the hub's key every proof is made for. */
  key?: { name: string; hub: string };
  /** The device's own token is kept, sealed. */
  sealed?: boolean;
}

/** What the browser keeps for a device: keys whose bytes no script reads, and what one of them sealed. */
export interface KeyRecord {
  id: string;
  /** The device it is for: signing that one out lets go of all of its records, and of no other's. */
  device?: string;
  /** When it was written (ms since 1970): one no config names is let go of once it is old enough (`dropKeysBut`). */
  at?: number;
  sign?: CryptoKey;
  /** What the hub calls `sign`, once it kept it: a config that could not be written then may still come to name it. */
  key?: DeviceAuth["key"];
  seal?: CryptoKey;
  iv?: Uint8Array<ArrayBuffer>;
  sealed?: ArrayBuffer;
}

const utf8 = (text: string) => new TextEncoder().encode(text);

export function base64url(bytes: Uint8Array): string {
  let text = "";
  for (const b of bytes) text += String.fromCharCode(b);
  return btoa(text).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

/** `bytes` random bytes, in hex. */
export function randomHex(bytes: number): string {
  return Array.from(crypto.getRandomValues(new Uint8Array(bytes)), (b) => b.toString(16).padStart(2, "0")).join("");
}

/** The words a proof signs, as the hub reads them (`pill_proto::client::device_proof_message`). */
export const proofMessage = (hub: string, device: string, nonce: string) => utf8(`pill-device-proof-v1\n${hub}\n${device}\n${nonce}`);

const ECDSA = { name: "ECDSA", namedCurve: "P-256" } as const;
export const SIGNING = { name: "ECDSA", hash: "SHA-256" } as const;

/** Whether this page may keep a key: WebCrypto is only given to a secure context, IndexedDB not to every private window. */
export const canKeepKeys = (): boolean => typeof crypto !== "undefined" && !!crypto.subtle && typeof indexedDB !== "undefined";

/** A new signing key, the bytes of its private half read by no script, and its public half as the hub is told it. */
export async function newDeviceKey(): Promise<{ sign: CryptoKey; publicKey: string }> {
  const pair = (await crypto.subtle.generateKey(ECDSA, false, ["sign", "verify"])) as CryptoKeyPair;
  return { sign: pair.privateKey, publicKey: base64url(new Uint8Array(await crypto.subtle.exportKey("raw", pair.publicKey))) };
}

/** The device's token, sealed under a key of its own whose bytes no script reads either, for the record `id` alone. */
export async function sealToken(id: string, token: string): Promise<Required<Pick<KeyRecord, "seal" | "iv" | "sealed">>> {
  const seal = (await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"])) as CryptoKey;
  const iv = crypto.getRandomValues(new Uint8Array(12));
  return { seal, iv, sealed: await crypto.subtle.encrypt({ name: "AES-GCM", iv, additionalData: utf8(id) }, seal, utf8(token)) };
}

export async function openToken(record: KeyRecord | null | undefined): Promise<string | null> {
  if (!record?.seal || !record.iv || !record.sealed) return null;
  return new TextDecoder().decode(await crypto.subtle.decrypt({ name: "AES-GCM", iv: record.iv, additionalData: utf8(record.id) }, record.seal, record.sealed));
}

// ----------------------------------------------------------------------------------------------------- the store

/** How long the browser's store may take to answer. */
const STORE_MOST = 5_000;

/** One request of the store, in a connection of its own: closed after, so nothing holds the database's delete up. */
function withStore<T>(mode: IDBTransactionMode, ask: (store: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("the browser's store did not answer")), STORE_MOST);
    const end = (fn: () => void) => (clearTimeout(timer), fn());
    let open: IDBOpenDBRequest;
    try {
      open = indexedDB.open(AUTH_DATABASE, 1);
    } catch (e) {
      return end(() => reject(e as Error));
    }
    open.onupgradeneeded = () => void open.result.createObjectStore(STORE, { keyPath: "id" });
    open.onerror = () => end(() => reject(open.error ?? new Error("the browser's store did not open")));
    open.onsuccess = () => {
      const db = open.result;
      db.onversionchange = () => db.close();
      try {
        const tx = db.transaction(STORE, mode);
        const asked = ask(tx.objectStore(STORE));
        // Written once the transaction is, never merely asked for.
        tx.oncomplete = () => (db.close(), end(() => resolve(asked.result)));
        tx.onabort = tx.onerror = () => (db.close(), end(() => reject(tx.error ?? new Error("the browser's store refused"))));
      } catch (e) {
        db.close();
        end(() => reject(e as Error));
      }
    };
  });
}

const allKeys = (): Promise<KeyRecord[]> => withStore<KeyRecord[]>("readonly", (s) => s.getAll() as IDBRequest<KeyRecord[]>);
const newestOf = (all: readonly KeyRecord[], device: string): KeyRecord[] => all.filter((r) => r.device === device).sort((a, b) => (b.at ?? 0) - (a.at ?? 0));
/** What is kept for `device`, the newest first. */
export const keysOf = async (device: string): Promise<KeyRecord[]> => newestOf(await allKeys(), device);

/**
 * The record `id`; with `device`, where that is gone, the newest of the device's: another tab gave it another key, and
 * this one was not told yet under which name. One the hub named goes before any it did not, however new: that one may be
 * a key still being made, which the hub would not take. Read in one step: none another tab writes, or lets go of, between
 * the two goes unseen.
 */
export async function readKeys(id: string, device?: string): Promise<KeyRecord | null> {
  const all = await allKeys();
  const held = all.find((r) => r.id === id);
  if (held || !device) return held ?? null;
  const its = newestOf(all, device);
  return its.find((r) => r.key) ?? its[0] ?? null;
}
export const writeKeys = (record: KeyRecord): Promise<void> => withStore("readwrite", (s) => s.put({ ...record, at: record.at ?? Date.now() })).then(() => undefined);
export const dropKeys = (id: string): Promise<void> => withStore("readwrite", (s) => s.delete(id)).then(() => undefined);

/**
 * The browser's databases, or undefined where it cannot say, or does not within `STORE_MOST`. Asked with the lock of
 * `shell/deviceAuth.ts` held (`alone`), where every wait is to end: one that never did would keep every tab out of it.
 */
async function databasesKnown(): Promise<IDBDatabaseInfo[] | undefined> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<undefined>((resolve) => (timer = setTimeout(() => resolve(undefined), STORE_MOST)));
  try {
    return await Promise.race([indexedDB.databases?.(), late]);
  } finally {
    clearTimeout(timer);
  }
}

/**
 * Lets go of the records `which` picks, told of all there are, in one step: none written meanwhile goes unseen. A
 * browser that never kept any is given no database for the asking, where it can say so.
 */
export async function dropKeysWhere(which: (record: KeyRecord, all: readonly KeyRecord[]) => boolean): Promise<void> {
  if (typeof indexedDB === "undefined") return;
  const known = await databasesKnown();
  if (known && !known.some((db) => db.name === AUTH_DATABASE)) return;
  await withStore<KeyRecord[]>("readwrite", (s) => {
    const all = s.getAll() as IDBRequest<KeyRecord[]>;
    all.addEventListener("success", () => {
      for (const record of all.result) if (which(record, all.result)) s.delete(record.id);
    });
    return all;
  });
}

/**
 * Lets go of every record but `keep`'s written before `before`: what a sign-out cut short, or a pairing never kept,
 * left behind. One written since may be a pairing another tab is only now making; and a key of `keep`'s device newer
 * than its own is one the hub keeps in its place, the config only not written yet (`shell/deviceAuth.ts`).
 */
export async function dropKeysBut(keep: Pick<DeviceAuth, "id" | "device"> | null, before: number): Promise<void> {
  if (!keep && !indexedDB.databases) return;
  await dropKeysWhere((r, all) => {
    if (r.id === keep?.id || (r.at ?? 0) >= before) return false;
    return !(keep && r.device === keep.device && r.key && (r.at ?? 0) > (all.find((own) => own.id === keep.id)?.at ?? 0));
  });
}

// --------------------------------------------------------------------------------------------------- the session

/** What asking the hub for something of the session came to; `status` where anything answered at all. */
export type SessionAnswer = { ok: true; token: string; device?: string } | { ok: false; gone: boolean; status?: number };

/** Whether an answer is the hub's own word that the page has no session: a 401 that says so (`device_auth.rs` `Answer::gone`). */
async function saysGone(res: Response): Promise<boolean> {
  if (res.status !== 401) return false;
  const said = (await res.json().catch(() => null)) as { session?: unknown } | null;
  return said?.session === "gone";
}

/**
 * `POST <origin>/session/<what>`, from the page the hub serves at `origin`. `gone`: the hub itself says there is no such
 * session. Nothing else says it: a hub not reached, one that could not say just now or is from before sessions (404,
 * 405), and whatever a proxy between answers for a reason of its own (403, 408, 429, a 401 that is not the hub's), all
 * of which pass.
 */
export async function askSession(origin: string, what: "start" | "token" | "end", bind: string, token?: string, ms = 5_000): Promise<SessionAnswer> {
  const stop = new AbortController();
  const timer = setTimeout(() => stop.abort(), ms);
  try {
    const res = await fetch(`${origin}/session/${what}`, {
      method: "POST",
      headers: { "x-pill-bind": bind, ...(token ? { "x-pill-token": token } : {}) },
      credentials: "same-origin",
      cache: "no-store",
      redirect: "error",
      referrerPolicy: "no-referrer",
      signal: stop.signal,
      // Signing out loads the page again at once.
      ...(what === "end" ? { keepalive: true } : {}),
    });
    if (!res.ok) return { ok: false, gone: await saysGone(res), status: res.status };
    const said = (await res.json()) as { token?: unknown; device?: unknown };
    if (what === "end") return { ok: true, token: "" };
    if (typeof said.token !== "string" || !said.token) return { ok: false, gone: false, status: res.status };
    return { ok: true, token: said.token, ...(typeof said.device === "string" ? { device: said.device } : {}) };
  } catch {
    return { ok: false, gone: false };
  } finally {
    clearTimeout(timer);
  }
}

/** The page a feed's address is served beside: `wss://hub/` is `https://hub`. */
export function originOf(feed: string): string | null {
  try {
    const u = new URL(feed);
    return `${/^(wss|https):$/.test(u.protocol) ? "https:" : "http:"}//${u.host}`;
  } catch {
    return null;
  }
}
