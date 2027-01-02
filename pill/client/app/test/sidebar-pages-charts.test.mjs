// Sidebar Pages (S3): `window.pill.charts` and `window.pill.ui`. A chart takes no colour (only emphasis), at most
// three series told apart by tone and dash and named where they end, bar / stacked bar / line / sparkline only, a
// readout line instead of a floating tip, and the same drawing in SVG and on a canvas. Numbers carry a true minus.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";
import { Doc, FakeEvent, flush } from "./sidebar-pages-dom.mjs";

const { makeCharts, MAX_TICKS } = await load("sidebar-pages/charts");
const { makeUi } = await load("sidebar-pages/ui");
// What a Page gets, and (for these tests only) the pieces under it.
const charts = makeCharts();
const I = makeCharts(true).internals;
const ui = makeUi();

const labels = ["Mon", "Tue", "Wed", "Thu"];
const two = { labels, series: [{ name: "Revenue", values: [10, 20, -5, 40] }, { name: "Costs", values: [8, 12, 9, null] }] };

test("no colour, in any spelling, anywhere in the spec", () => {
  for (const bad of [
    { ...two, color: "#FF4019" },
    { ...two, colors: ["red"] },
    { ...two, palette: "warm" },
    { labels, series: [{ name: "A", values: [1, 2, 3, 4], color: "orange" }] },
    { labels, series: [{ name: "A", values: [1, 2, 3, 4], stroke: "#000" }] },
    { labels, series: [{ name: "A", values: [1, 2, 3, 4], fill: true }] },
    { labels, series: [{ name: "A", values: [1, 2, 3, 4], style: { colour: "red" } }] },
    { ...two, theme: { background: "#fff" } },
  ])
    assert.throws(() => I.check(bad), /take no colour.*emphasis/);
  assert.throws(() => I.check({ labels, series: [{ name: "A", values: [1, 2, 3, 4], emphasis: "orange" }] }), /emphasis/);
  assert.doesNotThrow(() => I.check({ labels, series: [{ name: "A", values: [1, 2, 3, 4], emphasis: "muted" }] }));
});

test("no pie, donut, gauge or area; at most three series; values that match their labels", () => {
  for (const type of ["pie", "donut", "doughnut", "gauge", "area", "radar"]) assert.throws(() => I.check({ ...two, type }), new RegExp(`no \`${type}\``));
  assert.throws(() => I.check({ ...two, type: "scatter" }), /type/);
  const four = { labels, series: ["A", "B", "C", "D"].map((name) => ({ name, values: [1, 2, 3, 4] })) };
  assert.throws(() => I.check(four), /at most 3 series/);
  assert.equal(charts.MAX_SERIES, 3);
  assert.doesNotThrow(() => I.check({ ...four, series: four.series.slice(0, 3) }));
  assert.throws(() => I.check({ labels, series: [{ name: "A", values: [1, 2] }] }), /2 values for 4 labels/);
  assert.throws(() => I.check({ labels, series: [{ name: "A", values: [1, 2, NaN, 4] }] }), /not a number/);
  assert.throws(() => I.check({ labels, series: [{ name: "", values: [1, 2, 3, 4] }] }), /name/);
  assert.throws(() => I.check({ type: "sparkline", ...two }), /one series/);
  assert.throws(() => I.check({ ...two, renderer: "webgl" }), /renderer/);
});

