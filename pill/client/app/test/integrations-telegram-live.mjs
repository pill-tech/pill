// Telegram's own sign-in on a real `pill-node` (integrations-live-node.mjs), for its browser test and pictures
// (integrations-telegram-signin-e2e.test.mjs, integrations-telegram-shots.mjs). The page, the hub, the node and the
// node's sign-in driver are the real ones; three programs are stood in for, on the node's PATH or by them:
//
// - `uv`, which "installs" telegram-mcp by laying out what uv does: a virtual environment and its two programs;
// - that environment's `python`, which runs the node's driver on a stand-in Telethon (`fake_telethon.py`, the one the
//   node's own tests use), its scenario read from `scenario.json` as each sign-in starts;
// - `telegram-mcp`, whose `get_me` answers a user only while it is given an API ID, an API hash and a session.
//
// Everything typed is made up, and nothing reaches Telegram.

import { chmodSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { liveNode } from "./integrations-live-node.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const FAKE = resolve(here, "../../../crates/node/src/integrations/telegram_auth/fake_telethon.py");
/** The release its manifest pins, which the node wants of the install. */
const PINNED = JSON.parse(readFileSync(resolve(here, "../../../plugins/integrations/telegram/pill-plugin.json"), "utf8")).install.version;
/** What tells a hub to leave Telegram's sign-in in the app out. */
export const LEFT_OUT = { PILL_HUB_FEATURES: "-telegram_in_app_login" };
/**
 * Whether the demo's hub offers Telegram's sign-in in the app: every hub does with nothing named to it
 * (`crates/proto/src/features.rs`), unless it is told to leave it out. Before `openApp`.
 */
export function offerInAppLogin(on = true) {
  if (on) delete process.env.PILL_DEMO_HUB_ENV;
  else process.env.PILL_DEMO_HUB_ENV = JSON.stringify(LEFT_OUT);
}
/** Pill's own Telegram app, as the node of the test holds it: made up. */
export const NODE_APP = { PILL_TELEGRAM_API_ID: "7654321", PILL_TELEGRAM_API_HASH: "fedcba9876543210fedcba9876543210" };
/**
 * `PILL_TEST_NODE_HAS_APP=1`: the release `pill-node` was built with `NODE_APP` (as an official build is with Pill's). It
 * is then given another in its environment, which it must never use.
 */
const NODE_ENV = process.env.PILL_TEST_NODE_HAS_APP === "1" ? { PILL_TELEGRAM_API_ID: "99999", PILL_TELEGRAM_API_HASH: "0".repeat(32) } : NODE_APP;
export const PHONE = "+1 555 555 0100";
export const CODE = "48151";
/** Its own spaces at both ends count: a password is sent as it was typed. */
export const PASSWORD = "  correct horse battery ";
/** A session string as the manifest's pattern has it, made up: pasted, never one a sign-in gave. */
export const PASTED = `1${"Pa5ted".repeat(40)}`;
export const OWN = { id: "12345", hash: "0123456789abcdef0123456789abcdef" };

const program = (file, text) => {
  writeFileSync(file, text);
  chmodSync(file, 0o755);
};

/** A real node with the stand-ins; `app: false`, one that holds no Telegram app. */
export async function telegramNode(app, { name = "Live studio", holds = true } = {}) {
  let bin = "";
  const node = await liveNode(app, {
    name,
    env: holds ? NODE_ENV : {},
    prepare(marks) {
      bin = join(marks, "path");
      mkdirSync(bin, { recursive: true });
      program(
        join(marks, "python"),
        `#!/bin/sh\nFAKE_TELEGRAM="$(cat '${marks}/scenario.json')" FAKE_TELEGRAM_LOG='${marks}/telethon.log' exec python3 "$1" "$2" "$3" '${FAKE}' "$4"\n`,
      );
      program(
        join(marks, "telegram-mcp"),
        `#!/bin/sh
echo $$ >> '${marks}/server.pid'
while read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\\([0-9]*\\).*/\\1/p')
  case "$line" in
    *'"initialize"'*) echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"t","version":"1"}}}' ;;
    *'"tools/list"'*) echo '{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"get_me","inputSchema":{"type":"object"},"annotations":{"readOnlyHint":true}}]}}' ;;
    *'"tools/call"'*) sleep "$(cat '${marks}/slow' 2>/dev/null || echo 0)"
      if [ ! -f '${marks}/deny' ] && [ -n "$TELEGRAM_API_ID" ] && [ -n "$TELEGRAM_API_HASH" ] && [ -n "$TELEGRAM_SESSION_STRING" ]; then type=user; else type=none; fi
      printf '%s' "$TELEGRAM_API_ID $TELEGRAM_API_HASH" > '${marks}/ran-as'
      printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"{\\\\"type\\\\": \\\\"%s\\\\"}"}]}}\\n' "$id" "$type" ;;
  esac
done
`,
      );
      program(
        join(bin, "uv"),
        `#!/bin/sh
case " $* " in
  *" tool list "*) echo 'telegram-mcp v${PINNED}'; echo '- telegram-mcp' ;;
  *" tool install "*)
    at="$UV_TOOL_DIR/telegram-mcp"
    mkdir -p "$at/bin" "$UV_TOOL_BIN_DIR"
    echo 'version_info = 3.12.3' > "$at/pyvenv.cfg"
    cp '${marks}/python' "$at/bin/python"
    cp '${marks}/telegram-mcp' "$at/bin/telegram-mcp"
    ln -sf "$at/bin/telegram-mcp" "$UV_TOOL_BIN_DIR/telegram-mcp" ;;
  *) echo 'uv 0.12.0' ;;
esac
`,
      );
      return [bin];
    },
  });
  /** What the next sign-ins meet. `approve`: the file that, once there, is a scan. */
  const scenario = (s) => {
    for (const file of ["approve-tg", "hold-send"]) rmSync(join(node.dir, file), { force: true });
    writeFileSync(join(node.dir, "scenario.json"), JSON.stringify({ approve: join(node.dir, "approve-tg"), hold_send: join(node.dir, "hold-send"), ...s }));
  };
  scenario({});
  return {
    ...node,
    scenario,
    scan: () => writeFileSync(join(node.dir, "approve-tg"), "yes"),
    /** While on, Telegram takes a phone number and does not send its code (nor refuse the number) yet. */
    holdCode: (on) => (on ? writeFileSync(join(node.dir, "hold-send"), "yes") : rmSync(join(node.dir, "hold-send"), { force: true })),
    /** How many times a code was asked of Telegram. */
    codesAsked: () => (existsSync(join(node.dir, "telethon.log")) ? readFileSync(join(node.dir, "telethon.log"), "utf8").split("\n").filter((l) => l === "send").length : 0),
    /** How long the server's `get_me` takes, in seconds. */
    slow: (secs) => writeFileSync(join(node.dir, "slow"), String(secs)),
    /** While on, the server's `get_me` answers no user, as for a session Telegram no longer knows. */
    deny: (on) => (on ? writeFileSync(join(node.dir, "deny"), "yes") : rmSync(join(node.dir, "deny"), { force: true })),
    /** The app the server last ran on: its API ID and hash, a space between. */
    ranAs: () => (existsSync(join(node.dir, "ran-as")) ? readFileSync(join(node.dir, "ran-as"), "utf8") : ""),
    /** The secrets the node keeps for a profile of Telegram's, by variable; null where it keeps none. */
    secrets(slug) {
      const file = join(node.data, "integrations", "secrets", "telegram", `${slug}.json`);
      return existsSync(file) ? { mode: statSync(file).mode & 0o777, kept: JSON.parse(readFileSync(file, "utf8")) } : null;
    },
  };
}

/** Every file under `dir` that holds `needle`, links and sockets passed over,
 * and what the running node takes away mid-look (its installs' temporary folders). */
export function holding(dir, needle) {
  const found = [];
  const there = (read, none) => {
    try {
      return read();
    } catch (err) {
      if (err.code === "ENOENT") return none;
      throw err;
    }
  };
  const look = (at) => {
    for (const entry of there(() => readdirSync(at, { withFileTypes: true }), [])) {
      const path = join(at, entry.name);
      if (entry.isDirectory()) look(path);
      else if (entry.isFile() && there(() => readFileSync(path).includes(needle), false)) found.push(path);
    }
  };
  look(dir);
  return found;
}

// ------------------------------------------------------------------ the page

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
export const SHEET = `[...document.querySelectorAll('.u-sheet')].at(-1)`;
export const sheetText = (app) => app.run(`${SHEET}?.innerText ?? ''`);
export const until = async (ok, ms = 20_000) => {
  for (let i = 0; i < ms / 100; i++) {
    const v = await ok();
    if (v) return v;
    await sleep(100);
  }
  return ok();
};

/** Presses the last visible, enabled control in the sheet whose words match, as a pointer does. */
export async function press(app, words, scope = ".u-sheet") {
  const at = await until(
    () =>
      app.run(`(() => {
    const re = new RegExp(${J(words.source)});
    const b = [...document.querySelectorAll(${J(`${scope} button, ${scope} [role=radio], ${scope} label.u-toggle, ${scope} a.u-btn`)})].filter((b) => b.getClientRects().length && !b.disabled && b.getAttribute('aria-disabled') !== 'true' && re.test((b.textContent || '').trim())).at(-1);
    if (!b) return null;
    b.scrollIntoView({ block: 'center' });
    const r = b.getBoundingClientRect();
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
  })()`),
    10_000,
  );
  if (!at) return false;
  // Done within 500ms of the primary it came in the place of is the other half of a double press, and does nothing.
  await sleep(/Done/.test(words.source) ? 600 : 150);
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: type === "mouseMoved" ? 0 : 1 });
  await sleep(150);
  return true;
}

