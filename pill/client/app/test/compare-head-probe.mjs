// Compare's two side heads on the real app (a demo hub), shared by compare-head-browser.test.mjs, which holds them level,
// and compare-head-shots.mjs, which takes their pictures: a workbook whose second version the member made and whose third
// an agent proposes, and what is read of the two sides in the page.

import { createHash } from "node:crypto";
import { openApp } from "./browser.mjs";
import { cmd, hubRead, rows, uploadKept, workbook } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const XLSX = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
export const COMPARE = "section.dlv[data-placement=compare]";
/** What the proposal says it changed, as reported: wider than half a window has left beside the revision and its maker. */
export const LONG = "Capped paid search at $12,000. Total spend and margin recalculated.";
export const SHORT = "Capped paid search.";
/** The sizes of the UI gate. Side by side from 1100px of surface; under it one side at a time, with no heads. `whole`: `LONG` fits. */
export const SIZES = [
  { name: "desktop-1260x1080", width: 1260, height: 1080, beside: true },
  { name: "desktop-1440x900", width: 1440, height: 900, beside: true, whole: true },
  { name: "tablet-landscape-1194x834", width: 1194, height: 834, touch: true, beside: true },
  { name: "tablet-portrait-834x1194", width: 834, height: 1194, touch: true, beside: false },
  { name: "phone-390x844", width: 390, height: 844, touch: true, mobile: true, beside: false },
];
/** `pointer: coarse` is settled as Chrome starts: a finger's sizes want a Chrome of their own. */
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];

const table = (search) => {
  const spend = [["Paid search", 15200, search], ["Paid social", 9400, 9800], ["Events", 7200, 8000], ["Partners", 4100, 4600], ["Content", 3600, 3900], ["Email", 1200, 1300]];
  const sum = (i) => spend.reduce((n, r) => n + r[i], 0);
  return [["Channel", "Q3 spend", "Q4 plan"], ...spend, ["Total spend", sum(1), sum(2)], ["Revenue", 92000, 98000], ["Margin", 92000 - sum(1), 98000 - sum(2)]];
};

/** "Channel plan.xlsx": revisions 1 and 2 the member's, revision 3 an agent's proposal that says `summary`. Its id. */
function seedProposal(hub, project, thread, name, summary) {
  let head = null;
  let deliverable = null;
  for (const [i, search] of [16000, 14500, 12000].entries()) {
    const bytes = workbook(table(search));
    const attachment = uploadKept(hub, name, XLSX, bytes);
    if (!deliverable) {
      cmd(hub, "deliverable.register", { ...(project ? { project } : {}), thread, name, media_type: XLSX, source: { kind: "artifact", attachment } }, thread);
      deliverable = rows(hub, "deliverable").find((d) => d.name === name).id;
    }
    const proposed = i === 2;
    cmd(hub, "deliverable.commit_revision", {
      deliverable, content_ref: { kind: "attachment", attachment }, sha256: createHash("sha256").update(bytes).digest("hex"), byte_size: bytes.length,
      summary: proposed ? summary : ["First plan", "Paid search trimmed"][i], ...(proposed ? { state: "proposed" } : {}), ...(head ? { expect_head: head } : {}),
    }, proposed ? thread : undefined);
    if (!proposed) head = hubRead(hub, "deliverables.get", { deliverable }).head.id;
  }
  return deliverable;
}

/** The two sides as drawn. Lines are counted from the words' own boxes, not from a height. */
const READ = `(() => {
  const sec = document.querySelector(${J(COMPARE)});
  const side = (s) => {
    const el = sec.querySelector(".dlv-side[data-side=" + s + "]"), head = el?.querySelector(".dlv-cmp-head"), grid = el?.querySelector(".dlv-grid");
    const shown = (e) => !!e && e.getClientRects().length > 0;
    const words = (e) => {
      if (!shown(e)) return null;
      const r = document.createRange();
      r.selectNodeContents(e);
      const b = e.getBoundingClientRect();
      return { text: e.textContent, lines: new Set([...r.getClientRects()].map((x) => Math.round(x.top))).size, cut: e.scrollWidth > e.clientWidth, left: b.left, right: b.right, title: e.getAttribute("title") };
    };
    const b = shown(head) ? head.getBoundingClientRect() : null, own = shown(el) ? el.getBoundingClientRect() : null;
    return {
      shown: shown(el), left: own?.left, right: own?.right, head: b && { top: b.top, height: b.height, left: b.left, right: b.right, over: head.scrollWidth - head.clientWidth },
      name: words(head?.querySelector("strong")), who: words(head?.querySelector("strong + span:not(.dlv-cmp-what)")), what: words(head?.querySelector(".dlv-cmp-what")),
      grid: shown(grid) ? grid.getBoundingClientRect().top : null,
      cells: shown(grid) ? [...grid.querySelectorAll("td[aria-selected=true]")].map((c) => ({ cell: c.dataset.cell, top: c.getBoundingClientRect().top })) : [],
    };
  };
  return { before: side("before"), after: side("main"), over: sec.scrollWidth - sec.clientWidth, coarse: matchMedia("(pointer:coarse)").matches };
})()`;

/** The app with the workbooks in it, under a mouse or a finger (`touch`), and hands to open one in Compare and read it. */
export async function openCompare({ touch = false, signal, dist = "" } = {}) {
  const app = await openApp({ width: 1260, height: 1080, signal, ...(dist ? { dist } : {}), ...(touch ? { chrome: FINGER } : { hover: true }) });
  try {
    const project = rows(app.hub, "project")[0]?.id ?? null;
    const title = "Channel plan";
    cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
    const thread = rows(app.hub, "thread").find((t) => t.title === title).id;
    const ids = { [LONG]: seedProposal(app.hub, project, thread, "Channel plan.xlsx", LONG), [SHORT]: seedProposal(app.hub, project, thread, "Channel plan, short.xlsx", SHORT) };
    await sleep(600);

    const size = async (d) => {
      await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 0, mobile: !!d.mobile });
      await app.send("Emulation.setTouchEmulationEnabled", touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    };
    const theme = async (mode) => {
      await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), window.__leaving = true, true)`);
      await app.send("Page.reload", { ignoreCache: false });
      await app.until("typeof __pill !== 'undefined' && !window.__leaving && !!document.querySelector('.col, .scr, .app')", 30_000);
    };
    /** The proposal that says `summary`, in Compare, its first change marked on each side shown. */
    const compare = async (summary = LONG) => {
      await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "needs" } }), true)`);
      await app.until(`!document.querySelector(${J(COMPARE)})`, 15_000);
      await sleep(650);
      await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "deliverable", id: ${J(ids[summary])}, view: "compare" } }), true)`);
      await app.until(`(() => { const s = [...document.querySelectorAll(${J(`${COMPARE} .dlv-side`)})].filter((e) => e.getClientRects().length > 0); return s.length > 0 && s.every((e) => e.querySelector(".dlv-grid td[aria-selected=true]")); })()`, 45_000);
      await app.run("document.fonts.ready.then(() => true)");
      await sleep(700);
    };
    return { app, size, theme, compare, read: () => app.run(READ) };
  } catch (e) {
    await app.close();
    throw e;
  }
}
