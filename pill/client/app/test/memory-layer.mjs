// The past sessions on the machines, stood in on a page: a demo's stand-in node does not look around. What
// `memory.detect` says is made up, and said when the test lets it be; the sources are the real hub's, their state as the
// test puts it, since no machine reads them here. The app is the real one, and so is every command it sends, but for one
// the test refuses or holds back. As mac-layer.mjs does for a Mac.
//
// (`harness.remove` takes a harness out of the record whole, where a new hub has every one Pill ships, only available:
// `shipped`, deliverables-seed.mjs, puts them so.)
//
// `sessionsIn(app, how)` before the page is loaded, then `reload`; `window.__mem` then changes it.

const J = JSON.stringify;
export const NODE = { studio: "nod_01J0000000000000000000MEMA", mini: "nod_01J0000000000000000000MEMB" };
export const folder = (path, count, more = {}) => ({ folder: path, exists: true, count, bytes: count * 1000, ...more });
export const CLAUDE = { harness: "Claude Code", installed: true, sessions: folder("~/.claude/projects", 412) };
export const CODEX = { harness: "Codex", installed: true, sessions: folder("~/.codex/sessions", 112), sessions_extra: [folder("~/.codex/archived_sessions", 26, { label: "archive" })] };
export const OPENCODE = { harness: "opencode", installed: true, sessions: folder("~", 9) };
export const machine = (harnesses = [CLAUDE, CODEX, OPENCODE], more = {}) => ({ node: NODE.studio, name: "Studio", connected: true, harnesses, ...more });

