// Many ways to the real hub (`pill-hub run`): its `/pill.json` and welcome
// say its keys, which the device learns from its first welcome. Ways added
// once the line is open take it on as the paired way's; a way to the local
// network reaches the hub only end to end, through the pill.link handshake
// on the hub's own `/e2e`, and takes the line over without it going
// offline; a way to another hub is refused before the device's token goes
// there; and a paired hub that says another key stops the line until the
// person decides.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { startLocal } from "../src/local.js";
import { pillJsonOf } from "../src/routes.js";
import type { Route } from "../src/routes.js";
import { until } from "./hub.js";
import { RealHub } from "./real.js";

const quick = { waitFirst: 20, waitMost: 200, dialMost: 3_000 };

async function pillJson(feed: string): Promise<Record<string, unknown>> {
  const res = await fetch(pillJsonOf(feed), { headers: { origin: "https://app.pill.link" } });
  assert.equal(res.status, 200);
  assert.equal(res.headers.get("access-control-allow-origin"), "*");
  return (await res.json()) as Record<string, unknown>;
}

test("ways added mid-session take the open line on, a way to the local network goes end to end through /e2e, and another hub is refused", async () => {
  const dir = await mkdtemp(join(tmpdir(), "pill-multiline-"));
  const hub = await RealHub.start(join(dir, "a"));
  const other = await RealHub.start(join(dir, "b"));
  try {
    const said = await pillJson(hub.url);
    const key = String(said.hub_key);
    assert.match(key, /^hpk_[0-9a-f]{20}$/, JSON.stringify(said));
    assert.equal(said.relay_hub_key, undefined, "no relay key while the relay is off");
    const otherKey = String((await pillJson(other.url)).hub_key);
    assert.notEqual(otherKey, key, "two hubs, two keys");
    const health = await fetch(new URL("/healthz", hub.url.replace(/^ws/, "http")), { headers: { origin: "https://app.pill.link" } });
    assert.equal(health.headers.get("access-control-allow-origin"), "*");

    const { token } = hub.device("A laptop");
    const port = new URL(hub.url).port;
    // Started with no way but the one it was paired by.
    const { pill, engine, close } = await startLocal({
      url: hub.url,
      token,
      ...quick,
      multi: { pageSecure: false, stagger: 50, upgradeEvery: 100, upgradeSoon: 50, upgradeAfter: 0, upgradeWins: 2, verifyMost: 2_000 },
    });
    // Every status, in order, for the messages of what fails.
    const seen: string[] = [];
    pill.onStatus((st) => seen.push(`${st.line}/${st.activeRouteId ?? "-"}${st.why ? `(${st.why})` : ""}`));
    const history = () => seen.slice(-40).join(" | ");
    try {
      await pill.until((s) => s.caughtUp && s.hubKey === key && typeof s.e2eKey === "string");
      const e2eKey = pill.status.e2eKey!;
      assert.match(e2eKey, /^[A-Za-z0-9_-]{43}$/);
      assert.equal(engine.multi, null, "no ways yet: a single line");

      // The person adds ways while the line is open: the paired way (as they named it), the local network (this
      // machine's other name stands in for it here, as `lan`), and another hub posing as this machine.
      const routes: Route[] = [
        { id: "paired", kind: "custom", url: hub.url },
        { id: "better", kind: "lan", url: `ws://localhost:${port}/` },
        { id: "impostor", kind: "local", url: other.url },
      ];
      const states: string[] = [];
      const syncing: string[] = [];
      let caught = 0;
      const off = pill.onStatus((st) => {
        states.push(st.line);
        if (!st.caughtUp) syncing.push(`${st.line}/${st.activeRouteId}`);
      });
      const offCaught = pill.onCaughtUp(() => caught++);
      pill.setRoutes(routes);
      // Taken on as the paired way's, never dropped to race...
      await pill.until((st) => st.activeRouteId === "paired" || st.activeRouteId === "better");
      assert.ok(seen.some((s) => s.startsWith("open/paired")), `the open line taken on as the paired way's: ${history()}`);
      // ...then moved to the local network, end to end, with no offline state.
      await pill.until((st) => st.activeRouteId === "better" && st.caughtUp);
      // The real hub's welcome and what was missed, on the new way: never said to be syncing, its end told all the same.
      await until(() => caught >= 1, 5_000, "the catch-up on the new way ended");
      await pill.until((st) => st.sync?.phase === "ready");
      off();
      offCaught();
      assert.deepEqual(syncing, [], `caught up all along: ${history()}`);
      assert.ok(!states.some((l) => l !== "open"), `never offline while it moved: ${states.join(",")}`);
      const s = pill.status;
      assert.equal(s.activeRouteKind, "lan");
      assert.equal(s.why, undefined, "a move says no reason: the line did not close");
      assert.equal(s.routes?.find((r) => r.id === "impostor")?.state, "mismatch", JSON.stringify(s.routes));

      // Commands go and come back over the end-to-end way.
      const made = await pill.send("project.create", { name: "Made over the local network" }).answer;
      assert.equal(made.ok, true, JSON.stringify(made));

      const probed = await pill.probeRoutes();
      assert.equal(probed.activeRouteId, "better", history());
      assert.equal(probed.hubKey, key);
      assert.equal(probed.e2eKey, e2eKey);
      assert.equal(probed.routes.find((r) => r.id === "paired")?.state, "ok");
    } finally {
      await close();
    }

    // Pinned to this hub, dialling another: refused before the token goes there, and stopped until the person decides.
    const wrong = await startLocal({ url: other.url, token, routes: [], hubKey: key, ...quick, multi: { pageSecure: false } });
    try {
      // The change is said first, then the line stops.
      await wrong.pill.until((st) => st.hubKeyChanged?.said === otherKey && st.line === "stopped");
      const changed = wrong.pill.status.hubKeyChanged!;
      assert.equal(changed.key, "hub_key");
      assert.equal(changed.pinned, key);
      assert.equal(changed.primary, true);
      assert.equal(wrong.pill.status.line, "stopped");
      assert.equal(wrong.pill.status.caughtUp, false);
      assert.equal(wrong.pill.status.signedOut, undefined, "the other hub never saw the token, so never refused it");
    } finally {
      await wrong.close();
    }
  } finally {
    await hub.stop();
    await other.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test("a key change caught on the line alone, then ways added, then trusted: the ways pin the trusted key and the line comes back", async () => {
  const dir = await mkdtemp(join(tmpdir(), "pill-multiline-trust-"));
  const hub = await RealHub.start(join(dir, "a"));
  try {
    const key = String((await pillJson(hub.url)).hub_key);
    const pinned = key === "hpk_ffffffffffffffffffff" ? "hpk_eeeeeeeeeeeeeeeeeeee" : "hpk_ffffffffffffffffffff";
    const { token } = hub.device("A phone");
    // Pinned to another key, with no ways yet: the change is caught on the line alone.
    const { pill, engine, close } = await startLocal({ url: hub.url, token, hubKey: pinned, ...quick, multi: { pageSecure: false, verifyMost: 2_000, upgradeEvery: 0 } });
    try {
      // The change is said first, then the line stops.
      await pill.until((s) => s.hubKeyChanged?.said === key && s.line === "stopped");
      assert.equal(engine.multi, null, "caught before any way was added");
      // Ways added while it waits for the person: made with the key pinned before.
      pill.setRoutes([{ id: "paired", kind: "custom", url: hub.url }]);
      await pill.until((s) => Array.isArray(s.routes));
      assert.equal(engine.multi!.hubKey, pinned);
      // Trusted: the ways pin it too, so the paired way's /pill.json and welcome are taken, not refused again.
      pill.trustHubKey();
      await pill.until((s) => s.caughtUp && s.hubKey === key && !s.hubKeyChanged && s.line === "open");
      assert.equal(engine.multi!.hubKey, key, "the ways pin the trusted key");
      assert.equal(engine.multi!.keyChanged, null);
      assert.equal(pill.status.activeRouteId, "paired");
    } finally {
      await close();
    }
  } finally {
    await hub.stop();
    await rm(dir, { recursive: true, force: true });
  }
});
