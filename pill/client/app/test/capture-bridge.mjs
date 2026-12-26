// A device that can listen on a loopback port (`PlatformBridge.oauthCaptureStart`), stood in for: which ports are taken,
// what it was asked, and the browser's return (or an end) as a test sends it. A port is one catcher's at a time.

/** `opens`: a phone, which opens the page itself. `one`: it catches one at a time, a newer start ending the older. `last`: a port goes to whoever asks last, as the desktop gives it. `none`: a device with no catcher (a browser). `taken`: ports another program holds. `silent`: it never answers. */
export function captureBridge({ taken = [], none = false, silent = false, holdCancel = false, opens = false, one = false, last = false } = {}) {
  const open = new Map();
  const heard = new Set();
  const starts = [];
  const cancels = [];
  const inUse = new Set(taken);
  let n = 0;
  const bridge = {
    oauthCaptureOpens: opens,
    async oauthCaptureStart(req) {
      starts.push(req);
      if (silent) return new Promise(() => {});
      if (none) return { status: "unavailable" };
      const port = req.port || 60_000 + ++n;
      if (last) for (const [old, c] of [...open]) if (c.port === port) open.delete(old), heard.forEach((fn) => fn({ id: old, kind: "cancelled" }));
      if (inUse.has(port) || [...open.values()].some((c) => c.port === port)) return { status: "port_in_use" };
      if (one) for (const old of [...open.keys()]) open.delete(old), heard.forEach((fn) => fn({ id: old, kind: "cancelled", detail: "another sign-in was started" }));
      const id = `cap_${++n}`;
      open.set(id, { ...req, port });
      return { status: "listening", id, port };
    },
    async oauthCaptureCancel(id) {
      cancels.push(id);
      if (holdCancel) await new Promise((r) => setTimeout(r, 15));
      return { cancelled: open.delete(id) };
    },
    onOauthCapture(fn) {
      heard.add(fn);
      return () => heard.delete(fn);
    },
  };
  const end = (e) => {
    const [id] = [...open.entries()].at(-1) ?? [];
    open.delete(id);
    for (const fn of [...heard]) fn({ id, ...e });
  };
  return {
    bridge,
    starts,
    cancels,
    /** The catchers listening now. */
    open: () => [...open.values()],
    listeners: () => heard.size,
    take: (port) => inUse.add(port),
    /** The browser comes back to the one listening. */
    caught: (query) => end({ kind: "caught", query }),
    end: (kind) => end({ kind }),
    emit: (e) => [...heard].forEach((fn) => fn(e)),
  };
}