/** The field under the label `label` in the sheet: what a test reads of it, or null. */
export const field = (app, label) =>
  app.run(`(() => {
    const l = [...${SHEET}.querySelectorAll('.u-field > label')].find((l) => l.textContent.trim() === ${J(label)});
    const el = l && document.getElementById(l.htmlFor);
    if (!el) return null;
    return { value: el.value, type: el.type, disabled: el.disabled, focused: el === document.activeElement, autocomplete: el.getAttribute('autocomplete'), inputmode: el.getAttribute('inputmode'), says: el.closest('.u-field').querySelector('.u-field-h')?.textContent.trim() ?? '', bad: el.getAttribute('aria-invalid') === 'true' };
  })()`);

/** The cloud password's sealed field: what a test reads of it (never its value), or null. */
export const passwordField = (app) =>
  app.run(`(() => {
    const box = ${SHEET}?.querySelector('.um-int-tg [data-k=password]');
    const el = box?.querySelector('textarea');
    if (!el) return null;
    return { empty: !el.value, disabled: el.disabled || el.readOnly, focused: el === document.activeElement, autocomplete: el.getAttribute('autocomplete'), covered: getComputedStyle(el).webkitTextSecurity !== 'none', says: box.innerText };
  })()`);

/** Types into it, in place of what is there. */
export async function typePassword(app, text) {
  if (!(await until(async () => (await passwordField(app))?.disabled === false))) return false;
  await app.run(`(() => { const el = ${SHEET}.querySelector('.um-int-tg [data-k=password] textarea'); el.focus(); el.select(); return true; })()`);
  await app.send("Input.insertText", { text });
  await sleep(100);
  return true;
}

