// Low-bandwidth mode on the real app, against a hub told to offer it: what loads by itself is held until it is asked for.
// A picture in a reply (md/LocalImage.tsx) shows its name, dimensions and size after 4 KiB of it and no more; Load says how
// far it has got, a double tap is one press, Cancel holds it again, and a load goes on while its place is scrolled away,
// until the screen is left; a line that drops decides again, but for one asked for. A deliverable's card is its head alone,
// a library tile its kind's mark and its size, and neither reads a file. Where a tile stands nothing moves: not as its button
// becomes Cancel or Retry, not in an ask's gallery as the picture comes, not beside a chat's bubbles. Then the choice in
// Connections, the word beside Health, and More.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { cmd, rows, seedTextDeliverable } from "./deliverables-seed.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";
import { png } from "./deliverables-library-seed.mjs";
import { HEALTH_WELL, homeServerUp } from "./home-server-up.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const stop = new AbortController();
let app;
let made;
let homeDown;

/** Points no compressor shrinks: a picture's bytes are about 3 for each. */
const noise = (w, h, seed = 7) => {
  let s = seed;
  const next = () => ((s = (Math.imul(s, 1103515245) + 12345) & 0x7fffffff) >> 16) & 255;
  return png(w, h, () => [next(), next(), next()]);
};
const BIG = noise(400, 300);
const SMALL = noise(80, 60, 11);
const TINY = noise(12, 12, 3);
/** Over 32 KiB, so held, and all of it in one answer. */
const ONE = noise(130, 110, 5);
assert.ok(ONE.length > 32_768 && ONE.length < 65_536, `${ONE.length}`);
assert.ok(BIG.length > 200_000 && SMALL.length > 4096 && SMALL.length < 32_768 && TINY.length < 4096, `${BIG.length} ${SMALL.length} ${TINY.length}`);
const ATT = "att_01ARZ3NDEKTSV4RRFFQ69G5FA1";
const HEIC_ATT = "att_01ARZ3NDEKTSV4RRFFQ69G5FA2";
const ONE_ATT = "att_01ARZ3NDEKTSV4RRFFQ69G5FA3";
const WIKI_PIC = "was_01ARZ3NDEKTSV4RRFFQ69G5FA4";

before(async () => {
  app = await withHubEnv({ PILL_HUB_FEATURES: "low_bandwidth_mode,deliverables_library_v2" }, () => openApp({ width: 1024, height: 900, hover: true, signal: stop.signal }));
  made = seedTextDeliverable(app.hub, { name: "Launch plan.md", mime: "text/markdown", text: `# Launch plan\n\n${"Ship it on Friday. ".repeat(400)}` });
  homeDown = await homeServerUp(app);
  await app.until(HEALTH_WELL, 20_000);
  // The hub's reads of files and of what it keeps, watched and stood in for by path and by id: a piece at most 64 KiB, so a
  // load takes several, and those past the first held while `paused` names them (`shut`: the first too). `down`: no line, so
  // every read fails but the list of deliverables, without which no card or tile is there to hold. And each picture's
  // address, made and not let go of yet.
  await app.run(`(() => {
    const W = (window.__lb = { calls: [], reads: [], files: {}, kept: {}, fail: {}, wiki: {}, down: false, paused: new Set(), shut: new Set(), waits: [], mounts: [] });
    const p = __pill.the();
    W.real = { files: p.files, read: p.read, page: p.page };
    const bytes = (b64) => Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
    W.put = (path, b64) => (W.files[path] = bytes(b64));
    W.keep = (id, mime, b64) => (W.kept[id] = { mime, bytes: bytes(b64) });
    const urls = new Set(), make = URL.createObjectURL, drop = URL.revokeObjectURL;
    URL.createObjectURL = (b) => { const u = make.call(URL, b); if (/^image\\//.test(b?.type)) urls.add(u); return u; };
    URL.revokeObjectURL = (u) => (urls.delete(u), drop.call(URL, u));
    W.live = () => urls.size;
    const gate = async (name, offset) => {
      while ((offset > 0 && W.paused.has(name)) || W.shut.has(name)) await new Promise((r) => W.waits.push(r));
      if (W.fail[name]) throw new Error(W.fail[name]);
    };
    W.go = (name) => (name ? (W.paused.delete(name), W.shut.delete(name)) : (W.paused.clear(), W.shut.clear()), W.waits.splice(0).forEach((r) => r()), true);
    p.files = async (a) => {
      if (W.down) throw new Error('offline');
      if (a.what !== 'file' || !(a.path in W.files || a.path in W.fail)) return W.real.files.call(p, a);
      W.calls.push([a.path, a.offset, a.length]);
      await gate(a.path, a.offset);
      const f = W.files[a.path];
      return { piece: { size: f.length, bytes: f.slice(a.offset, a.offset + Math.min(a.length, 65536)) } };
    };
    p.page = async (...a) => {
      if (W.down) throw new Error('offline');
      return W.real.page.apply(p, a);
    };
    p.read = async (name, a) => {
      if (W.down && name !== 'deliverables.list') throw new Error('offline');
      W.reads.push(name);
      if (name === 'wiki.asset_read' && W.wiki[a.asset]) {
        W.calls.push([a.asset, 'wiki']);
        await gate(a.asset, 0);
        return { id: a.asset, project: a.project, filename: 'plan.png', bytes_b64: W.wiki[a.asset] };
      }
      const k = W.kept[a?.attachment];
      if (!k) return W.real.read.call(p, name, a);
      if (name === 'attachment.picture') {
        W.calls.push([a.attachment, 'picture']);
        await gate(a.attachment, 0);
        return { attachment: a.attachment, media_type: 'image/png', bytes_b64: W.jpeg };
      }
      W.calls.push([a.attachment, a.offset, a.length]);
      await gate(a.attachment, a.offset);
      const end = Math.min(k.bytes.length, a.offset + Math.min(a.length, 65536));
      return { media_type: k.mime, name: '', size: k.bytes.length, eof: end >= k.bytes.length, bytes: k.bytes.slice(a.offset, end) };
    };
    W.mount = (text, wiki) => {
      const host = document.createElement('div');
      host.className = 'th lb-host';
      host.style.cssText = 'position:fixed;inset:0;overflow:auto;z-index:5;background:var(--ground);padding:24px';
      (document.querySelector('.pd') ?? document.body).append(host);
      const m = __pillWords.mount(host, wiki ? { text, wiki } : { text, thread: ${J(made.thread)}, messageable: true });
      W.mounts.push({ host, close: () => (m.stop(), host.remove()) });
      return true;
    };
    W.clear = () => { for (const m of W.mounts.splice(0)) m.close(); W.go(); W.fail = {}; W.down = false; __pillWords.resetImageCache(); W.calls.length = 0; W.reads.length = 0; __pill.showLowBandwidth(null); return true; };
    return true;
  })()`);
  await app.run(`(() => { const W = __lb; W.put('big.png', ${J(BIG.toString("base64"))}); W.put('small.png', ${J(SMALL.toString("base64"))}); W.put('tiny.png', ${J(TINY.toString("base64"))}); W.put('one.png', ${J(ONE.toString("base64"))}); W.keep(${J(ONE_ATT)}, 'image/png', ${J(ONE.toString("base64"))}); W.wiki[${J(WIKI_PIC)}] = ${J(ONE.toString("base64"))}; W.jpeg = ${J(TINY.toString("base64"))}; return true; })()`);
});
after(async () => {
  homeDown?.();
  await app?.close();
  stop.abort();
});

