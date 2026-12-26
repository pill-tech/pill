// A page of the demo (`openApp`, browser.mjs) started again as a device that holds nothing: for the tests of what the hub
// sends one.

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/**
 * Lets go of every database the page keeps, then loads it again; settles once the new page is up. The engine is stopped
 * for good first, as a sign-out stops it: its copy only deleted, it takes that for an eviction (`IdbDisk`), and what it
 * saves next, as late as the reload putting the page away, makes the copy again whole, for the new page to start from.
 * A delete that fails throws. One blocked by a connection still open is said here, by the database's name, and waited
 * for: it goes on once that closes. The page keeps how its deletes go and is asked, so a block is said as it stands, not
 * only after it.
 */
export async function reloadCold(app, ms = 30_000) {
  await app.run(`(async () => {
    await window.__pill.the().stop({ forget: true });
    const names = (await indexedDB.databases()).map((d) => d.name).filter(Boolean);
    const s = (window.__wipe = { left: names, blocked: [], failed: [] });
    for (const name of names) {
      const req = indexedDB.deleteDatabase(name);
      req.onsuccess = () => (s.left = s.left.filter((n) => n !== name));
      req.onerror = () => s.failed.push(name + ': ' + req.error);
      req.onblocked = () => s.blocked.push(name);
    }
    return true;
  })()`);
  let said = 0;
  for (const end = Date.now() + ms; ; await sleep(50)) {
    const { left, blocked, failed } = await app.run(`window.__wipe`);
    for (; said < blocked.length; said++) console.warn(`cold device: deleting ${blocked[said]} is blocked by a connection still open`);
    if (failed.length) throw new Error(`cold device: not deleted: ${failed.join("; ")}`);
    if (!left.length) break;
    if (Date.now() > end) throw new Error(`cold device: not deleted in ${ms} ms: ${left.join(", ")} (blocked: ${blocked.join(", ") || "none"})`);
  }
  // An expression of its own: under a promise `app.run` holds, the reload takes the page before that is seen to settle.
  await app.run(`(location.reload(), true)`);
  // The new page, never the old one, which still says it is caught up.
  await app.until(`!window.__wipe && typeof __pill !== 'undefined' && !!document.querySelector('.col')`, ms);
}