test("SVG: kit tones only, series told apart by tone and dash, named where they end, no legend", () => {
  const svg = I.svg(I.check({ type: "line", ...two }), 640, 200);
  assert.ok(!/#[0-9a-f]{3,8}\b/i.test(svg), "no hex colour");
  assert.ok(!/rgba?\(|hsla?\(|gradient|shadow/i.test(svg));
  const paints = new Set(Array.from(svg.matchAll(/(?:fill|stroke)="([^"]+)"/g), (m) => m[1]));
  for (const p of paints) assert.match(p, /^(none|var\(--u-(text|text-2|rule|ground)\))$/, p);
  const paths = Array.from(svg.matchAll(/<path [^>]*>/g), (m) => m[0]);
  assert.equal(paths.length, 2, "one path a series (a missing value ends a run; nothing is drawn past it)");
  assert.ok(paths[0].includes('stroke="var(--u-text)"') && !paths[0].includes("dasharray"), "the first series: text tone, solid");
  assert.ok(paths.slice(1).every((p) => p.includes('stroke="var(--u-text-2)"') && p.includes('stroke-dasharray="6 4"')), "the second: muted, dashed");
  assert.ok(svg.includes('class="u-chart-label">Revenue<') && svg.includes('class="u-chart-label">Costs<'), "direct labels");
  assert.ok(!/legend/i.test(svg));
  assert.match(svg, /aria-hidden="true"/, "the picture is hidden: the plot around it carries the name");
  assert.ok(!/aria-label|role=/.test(svg), "no second name on the svg");
  assert.match(svg, />−20</, "an axis below zero shows a true minus");
  assert.ok(!/>-\d/.test(svg), "never a hyphen for a minus");
});

test("emphasis sets the tone; a third series is a dotted line, or a hollow dashed bar", () => {
  const three = { labels, series: [{ name: "A", values: [1, 2, 3, 4], emphasis: "muted" }, { name: "B", values: [2, 3, 4, 5], emphasis: "primary" }, { name: "C", values: [3, 4, 5, 6] }] };
  const n = I.check({ type: "line", ...three });
  assert.deepEqual(n.series.map((s) => [s.tone, s.dash]), [["text-2", ""], ["text", "6 4"], ["text-2", "2 3"]]);
  const bars = I.svg(I.check({ type: "bar", ...three }), 640, 200);
  assert.ok(bars.includes('fill="none" stroke="var(--u-text-2)" stroke-width="1.5" stroke-dasharray="3 2"'), "the third bar series is an outline");
  assert.equal((bars.match(/<rect /g) ?? []).length, 12);
});

test("stacked bars stack positives up and negatives down; bars include zero", () => {
  const n = I.check({ type: "stacked-bar", labels: ["a", "b"], series: [{ name: "In", values: [3, 4] }, { name: "Out", values: [-2, 1] }] });
  const { prims, plot } = I.layout(n, 400, 200);
  const rects = prims.filter((p) => p.k === "rect");
  assert.equal(rects.length, 4);
  const zeroY = rects[0].y + rects[0].h; // the first segment stands on zero
  const neg = rects.find((r) => r.tone === "text-2" && r.y >= zeroY - 1);
  assert.ok(neg, "the negative segment hangs below zero");
  assert.ok(rects.every((r) => r.y >= plot.y - 0.01 && r.y + r.h <= plot.y + plot.h + 0.01), "inside the plot");
});

test("Canvas draws the same geometry with the colours the frame resolves, nothing else", () => {
  const calls = [];
  const ctx = new Proxy(
    {},
    {
      get: (t, k) => (k in t ? t[k] : (...a) => calls.push([k, ...a])),
      set: (t, k, v) => (calls.push([`=${String(k)}`, v]), (t[k] = v), true),
    },
  );
  const colors = { text: "#F4F4F1", "text-2": "#9FA197", rule: "#2A2B27", ground: "#121311" };
  const n = I.check({ type: "line", renderer: "canvas", ...two });
  I.drawCanvas(ctx, n, 640, 200, colors, 1);
  const set = calls.filter((c) => c[0] === "=strokeStyle" || c[0] === "=fillStyle").map((c) => c[1]);
  assert.ok(set.length > 0);
  for (const c of set) assert.ok(Object.values(colors).includes(c), c);
  assert.ok(calls.some((c) => c[0] === "setLineDash" && c[1].join() === "6,4"), "the second series dashed");
  assert.ok(calls.some((c) => c[0] === "setLineDash" && c[1].join() === "2,2"), "the readout's guide line at the picked point");
  assert.ok(calls.some((c) => c[0] === "fillText" && c[1] === "Revenue"));
  const svgPaths = (I.svg(n, 640, 200).match(/<path /g) ?? []).length;
  const strokes = calls.filter((c) => c[0] === "stroke").length;
  assert.ok(strokes >= svgPaths, "every SVG path is stroked on the canvas too");
});

test("readout: one line above the plot, for the last point or the one picked", () => {
  const spec = { type: "bar", unit: " ms", ...two };
  assert.deepEqual(charts.readout(spec), { label: "Thu", items: [{ name: "Revenue", value: "40 ms" }, { name: "Costs", value: "–" }] });
  assert.deepEqual(charts.readout(spec, 2).items[0], { name: "Revenue", value: "−5 ms" });
  assert.deepEqual(I.readout(I.check(spec), 2), charts.readout(spec, 2));
  assert.throws(() => charts.readout({ ...spec, color: "orange" }), /take no colour/, "the Page's readout checks its spec");
  assert.equal(charts.format(-1234.5), "−1,235");
  assert.equal(charts.format(-1234.5, 1), "−1,234.5");
  assert.equal(charts.format(0.25), "0.25");
  assert.equal(charts.format(-0.0001, 2), "0.00", "no minus on a zero");
  assert.equal(charts.format(-1234, 0), "−1,234");
});

test("mounted: hover, a tap or the keys move the readout; nothing floats; update and destroy", () => {
  const doc = new Doc();
  doc.defaultView = { devicePixelRatio: 2, getComputedStyle: () => ({ getPropertyValue: () => "" }) };
  const el = doc.createElement("div");
  doc.body.append(el);
  const h = charts.bar(el, two);
  const [out, plot] = el.children;
  assert.ok(el.classList.contains("u-chart"));
  assert.equal(out.getAttribute("aria-live"), null, "nothing is spoken until the keys move the readout");
  assert.equal(plot.getAttribute("role"), "group");
  assert.match(plot.getAttribute("aria-label"), /^Bar chart\. Thu: Revenue 40, Costs –$/, "the plot carries the one name");
  assert.ok(!/aria-label|role="img"/.test(plot.innerHTML), "the svg inside is not named again");
  assert.equal(plot.tabIndex, 0);
  assert.equal(out.textContent, "ThuRevenue 40Costs –");
  plot.dispatchEvent(new FakeEvent("keydown", { key: "Home" }));
  assert.equal(out.getAttribute("aria-live"), "polite", "the keys move it: it is spoken");
  assert.equal(out.textContent, "MonRevenue 10Costs 8");
  plot.dispatchEvent(new FakeEvent("keydown", { key: "ArrowRight" }));
  assert.match(out.textContent, /^Tue/);
  assert.match(plot.innerHTML, /stroke-dasharray="2 2"/, "a guide line at the point, in the plot");
  assert.ok(!/position:\s*(absolute|fixed)/.test(plot.innerHTML), "no floating tip");
  plot.dispatchEvent(new FakeEvent("pointermove", { clientX: 10 + 600, pointerType: "mouse" }));
  assert.match(out.textContent, /^Thu/);
  assert.equal(out.getAttribute("aria-live"), null, "a pointer passing over says nothing");
  plot.dispatchEvent(new FakeEvent("keydown", { key: "End" }));
  assert.equal(out.getAttribute("aria-live"), "polite");
  plot.dispatchEvent(new FakeEvent("blur"));
  assert.equal(out.getAttribute("aria-live"), null, "leaving the plot stops it speaking");
  plot.dispatchEvent(new FakeEvent("pointerleave", { pointerType: "touch" }));
  assert.match(out.textContent, /^Thu/, "a finger lifting keeps the readout");
  h.update({ ...two, labels: ["a", "b", "c", "d"] });
  assert.match(out.textContent, /^d/);
  assert.throws(() => charts.bar(el, { ...two, type: "line" }), /bar/);
  assert.throws(() => charts.line(el, { ...two, type: "pie" }), /no `pie`/);
  h.destroy();
  assert.equal(el.children.length, 0);
  assert.equal(plot.count("keydown"), 0);
});

/** A document whose canvases count their drawings, and whose fonts, when it has any, come in when `arrive` says so. */
function inked({ fonts = true } = {}) {
  const doc = new Doc();
  doc.defaultView = { devicePixelRatio: 1, getComputedStyle: () => ({ getPropertyValue: () => "" }) };
  const seen = { drawn: 0, loads: [], arrive: null };
  const create = doc.createElement.bind(doc);
  doc.createElement = (tag) => {
    const el = create(tag);
    if (tag === "canvas") el.getContext = () => new Proxy({ clearRect: () => void seen.drawn++ }, { get: (t, k) => (k in t ? t[k] : () => {}), set: () => true });
    return el;
  };
  if (fonts) doc.fonts = { check: () => false, load: (font, words) => (seen.loads.push([font, words]), new Promise((r) => (seen.arrive = () => r([{}])))) };
  const el = doc.createElement("div");
  doc.body.append(el);
  return { el, seen };
}
const signed = { renderer: "canvas", labels, series: [{ name: "Floor m²", values: [3, 5, 9, 4] }, { name: "Cost ₹", values: [2, 4, 1, 3] }] };

test("a canvas chart asks for the face its names need, once, and is drawn again when it is in", async () => {
  const { el, seen } = inked();
  const h = charts.line(el, signed);
  assert.deepEqual([seen.drawn, seen.loads], [1, [['500 11px "Instrument Sans"', "Floor m² Cost ₹"]]]);
  h.select(1);
  assert.deepEqual([seen.drawn, seen.loads.length], [2, 1], "drawn for the point, nothing asked again");
  seen.arrive();
  await flush();
  assert.equal(seen.drawn, 3);
  assert.equal(seen.loads.length, 1);
});

test("a canvas chart where the document has no `fonts` is drawn, and nothing throws", async () => {
  const { el, seen } = inked({ fonts: false });
  const h = charts.line(el, signed);
  assert.equal(seen.drawn, 1);
  h.update({ ...signed, series: [{ name: "Area m³", values: [1, 2, 3, 4] }, signed.series[1]] });
  await flush();
  assert.equal(seen.drawn, 2, "the update's own drawing and no other");
  h.destroy();
});

test("a canvas chart switched to SVG, or taken away, before its face is in is left as it is", async () => {
  const svg = inked();
  const h = charts.line(svg.el, signed);
  h.update({ ...signed, renderer: "svg" });
  const plot = svg.el.children[1];
  // Marked, so a second drawing of the same SVG would be seen: it would put the mark out.
  plot.innerHTML += "<!--kept-->";
  const was = plot.innerHTML;
  assert.match(was, /^<svg/);
  svg.seen.arrive();
  await flush();
  assert.equal(plot.innerHTML, was, "the SVG is not drawn again");
  assert.equal(svg.seen.drawn, 1, "nor a canvas");

  const gone = inked();
  charts.line(gone.el, signed).destroy();
  gone.seen.arrive();
  await flush();
  assert.deepEqual([gone.seen.drawn, gone.el.children.length], [1, 0]);
});

test("pill.ui.num: a true minus, no minus on zero, a sign when asked", () => {
  assert.equal(ui.num(-1234.5), "−1,234.50");
  assert.equal(ui.num(-0.001, { decimals: 2 }), "0.00");
  assert.equal(ui.num(12, { sign: true, unit: "%" }), "+12%");
  assert.equal(ui.num(null), "–");
  assert.ok(!ui.num(-3).includes("-"), "never a hyphen");
});

test("pill.ui.windowOf: only rows near the screen, with overscan, never past the ends", () => {
  assert.deepEqual(ui.windowOf(0, 800, 40, 100000, 8), { start: 0, end: 28, top: 0, total: 4000000 });
  assert.deepEqual(ui.windowOf(40000, 800, 40, 100000, 8), { start: 992, end: 1028, top: 39680, total: 4000000 });
  assert.deepEqual(ui.windowOf(4000000, 800, 40, 100000, 8), { start: 99992, end: 100000, top: 3999680, total: 4000000 });
  assert.deepEqual(ui.windowOf(-500, 800, 40, 3), { start: 0, end: 3, top: 0, total: 120 });
  assert.deepEqual(ui.windowOf(0, 800, 40, 0), { start: 0, end: 0, top: 0, total: 0 });
});

test("pill.ui.shownColumns: priority by width; a phone frame shows only the first priority", () => {
  const cols = [{ key: "a", label: "A", prio: 1 }, { key: "b", label: "B", prio: 2 }, { key: "c", label: "C", prio: 3 }, { key: "d", label: "D" }];
  const keys = (w, phone) => ui.shownColumns(cols, w, phone).map((c) => c.key).join("");
  assert.equal(keys(1200, false), "abcd");
  assert.equal(keys(900, false), "abd");
  assert.equal(keys(600, false), "ad");
  assert.equal(keys(1200, true), "ad");
});

test("the Page's pill.charts: only the drawing calls, frozen; the pieces under them are not on it", () => {
  assert.deepEqual(Object.keys(charts).sort(), ["MAX_SERIES", "bar", "format", "line", "readout", "render", "sparkline", "stackedBar"]);
  assert.ok(Object.isFrozen(charts));
  for (const k of ["check", "layout", "svg", "drawCanvas", "internals", "ticks"]) assert.equal(charts[k], undefined, k);
  assert.ok(Object.isFrozen(I));
});

test("a checked shape made up by the Page cannot reach an attribute: every call checks the spec again", () => {
  const doc = new Doc();
  doc.defaultView = { devicePixelRatio: 1, getComputedStyle: () => ({ getPropertyValue: () => "" }) };
  const forged = {
    type: "line",
    labels,
    series: [
      { name: "A", values: [1, 2, 3, 4], tone: 'text)" style="stroke:orange', dash: '1" style="stroke:orange', hollow: true },
      { name: "B", values: [1, 2, 3, 4], tone: "x", dash: '" onload="x' },
    ],
    renderer: "svg",
    height: 200,
    unit: "",
    decimals: null,
    label: "",
  };
  for (const draw of ["render", "line"]) {
    const el = doc.createElement("div");
    charts[draw](el, forged);
    const html = el.children[1].innerHTML;
    assert.ok(!/orange|style=|onload/.test(html), `${draw}: ${html.slice(0, 200)}`);
    const dashes = Array.from(html.matchAll(/stroke-dasharray="([^"]*)"/g), (m) => m[1]);
    for (const d of dashes) assert.match(d, /^(6 4|2 3|2 2|3 2)$/);
  }
  const r = charts.readout(forged);
  assert.equal(r.label, "Thu");
  // A spec with more than three series or a pie is refused, however it is dressed.
  assert.throws(() => charts.render(doc.createElement("div"), { ...forged, series: [...forged.series, ...forged.series] }), /at most 3 series/);
  assert.throws(() => charts.render(doc.createElement("div"), { ...forged, type: "pie" }), /no `pie`/);
});

test("ticks are counted, not added up: huge numbers with a tiny spread draw promptly, at most 32 lines", () => {
  for (const [lo, hi] of [
    [1e17, 1e17 + 16],
    [1.7e18, 1.7e18 + 300],
    [-1.7e18 - 300, -1.7e18],
    [0, 5e-324],
    [-Number.MAX_VALUE, Number.MAX_VALUE],
    [0.1, 0.30000000000000004],
    [0, 1e6],
  ]) {
    const t0 = Date.now();
    const a = I.ticks(lo, hi);
    assert.ok(a.ticks.length >= 1 && a.ticks.length <= MAX_TICKS, `${lo}..${hi}: ${a.ticks.length} ticks`);
    assert.ok(a.ticks.every(Number.isFinite), "every tick a number");
    assert.ok(a.lo <= lo && a.hi >= hi && a.hi > a.lo, `${lo}..${hi} inside ${a.lo}..${a.hi}`);
    for (let i = 1; i < a.ticks.length; i++) assert.ok(a.ticks[i] > a.ticks[i - 1], "ascending");
    assert.ok(Date.now() - t0 < 50);
  }
  assert.equal(MAX_TICKS, 32);
  const doc = new Doc();
  doc.defaultView = { devicePixelRatio: 1, getComputedStyle: () => ({ getPropertyValue: () => "" }) };
  for (const values of [
    [1e17, 1e17 + 8, 1e17 + 16],
    [1.7e18, 1.7e18 + 100, 1.7e18 + 300],
  ]) {
    const spec = { labels: ["a", "b", "c"], series: [{ name: "ns", values }] };
    const t0 = Date.now();
    for (const type of ["line", "bar"]) {
      const svg = I.svg(I.check({ ...spec, type }), 640, 200);
      const grid = (svg.match(/shape-rendering="crispEdges"/g) ?? []).length;
      assert.ok(grid >= 1 && grid <= MAX_TICKS, `${type}: ${grid} gridlines`);
    }
    const calls = [];
    const ctx = new Proxy({}, { get: (t, k) => (k in t ? t[k] : (...a) => calls.push([k, ...a])), set: (t, k, v) => ((t[k] = v), true) });
    I.drawCanvas(ctx, I.check({ ...spec, type: "line", renderer: "canvas" }), 640, 200, { text: "a", "text-2": "b", rule: "c", ground: "d" });
    assert.ok(calls.filter((c) => c[0] === "stroke").length <= MAX_TICKS + 4, "the canvas strokes a bounded grid");
    charts.line(doc.createElement("div"), spec);
    assert.equal(charts.readout(spec).items[0].value, charts.format(values[2]));
    assert.ok(Date.now() - t0 < 500, "drawn promptly");
  }
});

test("gridline labels keep the step's decimals: a 2.5 step reads 2.5 and 7.5, never 3 and 8", () => {
  // The step decides the decimals: 2.5 needs one, 0.25 two, whole steps none.
  for (const [lo, hi, decimals, step] of [
    [0, 10, 1, 2.5],
    [0, 1, 2, 0.25],
    [0, 100, 0, 25],
    [0, 20, 0, 5],
    [0, 8, 0, 2],
    [0, 2, 1, 0.5],
    [0, 0.1, 3, 0.025],
  ]) {
    const a = I.ticks(lo, hi);
    assert.ok(Math.abs(a.ticks[1] - a.ticks[0] - step) < 1e-12, `${lo}..${hi}: step ${a.ticks[1] - a.ticks[0]}`);
    assert.equal(a.decimals, decimals, `${lo}..${hi}: decimals`);
    // Every gridline's label reads back as the gridline's own value.
    for (const t of a.ticks) assert.equal(Number(charts.format(t, a.decimals).replace("\u2212", "-").replace(/,/g, "")), Number(t.toFixed(a.decimals)));
  }
  // Values that are not all whole, the largest 10: gridlines at 0, 2.5, 5, 7.5, 10.
  const spec = { labels: ["a", "b"], series: [{ name: "n", values: [10, 4.5] }] };
  const svg = I.svg(I.check({ ...spec, type: "bar" }), 640, 200);
  const texts = [...svg.matchAll(/text-anchor="end"[^>]*>([^<]*)</g)].map((m) => m[1]);
  assert.deepEqual(texts, ["0.0", "2.5", "5.0", "7.5", "10.0"]);
  const calls = [];
  const ctx = new Proxy({}, { get: (t, k) => (k in t ? t[k] : (...a) => calls.push([k, ...a])), set: (t, k, v) => ((t[k] = v), true) });
  I.drawCanvas(ctx, I.check({ ...spec, type: "bar", renderer: "canvas" }), 640, 200, { text: "a", "text-2": "b", rule: "c", ground: "d" });
  const drawn = calls.filter((c) => c[0] === "fillText").map((c) => c[1]);
  for (const s of ["2.5", "7.5"]) assert.ok(drawn.includes(s), `canvas draws ${s}: ${drawn.join(" ")}`);
  for (const s of ["3", "8"]) assert.ok(!drawn.includes(s), `canvas never draws ${s}`);
});

/** The labels down the axis, as the SVG writes them; the canvas must write the same. */
function axis(type, values, more = {}) {
  const series = (Array.isArray(values[0]) ? values : [values]).map((v, i) => ({ name: `s${i}`, values: v }));
  const spec = { type, labels: series[0].values.map((_, i) => `d${i}`), series, ...more };
  const svg = I.svg(I.check(spec), 640, 200);
  const said = [...svg.matchAll(/text-anchor="end"[^>]*>([^<]*)</g)].map((m) => m[1]);
  const drawn = [];
  const ctx = new Proxy({}, { get: (t, k) => (k in t ? t[k] : (...a) => k === "fillText" && t.textAlign === "right" && drawn.push(a[0])), set: (t, k, v) => ((t[k] = v), true) });
  I.drawCanvas(ctx, I.check({ ...spec, renderer: "canvas" }), 640, 200, { text: "a", "text-2": "b", rule: "c", ground: "d" });
  assert.deepEqual(drawn, said, `${type} ${JSON.stringify(values)}: the canvas draws the SVG's gridlines`);
  return said;
}

test("whole-number counts get whole-number gridlines: never 16.25 downloads", () => {
  // The reported chart, mounted as a Page mounts it.
  const doc = new Doc();
  doc.defaultView = { devicePixelRatio: 1, getComputedStyle: () => ({ getPropertyValue: () => "" }) };
  const el = doc.createElement("div");
  charts.line(el, { labels: ["25 Dec", "26 Dec"], series: [{ name: "Unique downloads", values: [16, 17] }], decimals: 0 });
  const mounted = [...el.children[1].innerHTML.matchAll(/text-anchor="end"[^>]*>([^<]*)</g)].map((m) => m[1]);
  assert.deepEqual(mounted, ["16", "17"]);

  for (const [type, values, want] of [
    ["line", [16, 17], ["16", "17"]],
    ["line", [16, 18], ["16", "17", "18"]],
    ["line", [16, null, 17], ["16", "17"]],
    ["line", [-17, -16], ["−17", "−16"]],
    ["line", [16, 26], ["15", "20", "25", "30"]],
    ["bar", [10, 4], ["0", "5", "10"]],
    ["bar", [9, 4], ["0", "5", "10"]],
    ["bar", [0, 1], ["0", "1"]],
    ["bar", [1, 1], ["0", "1"]],
    ["bar", [0, 0], ["0", "1"]],
    ["bar", [-1, 1], ["−1", "0", "1"]],
    ["stacked-bar", [[1, 0], [0, 1]], ["0", "1"]],
    ["stacked-bar", [[1, 2], [1, 0]], ["0", "1", "2"]],
    ["line", [null, null], ["0", "1"]],
    // From 100 up a 2.5 step is whole already: 25.
    ["bar", [100, 40], ["0", "25", "50", "75", "100"]],
  ]) {
    assert.deepEqual(axis(type, values), want, `${type} ${JSON.stringify(values)}, inferred`);
    assert.deepEqual(axis(type, values, { decimals: 0 }), want, `${type} ${JSON.stringify(values)}, decimals: 0`);
  }
  // Asked for with `decimals: 0`, whatever the values.
  assert.deepEqual(axis("line", [16.2, 16.8], { decimals: 0 }), ["16", "17"]);
});

test("fractional gridlines stay where the values or the decimals asked for are fractional", () => {
  assert.deepEqual(axis("line", [16, 17], { decimals: 2 }), ["16.00", "16.25", "16.50", "16.75", "17.00"]);
  assert.deepEqual(axis("line", [1, 2], { decimals: 1 }), ["1.00", "1.25", "1.50", "1.75", "2.00"]);
  assert.deepEqual(axis("bar", [10, 4.5]), ["0.0", "2.5", "5.0", "7.5", "10.0"]);
  assert.deepEqual(axis("line", [0.1, 0.9]), ["0.0", "0.2", "0.4", "0.6", "0.8", "1.0"]);
  assert.deepEqual(axis("line", [[16, 17], [16, 16.5]]), ["16.00", "16.25", "16.50", "16.75", "17.00"], "one fractional value in any series");
});

test("whole ticks, at any size: whole, ascending, around the values, at most 32", () => {
  const ranges = [[1e15 + 1, 1e15 + 2], [1e17, 1e17 + 16], [-1e15 - 2, -1e15 - 1], [1.5e12, 1.5e12 + 1], [0, Number.MAX_SAFE_INTEGER], [16.2, 16.8], [0, 1e-9]];
  for (let span = 1; span <= 1200; span++) ranges.push([0, span], [16, 16 + span], [-7, span - 7]);
  for (const [lo, hi] of ranges) {
    const a = I.ticks(lo, hi, true);
    const say = `${lo}..${hi}: ${a.ticks.join(" ")}`;
    assert.ok(a.ticks.length >= 2 && a.ticks.length <= MAX_TICKS, say);
    assert.ok(a.ticks.every(Number.isInteger), say);
    assert.ok(a.ticks.every((t, i) => i === 0 || t > a.ticks[i - 1]), say);
    assert.ok(a.lo <= lo && a.hi >= hi && a.hi > a.lo, say);
    assert.equal(a.decimals, 0, say);
  }
});

/** What a canvas is asked to draw: each path, box, tint, dot and ring, with the dash it is drawn in. */
function canvasOf(spec, w = 640, h = 200) {
  const out = { paths: [], hollow: [], filled: [], washed: [], dots: [] };
  let pts = [];
  let arc = null;
  let dash = "";
  const ctx = new Proxy(
    {
      setLineDash: (d) => (dash = d.join(" ")),
      globalAlpha: 1,
      beginPath: () => ((pts = []), (arc = null)),
      moveTo: (x, y) => pts.push([x, y]),
      lineTo: (x, y) => pts.push([x, y]),
      stroke: () => (arc ? out.dots.push({ ...arc, ring: ctx.lineWidth, dash, tone: ctx.strokeStyle }) : pts.length && out.paths.push({ pts, dash, width: ctx.lineWidth })),
      fill: () => arc && out.dots.push({ ...arc, tone: ctx.fillStyle }),
      strokeRect: (...box) => out.hollow.push({ box, dash, tone: ctx.strokeStyle, alpha: ctx.globalAlpha }),
      fillRect: (...box) => (ctx.globalAlpha === 1 ? out.filled : out.washed).push({ box, tone: ctx.fillStyle, alpha: ctx.globalAlpha }),
      arc: (x, y, r) => (arc = { x, y, r }),
    },
    { get: (t, k) => (k in t ? t[k] : () => {}), set: (t, k, v) => ((t[k] = v), true) },
  );
  I.drawCanvas(ctx, I.check({ ...spec, renderer: "canvas" }), w, h, { text: "text", "text-2": "text-2", rule: "rule", ground: "ground" });
  // Lines 1px wide are the axis and the readout's guide.
  return { ...out, paths: out.paths.filter((p) => p.width > 1) };
}
const near = (a, b, say) => assert.ok(Math.abs(a - b) < 0.06, `${say}: ${a} and ${b}`);
/** The data marks as laid out, held to be the same in the SVG and on the canvas. */
function marks(spec, w = 640, h = 200) {
  const n = I.check(spec);
  const { prims, xs, plot } = I.layout(n, w, h);
  const paths = prims.filter((p) => p.k === "path");
  const rects = prims.filter((p) => p.k === "rect");
  const dots = prims.filter((p) => p.k === "dot");
  const svg = I.svg(n, w, h);
  const canvas = canvasOf(spec, w, h);
  const inSvg = [...svg.matchAll(/<path d="M([^"]*)"[^>]*?(?: stroke-dasharray="([^"]*)")?\/>/g)].map((m) => ({ pts: m[1].split("L").map((p) => p.split(" ").map(Number)), dash: m[2] ?? "" }));
  for (const drawn of [inSvg, canvas.paths]) {
    assert.deepEqual(drawn.map((p) => p.dash), paths.map((p) => p.dash), "the same dashes");
    drawn.forEach((p, i) => {
      assert.equal(p.pts.length, paths[i].pts.length);
      p.pts.forEach(([x, y], j) => (near(x, paths[i].pts[j][0], "x"), near(y, paths[i].pts[j][1], "y")));
    });
  }
  const attrs = (tag) => [...svg.matchAll(new RegExp(`<${tag} ([^>]*)/>`, "g"))].map((m) => Object.fromEntries([...m[1].matchAll(/([\w-]+)="([^"]*)"/g)].map((a) => [a[1], a[2]])));
  const tone = (v) => v.replace(/^var\(--u-(.*)\)$/, "$1");
  const edge = (r) => `${r.tone} edge ${r.dash || "whole"}`;
  const hollow = rects.filter((r) => r.hollow);
  const boxes = attrs("rect");
  assert.equal(boxes.length, rects.length);
  assert.deepEqual(boxes.filter((b) => b.stroke).map((b) => edge({ tone: tone(b.stroke), dash: b["stroke-dasharray"] })), hollow.map(edge), "the same edges");
  assert.deepEqual(canvas.hollow.map(edge), hollow.map(edge), "the same edges on the canvas");
  assert.ok(canvas.hollow.every((b) => b.alpha === 1), "an edge is never faded");
  const washed = hollow.filter((r) => r.wash).map((r) => `${r.tone} 0.3`);
  assert.deepEqual(boxes.filter((b) => b["fill-opacity"]).map((b) => `${tone(b.fill)} ${b["fill-opacity"]}`), washed, "the same tints");
  assert.deepEqual(canvas.washed.map((b) => `${b.tone} ${b.alpha}`), washed, "the same tints on the canvas");
  assert.equal(boxes.filter((b) => b.fill === "none").length, hollow.length - washed.length);
  assert.equal(canvas.filled.length, rects.length - hollow.length);
  const round = (d) => `${d.tone} r ${d.r} ring ${d.ring ?? "none"}`;
  const circles = attrs("circle").map((c) => ({ x: +c.cx, y: +c.cy, r: +c.r, ring: c.stroke && +c["stroke-width"], tone: tone(c.stroke ?? c.fill), fill: c.fill }));
  for (const drawn of [circles, canvas.dots]) {
    assert.deepEqual(drawn.map(round), dots.map(round), "the same dots and rings");
    drawn.forEach((d, i) => (near(d.x, dots[i].x, "x"), near(d.y, dots[i].y, "y")));
  }
  assert.ok(circles.every((c) => !c.ring || c.fill === "none") && canvas.dots.every((d) => !d.ring || d.dash === ""), "a ring is open, its line whole");
  // A line into a ring stops short of its point: the point is the nearest one.
  const at = (p) => p.pts.map(([x]) => xs.reduce((b, v, j) => (Math.abs(v - x) < Math.abs(xs[b] - x) ? j : b), 0));
  return { paths: paths.map((p) => ({ at: at(p), dash: p.dash, tone: p.tone })), rects, dots: dots.map((d) => ({ ...d, at: xs.indexOf(d.x) })), plot, xs, all: paths };
}
const one = (type, values, more = {}) => ({ type, labels: values.map((_, i) => `d${i}`), series: [{ name: "n", values }], ...more });

test("`from` and `partialFrom`: a number, and the index of a label; left out, a chart is as it was", () => {
  const spec = one("line", [5, 6, 7]);
  for (const from of ["0", NaN, Infinity, -Infinity, true, [0], {}]) assert.throws(() => I.check({ ...spec, from }), /^Error: pill\.charts: `from` is a number/, String(from));
  for (const partialFrom of ["2", NaN, Infinity, -1, 1.5, 3, 99, true, [2]]) assert.throws(() => I.check({ ...spec, partialFrom }), /^Error: pill\.charts: `partialFrom` is the index.*3 labels/, String(partialFrom));
  for (const partialFrom of [0, 1]) assert.throws(() => I.check({ type: "line", labels: [], series: [{ name: "n", values: [] }], partialFrom }), /0 labels/);
  for (const from of [0, -3, 4.5, null, undefined]) assert.equal(I.check({ ...spec, from }).from, from ?? null);
  for (const partialFrom of [0, 2, null, undefined]) assert.equal(I.check({ ...spec, partialFrom }).partialFrom, partialFrom ?? null);
  // Every call of the Page's checks them too, an update among them.
  assert.throws(() => charts.readout({ ...spec, from: "0" }), /`from`/);
  const doc = new Doc();
  doc.defaultView = { devicePixelRatio: 1, getComputedStyle: () => ({ getPropertyValue: () => "" }) };
  const h = charts.line(doc.createElement("div"), { ...spec, from: 0, partialFrom: 2 });
  assert.throws(() => h.update({ ...spec, labels: ["a"], series: [{ name: "n", values: [1] }], partialFrom: 2 }), /`partialFrom`/);
  for (const type of ["line", "bar", "stacked-bar", "sparkline"]) assert.equal(I.svg(I.check({ ...spec, type, from: null, partialFrom: null })), I.svg(I.check({ ...spec, type })), type);
});

test("`from`: the axis reaches it, on every kind of chart", () => {
  for (const [type, values, from, want] of [
    ["line", [5, 6, 7], 0, ["0", "2", "4", "6", "8"]],
    ["line", [-3, -2], 0, ["−3", "−2", "−1", "0"]],
    ["line", [5, 6, 7], 6, ["5", "6", "7"]],
    ["line", [5, 6, 7], 10, ["4", "6", "8", "10"]],
    ["line", [0, 0, 0], 0, ["0", "1"]],
    ["line", [4, 4], 4, ["4", "5"]],
    ["line", [4, 4], 0, ["0", "1", "2", "3", "4"]],
    ["line", [null, null], 0, ["0", "1"]],
    ["line", [null, null], 7, ["7", "8"]],
    ["bar", [5, 6], 0, ["0", "2", "4", "6"]],
    ["bar", [1, 2], -2, ["−2", "−1", "0", "1", "2"]],
    ["bar", [0, 0], 0, ["0", "1"]],
    ["stacked-bar", [[1, 2], [1, 0]], 4, ["0", "1", "2", "3", "4"]],
    // Nothing yet on any bar: from the baseline up, stacked as beside one another.
    ...["bar", "stacked-bar"].flatMap((type) => [
      [type, [[null, null], [null, null]], 5, ["5", "6"]],
      [type, [[null, null], [null, null]], -5, ["−5", "−4"]],
      [type, [[null, null], [null, null]], 0, ["0", "1"]],
      [type, [[null, null], [null, null]], undefined, ["0", "1"]],
      [type, [[null, 2], [null, null]], 5, ["0", "2", "4", "6"]],
      [type, [[null, 0], [null, null]], undefined, ["0", "1"]],
    ]),
  ])
    for (const decimals of [undefined, 0]) assert.deepEqual(axis(type, values, { from, decimals }), want, `${type} ${JSON.stringify(values)} from ${from}, decimals ${decimals}`);
  // A `from` that is not whole lets the gridlines be, unless whole ones are asked for.
  assert.deepEqual(axis("line", [1, 2], { from: 0.5 }), ["0.5", "1.0", "1.5", "2.0"]);
  assert.deepEqual(axis("line", [1, 2], { from: 0.5, decimals: 0 }), ["0", "1", "2"]);

  // A sparkline of 5, 6, 7: from its floor to its top without `from`; on zero, near the top, with it.
  const ys = (more) => {
    const { all, plot } = marks(one("sparkline", [5, 6, 7], more), 120, 32);
    return all[0].pts.map(([, y]) => (plot.y + plot.h - y) / plot.h);
  };
  const close = (got, want) => got.forEach((v, i) => assert.ok(Math.abs(v - want[i]) < 1e-9, `${got} is not ${want}`));
  close(ys({}), [0, 0.5, 1]);
  close(ys({ from: 0 }), [5 / 7, 6 / 7, 1]);
  const { all, plot } = marks(one("sparkline", [0, 0, 0], { from: 0 }), 120, 32);
  assert.ok(all[0].pts.every(([, y]) => y === plot.y + plot.h), "nothing yet lies on the floor");
  // A series with no last value is still named inside the plot.
  for (const type of ["bar", "stacked-bar"])
    for (const from of [-5, 5]) {
      const n = I.check({ type, labels: ["a"], series: [{ name: "A", values: [null] }, { name: "B", values: [null] }], from });
      const l = I.layout(n, 640, 200);
      for (const p of l.prims.filter((p) => p.label)) assert.ok(p.y >= l.plot.y && p.y <= l.plot.y + l.plot.h + 12, `${type} from ${from}: ${p.y}`);
    }
});

test("`decimals: 0`: whole gridlines at every small range", () => {
  const ten = ["0", "5", "10"];
  for (const [values, want] of [
    [[0, 0, 0], ["0", "1"]],
    [[0, 1], ["0", "1"]],
    [[0, 2], ["0", "1", "2"]],
    [[0, 3], ["0", "1", "2", "3"]],
    [[0, 5], ["0", "2", "4", "6"]],
    [[0, 9], ten],
    [[0, 10], ten],
    [[0, 25], ["0", "10", "20", "30"]],
    [[0, 100], ["0", "25", "50", "75", "100"]],
    [[-3, 0], ["−3", "−2", "−1", "0"]],
  ])
    for (const more of [{}, { from: 0 }]) assert.deepEqual(axis("line", values, { decimals: 0, ...more }), want, JSON.stringify(values));
  // Where no round step fits, the two ends are whole too.
  for (const [lo, hi, a, b] of [[16.5, 16.5, 16, 17], [3, 3, 3, 4], [-4, -4, -4, -3]]) {
    const t = I.ticks(lo, hi, true);
    assert.deepEqual([t.lo, t.hi, t.ticks, t.decimals], [a, b, [a, b], 0]);
  }
  assert.deepEqual(I.ticks(16.5, 16.5).ticks, [16.5, 17.5], "not asked for: as it was");
});

test("`partialFrom`, a line: dashed from the last finished point on, never over a gap, in the SVG and on the canvas", () => {
  const lines = (values, partialFrom, type = "line") => {
    const m = marks(one(type, values, { partialFrom }));
    return [...m.paths.map((p) => `${p.dash ? "dashed" : "solid"} ${p.at.join("-")}`), ...m.dots.map((d) => `${d.ring ? "ring" : "dot"} ${d.at}`)];
  };
  // `rings`: the open ring each stretch in progress ends in; a sparkline draws one only where no line leads to it.
  for (const [values, partialFrom, want, rings, alone = []] of [
    [[1, 2, 3, 4], 3, ["solid 0-1-2", "dashed 2-3"], ["ring 3"]],
    [[1, 2, 3, 4], 2, ["solid 0-1", "dashed 1-2-3"], ["ring 3"]],
    [[1, 2, 3, 4], 1, ["dashed 0-1-2-3"], ["ring 3"]], // one finished point: where the dashes start
    [[1, 2, 3, 4], 0, ["dashed 0-1-2-3"], ["ring 3"]],
    [[1, 2, null, 4], 3, ["solid 0-1"], ["ring 3"], ["ring 3"]], // a gap before it is not bridged
    [[1, 2, 3, null], 3, ["solid 0-1-2"], []], // nothing yet today
    [[1, 2, 3, null, 5, 6], 2, ["solid 0-1", "dashed 1-2", "dashed 4-5"], ["ring 2", "ring 5"]],
    [[1, null, 3, 4], 3, ["dashed 2-3"], ["dot 0", "ring 3"], ["dot 0"]],
    [[7], 0, [], ["ring 0"], ["ring 0"]],
    [[null, null], 1, [], []],
    [[1, null, 3], undefined, [], ["dot 0", "dot 2"], ["dot 0", "dot 2"]],
  ]) {
    const say = `${JSON.stringify(values)} from ${partialFrom}`;
    assert.deepEqual(lines(values, partialFrom), [...want, ...rings], say);
    assert.deepEqual(lines(values, partialFrom, "sparkline"), [...want, ...alone], `${say}, sparkline`);
  }
  // Three series: each in its own tone, its stretch in progress in a dash no other stretch on the chart has.
  const spec = { type: "line", labels, series: ["A", "B", "C"].map((name, i) => ({ name, values: [1 + i, 2 + i, 3 + i, 4 + i] })), partialFrom: 3 };
  const { paths } = marks(spec);
  assert.deepEqual(paths.map((p) => p.at.join("-")), ["0-1-2", "2-3", "0-1-2", "2-3", "0-1-2", "2-3"]);
  assert.deepEqual(paths.filter((_, i) => i % 2 === 0).map((p) => p.dash), ["", "6 4", "2 3"], "finished: as ever");
  assert.equal(new Set(paths.map((p) => p.dash)).size, 6);
  for (let i = 0; i < 6; i += 2) assert.equal(paths[i].tone, paths[i + 1].tone);
  assert.ok(!/#[0-9a-f]{3,8}\b|opacity/i.test(I.svg(I.check(spec))), "no colour, no fading");
});

test("`partialFrom`, a line: its last stretch stops at the outer edge of an open ring on the point itself", () => {
  const ring = (values, more = {}, w = 640) => {
    const m = marks(one("line", values, { partialFrom: values.length - 1, ...more }), w);
    return { ...m, ring: m.dots.at(-1), dashed: m.all.filter((p) => p.dash) };
  };
  for (const values of [[5, 6, 7, 2], [5, 6, 2, 7], [4, 4, 4, 4]]) {
    const { ring: o, dashed, plot, xs } = ring(values, { from: 0 });
    assert.deepEqual([o.r, o.ring, o.at], [2.5, 1.5, 3]);
    const [a, b] = dashed[0].pts;
    assert.ok(Math.abs(Math.hypot(b[0] - o.x, b[1] - o.y) - 3.25) < 1e-9, "the line stops at the ring's outer edge");
    assert.ok(Math.abs((b[0] - a[0]) * (o.y - a[1]) - (b[1] - a[1]) * (o.x - a[0])) < 1e-6 && b[0] < o.x, "on its way to the point");
    assert.equal(o.x, xs[3]);
    assert.ok(o.y >= plot.y && o.y <= plot.y + plot.h);
  }
  // Points closer together than the ring is wide (a year of days): none is drawn inside it, and it still stands on
  // today. Where the whole stretch in progress is inside, the finished line is the one that stops at the edge.
  const year = Array.from({ length: 365 }, () => 4);
  for (const [partialFrom, dashes] of [[364, 0], [350, 1]]) {
    const { ring: o, all, paths } = ring(year, { partialFrom }, 344);
    assert.equal(o.at, 364);
    assert.deepEqual(paths.map((p) => !!p.dash), dashes ? [false, true] : [false]);
    const gaps = all.flatMap((p) => p.pts).map(([x, y]) => Math.hypot(x - o.x, y - o.y));
    assert.ok(Math.abs(Math.min(...gaps) - 3.25) < 1e-9, `${partialFrom}: ${Math.min(...gaps)}`);
  }
  // Alone on a sparkline it is as wide as the dot of a finished point; a joined one is drawn to the point itself.
  const [lone] = marks(one("sparkline", [5, 6, null, 3], { partialFrom: 3 }), 120, 32).dots;
  assert.deepEqual([lone.r, lone.ring], [1.5, 1]);
  const joined = marks(one("sparkline", [5, 6, 7, 3], { partialFrom: 3 }), 120, 32);
  assert.equal(joined.all.at(-1).pts.at(-1)[0], joined.xs[3]);

  // The names beside the plot stand 2px further out where there is a ring, and keep their room.
  const names = (more) => {
    const l = I.layout(I.check({ type: "line", labels, series: [{ name: "Search", values: [1, 2, 3, 4] }, { name: "Direct", values: [2, 3, 4, 5] }], ...more }), 640, 200);
    const [name] = l.prims.filter((p) => p.label);
    return [name.x - l.plot.x - l.plot.w, 640 - name.x];
  };
  const [gap, room] = names({});
  assert.equal(gap, 6);
  assert.deepEqual(names({ partialFrom: 3 }), [8, room]);
  for (const type of ["bar", "stacked-bar"]) assert.deepEqual(names({ type, partialFrom: 3 }), [6, room], type);
  const gone = [{ name: "Search", values: [1, 2, 3, null] }, { name: "Direct", values: [2, 3, 4, null] }];
  assert.deepEqual(names({ series: gone, partialFrom: 3 }), [6, room], "nothing yet today: no ring");
});

test("`partialFrom`, bars: tinted with a dashed edge from it on, in the SVG and on the canvas", () => {
  const abc = [{ name: "A", values: [1, 2, 3, 4] }, { name: "B", values: [2, 1, 2, 1] }, { name: "C", values: [1, 1, 1, 1] }];
  /** Each series' bars, in order of day: its fill and its edge. */
  const looks = (type, more) => {
    const { rects, xs } = marks({ type, labels, series: abc, ...more });
    assert.equal(rects.length, 12);
    const day = (r) => xs.reduce((b, x, j) => (Math.abs(x - r.x - r.w / 2) < Math.abs(xs[b] - r.x - r.w / 2) ? j : b), 0);
    const order = type === "bar" ? rects : abc.flatMap((_, si) => rects.filter((_, i) => i % 3 === si));
    assert.deepEqual(order.map(day), [0, 1, 2, 3, 0, 1, 2, 3, 0, 1, 2, 3]);
    return [0, 4, 8].map((i) => order.slice(i, i + 4).map((r) => (r.hollow ? `${r.wash ? "tint" : "none"}, ${r.dash || "whole"}` : "full")));
  };
  for (const type of ["bar", "stacked-bar"]) {
    const two = ["full", "full", "tint, 3 2", "tint, 3 2"];
    assert.deepEqual(looks(type, { partialFrom: 2 }), [two, two, ["none, whole", "none, whole", "none, 3 2", "none, 3 2"]], type);
    // No period in progress: the third series keeps its dashed edge, as ever.
    for (const partialFrom of [undefined, null]) assert.deepEqual(looks(type, { partialFrom }), [Array(4).fill("full"), Array(4).fill("full"), Array(4).fill("none, 3 2")], type);
  }
  // A zero so far today is a line on the baseline.
  const { rects, plot } = marks({ type: "bar", labels, series: [{ name: "A", values: [1, 2, 3, 0] }], partialFrom: 3 });
  assert.deepEqual([rects[3].h, rects[3].y, rects[3].wash], [1, plot.y + plot.h, true]);
});

test("`partialFrom`: each series is said once at every point, the join and today among them", () => {
  const spec = { labels, series: [{ name: "Downloads", values: [5, 6, 7, 3] }, { name: "Visits", values: [9, 8, 9, 4] }], from: 0, decimals: 0, partialFrom: 3 };
  for (const type of ["line", "bar", "stacked-bar"])
    for (let i = 0; i < 4; i++) {
      const r = charts.readout({ ...spec, type }, i);
      assert.deepEqual(r, { label: labels[i], items: spec.series.map((s) => ({ name: s.name, value: String(s.values[i]) })) });
      assert.deepEqual(r, charts.readout({ ...spec, type, partialFrom: undefined }, i));
    }
  const doc = new Doc();
  doc.defaultView = { devicePixelRatio: 1, getComputedStyle: () => ({ getPropertyValue: () => "" }) };
  const el = doc.createElement("div");
  const h = charts.line(el, spec);
  assert.equal(el.children[0].textContent, "ThuDownloads 3Visits 4");
  h.select(2);
  assert.equal(el.children[0].textContent, "WedDownloads 7Visits 9");
  assert.match(el.children[1].getAttribute("aria-label"), /^Line chart\. Thu: Downloads 3, Visits 4$/);
});

test("a label at either end of the axis is whole: it moves in from the picture's edge, and a neighbour it meets stands aside", () => {
  const wide = (p) => p.text.length * 6.6;
  const cats = (spec, w) => {
    const n = I.check(spec);
    const { prims, plot } = I.layout(n, w, 200);
    return prims.filter((p) => p.k === "text" && p.anchor === "middle" && p.y > plot.y + plot.h);
  };
  const whole = (list, w, say) => {
    for (const p of list) assert.ok(p.x - wide(p) / 2 >= -0.01 && p.x + wide(p) / 2 <= w + 0.01, `${say}: "${p.text}" at ${p.x} in ${w}`);
    for (let i = 1; i < list.length; i++) assert.ok(list[i].x - wide(list[i]) / 2 >= list[i - 1].x + wide(list[i - 1]) / 2, `${say}: "${list[i - 1].text}" runs into "${list[i].text}"`);
  };
  const line = (labels, more = {}) => ({ type: "line", labels, series: [{ name: "Score", values: labels.map((_, i) => i) }], ...more });
  const runs = ["Run 1", "Run 2", "Run 3", "Run 4", "Run 5", "Run 6"];
  for (const renderer of ["svg", "canvas"]) {
    const got = cats(line(runs, { renderer }), 640);
    assert.deepEqual(got.map((p) => p.text), runs, "none is dropped where all fit");
    whole(got, 640, renderer);
  }
  // Labels in the middle stay under their points.
  const { xs } = I.layout(I.check(line(runs)), 640, 200);
  assert.deepEqual(cats(line(runs), 640).slice(1, -1).map((p) => p.x), xs.slice(1, -1));
  // Dates, 66px each and 80px apart: the ends move in over their neighbours, which go; the ends themselves stay.
  const days = ["2026-12-01", "2026-12-02", "2026-12-03", "2026-12-04", "2026-12-05"];
  const tight = cats(line(days), 344);
  whole(tight, 344, "days");
  assert.deepEqual(tight.map((p) => p.text), [days[0], days[2], days[4]]);
  // Said in the drawing as it is laid out.
  assert.match(I.svg(I.check(line(runs)), 640, 200), /<text x="623\.5" [^>]*text-anchor="middle">Run 6</);
});

test("words the mono face lacks are given their own width, and long ones never run into one another (#59099 m8)", () => {
  // As a browser draws 11px: 6.6 a letter, 11 a Chinese, Japanese or Korean one.
  const wide = (t) => [...t].reduce((n, c) => n + (/[\u2E80-\uA4CF\uAC00-\uD7A3]/u.test(c) ? 11 : 6.6), 0);
  const cats = (labels, w, type = "line") => {
    const { prims, plot } = I.layout(I.check({ type, labels, series: [{ name: "n", values: labels.map((_, i) => i) }] }), w, 200);
    return prims.filter((p) => p.k === "text" && p.anchor === "middle" && p.y > plot.y + plot.h);
  };
  const clear = (list, w, say) => {
    list.forEach((p, i) => {
      const half = wide(p.text) / 2;
      assert.ok(p.x - half >= -0.01 && p.x + half <= w + 0.01, `${say}: "${p.text}" whole`);
      if (i) assert.ok(p.x - half - list[i - 1].x - wide(list[i - 1].text) / 2 >= 7.9, `${say}: "${list[i - 1].text}" clear of "${p.text}"`);
    });
  };
  const SETS = {
    japanese: ["十二月一日", "十二月二日", "十二月三日", "十二月四日", "十二月五日", "十二月六日"],
    korean: ["서울특별시", "부산광역시", "대구광역시", "인천광역시"],
    long: ["Search engines", "Newsletter issue", "Conference talks", "Partner referrals", "Podcast adverts", "Documentation", "Product Hunt", "Hacker News"],
    one: ["Mon", "Tue", "A very long label in the middle", "Thu", "Fri", "Sat"],
    longest: ["a".repeat(60), "b".repeat(60), "c".repeat(60)],
    pair: ["The first of the two", "The second of the two"],
    many: Array.from({ length: 400 }, (_, i) => `2026-12-01 ${i}`),
  };
  for (const type of ["line", "bar"]) for (const w of [160, 344, 640, 1100]) for (const [name, labels] of Object.entries(SETS)) {
    const got = cats(labels, w, type);
    clear(got, w, `${name}, ${type}, ${w}`);
    // The narrowest picture has room for one.
    assert.ok(got.length >= (w === 160 ? 1 : 2), `${name}, ${type}, ${w}: ${got.length} drawn`);
  }
  // Nothing is dropped or cut that fits.
  assert.deepEqual(cats(SETS.japanese, 640).map((p) => p.text), SETS.japanese);
  assert.deepEqual(cats(SETS.long, 1100).map((p) => p.text), SETS.long);
  // Cut only where two would not fit side by side; the readout still says it whole.
  assert.ok(cats(SETS.longest, 344).every((p) => /^\w+…$/.test(p.text)));
  assert.equal(charts.readout({ labels: SETS.longest, series: [{ name: "n", values: [1, 2, 3] }] }).label, SETS.longest[2]);
  // An accent laid over a letter and an emoji of several parts are each one: neither pushes its neighbours out.
  assert.deepEqual(cats(["e\u0301".repeat(6), "b", "c", "d", "e"], 344)[0].text, "e\u0301".repeat(6));
  assert.equal(cats(["\u{1F468}\u200D\u{1F469}\u200D\u{1F467}", "b"], 160)[0].text, "\u{1F468}\u200D\u{1F469}\u200D\u{1F467}");
  // A flag is one letter of two code points: cut, it is there whole or not at all (#67664 Minor 1).
  const flags = "\u{1F1EF}\u{1F1F5}".repeat(15);
  for (let w = 160; w < 200; w += 3) for (const p of cats([flags, flags, flags], w)) assert.equal((p.text.match(/[\u{1F1E6}-\u{1F1FF}]/gu) ?? []).length % 2, 0, `${w}: ${p.text}`);
  // The names at the end of the plot are given their room too.
  const { plot } = I.layout(I.check({ type: "line", labels: ["a", "b"], series: [{ name: "売上高合計", values: [1, 2] }, { name: "費用", values: [2, 1] }] }), 640, 200);
  assert.ok(640 - plot.x - plot.w >= 55 + 6);
});

test("a long table under a finger: its rows grow once one holds a control, keep it, and the row at the top stays there", () => {
  const doc = new Doc();
  const scrolled = [];
  const asked = [];
  let scrollY = 0;
  doc.defaultView = {
    innerHeight: 440,
    // As kit.css says it: 44px, and 52px once [data-held] is on the table.
    getComputedStyle: (e) => ({ getPropertyValue: () => (e.hasAttribute("data-held") ? "52px" : "44px") }),
    addEventListener() {}, removeEventListener() {}, cancelAnimationFrame() {}, requestAnimationFrame: (f) => (f(), 0),
    scrollBy: ({ top, behavior }) => { scrolled.push([top, behavior]); scrollY += top; },
    // As a Page's `scroll-behavior: smooth` leaves it: asked for, not there yet.
    get scrollY() { return scrollY; },
    scrollTo: ({ top }) => asked.push(top),
  };
  const el = doc.createElement("div");
  el.getBoundingClientRect = () => ({ top: -scrollY });
  doc.body.append(el);
  const rows = Array.from({ length: 300 }, (_, i) => ({ w: `Row ${i}` }));
  const render = (row, c) => {
    if (c.key !== "act" || Number(row.w.slice(4)) < 100) return row[c.key];
    const b = doc.createElement("button");
    b.className = "u-btn";
    b.nodeType = 1; // the table draws a cell's own node only if it says it is one
    return b;
  };
  const heights = () => [...new Set(el.children[1].children.map((r) => r.style.height))];
  const t = ui.virtualTable(el, { columns: [{ key: "w", label: "What" }, { key: "act", label: "Next" }], rows, render });
  assert.deepEqual(heights(), ["44px"], "no control drawn yet");
  assert.equal(el.hasAttribute("data-held"), false);
  scrollY = 44 * 100;
  t.update(rows);
  assert.deepEqual(heights(), ["52px"], "every row, once one holds a button");
  assert.deepEqual(scrolled, [[100 * 8, "instant"]], "row 100 is still at the top, at once whatever the Page's scroll-behavior");
  assert.deepEqual(asked, [], "nobody asked for a row");
  assert.equal(el.children[1].style.height, `${300 * 52}px`);
  assert.ok(t.range()[0] <= 100 && t.range()[1] > 100);
  scrollY = 0;
  t.update(rows);
  assert.deepEqual(heights(), ["52px"], "and kept, where none does");
  t.destroy();
  assert.equal(el.hasAttribute("data-held"), false);

  // On its way to row 200 when the rows grow: set off again, to where that row is now (#59099 m1).
  const way = () => {
    scrolled.length = asked.length = scrollY = 0;
    return ui.virtualTable(el, { columns: [{ key: "w", label: "What" }, { key: "act", label: "Next" }], rows, render });
  };
  let v = way();
  v.scrollTo(200);
  assert.deepEqual(asked, [200 * 44]);
  scrollY = 44 * 100;
  v.update(rows);
  assert.deepEqual(asked, [200 * 44, 200 * 52]);
  v.destroy();
  // There already, or arrived: forgotten, so rows that grow later, wherever the page is by then, never pull it back.
  v = way();
  v.scrollTo(0);
  v.scrollTo(20);
  scrollY = 44 * 20;
  v.update(rows);
  scrollY = 44 * 100;
  v.update(rows);
  assert.deepEqual(asked, [0, 20 * 44]);
  v.destroy();

  // Asked for from the Page's own key handler: that same key, on its way up to the window, does not let the row go
  // (#60664 n2). A key of the hand's after it does.
  const heard = new Set();
  const tag = (t, f, o) => `${t} ${!!(o === true || o?.capture)}`;
  doc.defaultView.addEventListener = (t, f, o) => heard.add([tag(t, f, o), f]);
  doc.defaultView.removeEventListener = (t, f, o) => { for (const h of heard) if (h[0] === tag(t, f, o) && h[1] === f) heard.delete(h); };
  const key = (page) => {
    for (const [at, f] of [...heard]) if (at === "keydown true") f();
    page?.();
    for (const [at, f] of [...heard]) if (at === "keydown false") f();
  };
  v = way();
  key(() => v.scrollTo(200));
  scrollY = 44 * 100;
  v.update(rows);
  assert.deepEqual(asked, [200 * 44, 200 * 52]);
  v.destroy();
  assert.equal(heard.size, 0, "nothing left on the window");
  v = way();
  key(() => v.scrollTo(200));
  key();
  scrollY = 44 * 100;
  v.update(rows);
  assert.deepEqual(asked, [200 * 44]);
  v.destroy();

  // The app puts the page back where it was left after the Page asked for a row: the row is let go, and the page stays
  // where it was put as its rows grow (#60664 n4).
  v = way();
  v.scrollTo(200);
  for (const [at, f] of [...heard]) if (at === "pill-restore true") f();
  scrollY = 44 * 100;
  v.update(rows);
  assert.deepEqual([asked, scrolled], [[200 * 44], [[100 * 8, "instant"]]]);
  v.destroy();
  assert.equal(heard.size, 0);
});

test("a long table under a finger: its rows grow once more for a switch, whose track is higher than a button (#59099 m2)", () => {
  const doc = new Doc();
  let scrollY = 0;
  const asked = [];
  doc.defaultView = {
    innerHeight: 440,
    // As kit.css says it.
    getComputedStyle: (e) => ({ getPropertyValue: () => ({ seg: "56px", "": "52px" })[e.getAttribute("data-held")] ?? "44px" }),
    addEventListener() {}, removeEventListener() {}, cancelAnimationFrame() {}, requestAnimationFrame: (f) => (f(), 0),
    scrollBy: ({ top }) => (scrollY += top),
    get scrollY() { return scrollY; },
    scrollTo: ({ top }) => asked.push(top),
  };
  const el = doc.createElement("div");
  el.getBoundingClientRect = () => ({ top: -scrollY });
  doc.body.append(el);
  const rows = Array.from({ length: 300 }, (_, i) => ({ w: i }));
  const render = (row, c) => {
    const cls = c.key !== "act" ? "" : row.w >= 200 ? "u-seg" : row.w >= 100 ? "u-btn" : "";
    if (!cls) return String(row.w);
    const b = doc.createElement("div");
    b.className = cls;
    b.nodeType = 1;
    return b;
  };
  const height = () => [...new Set(el.children[1].children.map((r) => r.style.height))];
  const t = ui.virtualTable(el, { columns: [{ key: "w", label: "What" }, { key: "act", label: "Next" }], rows, render });
  assert.deepEqual([height(), el.getAttribute("data-held")], [["44px"], null]);
  scrollY = 44 * 100;
  t.update(rows);
  assert.deepEqual([height(), el.getAttribute("data-held")], [["52px"], ""]);
  // A row asked for among those that hold a switch: the page is set off again to where it is once they have grown.
  t.scrollTo(250);
  scrollY = 52 * 200;
  t.update(rows);
  assert.deepEqual([height(), el.getAttribute("data-held")], [["56px"], "seg"]);
  assert.deepEqual(asked, [250 * 52, 250 * 56]);
  assert.equal(scrollY, 56 * 200, "the row at the top is still there");
  scrollY = 56 * 100;
  t.update(rows);
  assert.deepEqual(height(), ["56px"], "kept, where only buttons are");
  t.destroy();
  assert.equal(el.hasAttribute("data-held"), false);
});