const LOW = { mode: "auto", slowLink: true, rttMs: 918 };
const show = (p) => app.run(`(__pill.showLowBandwidth(${J(p)}), true)`);
/** A fresh page of words in low-bandwidth mode (or as `p` says). */
const words = async (text, p = LOW) => {
  await app.run(`__lb.clear()`);
  await show(p);
  await app.run(`__lb.mount(${J(text)})`);
};
const HOST = `(__lb.mounts.at(-1)?.host ?? document.createElement('div'))`;
const TILE = `(() => { const t = ${HOST}.querySelector('.limg-err'); if (!t) return null; const b = t.querySelector('.limg-err-b'), p = t.querySelector('[role=progressbar]'); return { name: t.querySelector('.limg-err-n').textContent, line: t.querySelector('.limg-err-s')?.textContent ?? '', word: b?.textContent ?? null, says: b?.getAttribute('aria-label') ?? null, label: t.getAttribute('aria-label'), why: t.dataset.why, loading: t.hasAttribute('data-loading'), at: p?.getAttribute('aria-valuenow') ?? null, bar: !!p, off: !!t.querySelector('use[href="#i-img-off"]') }; })()`;
const tile = () => app.run(TILE);
const tileWhere = (ok, ms = 15_000) => app.until(`(() => { const t = ${TILE}; return t && (${ok}) ? t : null; })()`, ms);
const press = () => app.run(`(${HOST}.querySelector('.limg-err-b').click(), true)`);
const cue = () => app.run(`${HOST}.querySelector('.limg-sr')?.textContent ?? ''`);
const DRAWN = `[...${HOST}.querySelectorAll('img.limg-i')].filter((i) => i.complete && i.naturalWidth > 0).length`;
const calls = (path) => app.run(`__lb.calls.filter((c) => c[0] === ${J(path)}).map((c) => c.slice(1))`);
const SIZE = `${Math.round(BIG.length / 1024)} KB`;

test("a picture over 32 KiB is held: 4 KiB of it is read, and it says its dimensions and size", async () => {
  await words("![Pricing page](big.png)");
  const t = await tileWhere(`t.line`);
  assert.deepEqual(t, { name: "Pricing page", line: `400 × 300 · ${SIZE}`, word: "Load", says: `Load Pricing page, ${SIZE}`, label: `Pricing page, 400 × 300, ${SIZE}`, why: "held", loading: false, at: null, bar: false, off: false });
  await sleep(600);
  assert.deepEqual(await calls("big.png"), [[0, 4096]], "nothing past its first 4 KiB");
  assert.equal(await app.run(DRAWN), 0);
  // Drawn again (a list scrolled back), it says the same with nothing read.
  await app.run(`(__lb.mounts.pop().close(), __lb.mount('![Pricing page](big.png)'))`);
  assert.equal((await tile()).line, `400 × 300 · ${SIZE}`);
  await sleep(300);
  assert.equal((await calls("big.png")).length, 1);
});