/** Pastes into it, in place of what is there. */
export async function pastePassword(app, text) {
  if (!(await until(async () => (await passwordField(app))?.disabled === false))) return false;
  await app.run(`(() => { const el = ${SHEET}.querySelector('.um-int-tg [data-k=password] textarea'); el.focus(); el.select(); const d = new DataTransfer(); d.setData("text/plain", ${J(text)}); el.dispatchEvent(new ClipboardEvent("paste", { clipboardData: d, bubbles: true, cancelable: true })); return true; })()`);
  await sleep(100);
  return true;
}

/** Types into the sealed field of the input `name` (`api_hash`, `session_string`), in place of what is there. */
export async function typeSecret(app, name, text) {
  const at = `[...(${SHEET}?.querySelectorAll('.um-secret[data-k=${name}] textarea') ?? [])].find((el) => el.getClientRects().length)`;
  if (!(await until(() => app.run(`!!(${at}) && !(${at}).readOnly`)))) return false;
  await app.run(`(() => { const el = ${at}; el.focus(); el.select(); return true; })()`);
  await app.send("Input.insertText", { text });
  await sleep(100);
  return true;
}

/** Types into the field under `label`, in place of what is there. */
export async function type(app, label, text) {
  const ok = await until(async () => {
    const f = await field(app, label);
    return f && !f.disabled;
  });
  if (!ok) return false;
  await app.run(`(() => { const l = [...${SHEET}.querySelectorAll('.u-field > label')].find((l) => l.textContent.trim() === ${J(label)}); const el = document.getElementById(l.htmlFor); el.focus(); el.select(); return true; })()`);
  await app.send("Input.insertText", { text });
  await sleep(100);
  return true;
}

/**
 * While on, the page reads the machine named `name` as one whose Pill is from before Telegram's sign-in (the hub's
 * `telegram_auth: false`), from its next load.
 */
export const olderPill = async (app, node) => {
  await app.send("Page.addScriptToEvaluateOnNewDocument", {
    source: `(() => {
      if (globalThis.__olderPill) return;
      globalThis.__olderPill = true;
      const patch = (v, id, depth) => {
        if (!v || typeof v !== "object" || depth > 9) return;
        const c = v.node_capabilities?.[id];
        if (c) Object.assign(c, { telegram_auth: false, telegram_default_app: false });
        for (const k in v) patch(v[k], id, depth + 1);
      };
      // What the hub says reaches the page as its sync worker's messages.
      const read = (fn, self) => (ev) => { const id = sessionStorage.getItem("older-pill"); if (id) patch(ev.data, id, 0); return fn.call(self, ev); };
      const Real = globalThis.Worker;
      globalThis.Worker = class extends Real {
        addEventListener(type, fn, ...rest) { return super.addEventListener(type, type === "message" && typeof fn === "function" ? read(fn, this) : fn, ...rest); }
        set onmessage(fn) { super.onmessage = typeof fn === "function" ? read(fn, this) : fn; }
        get onmessage() { return super.onmessage; }
      };
    })()`,
  });
  await app.run(`(${node ? `sessionStorage.setItem("older-pill", ${J(node)})` : 'sessionStorage.removeItem("older-pill")'}, true)`);
};

/** Telegram's page, then its sign-in sheet on `node`. */
export async function openSheet(app, more = {}) {
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: ["telegram"] })} }), true)`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000);
  await sleep(300);
  await app.run(`(__pill.integrations.openSetup(${J({ integration: "telegram", ...more })}), true)`);
  await app.until(`!!${SHEET}`, 10_000);
  // Opened before the hub's catalog came, it shows a skeleton first: read once its sign-in options are in.
  await app.until(`!${SHEET}?.querySelector('.u-sk')`, 15_000);
  await sleep(400);
}
