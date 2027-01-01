#!/usr/bin/env node
// Interactive asks' contact sheet on the real app (slice 2, Step 4; UI Quality Gate, layer 3): the asks raised against a
// real hub (test/asks-interactive-world.mjs), drawn by the real surfaces: Inbox's own ask page (AskView, its questions
// and answer bar), Inbox's list and a thread's ask card. At Desktop (1440x900, mouse), Tablet (834x1194, finger)
// iPad Pro landscape (1376x1032, finger: the wide bar under a finger) and Phone (390x844, finger), in Dark (ink) and
// Light (paper). The member's edits are made as a person makes them
// (typed, opened with Edit) before each shot. Each frame is measured: no sideways scroll, the editors at least
// 8px from the sides, every control in them at least 44px tall under a finger, and none of the retired words (a mid-dot,
// "Node", "Needs you") nor a status dot in them. The answer bar's field, Attach, mic and buttons stand on one centre line
// (the field's last line, 44px tall at one line), and every target in it is 44px under a finger. Findings go to
// `audit.json` beside the shots; any is a failure.
//
//   CHROME=/path/to/chrome node test/asks-interactive-real-shots.mjs --out /tmp/aki-real [--frames desk,tablet,tablet-land,phone]
//     [--modes ink,paper] [--only inbox-text-edited,row]
//
// Needs the release hub and the stand-in node (`cargo build --release -p pill-hub`, and `-p pill-sync --example
// stand_in_node`), as every test that opens the app does.

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { HOVER_FLAGS, openApp } from "./browser.mjs";
import { J, cmd, rows, seedAsks, seedRoleAsks, seedWasAsks, sleep } from "./asks-interactive-world.mjs";
import { openScript, stage } from "./dictation-inputs-lib.mjs";

const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const OUT = flag("out", "/tmp/aki-real");
const ONLY_FRAMES = flag("frames", "desk,tablet,tablet-land,phone").split(",");
const MODES = ["ink", "paper"].filter((m) => flag("modes", "ink,paper").split(",").includes(m));
const ONLY = flag("only", "").split(",").filter(Boolean);
mkdirSync(OUT, { recursive: true });