test("one at most 32 KiB draws by itself, never its start read twice; and out of the mode every picture does", async () => {
  await words("![](small.png)\n\n![](tiny.png)");
  await app.until(`${DRAWN} === 2`, 15_000);
  assert.deepEqual(await calls("small.png"), [[0, 4096], [4096, SMALL.length - 4096]]);
  assert.deepEqual(await calls("tiny.png"), [[0, 4096]]);
  for (const p of [{ mode: "off", slowLink: true }, { mode: "auto", slowLink: false }]) {
    await words("![](big.png)", p);
    await app.until(`${DRAWN} === 1`, 15_000);
  }
});

test("Load says how far it has got, its button is Cancel, and the picture takes the focus as it comes", async () => {
  await words("![Pricing page](big.png)");
  await tileWhere(`t.line`);
  await app.run(`(__lb.paused.add('big.png'), ${HOST}.querySelector('.limg-err-b').focus(), window.__b = document.activeElement, true)`);
  await press();
  const t = await tileWhere(`t.loading && t.at !== '0' && t.at !== null`);
  assert.equal(t.word, "Cancel");
  assert.equal(t.line, `64 KB / ${SIZE}`);
  assert.equal(await cue(), "Loading");
  assert.equal(await app.run(`document.activeElement === window.__b`), true, "one button whose word changed: the focus stayed");
  await app.run(`__lb.go()`);
  await app.until(`${DRAWN} === 1`, 15_000);
  assert.equal(await tile(), null);
  assert.equal(await app.run(`document.activeElement?.className`), "limg-b");
  assert.equal(await cue(), "");
});

test("a double tap is one press; Cancel holds it again and nothing more is read; Load asks again", async () => {
  await words("![Pricing page](big.png)");
  await tileWhere(`t.line`);
  await app.run(`(__lb.paused.add('big.png'), true)`);
  await app.run(`(() => { const b = ${HOST}.querySelector('.limg-err-b'); b.click(); b.click(); return true; })()`);
  await sleep(120);
  await press();
  assert.equal((await tile()).word, "Cancel", "still loading");
  await sleep(450);
  await press();
  const back = await tile();
  assert.deepEqual([back.word, back.line, back.loading], ["Load", `400 × 300 · ${SIZE}`, false]);
  assert.equal(await cue(), "");
  const n = (await calls("big.png")).length;
  await app.run(`__lb.go()`);
  await sleep(500);
  assert.equal((await calls("big.png")).length, n, "its read ended");
  assert.equal(await app.run(DRAWN), 0);
  await press();
  await app.until(`${DRAWN} === 1`, 15_000);
});

test("Load starts at once, before the size is known and ahead of pictures that wait to say theirs", async () => {
  await app.run(`(() => { for (let i = 0; i < 8; i++) __lb.files['q' + i + '.png'] = __lb.files['big.png']; return true; })()`);
  await words("");
  await app.run(`(() => { const W = __lb, real = __pill.the().files; W.hold = []; W.un = () => { __pill.the().files = real; W.hold.splice(0).forEach((r) => r()); return true; }; __pill.the().files = async (a) => { if (a.length === 4096) { W.calls.push(['start', a.path]); await new Promise((r) => W.hold.push(r)); } return real(a); }; return true; })()`);
  await app.run(`(__lb.mounts.pop().close(), __lb.mount(${J(Array.from({ length: 8 }, (_, i) => `![P${i}](q${i}.png)`).join("\n\n"))}))`);
  await app.until(`__lb.calls.filter((c) => c[0] === 'start').length === 4`, 10_000);
  await app.run(`([...${HOST}.querySelectorAll('.limg-err-b')].at(-1).click(), true)`);
  await app.until(`${DRAWN} === 1`, 10_000);
  assert.equal(await app.run(`__lb.calls.filter((c) => c[0] === 'start').length`), 4, "no size was waited for");
  await app.run(`__lb.un()`);
});

test("a load goes on while its place is scrolled away, says so when it is back, and ends as the screen is left", async () => {
  const again = `(__lb.mounts.pop().close(), true)`;
  await words("![Pricing page](big.png)");
  await tileWhere(`t.line`);
  await app.run(`(__lb.paused.add('big.png'), true)`);
  await press();
  await tileWhere(`t.loading && t.at > 0`);
  await app.run(again);
  await sleep(900);
  await app.run(`__lb.mount('![Pricing page](big.png)')`);
  const t = await tile();
  assert.deepEqual([t.word, t.loading, t.line], ["Cancel", true, `64 KB / ${SIZE}`], "still on its way");
  await app.run(again);
  await app.run(`__lb.go()`);
  await sleep(700);
  const n = (await calls("big.png")).length;
  await app.run(`__lb.mount('![Pricing page](big.png)')`);
  await app.until(`${DRAWN} === 1`, 5_000);
  assert.equal((await calls("big.png")).length, n, "it came while nothing showed it");

  await words("![Pricing page](big.png)");
  await tileWhere(`t.line`);
  await app.run(`(__lb.paused.add('big.png'), true)`);
  await press();
  await tileWhere(`t.loading && t.at > 0`);
  await app.run(`(__pill.go({ project: null, screen: { kind: 'settings-page', area: 'general' } }), true)`);
  await tileWhere(`t.word === 'Load' && !t.loading`, 5_000);
  const left = (await calls("big.png")).length;
  await app.run(`__lb.go()`);
  await sleep(500);
  assert.equal((await calls("big.png")).length, left);
  await app.run(`(__pill.go({ project: null, screen: { kind: 'none' } }), true)`);
});

