// A filled control under the pointer (design/hover-fill.css): its fill steps on and its words stay. No fade of a whole
// control, which took its words under 4.5:1 with it; and what is drawn instead reads in every palette, on every surface a
// control stands on, in every accent. Read from the stylesheets and the palettes: the running app is
// button-hover-ui.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join, relative } from "node:path";
import { SRC, load, random, randomHex } from "./appearance-lib.mjs";

const C = await load("appearance/color.ts");
const P = await load("appearance/palettes.ts");
const S = await load("appearance/sheet.ts");
const { contrast, mix } = C;

const bare = (css) => css.replace(/\/\*[\s\S]*?\*\//g, (m) => m.replace(/[^\n]/g, " "));
const sheets = readdirSync(SRC, { recursive: true, withFileTypes: true })
  .filter((e) => e.isFile() && e.name.endsWith(".css"))
  .map((e) => join(e.parentPath, e.name))
  // A View's own page has its own kit, whose hovers already step.
  .filter((f) => !relative(SRC, f).startsWith("sidebar-pages"));
const unified = bare(readFileSync(join(SRC, "design/unified.css"), "utf8"));
const hover = bare(readFileSync(join(SRC, "design/hover-fill.css"), "utf8"));

// ---- the controls the shared rule reaches, by every name a sheet may call them
const classes = (part) => [...part.replace(/:not\([^)]*\)/g, "").matchAll(/\.([\w-]+)/g)].map((m) => m[1]);
/** Whether an element of these classes is one the shared rule reaches. */
const reached = (c) => {
  const has = (...k) => k.every((x) => c.includes(x));
  return (has("u-btn") && !has("quiet")) || ["btn", "chip", "olk", "phr", "chx", "onb-btn", "onb-chip", "ab-mini"].some((k) => has(k)) || has("ib", "tn") || has("ib", "fil") || has("ab-btn", "inv");
};
/** Names said of any control, which tell none from another. */
const COMMON = new Set("btn u-btn ib tn fil pri chip on ic s one quiet ghost bad add dng inv ab-btn".split(" "));
/** Each other name such a control has in the app's own markup (`btn akv-sz`, `<Btn class="nsto-ask">`), and where. */
const NAMES = new Map();
for (const e of readdirSync(SRC, { recursive: true, withFileTypes: true })) {
  const file = join(e.parentPath, e.name);
  if (!e.isFile() || !e.name.endsWith(".tsx") || relative(SRC, file).startsWith("sidebar-pages")) continue;
  const tsx = readFileSync(file, "utf8").replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");
  const said = [...tsx.matchAll(/<Btn\b[^>]*?\bclass="([^"]+)"/g)].map((m) => `u-btn ${m[1]}`);
  for (const m of tsx.matchAll(/class=\{\[([^\]]*)\]/g)) said.push([...m[1].matchAll(/"([^"]*)"/g)].map((x) => x[1]).join(" "));
  for (const m of tsx.matchAll(/"([^"\n]*)"|`([^`]*)`/g)) said.push(m[1] ?? m[2]);
  for (const s of said) {
    const c = s.split(/\s+/).filter(Boolean);
    if (c.length > 9 || !c.every((x) => /^[a-z][\w-]*$/.test(x)) || !reached(c)) continue;
    for (const k of c) if (!COMMON.has(k)) NAMES.set(k, `${relative(SRC, file)}: ${s}`);
  }
}
// A list's box is a component's (`<SelectIn class="vt-cur">`): the sheets say both (`.vt-cur.sel.pd-sel > select`).
for (const file of sheets) {
  for (const [part] of bare(readFileSync(file, "utf8")).matchAll(/(?:\.[\w-]+)*\.pd-sel(?:\.[\w-]+)*/g)) for (const k of classes(part)) if (!["sel", "pd-sel"].includes(k) && !COMMON.has(k)) NAMES.set(k, `${relative(SRC, file)}: sel ${k}`);
}
/** Each rule of a sheet with the at-rules it stands in. */
function* rules(css) {
  const open = [];
  let said = "";
  for (const ch of css) {
    if (ch === "{") { open.push(said.trim()); said = ""; }
    else if (ch === "}") {
      const sel = open.pop();
      if (sel && !sel.startsWith("@")) yield { sel, body: said, at: open.filter((x) => x.startsWith("@")).join(" ") };
      said = "";
    } else if (ch === ";" && (!open.length || open.at(-1).startsWith("@"))) said = "";
    else said += ch;
  }
}
const each = (sel) => sel.split(/,(?![^(]*\))/).map((s) => s.trim().replace(/\s+/g, " "));
const lastOf = (sel) => sel.split(/[\s>+~]+(?![^(]*\))/).at(-1);
/** The control a selector's last part is, when the shared rule reaches it. */
const control = (part) => {
  const c = classes(part);
  return reached(c) || /(?:^|[^\w-])select(?![\w-])/.test(part) || c.some((k) => NAMES.has(k));
};
const fillOf = (body) => /(?:^|[;\s])background(?:-color)?:\s*([^;]+)/.exec(body)?.[1].trim();
/** Every rule on a control the shared rule reaches: its last part, what it fills it with, whether it is a mark drawn in it. */
function* onControls() {
  for (const file of sheets) {
    if (file.endsWith("hover-fill.css")) continue;
    for (const { sel, body, at } of rules(bare(readFileSync(file, "utf8")))) {
      if (/forced-colors:\s*active/.test(at)) continue;
      for (const one of each(sel)) {
        const last = lastOf(one);
        if (control(last)) yield { where: `${relative(SRC, file)}: ${one}`, one, last, body, at, fill: fillOf(body), drawn: /::?(?:before|after)/.test(last) };
      }
    }
  }
}

/** Percent of the text in a `color-mix(in srgb, var(--u-text) N%, …)` token. */
const share = (name) => {
  const said = [...unified.matchAll(new RegExp(`${name}: color-mix\\(in srgb, var\\(--u-(?:text|on-button)\\) (\\d+)%`, "g"))].map((m) => Number(m[1]));
  assert.equal(said.length, 2, `${name}: on the root, and again on a frame that says its mode`);
  assert.equal(said[0], said[1], name);
  return said[0] / 100;
};
const [WASH, PRI, LIT, LIT_FAULT] = ["--u-wash", "--u-wash-pri", "--u-lit-2", "--u-lit-fault"].map(share);

test("nothing with words fades under the pointer", () => {
  // What has no words of its own: the wordmark, a new project's picture; and what is already off.
  const HELD = new Set([".wmk:hover", ".np-tile:hover:not(:disabled)", ".s10g.pr .btn.ton:disabled:hover"]);
  const fades = [];
  for (const file of sheets) {
    for (const [, sel, body] of bare(readFileSync(file, "utf8")).matchAll(/([^{};]*:hover[^{};]*)\{([^{}]*)\}/g)) {
      const o = /(?:^|[;\s])opacity:\s*(0?\.\d+|\d+%)/.exec(body);
      if (!o || HELD.has(sel.trim()) || /::before|::after|\.te-r|:disabled$|\[aria-disabled="true"\]:hover$/.test(sel.trim())) continue;
      fades.push(`${relative(SRC, file)}: ${sel.trim().replace(/\s+/g, " ")} { opacity: ${o[1]} }`);
    }
  }
  assert.deepEqual(fades, []);
});

test("the wash is over every fill a sheet gives, and never where the pointer cannot hover", () => {
  assert.match(hover, /background-image: linear-gradient\(var\(--u-wash\), var\(--u-wash\)\) !important/);
  assert.match(hover, /@media \(hover: hover\) and \(forced-colors: none\), \(any-hover: hover\) and \(any-pointer: fine\) and \(forced-colors: none\)/);
  // A button that waits (`aria-disabled`, K21) stays as dim as it was at rest: no step, as one that is off.
  assert.match(hover, /:where\(:hover\):where\(:not\(:disabled, \[aria-disabled="true"\]\)\) \{/);
  // A picture on one of these at rest would go under the pointer.
  for (const file of sheets) {
    for (const [, sel, body] of bare(readFileSync(file, "utf8")).matchAll(/([^{};]*)\{([^{}]*)\}/g)) {
      if (/\.(?:u-btn|btn|chip)(?![\w-])[^\s>+~]*$/.test(sel.trim()) && !file.endsWith("hover-fill.css")) assert.doesNotMatch(body, /background(?:-image)?:[^;]*(?:url\(|gradient\()/, `${relative(SRC, file)}: ${sel.trim()}`);
    }
  }
});

test("the markup tells a control by the names the sheets call it", () => {
  for (const k of ["snd", "stp", "map-exp", "akv-sz", "akno-ca", "nec-rm", "dlc-act", "lsp-audio", "nsto-ask", "me-up-b", "dla-notice-b", "vt-cur"]) assert.ok(NAMES.has(k), k);
});

test("a control with a step of its own under the pointer takes no second one from the wash", () => {
  const twice = [];
  for (const { where, one, last, body, at, fill, drawn } of onControls()) {
    if (!/:hover/.test(last) || !fill || /^(?:none|transparent)$/.test(fill) || /--u-wash/.test(body)) continue;
    // A pill drawn inside its button steps wherever the wash would have: a trackpad beside a finger too.
    if (drawn) {
      if (!/any-hover:\s*hover/.test(at)) twice.push(`${where}: not under a trackpad`);
      continue;
    }
    // The shared rule leaves out a quiet button (Inbox's Clear and its tabs' action are two); `.aconf`'s is `.btn.ghost`, which
    // says it. A composer's queued row and its field's chips are plain: a name they share with a button elsewhere.
    if (/\.quiet|\.ih-clear|\.mbi-tabs|\.aconf|\.qr>\.qa>\.qb|\.rte \.ich/.test(one)) continue;
    // A tool on a file's own bar is none of these; the one in a notice is, and `.dla-tool:hover` says it for both.
    if (/\.dla-tool(?:\.is-icon|:nth-child|\.pdfe-zoom-pick)/.test(last)) continue;
    twice.push(where);
  }
  assert.deepEqual(twice, []);
});

test("a pill drawn behind its button's words steps itself: no wash on the box round it", () => {
  const all = [...onControls()], halo = [];
  const quiet = all.filter((r) => !r.drawn && /:hover/.test(r.last) && /--u-wash:\s*transparent/.test(r.body)).map((r) => r.one);
  for (const { where, last, body, fill, drawn } of all) {
    if (!drawn || /:hover|:focus|:active/.test(last) || !/z-index:\s*-1/.test(body)) continue;
    const names = classes(last);
    if (!quiet.some((q) => classes(q).some((k) => names.includes(k)))) halo.push(where);
  }
  assert.deepEqual(halo, []);
  // The wash itself stands over a sheet's own `background:` everywhere it is said, a pill inside its button too.
  for (const [, said] of hover.matchAll(/background-image:([^;]*);/g)) assert.match(said, /!important\s*$/);
});

test("a fill in the button's color or the text's says which wash shows on it, and a quiet one on such a button takes the page's", () => {
  const parts = (sel) => sel.replaceAll('"', "").match(/\.[\w-]+|\[[^\]]*\]/g) ?? [];
  // What hover-fill.css names for them: the classes and states of its last part, and of what it stands under.
  const named = [...hover.matchAll(/:where\(((?:[^()]|\([^()]*\))*)\)\s*\{\s*--u-wash:/g)].flatMap((m) => each(m[1])).flatMap((sel) => {
    const any = /^:is\(([^)]*)\)(.*)$/.exec(sel);
    return any ? any[1].split(",").map((x) => x.trim() + any[2]) : [sel];
  }).map((sel) => ({ last: parts(lastOf(sel)), under: parts(sel.slice(0, -lastOf(sel).length)) })).filter((x) => x.last.length);
  assert.ok(named.length > 14, `${named.length} named`);
  const covers = (one, last) => {
    // The control as the markup has it: `.alk-go` is a `btn pri`.
    const has = new Set([...parts(last.replace(/:not\([^)]*\)/g, "")), ...classes(last).flatMap((k) => (NAMES.get(k)?.split(": ")[1] ?? "").split(" ").map((x) => `.${x}`))]);
    return named.some((n) => n.last.every((x) => has.has(x)) && n.under.every((x) => parts(one).includes(x)));
  };
  const bad = [];
  for (const { where, one, last, body, fill, drawn } of onControls()) {
    if (drawn || !fill || /:hover|:focus|:active|:disabled|aria-disabled|::/.test(last.replace(/:not\([^)]*\)/g, ""))) continue;
    const solid = /^var\(--(?:u-)?(?:button|text)\b/.test(fill), says = /--u-wash:/.test(body);
    if (solid && !says && !covers(one, last)) bad.push(`${where}: filled, and no wash that shows`);
    // `.hc` and a composer with a textarea are no longer drawn; a filled danger has a wash of its own (hover-fill.css);
    // the one `.dla-tool` that is a `.btn`, a notice's, is never pressed.
    if (!solid && !says && covers(one, last) && !/^(?:none|transparent)$/.test(fill) && !/\.dng|\.hc:|textarea|\.dla-tool/.test(where)) bad.push(`${where}: quiet, under a filled button's wash`);
  }
  assert.deepEqual(bad, []);
});

test("a control's words, its badge and the fault's word read on the step in all twelve palettes, and the step shows", () => {
  const low = [];
  for (const p of P.PALETTES) {
    for (const shade of ["dark", "light"]) {
      const m = p[shade], need = p.id === "high-contrast" ? 7 : 4.5;
      for (const on of ["ground", "panel", "control", "control_g", "float", "float_step"]) {
        const fill = mix(m[on], m.text, WASH), quiet = mix(m.text_muted, m.text, LIT);
        const read = {
          name: contrast(m.text, fill),
          quiet: contrast(quiet, fill),
          fault: contrast(mix(m.fault, m.text, LIT_FAULT), fill),
          // The place chip's "VM" and "+3" (kit/model-picker.css): 25% of the text in the quiet ink, on 8% of it over the chip.
          badge: contrast(mix(quiet, m.text, 0.25), mix(fill, m.text, 0.08)),
        };
        for (const [k, v] of Object.entries(read)) if (v < need) low.push(`${p.id} ${shade} ${on}: ${k} ${v.toFixed(2)}`);
        if (contrast(fill, m[on]) < 1.08) low.push(`${p.id} ${shade} ${on}: step ${contrast(fill, m[on]).toFixed(3)}`);
      }
      // Danger: outlined, its word on 8% of itself (detail-pages.css); filled, the page's own ink on it, 20% nearer the text.
      const lit = mix(m.fault, m.text, LIT_FAULT);
      for (const on of ["ground", "panel", "control"]) if (contrast(lit, mix(m[on], lit, 0.08)) < need) low.push(`${p.id} ${shade} ${on}: outlined danger`);
      if (contrast(m.ground, mix(m.fault, m.text, 0.2)) < 4.5) low.push(`${p.id} ${shade}: filled danger`);
      // A fill in the text's colour (Expand, Copied) under 14% of the ground, which letters it; and sound on in the live
      // screen, a fifth of the text on the ground, under the page's own wash (thread/cua-preview.css).
      const ink = mix(m.text, m.ground, 0.14), on20 = mix(m.ground, m.text, 0.2), lit20 = mix(on20, m.text, WASH);
      if (contrast(m.ground, ink) < need || contrast(ink, m.text) < 1.08) low.push(`${p.id} ${shade}: ink fill ${contrast(m.ground, ink).toFixed(2)}, step ${contrast(ink, m.text).toFixed(3)}`);
      if (contrast(m.text, lit20) < 4.5 || contrast(lit20, on20) < 1.08) low.push(`${p.id} ${shade}: sound on ${contrast(m.text, lit20).toFixed(2)}, step ${contrast(lit20, on20).toFixed(3)}`);
      const pri = C.fillWash(m.button, m.on_button);
      assert.equal(pri.color, m.on_button, `${p.id} ${shade}: the page's own wash`);
      assert.equal(pri.alpha, PRI);
      const lit14 = mix(m.button, pri.color, PRI);
      if (contrast(m.on_button, lit14) < need || contrast(lit14, m.button) < 1.08) low.push(`${p.id} ${shade}: primary, step ${contrast(lit14, m.button).toFixed(3)}`);
    }
  }
  assert.deepEqual(low, []);
});

test("a filled button's words read on its step in every accent, and in any color a member picks", () => {
  const rnd = random(84);
  const any = Array.from({ length: 400 }, () => randomHex(rnd));
  for (const p of P.PALETTES) {
    for (const shade of ["dark", "light"]) {
      for (const accent of [...P.ACCENTS.map((a) => a.id), ...any.slice(0, 40)]) {
        const vars = S.accentVars(accent, p, shade), fill = vars["--u-button"], on = vars["--u-on-button"];
        const w = C.fillWash(fill, on), lit = mix(fill, w.color, w.alpha);
        assert.equal(vars["--u-wash-pri"], C.withAlpha(w.color, w.alpha));
        assert.ok(contrast(on, lit) >= 4.5, `${p.id} ${shade} ${accent}: ${contrast(on, lit).toFixed(2)}`);
        assert.ok(contrast(fill, lit) >= 1.03, `${p.id} ${shade} ${accent}: a step of ${contrast(fill, lit).toFixed(3)}`);
      }
    }
  }
  for (const fill of any) {
    const on = C.onFill(fill), w = C.fillWash(fill, on);
    assert.ok(contrast(on, mix(fill, w.color, w.alpha)) >= 4.5, fill);
  }
});
