// The page held where a reconnect's catch-up stands before its end: the rows that changed while the line was down are in,
// and the page is not yet told that they are all in (`Status.caughtUp`). On a hub this near that is over in a moment. Used
// by isolated-vms.test.mjs and multimodal-live.test.mjs.

const J = JSON.stringify;

/** From now on the page is told it is catching up, whatever the engine says; rows come as ever. Once for each page load. */
export const holdCatchUp = async (app) => {
  const held = await app.run(`(() => {
    const p = __pill.the(), hold = (window.__catchUp = { on: true });
    const told = [...p.statusListeners];
    p.statusListeners.clear();
    for (const fn of told) p.statusListeners.add((s) => fn(hold.on ? { ...s, caughtUp: false } : s));
    hold.say = () => { for (const fn of [...p.statusListeners]) fn(p.status); return told.length; };
    return hold.say();
  })()`);
  if (!held) throw new Error("nothing on the page listens for the status: the catch-up is not held");
};

/** The catch-up ends: the page is told what the engine says. */
export const endCatchUp = (app) => app.run("(window.__catchUp.on = false, window.__catchUp.say(), true)");

/** The page has this row (`there` false: no longer has it), and has drawn what it makes of it. */
export const rowDrawn = async (app, kind, key, there = true) => {
  await app.until(`!!__pill.the().row(${J(kind)}, ${J(key)}) === ${there}`, 20_000);
  await app.run("new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(() => ok(true))))");
};