test("one that fails says why and offers Retry on the same button; Retry is a load too", async () => {
  const WIDE = `Math.round(${HOST}.querySelector('.limg-err-b').getBoundingClientRect().width)`;
  await words("![Pricing page](big.png)");
  await tileWhere(`t.line`);
  const wide = [await app.run(WIDE)];
  await app.run(`(__lb.fail['big.png'] = 'No such file', window.__b = ${HOST}.querySelector('.limg-err-b'), true)`);
  await press();
  const t = await tileWhere(`t.word === 'Retry'`);
  wide.push(await app.run(WIDE));
  assert.deepEqual(wide, [72, 72], "as wide whatever its word");
  assert.deepEqual([t.line, t.off, t.label, t.loading], ["Preview unavailable", true, "Pricing page, Preview unavailable", false]);
  assert.equal(await cue(), "Preview unavailable");
  assert.equal(await app.run(`${HOST}.querySelector('.limg-err-b') === window.__b`), true);
  await app.run(`(__lb.fail = {}, true)`);
  await sleep(450);
  await press();
  await app.until(`${DRAWN} === 1`, 15_000);
});

test("a line that drops: one nobody asked for decides again on the next line, one asked for is read again", async () => {
  await app.run(`__lb.clear()`);
  await show(LOW);
  await app.run(`(__lb.fail['big.png'] = 'offline', __lb.mount('![Pricing page](big.png)'))`);
  await tileWhere(`t.line === 'Source offline'`);
  await show({ mode: "auto", slowLink: false });
  await app.run(`(__lb.fail = {}, __pill.line.open(), true)`);
  await app.until(`${DRAWN} === 1`, 15_000);

  await words("![Pricing page](big.png)");
  await tileWhere(`t.line.includes('KB')`);
  await app.run(`(__lb.fail['big.png'] = 'the line dropped', true)`);
  await press();
  await tileWhere(`t.line === 'Source offline' && t.word === 'Retry'`);
  await app.run(`(__lb.fail = {}, __pill.line.open(), true)`);
  await app.until(`${DRAWN} === 1`, 15_000);
});

test("nothing turns into something else as the line changes: one held stays held, one shown stays shown", async () => {
  await words("![Pricing page](big.png)");
  await tileWhere(`t.line`);
  await show({ mode: "auto", slowLink: false });
  await sleep(400);
  assert.equal((await tile()).word, "Load");
  await press();
  await app.until(`${DRAWN} === 1`, 15_000);
  await show(LOW);
  await sleep(300);
  assert.equal(await app.run(DRAWN), 1);
});

test("a picture the hub keeps loads from its own bytes; a phone's photo as the picture the hub makes of it", async () => {
  await app.run(`(() => { const W = __lb; W.keep(${J(ATT)}, 'image/png', ${J(BIG.toString("base64"))}); const h = new Uint8Array(200000); h.set([0,0,0,24,102,116,121,112,104,101,105,99]); W.kept[${J(HEIC_ATT)}] = { mime: 'image/heic', bytes: h }; return true; })()`);
  await words(`![Board](pill-att://${ATT})`);
  assert.equal((await tileWhere(`t.line`)).line, `400 × 300 · ${SIZE}`);
  assert.deepEqual(await calls(ATT), [[0, 4096]]);
  await press();
  await app.until(`${DRAWN} === 1`, 15_000);
  assert.equal((await calls(ATT)).some((c) => c[0] === "picture"), false, "never the hub's copy, which says no progress");
  await words(`![Beach](pill-att://${HEIC_ATT})`);
  assert.equal((await tileWhere(`t.line`)).line, "195 KB");
  await press();
  await app.until(`${DRAWN} === 1`, 15_000);
  assert.deepEqual(await calls(HEIC_ATT), [[0, 4096], ["picture"]]);
});

test("a load stopped before its one answer came leaves no address behind: a file, a kept picture, a wiki's, a phone's photo", async () => {
  const wiki = `pill-wiki-asset://${WIKI_PIC}`;
  for (const [src, name, how, of] of [["one.png", "one.png", 0], [`pill-att://${ONE_ATT}`, ONE_ATT, 0], [wiki, WIKI_PIC, "wiki", made.project], [`pill-att://${HEIC_ATT}`, HEIC_ATT, "picture"]]) {
    for (const by of ["Cancel", "leaving"]) {
      const what = `${name}, ${by}`;
      await app.run(`__lb.clear()`);
      await show(LOW);
      const before = await app.run(`__lb.live()`);
      await app.run(`__lb.mount(${J(`![Plan](${src})`)}, ${J(of ?? null)})`);
      await tileWhere(`t.word === 'Load'${of ? "" : " && t.line"}`);
      await app.run(`(__lb.shut.add(${J(name)}), __lb.calls.length = 0, true)`);
      await press();
      await app.until(`__lb.calls.some((c) => c[0] === ${J(name)} && c[1] === ${J(how)})`, 15_000);
      await sleep(450);
      if (by === "Cancel") {
        await press();
        await tileWhere(`t.word === 'Load' && !t.loading`);
      } else {
        await app.run(`(__lb.mounts.pop().close(), true)`);
        await app.run(`(__pill.go({ project: null, screen: { kind: 'deliverables' } }), true)`);
        await sleep(300);
      }
      const asked = await app.run(`__lb.calls.length`);
      await app.run(`__lb.go()`);
      await sleep(400);
      assert.equal(await app.run(`__lb.live()`), before, `${what}: nothing of it is held`);
      assert.equal(await app.run(`__lb.calls.length`), asked, `${what}: nothing more is asked for`);
      if (by === "leaving") await app.run(`(__pill.go({ project: ${J(made.project)}, screen: { kind: 'thread', id: ${J(made.thread)} } }), true)`);
      else {
        await press();
        await app.until(`${DRAWN} === 1`, 15_000);
        assert.equal(await app.run(`__lb.live()`), before + 1, `${what}: asked for again, it is drawn`);
      }
    }
  }
});

