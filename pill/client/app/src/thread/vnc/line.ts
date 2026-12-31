// The line a cloud sandbox's screen comes down by VNC: a WebSocket of its own to the hub, which holds the provider's key
// and carries the bytes (`pill/crates/hub/src/screen_vnc.rs`). A ticket opens it once, soon (`integration_session.
// vnc_ticket`), so each connection asks for its own.
//
// It goes the way the app's own line goes: in the clear to a hub on this machine or over the tailnet's TLS, where the hub
// takes one so, with the ticket among the subprotocols; else sealed end to end (`/e2e`, or through a pill.link relay),
// with the ticket in the stream's first message. Nothing of it is kept, and no address holds the ticket.

import { e2eSocket, e2eUrlOf, isE2eKey, relaySocket } from "@pill/sync";
import type { RelayTarget } from "@pill/sync";
import { streamOrigin } from "../../deliverables/hubBridge";
import type { HubConfig } from "../../hubConfig";
import { hubConfig, read, status } from "../../sync";

/** What a connection is made of: a WebSocket, a sealed stream in its shape, or a test harness's stand-in. */
export type VncSocket = { readonly readyState: number } & Pick<WebSocket, "binaryType" | "onopen" | "onmessage" | "onclose" | "onerror" | "send" | "close">;

/** Which way a screen's line goes. */
export type VncWay = { kind: "plain"; origin: string } | { kind: "relay"; relay: RelayTarget; url: string } | { kind: "e2e"; key: string; url: string };

type Routed = NonNullable<Parameters<typeof streamOrigin>[0]> & { e2eKey?: string | null };

/**
 * The way for the line as it is on now, or none: a hub reached only by a way that would carry the screen in the clear
 * over a network that is not the tailnet, with no key of the hub's to seal it with (or no WebCrypto to do so).
 */
export function vncWay(s: Routed, c: Pick<HubConfig, "url" | "mode" | "relayUrl" | "hubKey" | "routes" | "keys"> | null, page: string | null, seals: boolean): VncWay | null {
  const plain = streamOrigin(s, page);
  if (plain) return { kind: "plain", origin: plain };
  if (!c || !seals) return null;
  const active = s?.activeRouteKind ? s.routes?.find((r) => r.id === s.activeRouteId) : undefined;
  const kept = active && (c.routes.find((r) => r.id === active.id) ?? c.routes.find((r) => r.url === active.url));
  const relayed = s?.activeRouteKind ? s.activeRouteKind === "relay" : c.mode === "relay";
  if (relayed) {
    const relay = kept?.relay ?? (c.relayUrl && c.hubKey ? { relayUrl: c.relayUrl, hubKey: c.hubKey } : null);
    return relay ? { kind: "relay", relay: { relayUrl: relay.relayUrl, hubKey: relay.hubKey }, url: active?.url ?? c.url } : null;
  }
  const key = s?.e2eKey ?? c.keys.e2e;
  if (!isE2eKey(key)) return null;
  try {
    return { kind: "e2e", key, url: e2eUrlOf(active?.url ?? c.url) };
  } catch {
    return null;
  }
}

/** Whether a read failed because the line was down (`read`, the sync client's own words), not because the hub refused it. */
const lineDown = (e: unknown): boolean => ["offline", "the line dropped"].includes(String((e as { message?: unknown })?.message ?? e));

/** The hub will not open this screen here, however often it is asked: its pictures stand. */
export class NoVnc extends Error {}

/** Opens a session's screen with a ticket of its own. Throws `NoVnc` where asking again would be refused again. */
export async function openVnc(session: string): Promise<VncSocket> {
  let ticket: { path?: unknown; ticket?: unknown; protocols?: unknown };
  try {
    ticket = await read("integration_session.vnc_ticket", { session_id: session });
  } catch (e) {
    throw lineDown(e) ? e : new NoVnc("the hub gives no ticket to this screen");
  }
  const path = `/api/integration-sessions/${session}/vnc`;
  const protocols = Array.isArray(ticket?.protocols) ? ticket.protocols.filter((p): p is string => typeof p === "string") : [];
  if (ticket?.path !== path || typeof ticket.ticket !== "string" || !protocols.length) throw new NoVnc("not a ticket");
  const way = vncWay(status() as Routed, hubConfig(), typeof location === "undefined" ? null : location.origin, typeof crypto !== "undefined" && !!crypto.subtle);
  if (!way) throw new NoVnc("no way that may carry a screen");
  if (way.kind === "plain") return new WebSocket(`${way.origin.replace(/^http/, "ws")}${path}`, protocols);
  const Sealed = way.kind === "relay" ? relaySocket(way.relay) : e2eSocket(way.key);
  return new VncLine(new Sealed(way.url), JSON.stringify({ t: "session_vnc", session_id: session, ticket: ticket.ticket }));
}

/**
 * A line's four words, passed on from the socket under it, and how it ended. `hello`: a sealed stream's first message, said
 * as it opens, asks for the screen; all after it is the screen's own bytes.
 *
 * One class with none under it: noVNC takes a channel only where `send`, `close` and the rest are its own or its class's
 * (`Websock.attach`), never those of a class that one extends.
 */
export class VncLine implements VncSocket {
  binaryType: BinaryType = "arraybuffer";
  readonly protocol = "";
  readyState: number = 0;
  onopen: VncSocket["onopen"] = null;
  onmessage: VncSocket["onmessage"] = null;
  onclose: VncSocket["onclose"] = null;
  onerror: VncSocket["onerror"] = null;
  /** The code it closed with; 0 while it has not. */
  code = 0;
  /** It opened: its other end is the hub. */
  opened = false;

  constructor(
    private readonly under: VncSocket,
    private readonly hello?: string,
  ) {
    under.binaryType = "arraybuffer";
    under.onopen = () => this.open();
    under.onmessage = (e) => {
      if (e.data instanceof ArrayBuffer) this.onmessage?.call(this as never, e);
    };
    under.onerror = (e) => this.onerror?.call(this as never, e);
    under.onclose = (e) => {
      this.readyState = 3;
      this.code = e.code || 1006;
      this.onclose?.call(this as never, e);
    };
    if (under.readyState === 1) this.open(false);
  }

  private open(say = true): void {
    if (this.hello !== undefined) this.under.send(this.hello);
    this.readyState = 1;
    this.opened = true;
    if (say) this.onopen?.call(this as never, new Event("open"));
  }

  /** What is sent is a copy: noVNC writes the next message over this one's bytes, and a sealed stream may seal it later. */
  send(data: Parameters<WebSocket["send"]>[0]): void {
    if (this.readyState !== 1) return;
    this.under.send(ArrayBuffer.isView(data) ? (new Uint8Array(data.buffer, data.byteOffset, data.byteLength).slice() as never) : data);
  }

  close(): void {
    if (this.readyState >= 2) return;
    this.readyState = 2;
    this.under.close();
  }
}

/**
 * Gives a socket to what draws it. One it cannot take is closed before that is said, as a provider has few places for a
 * viewer and an open one holds its own; and it is never asked again (`NoVnc`), as it would be refused again.
 */
export function seat<T>(socket: VncSocket, take: (line: VncLine) => T): { line: VncLine; viewer: T } {
  try {
    const line = socket instanceof VncLine ? socket : new VncLine(socket);
    return { line, viewer: take(line) };
  } catch (e) {
    socket.close();
    throw new NoVnc(`the viewer cannot take this line: ${String((e as { message?: unknown })?.message ?? e)}`);
  }
}
