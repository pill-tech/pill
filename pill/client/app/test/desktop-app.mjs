// The desktop app that runs a hub, stood in for: its control server alone (`pill/desktop/src/control.rs`), on this
// machine, which a real `pill-hub` follows (`crates/hub/src/desktop_control.rs`) and asks to restart. For the tests and
// the pictures of the app on the demo's hub: what a screen shows of the desktop app's update is what that hub was told.
// Not a test: the server's own are the shell's, in Rust.

import { randomBytes } from "node:crypto";
import { createServer } from "node:http";

const NOTES = [
  "## Calmer mornings",
  "",
  "### Highlights",
  "",
  "- **Faster switching**: Threads open at once, even with long histories.",
  "- **Machines reconnect**: Machines come back on their own after an update.",
  "",
].join("\n");

/**
 * `says` is where the update stands, moved by `move` (whole, over what is ready for a restart); `restarts` counts what
 * the hub asked, answered with `answer` (`null`: it restarts). `asked` keeps what else it asked, in order: a download
 * comes at once and, asked for by a person, counts down to its restart, which goes no further here than being called off.
 * `env`: what the hub is started with.
 */
export async function desktopApp(first = {}) {
  const token = randomBytes(32).toString("hex");
  const whole = (over) => ({ phase: "ready", running_version: "1.0.2", available_version: "1.0.3", release_notes: NOTES, downloaded_bytes: null, total_bytes: 490_000_000, install_mode: "self_update", can_restart: (over.phase ?? "ready") === "ready", unproven: false, held: false, held_reason: null, fault: null, manual_url: null, restart_at: null, restart_auto: false, updated_at_ms: Date.now(), ...over });
  const lines = new Set();
  const app = { says: whole(first), restarts: 0, asked: [], answer: null, wrong: [] };
  app.move = (over) => {
    app.says = whole(over);
    for (const line of lines) line.write(`${JSON.stringify(app.says)}\n`);
  };
  const server = createServer((req, res) => {
    const { port } = server.address();
    // What it says goes as it is, to the end of the connection, as the app writes it: never in chunks.
    res.removeHeader("transfer-encoding");
    if (req.headers.host !== `127.0.0.1:${port}` || req.headers.origin !== undefined || req.headers.authorization !== `Bearer ${token}`) {
      app.wrong.push(`${req.method} ${req.url}`);
      return void res.writeHead(403).end();
    }
    if (req.method === "GET" && req.url === "/updater/events") {
      res.writeHead(200, { "content-type": "application/x-ndjson" });
      res.write(`${JSON.stringify(app.says)}\n`);
      lines.add(res);
      return void res.on("close", () => lines.delete(res));
    }
    if (req.method === "POST" && req.url === "/updater/restart") {
      app.restarts++;
      const refused = app.answer;
      if (!refused) app.move({ phase: "restarting" });
      return void res.writeHead(refused ? 409 : 200, { "content-type": "application/json" }).end(JSON.stringify(refused ? { ok: false, code: refused, error: refused } : { ok: true, version: app.says.available_version }));
    }
    const steer = req.method === "POST" && /^\/updater\/(download|schedule_restart|cancel_restart)$/.exec(req.url)?.[1];
    if (steer) {
      let body = "";
      req.on("data", (d) => (body += d));
      return void req.on("end", () => {
        const asks = body ? JSON.parse(body) : {};
        app.asked.push([steer, asks]);
        const refused = app.answer;
        const soon = { restart_at: Date.now() + (asks.delay_ms ?? 30_000), restart_auto: steer === "schedule_restart" && asks.auto === true };
        if (!refused) app.move(steer === "schedule_restart" || (steer === "download" && asks.auto_restart) ? soon : {});
        res.writeHead(refused ? 409 : 200, { "content-type": "application/json" }).end(JSON.stringify(refused ? { ok: false, code: refused, error: refused } : { ok: true, version: app.says.available_version }));
      });
    }
    res.writeHead(404).end();
  });
  await new Promise((ok) => server.listen(0, "127.0.0.1", ok));
  const beat = setInterval(() => {
    for (const line of lines) line.write("\n");
  }, 2_000);
  app.env = { PILL_HUB_DESKTOP_MANAGED: "1", PILL_DESKTOP_CONTROL_URL: `http://127.0.0.1:${server.address().port}`, PILL_DESKTOP_CONTROL_TOKEN: token };
  app.close = () => {
    clearInterval(beat);
    server.closeAllConnections();
    server.close();
  };
  return app;
}

/** `open` with the demo's hub run by `app`: one at a time, as what the hub is started with is this whole process's. */
export function onItsHub(app, open) {
  const mine = opening.then(() => started(app, open));
  opening = mine.catch(() => {});
  return mine;
}
let opening = Promise.resolve();
async function started(app, open) {
  const was = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = JSON.stringify(app.env);
  try {
    return await open();
  } finally {
    if (was === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = was;
  }
}