test("drawn before the first line opened, an ask's pictures and attachments, a deliverable's card and its tile are held once the hub has said so", async () => {
  // No line before it is raised, and nothing known of the hub: the thread is on screen, and its card would read what the ask
  // attaches, which then stays drawn, or decide by the hub's own fast line that nothing is held.
  await app.run(`(__lb.clear(), (__lb.down = true), __pill.showLowBandwidth({ connecting: true }), true)`);
  cmd(app.hub, "ask.raise", {
    thread: made.thread,
    title: "Put the new hero live?",
    context: "It has passed every check.",
    blocks: [{ kind: "gallery", title: "At two widths", items: [{ src: "big.png", title: "Desktop" }, { src: "one.png", title: "Phone" }] }],
    attachments: [{ kind: "file", at: "big.png", title: "The hero" }],
    parts: [{ kind: "approve", action: "Put it live", does: "Puts the new hero on the pricing page.", where: "The pricing page", undo: "The first hero stays on file." }],
  });
  const ask = rows(app.hub, "ask").find((a) => a.title === "Put the new hero live?").id;
  const wide = () => app.run(`__lb.calls.filter((c) => c[0].endsWith('.png'))`);
  /** On `screen` with no line yet, then the line opens and the hub says what it offers. */
  const cold = async (at, drawn) => {
    await app.run(`(__lb.down = true, __pill.go({ project: null, screen: { kind: 'needs', home: true } }), true)`);
    await show({ connecting: true });
    await app.run(`(__pill.go(${J(at)}), true)`);
    await app.until(drawn, 20_000);
    await sleep(800);
    // In one turn: nothing is read over an open line of a hub that has not been heard.
    await app.run(`(__lb.calls.length = 0, __lb.reads.length = 0, __pill.showLowBandwidth(${J({ mode: "on", rttMs: 918 })}), __lb.down = false, __pill.line.open(), true)`);
  };
  await cold({ project: made.project, screen: { kind: "needs", ask } }, `document.querySelectorAll('.main.akv .rbk-grid li').length === 2`);
  await app.until(`document.querySelectorAll('.main.akv .rbk-grid .limg-err[data-spared] .limg-err-s bdi').length === 2`, 20_000);
  await sleep(600);
  assert.deepEqual((await wide()).sort(), [["big.png", 0, 4096], ["one.png", 0, 4096]], "the first piece of each reviewed, and nothing of what is attached");
  await cold({ project: made.project, screen: { kind: "thread", id: made.thread } }, `!!document.querySelector('.th .ask-att-c, .th .ask-att-pic') && !!document.querySelector('.th .dlc[data-deliverable]')`);
  await app.until(`!!document.querySelector('.th .dlc[data-deliverable][data-spared]') && !!document.querySelector('.th .ask-att-c')`, 20_000);
  await sleep(600);
  assert.deepEqual(await wide(), [], "an attachment is its name, and nothing of it is read");
  assert.equal(await app.run(`document.querySelectorAll('.th .ask-att-pic, .th .dlc[data-deliverable] .dlc-crop').length`), 0);
  await cold({ project: null, screen: { kind: "deliverables" } }, `!!document.querySelector('.dlx-c')`);
  await app.until(`!!document.querySelector('.dlx-c .dlx-show > .dlx-mark') && !!document.querySelector('.dlx-c .dlx-size')`, 20_000);
  await sleep(1200);
  assert.equal(await app.run(`document.querySelectorAll('.dlx-show[data-drawn]').length`), 0, "no tile's file is drawn");
});

test("inside a link: its name and size in words, and no button", async () => {
  await words("[![Pricing page](big.png)](https://example.com/pricing)");
  const got = await app.until(`(() => { const x = ${HOST}.querySelector('a .limg-xl'); return x?.querySelector('.limg-err-s') ? { text: [...x.children].map((c) => c.textContent).join('|'), label: x.getAttribute('aria-label'), buttons: ${HOST}.querySelectorAll('button').length } : null; })()`, 15_000);
  assert.deepEqual(got, { text: `|Pricing page|400 × 300 · ${SIZE}`, label: `Pricing page, 400 × 300, ${SIZE}`, buttons: 0 });
});