const script = ({ machines, answers, fails, local, late, held, cut, uploaded }) => `(() => {
  const M = (window.__mem = { machines: ${J(machines)}, sent: [], state: {}, refuse: [], throws: false, here: ${!late}, lists: ${!held}, watchers: new Set() });
  let say, let_;
  const said = new Promise((r) => (say = r));
  /** The machines say what they have. */
  M.answer = () => (say(), true);
  if (${answers}) say();
  let gate = Promise.resolve();
  /** What is sent from now on is answered only once let through. */
  M.wait = () => ((gate = new Promise((r) => (let_ = r))), true);
  M.through = () => (let_?.(), true);
  M.tell = () => { for (const w of M.watchers) w(); return true; };
  /** How the source at each of these paths stands: { path: kind }. */
  M.set = (state) => (Object.assign(M.state, state), M.tell());
  /** The workspace's row comes in: which machine is this computer. */
  M.arrive = () => ((M.here = true), M.tell());
  /** The harnesses' list comes in, and with it the last of the rows every screen reads. */
  M.list = () => ((M.lists = true), M.tell());
  /** With \`held\`, after \`list\`: the copy is emptied under the page, as when the hub sends its rows over again. */
  M.empty = () => ((M.lists = false), M.tell());
  if (${cut}) {
    const W = window.Worker;
    const dead = "self.WebSocket = class extends EventTarget { constructor() { super(); this.readyState = 0; setTimeout(() => { this.readyState = 3; const e = new CloseEvent('close', { code: 1006 }); this.onerror?.(new Event('error')); this.onclose?.(e); this.dispatchEvent(e); }, 20); } send() {} close() {} };";
    // What the page says before the worker's own script is in is kept for it.
    const late = (url) => dead + "const q = []; const keep = (e) => q.push(e); self.addEventListener('message', keep); import(" + JSON.stringify(url) + ").then(() => { self.removeEventListener('message', keep); for (const e of q) self.dispatchEvent(new MessageEvent('message', { data: e.data, ports: [...e.ports] })); });";
    window.Worker = function (url, opts) { return new W(URL.createObjectURL(new Blob([late(new URL(url, location.href).href)], { type: "text/javascript" })), opts); };
  }
  const merge = (kind, r) => kind === "workspace" && ${J(local)} ? (M.here && r ? { ...r, local_node: ${J(local)} } : null) : (kind === "source" && r && M.state[r.path] ? { ...r, state: { kind: M.state[r.path], ...(M.state[r.path] === "failed" ? { reason: "x" } : {}) } } : r);
  const wait = setInterval(() => {
    const p = window.__pill?.the?.();
    if (!p) return;
    clearInterval(wait);
    const row0 = p.row.bind(p), watch0 = p.watchRow.bind(p), send0 = p.send.bind(p), read0 = p.read.bind(p);
    p.row = (kind, key) => merge(kind, row0(kind, key));
    p.watchRow = (kind, key, fn) => {
      if (kind !== "source" && !(kind === "workspace" && ${J(local)})) return watch0(kind, key, fn);
      const waits = () => kind === "workspace" && !M.here;
      const w = () => fn(merge(kind, row0(kind, key) ?? null), waits());
      M.watchers.add(w);
      const stop = watch0(kind, key, (r, pending) => fn(merge(kind, r), pending || waits()));
      return () => (M.watchers.delete(w), stop());
    };
    if (!M.lists) {
      // A copy still short of its core rows, as on a device's first load: the list is empty, and the status says so.
      const list0 = p.list.bind(p), watchList0 = p.watchList.bind(p);
      const list = (spec) => (spec.kind === "harness" && !M.lists ? [] : list0(spec));
      p.list = list;
      p.watchList = (spec, fn) => {
        if (spec.kind !== "harness") return watchList0(spec, fn);
        const w = () => fn(list(spec) ?? []);
        M.watchers.add(w);
        const stop = watchList0(spec, w);
        return () => (M.watchers.delete(w), stop());
      };
      let real = p.status;
      const short = (s) => (M.lists || !s ? s : { ...s, core: false });
      Object.defineProperty(p, "status", { configurable: true, get: () => short(real), set: (s) => (real = s) });
      const told = [...p.statusListeners];
      p.statusListeners.clear();
      for (const fn of told) p.statusListeners.add((s) => fn(short(s)));
      const say = () => { for (const fn of told) fn(short(real)); };
      M.watchers.add(say);
      say();
    }
    p.read = (name, args) => (name === "memory.detect" ? said.then(() => { if (${fails}) throw new Error("no answer"); return { machines: M.machines, uploaded: ${Number(uploaded)}, format: {} }; }) : read0(name, args));
    p.send = (name, args, opts) => {
      if (name !== "source.add" && name !== "source.rescan") return send0(name, args, opts);
      if (M.throws) throw new Error("not sent");
      M.sent.push([name, args]);
      const answer = gate.then(() => (M.refuse.includes(args.path) ? { ok: false, reason: "no", rejected: { why: "invalid" } } : send0(name, args, opts).answer));
      return { id: "mem", answer };
    };
    M.on = true;
  }, 1);
})()`;

/**
 * Every page loaded from now on finds these. `answers` false: the machines say so only at `__mem.answer()`. `local`: the
 * machine this computer is, said by the workspace's row, which with `late` comes in only at `__mem.arrive()`. `held`: the
 * harnesses' list comes in only at `__mem.list()`. `cut`: no line to the hub ever opens, over what this device kept.
 * `uploaded`: how many sessions were uploaded by hand.
 */
export const sessionsIn = (app, { machines = [machine()], answers = true, fails = false, local = "", late = false, held = false, cut = false, uploaded = 0 } = {}) => app.send("Page.addScriptToEvaluateOnNewDocument", { source: script({ machines, answers, fails, local, late, held, cut, uploaded }) });
/** The page loaded again, all of it in place before any screen that reads it is drawn: `hash` is gone to after. */
export async function reload(app, { hash = "", query = "" } = {}) {
  await app.send("Page.navigate", { url: "about:blank" });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${query}` });
  await app.until(`!!window.__mem?.on && (!window.__mac || window.__mac.on) && !!__pill.onboarding`, 30_000);
  if (hash) await app.run(`(location.hash = ${J(hash)}, true)`);
}