const FRAMES = [
  { name: "desk", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  // The owner's iPad Pro 13" in landscape: the bar wide enough for the field beside its buttons, under a finger.
  { name: "tablet-land", width: 1376, height: 1032, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];
const SCOPE = ".aki-ps, .aki-ed-box, .aki-prop, .aki-model, .aki-card";
const page = (ask) => `document.querySelector(${J(`.main.akv[data-ask="${ask}"]`)})`;
const typeInto = (el, text) => `(() => { const f = ${el}; if (!f) return false; const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(f), 'value').set; set.call(f, ${J(text)}); f.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;

const audit = [];
let count = 0;
for (const finger of [false, true]) {
  const frames = FRAMES.filter((f) => f.finger === finger && ONLY_FRAMES.includes(f.name));
  if (!frames.length) continue;
  const first = frames[0];
  // Software WebGL (no GPU in a headless Chrome): the Pill Pals in the shots draw their pictures, as the other shot
  // sheets' do, never their loading capsules.
  const app = await openApp({ width: first.width, height: first.height, webgl: true, chrome: finger ? FINGER : HOVER_FLAGS });
  await app.listen();
  const project = app.world.projects[0];
  const asks = seedAsks(app.hub, project);
  const lead = rows(app.hub, "ask").find((a) => a.id === asks.bundle.id)?.thread;
  Object.assign(asks, seedRoleAsks(app.hub, project, lead), seedWasAsks(app.hub, project));
  // A script approval (its comment field and mic, no Attach), proposed once before any shot so every frame's Inbox
  // lists the same asks: from a thread outside any project (a workspace routine), else the project's own.
  const script = { project };
  {
    const title = "Shots: a proposed routine";
    cmd(app.hub, "thread.create", { title, harness: "claude-code" });
    script.thread = rows(app.hub, "thread").find((t) => t.title === title)?.id;
    await app.until("typeof __pill !== 'undefined'", 30_000);
    await openScript(app, script);
  }
  const where = (ask) => rows(app.hub, "ask").find((a) => a.id === ask.id)?.project ?? null;
  const threadOf = (ask) => rows(app.hub, "ask").find((a) => a.id === ask.id)?.thread;
  const go = (to) => app.run(`__pill.go(${J(to)})`);
  const openAsk = async (ask) => {
    await go({ project: where(ask), screen: { kind: "needs", ask: ask.id } });
    await app.until(`!!${page(ask.id)}`, 20_000);
  };
  const cardOf = (ask) => `[...document.querySelectorAll('article.ask')].find((c) => c.querySelector('h3 span')?.textContent === ${J(ask.title)})`;
  /**
   * What a shot is of, held in view until it is taken: a thread follows its end as anything in it grows (a pal drawn, a
   * field opened), which left shots of whatever card came last. Brought back until it stays; one that will not fails.
   */
  let subject = null;
  const hold = async (el, block) => {
    subject = [el, block];
    for (let i = 0, kept = 0; i < 40; i++) {
      const at = await app.run(`(() => { const e = ${el}; if (!e) return null; e.scrollIntoView({ block: ${J(block)} }); return Math.round(e.getBoundingClientRect().top); })()`);
      await sleep(150);
      const now = await app.run(`(() => { const e = ${el}; return e ? Math.round(e.getBoundingClientRect().top) : null; })()`);
      kept = at !== null && now !== null && Math.abs(now - at) <= 1 ? kept + 1 : 0;
      if (kept === 3) return;
    }
    throw new Error("what the shot is of did not stay in view");
  };
  const openCard = async (ask) => {
    await go({ project: where(ask), screen: { kind: "thread", id: threadOf(ask) } });
    await app.until(`!!${cardOf(ask)}`, 20_000);
    await hold(cardOf(ask), "start");
  };
  /** A proposed role's fields opened within `scope`, its words changed, and the card brought into view. */
  const editRole = async (scope, text) => {
    const card = `${scope}.querySelector('.aki-card[data-kind="role"]')`;
    await app.until(`!!${card}`, 15_000);
    // On Inbox's page Edit stands on the question's line; on a card, on the card's own.
    await app.run(`(${card}.querySelector('button.aki-edit') ?? ${card}.closest('.akq')?.querySelector('button.aki-edit'))?.click()`);
    await app.until(`!!${scope}.querySelector('.aki-ed-box[data-kind="role"]')`, 5_000);
    if (text) await app.run(typeInto(`${scope}.querySelector('.aki-ed-box[data-kind="role"] textarea')`, text));
    await app.run(`(document.activeElement?.blur(), true)`);
    await hold(`(${card}.closest('.akq') ?? ${card})`, "center");
  };
  const EDITED = "Reads each change before it merges, and every billing change twice.";
  // What each shot draws, and the member's edits made before it.
  const SHOTS = [
    ["inbox-model", () => openAsk(asks.model)],
    [
      "inbox-model-open",
      async () => {
        await openAsk(asks.model);
        await app.run(`${page(asks.model.id)}.querySelector('.aki-model .u-mp-chip')?.click()`);
        await sleep(400);
      },
    ],
    [
      "inbox-text-edited",
      async () => {
        await openAsk(asks.text);
        await app.until(`!!${page(asks.text.id)}.querySelector('.aki-prop textarea')`, 15_000);
        await app.run(`(() => { const t = ${page(asks.text.id)}.querySelector('.aki-prop textarea'); t.focus(); t.setSelectionRange(t.value.length, t.value.length); return true; })()`);
        await app.send("Input.insertText", { text: "\nFixed: notifications open the right ask." });
        await app.run(`document.activeElement?.blur()`);
      },
    ],
    [
      "inbox-rule-editing",
      async () => {
        await openAsk(asks.rule);
        await app.run(`${page(asks.rule.id)}.querySelector('button.aki-edit')?.click()`);
        await app.until(`!!${page(asks.rule.id)}.querySelector('.aki-ed-box textarea')`, 5_000);
        await app.run(typeInto(`${page(asks.rule.id)}.querySelector('.aki-ed-box textarea')`, "Every change gets one reviewer, and two for anything that touches billing."));
      },
    ],
    ["inbox-bundle", () => openAsk(asks.bundle)],
    ["inbox-setup-accounting", () => openAsk(asks.accounting)],
    [
      "inbox-setup-engineering-edited",
      async () => {
        await openAsk(asks.engineering);
        await app.until(`!!${page(asks.engineering.id)}.querySelector('.aki-ps')`, 15_000);
        await app.run(typeInto(`${page(asks.engineering.id)}.querySelector('.aki-ps-h input')`, "Atlas Web Studio"));
      },
    ],
    [
      "row",
      async () => {
        await go({ project: null, screen: { kind: "needs" } });
        // The desktop's rows, or the phone's Inbox (MobileInbox) rows.
        await app.until(`document.querySelectorAll('li.akr, li.mbi-ask').length > 0`, 20_000);
      },
    ],
    ["card-setup-engineering", () => openCard(asks.engineering)],
    ["card-model", () => openCard(asks.model)],
    [
      "card-bundle",
      async () => {
        await openCard(asks.bundle);
        await app.until(`${cardOf(asks.bundle)}.querySelectorAll('.aki-card').length === 2`, 10_000);
        await hold(`${cardOf(asks.bundle)}.querySelector('.pt')`, "start");
      },
    ],
    // A new role with every kind of grant: each said, by name, on both surfaces.
    ["inbox-role-grants", () => openAsk(asks.grants)],
    ["card-role-grants", () => openCard(asks.grants)],
    // A role changed: each field beside what it was; its fields open; and answered.
    ["inbox-role-update", () => openAsk(asks.update)],
    ["card-role-update", () => openCard(asks.update)],
    ["inbox-role-update-answered", () => openAsk(asks.answered)],
    // A new model alone: the harness and the effort the role keeps; a fallback in a harness with no mark of its own.
    ["inbox-role-kept", () => openAsk(asks.kept)],
    ["card-role-kept", () => openCard(asks.kept)],
    // Another project's role and rule, in one ask: each says whose it is.
    ["inbox-elsewhere", () => openAsk(asks.elsewhere)],
    [
      "card-elsewhere",
      async () => {
        await openCard(asks.elsewhere);
        await app.until(`${cardOf(asks.elsewhere)}.querySelectorAll('.aki-card').length === 2`, 10_000);
        await hold(`${cardOf(asks.elsewhere)}.querySelector('.pt')`, "start");
      },
    ],
    // What a rule was, short and long; a long rule whose words stay; a long list of fallbacks that stays.
    ...["ruleShort", "ruleLong", "rulePrivate", "fallbacks"].flatMap((k) => [
      [`inbox-was-${k}`, () => openAsk(asks[k])],
      [`card-was-${k}`, () => openCard(asks[k])],
    ]),
    // Then each edited: an edit is held on every surface until the page is loaded again, so none is read after it.
    // The role's fields open where it was read, Edited and Reset on the question's line.
    [
      "inbox-role-editing",
      async () => {
        await openAsk(asks.bundle);
        await editRole(page(asks.bundle.id), EDITED);
      },
    ],
    [
      "card-role-editing",
      async () => {
        await openCard(asks.bundle);
        await editRole(cardOf(asks.bundle), EDITED);
      },
    ],
    [
      "inbox-role-grants-editing",
      async () => {
        await openAsk(asks.grants);
        await editRole(page(asks.grants.id));
      },
    ],
    [
      "inbox-role-update-editing",
      async () => {
        await openAsk(asks.update);
        await editRole(page(asks.update.id));
      },
    ],
    // Its model alone to edit: its chip in the harness it stays in, and under it what it was, by its name.
    [
      "inbox-role-kept-editing",
      async () => {
        await openAsk(asks.kept);
        await editRole(page(asks.kept.id));
      },
    ],
    // Last, so the sheet's earlier numbers stand. The answer bar's comment, folded to its icon where the bar is narrow
    // (the shots above), opened as a person opens it: the icon pressed, the caret in the field. Where the field fits
    // beside the buttons (Desktop), there is no icon: the field is already there.
    [
      "inbox-comment-open",
      async () => {
        await openAsk(asks.rule);
        const p = page(asks.rule.id);
        await app.until(`!!${p}.querySelector('.akb .akb-row')`, 15_000);
        const icon = await app.run(`(() => { const b = ${p}.querySelector('.akb .akb-cm'); if (!b || !b.getClientRects().length) return false; b.click(); return true; })()`);
        if (icon) await app.until(`document.activeElement?.matches?.('.akb .akb-f textarea') === true`, 5_000);
      },
    ],
    // The folded bar itself, in view: a project's setup (Create project, Not now, Answer in words) at the ask's foot.
    [
      "inbox-setup-bar",
      async () => {
        await openAsk(asks.accounting);
        const p = page(asks.accounting.id);
        await app.until(`!!${p}.querySelector('.akb .akb-row')`, 15_000);
        await app.run(`${p}.querySelector('.akb').scrollIntoView({ block: 'end' })`);
      },
    ],
    // The same bar once the member renamed the project: its longer label, in view (the owner's call on how it wraps).
    [
      "inbox-setup-edited-bar",
      async () => {
        await openAsk(asks.engineering);
        const p = page(asks.engineering.id);
        await app.until(`!!${p}.querySelector('.aki-ps')`, 15_000);
        await app.run(typeInto(`${p}.querySelector('.aki-ps-h input')`, "Atlas Web Studio"));
        await app.until(`!!${p}.querySelector('.akb .akb-row')`, 15_000);
        await app.run(`${p}.querySelector('.akb').scrollIntoView({ block: 'end' })`);
      },
    ],
    // A script approval's bar: its comment and mic beside Approve and turn on and Decline (no Attach), opened where it
    // folds, so the field and its mic are measured on every frame.
    [
      "script-bar",
      async () => {
        const { view } = await openScript(app, script);
        await app.run(`(() => { const b = ${view}.querySelector('.akv-scb .akb-cm'); if (b && b.getClientRects().length) b.click(); ${view}.querySelector('.akv-scb').scrollIntoView({ block: 'end' }); return true; })()`);
        await app.until(`${view}.querySelector('.akv-scb .akf-r textarea').getClientRects().length > 0`, 5_000);
      },
    ],
    // The comment grown to three lines: Attach, the mic and the buttons stay by its last line.
    [
      "inbox-comment-lines",
      async () => {
        await openAsk(asks.rule);
        const p = page(asks.rule.id);
        await app.until(`!!${p}.querySelector('.akb .akb-row')`, 15_000);
        await app.run(`(() => { const b = ${p}.querySelector('.akb .akb-cm'); if (b && b.getClientRects().length) b.click(); return true; })()`);
        await app.until(`${p}.querySelector('.akb .akb-f textarea').getClientRects().length > 0`, 5_000);
        await app.run(typeInto(`${p}.querySelector('.akb .akb-f textarea')`, "Two reviewers for billing.\nOne for docs.\nNone for typos."));
        await app.run(`(document.activeElement?.blur(), ${p}.querySelector('.akb').scrollIntoView({ block: 'end' }), true)`);
      },
    ],
    // Last: the comment spoken (a staged recording, no microphone in a headless Chrome), its bar where the field was,
    // on the buttons' line. The next mode reloads the page, which ends it.
    [
      "inbox-comment-dictating",
      async () => {
        await openAsk(asks.rule);
        const p = page(asks.rule.id);
        await app.until(`!!${p}.querySelector('.akb .akb-row')`, 15_000);
        await app.run(`(() => { const b = ${p}.querySelector('.akb .akb-cm'); if (b && b.getClientRects().length) b.click(); return true; })()`);
        await app.until(`${p}.querySelector('.akb .akf-r textarea').getClientRects().length > 0`, 5_000);
        await stage(app, `${p}.querySelector('.akb .akf-r')`, "recording");
        await app.until(`!!${p}.querySelector('.akb .akf-r.vcb-rec .vcb')`, 5_000);
        await app.run(`${p}.querySelector('.akb').scrollIntoView({ block: 'end' })`);
      },
    ],
  ].filter(([n]) => !ONLY.length || ONLY.includes(n));

  for (const f of frames) {
    await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.finger });
    if (f.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of MODES) {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
      for (const [name, prep] of SHOTS) {
        let errors = [];
        subject = null;
        try {
          await prep();
        } catch (e) {
          errors.push(`prep: ${e instanceof Error ? e.message : String(e)}`);
        }
        await app.run("document.fonts.ready.then(() => true)");
        // Every Pill Pal drawn before the shot: its picture made (WebGL, decoded off the page's thread) and shown
        // (StaticAvatar's img.ab-pal.on), never the capsule it stands in with while it loads. Up to 10 s.
        const palsDrawn = await app.run(`new Promise((res) => {
          const end = Date.now() + 10000;
          const tick = () => {
            // Only the pals in view: the shot is the viewport, and a picture is made once its pal comes into view.
            // One scrolled under a thread's head or its composer is not: what is at its middle is not its own card.
            const pals = [...document.querySelectorAll('.aki-pal')].filter((p) => {
              const r = p.getBoundingClientRect();
              const at = r.width > 0 ? document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2) : null;
              return !!at && !!p.closest('.aki-card, .aki-ps')?.contains(at);
            });
            const ok = pals.every((p) => [...p.querySelectorAll('img.ab-pal.on')].some((i) => i.complete && i.naturalWidth > 0));
            if (ok || Date.now() > end) return res(ok);
            setTimeout(tick, 100);
          };
          tick();
        })`);
        // Its pals drawn, what the shot is of may have been pushed on: held again, never let go before the shot.
        if (subject) await hold(...subject).catch((e) => errors.push(`prep: ${e.message}`));
        await sleep(350);
        const found = await app.run(`(() => {
          const out = [];
          const vw = innerWidth;
          const de = document.documentElement;
          if (de.scrollWidth > vw + 1) out.push("sideways scroll: " + de.scrollWidth + " > " + vw);
          const scope = [...document.querySelectorAll(${J(SCOPE)})];
          for (const el of scope) {
            const r = el.getBoundingClientRect();
            if (r.width && (r.left < 8 || vw - r.right < 8)) out.push("edge: " + el.className + " " + Math.round(r.left) + "/" + Math.round(vw - r.right));
            if (r.width && el.scrollWidth > el.clientWidth + 1) out.push("overflow inside " + el.className);
            const text = el.textContent || "";
            if (text.includes("\\u00b7")) out.push("mid-dot in " + el.className);
            if (/\\bNodes?\\b/.test(text)) out.push("the word Node in " + el.className);
            if (/Needs you/.test(text)) out.push("Needs you in " + el.className);
            if (el.querySelector("[class*=dot]:not(.u-mp-dot)")) out.push("a status dot in " + el.className);
          }
          // A proposed rule or role: nothing said twice, nothing said for nothing, no id, and nothing drawn with a line
          // or a shadow round it, as measured (a clear border is a finger's room).
          for (const card of document.querySelectorAll(".aki-card")) {
            if (!card.getClientRects().length) continue;
            // A reason the ask's own words hold is said once, by them: any other is its change's card's to say.
            const whole = card.closest(".main.akv, article.ask");
            const plain = (e) => (e?.textContent ?? "").toLowerCase().replace(/\\s+/g, " ").trim().replace(/[.!]+$/, "");
            const given = [...(whole?.querySelectorAll('.alead, .rs>[id$="-b-c"], .akl-r>dd') ?? [])].map(plain).join(" ");
            const why = plain(card.querySelector('[data-fact="why"] dd'));
            if (why && given.includes(why)) out.push("why said by the ask, then by its change");
            // A harness is never told by its picture alone.
            for (const m of card.querySelectorAll(":is(.aki-m, .aki-tok):has(> .u-mp-mk)")) if (!m.querySelector(".aki-m-n + bdi")?.textContent.trim()) out.push("a harness's mark with no name: " + m.textContent.trim());
            const labels = [...card.querySelectorAll(".aki-facts dt")].map((d) => d.textContent.trim());
            const values = [...card.querySelectorAll(".aki-facts dd")].map((d) => d.textContent.trim());
            const own = card.querySelector("[data-fact]") || labels.length ? labels : [];
            const twice = own.filter((l, i) => own.indexOf(l) !== i);
            if (twice.length) out.push("said twice: " + twice.join(", "));
            if (own.includes("What")) out.push("the change named again in its own card");
            if (card.matches(".aki-ed-box") && own.includes("Effort") && card.querySelector(".aki-f-model .u-mp-chip-e")) out.push("an effort said by its chip, then under it");
            if (card.matches(".aki-ed-box")) for (const l of ["Name", "When to use", "Model", "At once", "Threads at once", "Text"]) if (own.includes(l)) out.push("a field said again under itself: " + l);
            if (values.some((v) => /^(none|off|auto)$/i.test(v) || /\\(project |\\bnone, /.test(v))) out.push("a row for nothing: " + values.join(" | "));
            if (/\\b[a-z]{2,8}_[0-9A-HJKMNP-TV-Z]{26}\\b/.test(card.textContent)) out.push("an id in a card");
            // Never squeezed: on Inbox's page the card is as wide as the line its Edit ends. And what a field was stands
            // on the very line of what it would be.
            const act = card.closest(".akq")?.querySelector(":scope>.akq-act");
            if (act && Math.abs(act.getBoundingClientRect().right - card.getBoundingClientRect().right) > 1) out.push("the card ends " + Math.round(act.getBoundingClientRect().right - card.getBoundingClientRect().right) + "px short of its question's line");
            for (const w of card.querySelectorAll(".aki-facts dd>.aki-was")) {
              const a = w.previousElementSibling?.getBoundingClientRect();
              const b = w.getBoundingClientRect();
              if (a && b.top < a.bottom - 4 && Math.abs(a.top - b.top) > 1) out.push("a value and what it was off by " + Math.round(b.top - a.top) + "px");
            }
            for (const e of [card, ...card.querySelectorAll("*")]) {
              if (e.closest(".aki-pal, .rbks, svg") || !e.getClientRects().length) continue;
              const c = getComputedStyle(e);
              const lined = ["Top", "Right", "Bottom", "Left"].some((x) => parseFloat(c["border" + x + "Width"]) > 0 && c["border" + x + "Style"] !== "none" && !/^(transparent|rgba\\(\\d+, \\d+, \\d+, 0\\))$/.test(c["border" + x + "Color"]));
              if (lined || c.boxShadow !== "none") out.push("a line or a shadow at rest: " + e.tagName.toLowerCase() + "." + (e.getAttribute("class") || ""));
            }
          }
          // A narrow card's fields share their edges, and their words one start: the text's and the model's.
          for (const box of document.querySelectorAll('.aki-card.aki-ed-box[data-kind="role"]')) {
            if (!box.getClientRects().length || box.clientWidth >= 380) continue;
            const words = box.querySelector("textarea.aki-in"), chip = box.querySelector(".aki-f-model>.u-mp-chip"), step = box.querySelector(".aki-f-n>.nst");
            const x = (e) => e.getBoundingClientRect();
            const ends = [words, chip, step].filter(Boolean);
            if (chip && Math.abs(x(chip).left - x(box).left) > 1) out.push("the model starts off the fields' edge");
            if (ends.length && Math.abs(Math.max(...ends.map((e) => x(e).right)) - x(box).right) > 1) out.push("the fields end short of the card");
            if (step && chip && x(step).top > x(chip).bottom - 8 && Math.abs(x(step).left - x(chip).left) > 1) out.push("the stepper wrapped off the model's edge");
            if (words && chip && Math.abs(parseFloat(getComputedStyle(words).paddingLeft) - (x(chip.firstElementChild).left - x(chip).left)) > 1) out.push("the model's words start off the text's");
          }
          // No word a member would say yes to is cut off under its field's edge.
          for (const t of document.querySelectorAll("textarea.aki-in")) if (t.getClientRects().length && t.scrollHeight > t.clientHeight + 1) out.push("words cut off in a field: " + t.scrollHeight + "px in " + t.clientHeight);
          // The answer bar: never wider than itself, and one line where its comment is folded to its icon.
          for (const bar of document.querySelectorAll(".main.akv .akb")) {
            if (!bar.getClientRects().length) continue;
            if (bar.scrollWidth > bar.clientWidth + 1) out.push("overflow inside the answer bar");
            const row = bar.querySelector(".akb-row[data-fold]");
            const icon = row?.querySelector(".akb-cm");
            if (row && icon?.getClientRects().length) {
              const field = row.querySelector(":scope>.akf-w");
              if (field?.getClientRects().length) out.push("answer bar: the comment's icon and its field both shown");
              // The icon always shares its line with the first button. Labels too long for one line (a project the member
              // renamed, "Create Atlas Web Studio") may still wrap the row: said beside the shot, not a fault.
              const shown = [...row.querySelectorAll(":scope>.akb-acts>:is(button,.btn)")].filter((b) => b.getClientRects().length);
              const mid = (b) => Math.round(b.getBoundingClientRect().top + b.getBoundingClientRect().height / 2);
              const first = shown.find((b) => b !== icon);
              if (first && Math.abs(mid(first) - mid(icon)) > 4) out.push("answer bar: the comment's icon off its buttons' line");
              const tops = shown.map(mid);
              if (Math.max(...tops) - Math.min(...tops) > 4) window.__akbNote = "answer bar wraps (labels too long for one line): " + shown.map((b) => b.getAttribute("aria-label") || b.textContent.trim()).join(" | ") + " in " + Math.round(row.getBoundingClientRect().width) + "px";
            }
          }
          // One centre line (an ask's bar, a script approval's): Attach and the mic level with each other, and with the
          // field's last line (1px border + 9px padding + half its 24px line: 22px off its foot); one line of field is
          // 44px. Beside the field (a wide bar), the buttons on its last line share it; spoken, the bar does.
          const cy = (e) => { const r = e.getBoundingClientRect(); return r.top + r.height / 2; };
          const seen = (e) => !!e && e.getClientRects().length > 0 && getComputedStyle(e).visibility !== "hidden";
          const px = (n) => n.toFixed(1) + "px";
          for (const row of document.querySelectorAll(".main.akv .akb .akb-row")) {
            const fr = row.querySelector(":scope>.akf-w>.akf-r");
            if (!seen(fr)) continue;
            const wide = getComputedStyle(row).gridTemplateColumns.trim().split(/\\s+/).length > 1;
            const acts = [...row.querySelectorAll(":scope>.akb-acts>:is(.btn,.lk)")].filter(seen);
            const foot = acts.length ? Math.max(...acts.map((b) => b.getBoundingClientRect().bottom)) : 0;
            const last = acts.filter((b) => foot - b.getBoundingClientRect().bottom < 12);
            const where = row.closest(".akv-scb") ? "script bar" : "answer bar";
            if (fr.classList.contains("vcb-rec")) {
              const bar = fr.querySelector(".vcb");
              if (wide && seen(bar)) for (const b of last) if (Math.abs(cy(bar) - cy(b)) > 1.5) out.push(where + ": spoken bar off " + b.textContent.trim() + " by " + px(cy(b) - cy(bar)));
              continue;
            }
            const ta = fr.querySelector(".akf>textarea");
            if (!seen(ta)) continue;
            const line = ta.getBoundingClientRect().bottom - 22;
            const clip = fr.querySelector(":scope>.akna-clip");
            const mic = fr.querySelector(":scope>.vb>.ib:last-of-type");
            if (!ta.value.includes("\\n") && ta.getBoundingClientRect().height < 56 && Math.abs(ta.getBoundingClientRect().height - 44) > 0.5) out.push(where + ": a line of field " + px(ta.getBoundingClientRect().height) + " tall, not 44px");
            if (seen(clip) && seen(mic) && Math.abs(cy(clip) - cy(mic)) > 1) out.push(where + ": Attach and the mic off by " + px(cy(mic) - cy(clip)));
            for (const [name, e] of [["Attach", clip], ["the mic", mic]]) if (seen(e) && Math.abs(cy(e) - line) > 1.5) out.push(where + ": " + name + " off the field's line by " + px(cy(e) - line));
            if (wide) for (const b of last) if (Math.abs(cy(b) - line) > 1.5) out.push(where + ": " + b.textContent.trim() + " off the field's line by " + px(cy(b) - line));
          }
          if (matchMedia("(pointer: coarse)").matches) for (const c of document.querySelectorAll(".main.akv .akb :is(.akb-cm, .akna-clip, .vb > .ib, .btn)")) {
            const r = c.getBoundingClientRect();
            if (r.width && (r.height < 44 || r.width < 44)) out.push("answer bar target under 44px: " + (c.getAttribute("aria-label") || c.textContent.trim() || c.tagName) + " " + Math.round(r.width) + "x" + Math.round(r.height));
          }
          if (matchMedia("(pointer: coarse)").matches) for (const c of document.querySelectorAll(".aki-ps :is(button, input, textarea), .aki-ed-box :is(button, input, textarea), .aki-prop :is(button, input, textarea), .aki-model button, .aki-alt button, .aki-card button, .aki-act button, .ak-raw > summary, .rbk-a button")) {
            const r = c.getBoundingClientRect();
            if (r.width && c.closest(".aki-act") && r.width < 44) out.push("target under 44px wide: " + (c.getAttribute("aria-label") || c.textContent.trim()) + " " + Math.round(r.width));
            if (r.width && r.height < 44 && !c.closest(".nst")) out.push("target under 44px: " + (c.getAttribute("aria-label") || c.textContent.trim() || c.tagName) + " " + Math.round(r.height));
          }
          return out;
        })()`);
        if (!palsDrawn && Array.isArray(found)) found.push("a Pill Pal in view not drawn in 10s (its loading capsule shot)");
        const note = await app.run(`(() => { const n = window.__akbNote || ""; window.__akbNote = ""; return n; })()`);
        // What the page said in error meanwhile: kept beside the shot, read by whoever audits it.
        const said = (app.said ?? []).splice(0).filter((x) => x?.level === "error").map((x) => String(x.text).slice(0, 300));
        errors = [...errors, ...said.filter((e) => !/favicon|ResizeObserver/.test(e))];
        const file = join(OUT, `${String(++count).padStart(3, "0")}-${mode}-${f.name}-${name}.png`);
        const shot = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
        writeFileSync(file, Buffer.from(shot.data, "base64"));
        audit.push({ file, frame: f.name, mode, shot: name, findings: found ?? ["not measured"], errors, ...(note ? { note } : {}) });
        console.log(`shot: ${file}${found?.length ? `  FINDINGS: ${found.join("; ")}` : ""}${errors.length ? `  ERRORS: ${errors.join("; ")}` : ""}${note ? `  NOTE: ${note}` : ""}`);
      }
    }
  }
  await app.close();
}
writeFileSync(join(OUT, "audit.json"), J(audit, null, 2));
// A shot whose surface could not be reached (its prep failed), or that measured a fault, fails the sheet.
const bad = audit.filter((a) => a.findings.length || a.errors.some((e) => e.startsWith("prep:")));
console.log(`asks-interactive-real-shots: ${count} shots in ${OUT}; ${bad.length} with findings`);
process.exit(bad.length ? 1 : 0);