test("a deliverable's card is its head alone, with the revision's size, and no file is read for it or for a library tile", async () => {
  await app.run(`__lb.clear()`);
  await show(LOW);
  const CARD = `document.querySelector('.th .dlc[data-deliverable=${J(made.deliverable)}]')`;
  await app.run(`(window.__fetched = [], window.__fetch ??= window.fetch, window.fetch = (u, ...a) => (window.__fetched.push(String(u?.url ?? u)), window.__fetch(u, ...a)), true)`);
  await app.run(`(__pill.go({ project: ${J(made.project)}, screen: { kind: 'thread', id: ${J(made.thread)} } }), true)`);
  const card = await app.until(`(() => { const c = ${CARD}, s = c?.querySelector('.dlc-size'); return s ? { compact: c.dataset.compact, crop: !!c.querySelector('.dlc-crop'), size: s.textContent, h: c.getBoundingClientRect().height } : null; })()`, 20_000);
  assert.deepEqual([card.compact, card.crop], ["true", false]);
  assert.match(card.size, /^7\.\d KB$/);
  assert.ok(card.h < 60, `one row: ${card.h}`);
  await app.run(`(__pill.go({ project: null, screen: { kind: 'deliverables' } }), true)`);
  const LIB = `document.querySelector('.dlx-c[data-deliverable=${J(made.deliverable)}]')`;
  await app.until(`!!${LIB}?.querySelector('.dlx-plate .dlx-size')`, 20_000);
  const tile = await app.run(`(() => { const c = ${LIB}; return { plate: [...c.querySelectorAll('.dlx-plate > span')].map((x) => x.textContent), marks: c.querySelectorAll('.dlx-show .ic').length, mark: !!c.querySelector('.dlx-show > .dlx-mark'), says: c.querySelector('.dlx-cb > .sr')?.textContent }; })()`);
  assert.deepEqual(tile, { plate: ["MD", card.size], marks: 1, mark: true, says: card.size }, "its kind's mark once, its ending and its size, from its record");
  await sleep(1200);
  assert.equal(await app.run(`document.querySelectorAll('.dlx-show[data-drawn]').length`), 0, "no file is drawn");
  const read = await app.run(`[...__lb.reads.filter((n) => /^(attachment\\.|files\\.)/.test(n)), ...__lb.calls, ...window.__fetched.filter((u) => /\\/(files?|stream|attachments?)\\b/.test(u))]`);
  assert.deepEqual(read, []);
  await app.run(`(window.fetch = window.__fetch, true)`);
});

test("in an ask's gallery a held picture stands in its picture's own frame: nothing moves from Load to Cancel to the picture", async () => {
  await app.run(`__lb.clear()`);
  await show(LOW);
  cmd(app.hub, "ask.raise", {
    thread: made.thread,
    title: "Which round ships?",
    context: "Both are built.",
    blocks: [
      { kind: "gallery", title: "On an iPad", items: [{ src: "big.png", title: "Round two" }, { src: "big-first-round-before-the-warmer-ground.png", title: "Round one" }] },
      { kind: "compare", title: "The two", items: ["Two", "One"].map((label) => ({ label, block: { kind: "media", src: "big.png" } })) },
    ],
    parts: [{ kind: "approve", action: "Ship round two", does: "Puts it on the checkout page.", where: "The checkout page", undo: "Round one stays on file." }],
  });
  await app.run(`(__lb.files['big-first-round-before-the-warmer-ground.png'] = __lb.files['big.png'], true)`);
  const ask = rows(app.hub, "ask").find((a) => a.title === "Which round ships?").id;
  await app.run(`(__pill.go({ project: ${J(made.project)}, screen: { kind: 'needs', ask: ${J(ask)} } }), true)`);
  const CELL = `document.querySelector('.main.akv .rbk-grid li')`;
  await app.until(`document.querySelectorAll('.main.akv .rbk-grid .limg-err-s bdi').length === 2`, 20_000);
  const at = (sel) => `(() => { const r = ${CELL}.querySelector(${J(sel)}).getBoundingClientRect(); return [r.left, r.top, r.width, r.height].map(Math.round); })()`;
  const read = async () => ({ tile: await app.run(at(".limg-err")), name: await app.run(at(".limg-err-n")), facts: await app.run(at(".limg-err-s")), button: await app.run(at(".limg-err-b")) });
  const held = await read();
  assert.ok(Math.abs(held.tile[2] / held.tile[3] - 4 / 3) < 0.03, `4:3, as its picture is: ${held.tile}`);
  assert.ok(held.button[1] + held.button[3] <= held.name[1], "its words are under its button, never beside it");
  assert.equal(await app.run(`[...document.querySelectorAll('.main.akv .rbk-grid .limg-err')].every((t) => t.scrollWidth <= t.clientWidth && t.querySelector('.limg-err-s').scrollWidth <= t.querySelector('.limg-err-s').clientWidth)`), true, "its facts are whole");
  await app.run(`(__lb.paused.add('big.png'), ${CELL}.querySelector('.limg-err-b').click(), true)`);
  await app.until(`${CELL}.querySelector('[role=progressbar]')?.getAttribute('aria-valuenow') > 0`, 15_000);
  const loading = await read();
  assert.deepEqual([loading.tile, loading.name, loading.button], [held.tile, held.name, held.button]);
  assert.equal(loading.facts[1], held.facts[1]);
  const bar = await app.run(at(".u-stream-track"));
  assert.ok(bar[1] >= held.button[1] + held.button[3] && bar[1] + bar[3] <= held.name[1], `its bar is in the room between: ${bar}`);
  await app.run(`__lb.go()`);
  await app.until(`(() => { const i = ${CELL}.querySelector('.rbk-img img'); return !!i && i.complete && i.naturalWidth > 0; })()`, 15_000);
  assert.deepEqual(await app.run(at(".rbk-img")), held.tile, "the picture is where its tile was");
  // One of two compared stands on the card it is in: no second one drawn, its mark under the card's own label.
  const compared = await app.run(`[...document.querySelectorAll('.main.akv .rbk-ci')].map((c) => { const t = c.querySelector('.limg-err'), x = (e) => Math.round(e.getBoundingClientRect().left); return t && [getComputedStyle(t).backgroundColor, x(t.querySelector('.limg-err-i')) - x(c.firstElementChild)]; })`);
  assert.deepEqual(compared, [["rgba(0, 0, 0, 0)", 0], ["rgba(0, 0, 0, 0)", 0]]);
});

test("in the chat a held photo ends where its run's bubbles do, as its tile, while it loads and once it is here", async () => {
  await app.run(`__lb.clear()`);
  await show(LOW);
  await app.run(`(() => { const now = Date.now(); __pill.inApp.standIn({ feed: { rev: 7, thread: ${J(made.thread)}, typing: false, reactions: {}, messages: [
    { message_id: 'm1', side: 'out', text: '', at: now - 60000, attachments: [{ id: ${J(ATT)}, name: 'Alserkal table.jpg', media_type: 'image/png', image: true }] },
    { message_id: 'm2', side: 'out', text: 'Save this spot in Alserkal for next time Sam visits', at: now - 59000 },
  ] } }); __pill.go({ project: null, screen: { kind: 'in-app' } }); return true; })()`);
  const HELD = `document.querySelector('.iac-held')`;
  await app.until(`!!${HELD}?.querySelector('.limg-err-s bdi')`, 20_000);
  const end = () => app.run(`(() => { const e = (x) => Math.round(x.getBoundingClientRect().right); return [e(${HELD}.firstElementChild), e(document.querySelector('.iac-run.out .iac-bub'))]; })()`);
  const same = async (when) => { const [a, b] = await end(); assert.equal(a, b, when); };
  await same("held");
  await app.run(`(__lb.paused.add(${J(ATT)}), ${HELD}.querySelector('.limg-err-b').click(), true)`);
  await app.until(`${HELD}.querySelector('[role=progressbar]')?.getAttribute('aria-valuenow') > 0`, 15_000);
  await same("loading");
  const [figures, button] = await app.run(`['.limg-err-p > .limg-err-s', '.limg-err-b'].map((x) => { const r = ${HELD}.querySelector(x).getBoundingClientRect(); return [Math.round(r.left), Math.round(r.right), Math.round(r.height)]; })`);
  assert.ok(figures[1] <= button[0] && figures[2] <= 18, `its figures are whole, on one line, clear of Cancel: ${figures} ${button}`);
  await app.run(`__lb.go()`);
  await app.until(`(() => { const i = ${HELD}.querySelector('.iac-photo img'); return !!i && i.complete && i.naturalWidth > 0; })()`, 15_000);
  await same("here");
  await app.run(`(__pill.inApp.standIn(null), true)`);
});

test("Connections: Auto says what came of it, the way in use says the line's own figure, and a choice is kept and undone", async () => {
  await app.run(`__lb.clear()`);
  await show(LOW);
  await app.run(`(__pill.go({ project: null, screen: { kind: 'settings-page', area: 'devices', path: ['connections'] } }), true)`);
  const ROW = `(() => { const r = document.querySelector('.dcx-lb .us-row'); return r ? { name: r.querySelector('.us-row-n').textContent, line: r.querySelector('.us-row-s')?.textContent ?? null, on: r.querySelector('[aria-checked=true]')?.textContent, h: Math.round(r.getBoundingClientRect().height), way: document.querySelector('.dcx-r.use .dcx-st')?.textContent } : null; })()`;
  await app.until(ROW, 15_000);
  const auto = await app.run(ROW);
  assert.deepEqual([auto.name, auto.line, auto.on, auto.way], ["Low-bandwidth mode", "Active", "Auto", "In use, 920 ms"]);
  await show({ ...LOW, slowLink: false });
  assert.equal((await app.run(ROW)).line, "Inactive");
  await show({ mode: "on", rttMs: 918 });
  const on = await app.run(ROW);
  assert.deepEqual([on.line, on.on, on.h], [null, "On", auto.h], "no second line, and the row as tall");
  // The real choice, on the real line.
  await show(null);
  const choose = (w) => app.run(`([...document.querySelectorAll('.dcx-lb [role=radio]')].find((b) => b.textContent === ${J(w)}).click(), true)`);
  await choose("On");
  await app.until(`JSON.parse(localStorage.getItem('pill.hub')).lowBandwidth === 'on' && __pill.the().status.slowLink === true && __pill.the().status.lowBandwidth === 'on'`, 10_000);
  await app.until(`(${ROW}).on === 'On'`);
  await app.until(`document.querySelector('.sft .fw2')?.textContent === 'Low bandwidth'`, 10_000);
  await choose("Auto");
  await app.until(`!('lowBandwidth' in JSON.parse(localStorage.getItem('pill.hub'))) && __pill.the().status.slowLink === false`, 10_000);
  await app.until(`!document.querySelector('.sft .fw2')`, 10_000);
});

test("beside Health: the word in the same button, the panel's row and Change; whatever passes is said first", async () => {
  await show(LOW);
  const FOOT = `(() => { const b = document.querySelector('.sft .hm'), w = b?.querySelector('.fw2'); return { label: b?.getAttribute('aria-label'), word: w?.textContent ?? null, seen: !!w && w.getBoundingClientRect().width > 0, first: b?.firstElementChild === w }; })()`;
  await app.until(`(${FOOT}).seen`, 10_000);
  assert.deepEqual(await app.run(FOOT), { label: "Health: Low bandwidth", word: "Low bandwidth", seen: true, first: true });
  await app.run(`(__pill.showSync({ phase: 'reconnecting' }), true)`);
  await app.until(`(${FOOT}).label === 'Health: Reconnecting' && (${FOOT}).word === null`, 10_000);
  await app.run(`(__pill.showSync(null), true)`);
  await app.until(`(${FOOT}).seen`, 10_000);
  await app.run(`(document.querySelector('.sft .hm').click(), true)`);
  const row = await app.until(`(() => { const r = document.querySelector('.hp [data-low-bandwidth]'); return r ? [r.querySelector('.n').textContent, r.querySelector('.v').textContent, r.querySelector('button').textContent.trim(), r.querySelector('button').getAttribute('aria-label')] : null; })()`, 10_000);
  assert.deepEqual(row, ["Low bandwidth", "Auto · 920 ms", "Change", "Change low-bandwidth mode"]);
  await app.run(`(document.querySelector('.hp [data-low-bandwidth] button').click(), true)`);
  await app.until(`location.hash.startsWith('#/settings/devices/connections')`, 10_000);
});

test("on a phone: More has no dot, and its Health says it", async () => {
  await app.run(`(__pill.go({ project: null, screen: { kind: 'none' } }), true)`);
  await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
  await app.until(`!!document.querySelector('.u-dock-b[data-tab=more]')`, 15_000);
  await show(LOW);
  assert.equal(await app.run(`!!document.querySelector('.u-dock-b[data-tab=more] .u-dock-dot')`), false);
  await app.run(`(document.querySelector('.u-dock-b[data-tab=more]').click(), true)`);
  await app.until(`document.querySelector('.u-more .u-more-health .u-more-v')?.textContent === 'Low bandwidth'`, 10_000);
  await show(null);
});

test("on a phone a held chat photo still ends where its run does, and a card's name has a line of its own over its facts", async () => {
  await app.run(`__lb.clear()`);
  await show(LOW);
  await app.run(`(__pill.go({ project: ${J(made.project)}, screen: { kind: 'thread', id: ${J(made.thread)} } }), true)`);
  const CARD = `document.querySelector('.th .dlc[data-deliverable=${J(made.deliverable)}]')`;
  await app.until(`!!${CARD}?.querySelector('.dlc-size')`, 20_000);
  const card = await app.run(`(() => { const c = ${CARD}, r = (x) => c.querySelector(x).getBoundingClientRect(), n = c.querySelector('.dlc-name'); return { h: Math.round(c.getBoundingClientRect().height), under: r('.dlc-size').top >= r('.dlc-name').bottom - 1, start: Math.round(r('.dlc-rev').left - r('.dlc-name').left), whole: n.scrollWidth <= n.clientWidth, clear: r('.dlc-name').right <= r('.dlc-act').left }; })()`);
  assert.deepEqual(card, { h: 52, under: true, start: 0, whole: true, clear: true });
  await app.run(`(() => { const now = Date.now(); __pill.inApp.standIn({ feed: { rev: 8, thread: ${J(made.thread)}, typing: false, reactions: {}, messages: [
    { message_id: 'm1', side: 'out', text: '', at: now - 60000, attachments: [{ id: ${J(ATT)}, name: 'Alserkal table.jpg', media_type: 'image/png', image: true }] },
    { message_id: 'm2', side: 'out', text: 'Save this spot in Alserkal for next time Sam visits', at: now - 59000 },
  ] } }); __pill.go({ project: null, screen: { kind: 'in-app' } }); return true; })()`);
  const ENDS = `(() => { const e = (x) => Math.round(x.getBoundingClientRect().right); return e(document.querySelector('.iac-held').firstElementChild) - e(document.querySelector('.iac-run.out .iac-bub')); })()`;
  await app.until(`!!document.querySelector('.iac-held .limg-err-s bdi')`, 20_000);
  assert.equal(await app.run(ENDS), 0);
  await app.run(`(document.querySelector('.iac-held .limg-err-b').click(), true)`);
  await app.until(`(() => { const i = document.querySelector('.iac-held .iac-photo img'); return !!i && i.complete && i.naturalWidth > 0; })()`, 15_000);
  assert.equal(await app.run(ENDS), 0, "once it is here too");
  await app.run(`(__pill.inApp.standIn(null), true)`);
  await show(null);
});
