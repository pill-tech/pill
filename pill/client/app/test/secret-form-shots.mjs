#!/usr/bin/env node
// The secret form's contact sheet, from the bundle that ships (`dist-secrets/`, vite.secrets.config.ts), never the lab:
// served with its own `_headers`, opened at a link as `https://secrets.pill.link/<hub>#k=&t=` is, and answered through
// the real end-to-end handshake (sync/src/pill_link/tunnel.ts, version 2) by a hub made up in the page, behind the one
// socket the form dials. Filled and sent by its own fields and button. Desktop (1440x900, mouse), Tablet (834x1194,
// finger) and Phone (390x844, finger), Dark (ink) and Light (paper); `low` (1440x800, mouse), `narrow` (360x740,
// finger), `slim` (320x568, finger), `short` (740x300, finger, the page at its foot) and `zoomed` (320x256, mouse, at
// its foot too) when asked for, but for the shots where an answer must stand still as it fails, which are drawn at them
// always. So are `turned` (360x740), `turned-375` (375x667) and `turned-390` (390x844), a phone opened on its side and
// then turned upright, and `magnified` (320x256), a desktop window opened at 1280x1024 and then zoomed to 400%: each is
// laid out as a page opened at that width, keeps what was typed, and goes back as it is turned back. Each frame is
// measured: no sideways scroll, no control under 44px on a finger, nothing said by the page, whom it goes to the largest
// words on it (the assistant its hub names, with its picture where it has one and no mark where it has none; the hub,
// where it names none), the hub's id always shown, no corner open under its band, the Vault's forms where the page
// connected and their fields as tall as their answers, no focus ring and a tone on each button the keyboard reaches; the
// findings go to `audit.json`, any is a failure (exit 1).
//
//   npx vite build -c vite.secrets.config.ts && CHROME=/path/to/chrome node test/secret-form-shots.mjs --out /tmp/shots
//     [--frames desk,low,tablet,phone,narrow,slim,short,zoomed,turned,turned-375,turned-390,magnified] [--modes ink,paper] [--only card,card-filled,card-done]
//     [--each-focus]: every control drawn with the keyboard on it, not the primary alone

import { spawn } from "node:child_process";
import { webcrypto as crypto } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { dirname, extname, join, normalize, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { crc32, deflateSync } from "node:zlib";
import { HOVER_FLAGS, evalInSession, exceptionSaid } from "./browser.mjs";

const DIST = resolve(dirname(fileURLToPath(import.meta.url)), "../dist-secrets");
const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const list = (name, fallback) => flag(name, fallback).split(",").filter(Boolean);
const OUT = flag("out", "/tmp/secret-form-shots");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
if (!process.env.CHROME) throw new Error("CHROME is not set: the path to a headless Chrome");
if (!existsSync(join(DIST, "index.html"))) throw new Error("no dist-secrets/: npx vite build -c vite.secrets.config.ts");
mkdirSync(OUT, { recursive: true });

const FRAMES = [
  { name: "desktop", key: "desk", width: 1440, height: 900, finger: false },
  { name: "low", key: "low", width: 1440, height: 800, finger: false, asked: true },
  { name: "tablet", key: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", key: "phone", width: 390, height: 844, finger: true },
  { name: "narrow", key: "narrow", width: 360, height: 740, finger: true, asked: true },
  { name: "slim", key: "slim", width: 320, height: 568, finger: true, asked: true },
  // A small phone held sideways: pressed with the page at its foot, where the line over the answers is out of view.
  { name: "short", key: "short", width: 740, height: 300, finger: true, asked: true, foot: true, back: true },
  // A desktop window at 400%, at its foot too: the keyboard goes back up to answers out of view, over which the line is.
  { name: "zoomed", key: "zoomed", width: 320, height: 256, finger: false, asked: true, foot: true, back: true },
  // Opened wide (`from`), then turned or zoomed with the form up and its password typed.
  { name: "turned", key: "turned", width: 360, height: 740, finger: true, asked: true, from: { width: 740, height: 360 } },
  { name: "turned-375", key: "turned-375", width: 375, height: 667, finger: true, asked: true, from: { width: 667, height: 375 } },
  { name: "turned-390", key: "turned-390", width: 390, height: 844, finger: true, asked: true, from: { width: 844, height: 390 } },
  { name: "magnified", key: "magnified", width: 320, height: 256, finger: false, asked: true, foot: true, back: true, from: { width: 1280, height: 1024 } },
].filter((f) => list("frames", "desk,low,tablet,phone,narrow,slim,short,zoomed,turned,turned-375,turned-390,magnified").includes(f.key));
/** Whether a shot is drawn at a frame: at one drawn only when asked for, those that must stand still there. */
const drawnAt = (f, shot) => !f.asked || shot.still || argv.includes("--frames");
const MODES = list("modes", "ink,paper");

/** A picture as a member might upload one: a planet over a warm sky, 256px square, as a PNG. */
function avatar() {
  const n = 256;
  const rows = Buffer.alloc(n * (n * 3 + 1));
  const mix = (a, b, t) => a.map((v, i) => v + (b[i] - v) * Math.min(1, Math.max(0, t)));
  for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) {
    let c = mix([255, 176, 84], [214, 62, 108], y / n);
    const [dx, dy] = [x - 128, y - 136];
    const r = Math.hypot(dx, dy);
    // The planet, lit from its upper left, with two bands; a ring before it below, behind it above.
    const ball = mix(Math.abs(((dy + dx * 0.35) % 46) + (dy + dx * 0.35 < 0 ? 46 : 0) - 23) < 8 ? [122, 226, 214] : [38, 132, 196], [16, 30, 84], Math.hypot(dx + 34, dy + 38) / 120);
    c = mix(ball, c, r - 72);
    const ring = Math.hypot(dx * 0.94 - dy * 0.34, (dy * 0.94 + dx * 0.34) * 3.4);
    if (dy * 0.94 + dx * 0.34 > 0 || r > 72) c = mix([255, 240, 214], c, Math.abs(ring - 104) - 9);
    rows.set(c.map(Math.round), y * (n * 3 + 1) + 1 + x * 3);
  }
  const chunk = (type, data) => {
    const body = Buffer.concat([Buffer.from(type), data]);
    const [size, sum] = [Buffer.alloc(4), Buffer.alloc(4)];
    size.writeUInt32BE(data.length);
    sum.writeUInt32BE(crc32(body));
    return Buffer.concat([size, body, sum]);
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(n, 0);
  head.writeUInt32BE(n, 4);
  head.set([8, 2], 8);
  return Buffer.concat([Buffer.from("89504e470d0a1a0a", "hex"), chunk("IHDR", head), chunk("IDAT", deflateSync(rows)), chunk("IEND", Buffer.alloc(0))]);
}
const dataUrl = (type, bytes) => `data:${type};base64,${bytes.toString("base64")}`;
const AVATAR = avatar();
const PICTURE = dataUrl("image/png", AVATAR);
const ATLAS = { assistant_name: "Atlas", assistant_picture: PICTURE };
// Its requester is the hub's own word for a link its assistant made (`secret_intake_link`, hub/src/vault.rs).
const CARD = { spec: { ...ATLAS, title: "Add a card", what: "The card for the Lisbon offsite bookings", requester: "Your assistant", name: "TRAVEL_CARD", secret_kind: "card", label: "Travel card", fields: [], scope: "workspace" }, kept: { name: "TRAVEL_CARD", kind: "card", label: "Travel card", meta: { brand: "visa", last4: "4242", exp_month: 12, exp_year: 2028, cardholder: "Alex Member" } } };
// The networks' published test number, put together here.
const FILL = { cardholder: "Alex Member", number: ["4242", "4242", "4242", "4242"].join(""), expiry: "1228", cvv: "123" };
// The page's other three forms, and what is done in them: typed in a field, pressed, waited for.
const UNLOCK = { ...ATLAS, mode: "vault_unlock", action: "login_fill", title: "", what: "Check in for the Lisbon flight", requester: "Trip \u202eplanner\u200b\n", name: "AIRLINE_LOGIN", label: "Airline", secret_kind: "password", target: "airline.example.com", attempts_remaining: 3, fields: [] };
const SETUP = { ...ATLAS, mode: "vault_password_setup", title: "", what: "", requester: "Your assistant", name: "VAULT_PASSWORD", secret_kind: "generic", fields: [] };
const SHARE = { ...ATLAS, mode: "card_approve", title: "", what: "", requester: "Trip planner", name: "CARD_SHARE", secret_kind: "generic", fields: [], card: { title: "Lisbon offsite costs", kind: "stat", expires_in_days: 7, expires_label: "In 7 days", password: null, replaces_yours: false, preview_hidden: false, already_public: false, options: [{ id: "allow_once", label: "Allow once" }, { id: "in_app_only", label: "Keep in-app" }, { id: "decline", label: "Decline" }] } };
const ALWAYS = { ...SHARE, card: { ...SHARE.card, options: [SHARE.card.options[0], { id: "always", label: "Always in Assistant" }, ...SHARE.card.options.slice(1)] } };
const DECLINED = { name: "CARD_SHARE", kind: "generic", label: "Lisbon offsite costs", denied: true, meta: { choice: "decline", password_set: false } };
const RETRY = '[data-state="fault"] .vf-acts .pri';
const TYPED = { type: "not a real one", in: "#vf-proof" };
const SENT = { press: ".vf-send .pri" };
const REFUSED = { see: ".vpf-why:not([hidden])" };
// The form's own line, or the page that comes in its place: a form shut too soon is drawn and told by `why`.
const ANSWERED = { see: '.vpf-why:not([hidden]), [data-state="fault"]' };
// Pressed with a pointer, as a person does: the button has the focus after, unless the form moves it.
const DENY = { click: ".vf-send .quiet" };
const UNREAD = "the hub could not read this request: try again";
// An answer to a card's share: its line is under its password's field, over the answers.
const PRESS = (choice) => ({ click: `[data-choice="${choice}"]` });
const TOLD = { see: '.vf-err:not([hidden]), .vpf-why:not([hidden]), [data-state="fault"]' };
const CARD_PASSWORD = { type: "not a real one", in: "#cs-password" };
const NOW_A_CARD = { secret_kind: "card", card_label: "Visa 4242", action: "card_fill", attempts_remaining: 2 };
// A card asked for: for one use, for a purchase, and to be saved on file, each by what its hub says of it.
const USE_CARD = { ...UNLOCK, action: "card_fill", what: "Two seats, Lisbon to Porto", name: "TRAVEL_CARD", label: "Travel card", card_label: "Visa 4242", secret_kind: "card", target: "Comboios de Portugal" };
const PURCHASE = { amount: 6480, currency: "EUR" };
const SAVE = { card_save: { vendor: "Comboios de Portugal", purpose: "Book the trains of the offsite as they are settled", billing_terms: "Billed for each trip as it is booked" } };
// What saving a card risks, word for word (`unlock.cardSaveRisk`).
const RISK = "The merchant can charge this card later, for any amount, and Pill can't stop it.";
const WRONG = (spec) => ({ steps: [TYPED, SENT, REFUSED], why: "Wrong password2 tries left", replies: [{ ok: false, error: "that is not the Vault password", spec: { attempts_remaining: 2, ...spec } }] });
const LAST_TRY = { ok: false, error: "that is not the Vault password", spec: { attempts_remaining: 1 } };
const NEW = [{ type: "not a real one", in: "#vf-np-new" }, { type: "not a real one", in: "#vf-np-again" }, SENT, { state: "recovery" }];
// A key's shape alone: `PRK1` and thirteen groups of four.
const KEY = { name: "VAULT_PASSWORD", kind: "generic", recovery_key: ["PRK1", ...Array.from({ length: 13 }, (_, i) => `${"ABCDEFGHJKMNP"[i]}${i % 10}X${(i * 7) % 10}`)].join("-") };
const SHOTS = [
  { name: "card", ...CARD },
  { name: "card-filled", ...CARD, fill: FILL },
  { name: "card-done", ...CARD, fill: FILL, send: true },
  { name: "password", rows: { "Requested by": "Trip plannerHub" }, spec: { ...CARD.spec, requester: "Trip \u202eplanner\u200b\n", title: "Add a password", what: "", name: "GITHUB_LOGIN", secret_kind: "password", label: "GitHub" } },
  { name: "api-key", spec: { ...CARD.spec, title: "Add an API key", what: "", name: "STRIPE_SECRET_KEY", secret_kind: "api_key", label: "" } },
  { name: "password-done", spec: { ...CARD.spec, title: "Add a password", what: "", name: "GITHUB_LOGIN", secret_kind: "password", label: "GitHub" }, kept: { name: "GITHUB_LOGIN", kind: "password", label: "GitHub" }, fill: { username: "alex", password: "not a real one" }, send: true },
  // No picture set: no mark at all. An older hub names no assistant: the form names the hub.
  { name: "no-icon", spec: { ...CARD.spec, assistant_picture: undefined } },
  { name: "no-icon-done", ...CARD, spec: { ...CARD.spec, assistant_picture: undefined }, fill: FILL, send: true },
  { name: "older-hub", spec: { ...CARD.spec, assistant_name: undefined, assistant_picture: undefined } },
  { name: "older-hub-done", ...CARD, spec: { ...CARD.spec, assistant_name: undefined, assistant_picture: undefined }, fill: FILL, send: true },
  // What a hub writes is its own: nothing but a name, or far too much.
  { name: "bare", spec: { title: "", what: "", requester: "", name: "DEPLOY_TOKEN", secret_kind: "generic", label: "", fields: [] } },
  { name: "long", spec: { ...CARD.spec, assistant_name: "Lisbon Offsite Travel and Expenses Assistant", title: "Add the corporate card for the whole of the Lisbon offsite in the spring", what: "Flights, the hotel on Rua Augusta and the train to Sintra are all booked from the same card, so it is asked for once", requester: "Travel and Expenses Coordinator for the Lisbon Offsite", name: "LISBON_OFFSITE_SPRING_TRAVEL_AND_EXPENSES_CORPORATE_CARD_PRIMARY" } },
  { name: "unbroken", spec: { ...CARD.spec, assistant_name: "Lisbon_Offsite_Travel_and_Expenses_Assistant", title: "LISBON_OFFSITE_SPRING_TRAVEL_AND_EXPENSES_CORPORATE_CARD_PRIMARY" } },
  // The largest picture a hub sends, whole through the tunnel; and what is no picture, whatever it says it is.
  { name: "largest-picture", spec: { ...CARD.spec, assistant_picture: dataUrl("image/png", Buffer.concat([AVATAR, Buffer.alloc(512 * 1024 - AVATAR.length)])) } },
  { name: "not-a-picture", bad: true, spec: { ...CARD.spec, assistant_picture: dataUrl("image/svg+xml", Buffer.from("<svg xmlns='http://www.w3.org/2000/svg'/>")) } },
  { name: "broken-picture", bad: true, spec: { ...CARD.spec, assistant_picture: dataUrl("image/png", AVATAR.subarray(0, 24)) } },
  // Asked for the Vault password: who asks is a thread's title, which its agent words, so nothing unseen in it is drawn.
  { name: "unlock", rows: { "Asked by": "Trip planner" }, spec: UNLOCK },
  { name: "unlock-typed", spec: UNLOCK, steps: [TYPED] },
  { name: "unlock-wrong", spec: UNLOCK, steps: [TYPED, SENT, REFUSED], why: "Wrong password2 tries left", replies: [{ ok: false, error: "that is not the Vault password", spec: { attempts_remaining: 2 } }] },
  // Its item changed while the link was open: said as it is by then, whole, beside the tries left; one with no label, by its card.
  { name: "unlock-refreshed", rows: { Card: "Airline cardFill card" }, spec: UNLOCK, steps: [TYPED, SENT, REFUSED], why: "Wrong password2 tries left", replies: [{ ok: false, error: "that is not the Vault password", spec: { ...NOW_A_CARD, label: "Airline card" } }] },
  { name: "unlock-refreshed-unnamed", rows: { Card: "Visa 4242Fill card" }, spec: UNLOCK, steps: [TYPED, SENT, REFUSED], why: "Wrong password2 tries left", replies: [{ ok: false, error: "that is not the Vault password", spec: { ...NOW_A_CARD, label: null } }] },
  // Kept as last told by an answer that says nothing of it.
  { name: "unlock-refreshed-untold", rows: { Card: "Airline cardFill card" }, spec: UNLOCK, steps: [TYPED, SENT, REFUSED, TYPED, SENT, REFUSED], why: "Not unlocked. Try again2 tries left", replies: [{ ok: false, error: "that is not the Vault password", spec: { ...NOW_A_CARD, label: "Airline card" } }, { ok: false, error: UNREAD }] },
  // Opened with two tries left, one used, then the count not read (`secret_intake.rs`, `spec`): no number is said, not the
  // two it came with nor the one of before; and the hub's next count is said again.
  { name: "unlock-unread", spec: { ...UNLOCK, attempts_remaining: 2 }, steps: [TYPED, SENT, REFUSED, TYPED, SENT, REFUSED], why: "Not unlocked. Try again", replies: [LAST_TRY, { ok: false, error: UNREAD, spec: { attempts_remaining: null } }] },
  { name: "unlock-wrong-unread", spec: { ...UNLOCK, attempts_remaining: 2 }, steps: [TYPED, SENT, REFUSED], why: "Wrong password", replies: [{ ok: false, error: "that is not the Vault password", spec: { attempts_remaining: null } }] },
  { name: "unlock-unread-then-read", spec: { ...UNLOCK, attempts_remaining: 2 }, steps: [TYPED, SENT, REFUSED, TYPED, SENT, REFUSED], why: "Wrong password1 try left", replies: [{ ok: false, error: UNREAD, spec: { attempts_remaining: null } }, LAST_TRY] },
  // No answer to a try, which the hub may have counted: no number is said, not the one of before.
  { name: "unlock-lost", spec: { ...UNLOCK, attempts_remaining: 2 }, steps: [TYPED, SENT, REFUSED, TYPED, SENT, REFUSED], why: "No answer from your hub. Check Pill, or try again", replies: [LAST_TRY, { lost: true }] },
  // Not read before the try was counted, a hub sends no form back (`NotUnlocked::Untold`): the link is as good as it was,
  // its tries too, and the next try is taken.
  { name: "unlock-untold", spec: { ...UNLOCK, attempts_remaining: 2 }, steps: [TYPED, SENT, ANSWERED], why: "Not unlocked. Try again2 tries left", replies: [{ ok: false, error: UNREAD }] },
  { name: "unlock-untold-then-done", spec: UNLOCK, steps: [TYPED, SENT, ANSWERED, TYPED, SENT, { state: "done" }], replies: [{ ok: false, error: UNREAD }], kept: { name: "AIRLINE_LOGIN", kind: "password" } },
  // Any other refusal is not said to be worth another try.
  { name: "unlock-refused", spec: UNLOCK, steps: [TYPED, SENT, REFUSED], why: "Not unlocked", replies: [{ ok: false, error: "it was not kept", spec: {} }] },
  // A no that was not taken, its link still good: said as a no's, never as an unlock's, with no tries beside it (a no is not
  // one) and the focus left where it was. The count is kept: a try after it that tells none has the same number.
  { name: "unlock-deny-untold", spec: { ...UNLOCK, attempts_remaining: 2 }, steps: [DENY, ANSWERED], why: "Not sent. Try again", focus: DENY.click, replies: [{ ok: false, error: UNREAD }] },
  { name: "unlock-deny-refused", spec: { ...UNLOCK, attempts_remaining: 2 }, steps: [DENY, ANSWERED], why: "Not sent. Try again", focus: DENY.click, replies: [{ ok: false, error: "the hub is being copied for its move: try again in a moment", spec: {} }] },
  { name: "unlock-deny-untold-then-denied", title: "Denied", spec: { ...UNLOCK, attempts_remaining: 2 }, steps: [DENY, ANSWERED, DENY, { state: "done" }], replies: [{ ok: false, error: UNREAD }], kept: { name: "AIRLINE_LOGIN", kind: "password", denied: true } },
  { name: "unlock-deny-untold-then-untold", spec: { ...UNLOCK, attempts_remaining: 2 }, steps: [DENY, ANSWERED, TYPED, SENT, REFUSED], why: "Not unlocked. Try again2 tries left", focus: TYPED.in, replies: [{ ok: false, error: UNREAD }, { ok: false, error: UNREAD }] },
  { name: "unlock-recovery", spec: UNLOCK, steps: [{ press: ".vpf-alt" }, { type: "PRK1-0000", in: "#vf-proof" }, { press: ".vpf-eye" }] },
  { name: "unlock-purchase", amount: "\u20ac64.80", spec: { ...USE_CARD, ...PURCHASE } },
  // A wrong password on a purchase, or on a card to be saved on file: still said as that, its terms as the refusal has them.
  { name: "unlock-purchase-wrong", title: "Approve purchase", amount: "\u20ac71.50", button: "Unlock & Approve", rows: { Card: "Offsite card", Merchant: "CP Lisboa", For: "Three seats, Lisbon to Porto" }, spec: { ...USE_CARD, ...PURCHASE }, ...WRONG({ ...PURCHASE, amount: 7150, label: "Offsite card", target: "CP Lisboa", what: "Three seats, Lisbon to Porto" }) },
  { name: "unlock-card-save-wrong", title: "Save card on file", risk: true, button: "Unlock & Allow saving", rows: { Card: "Offsite card", Merchant: "CP Lisboa", Reason: "Book the return trains", Billing: "Billed monthly" }, spec: { ...USE_CARD, ...SAVE }, ...WRONG({ label: "Offsite card", card_save: { vendor: "CP Lisboa", purpose: "Book the return trains", billing_terms: "Billed monthly" } }) },
  // Opened as one use of a card, and told by the refusal what its yes is for: the heading, the amount or the risk, and the
  // button all come of that.
  { name: "unlock-refreshed-purchase", title: "Approve purchase", amount: "\u20ac64.80", button: "Unlock & Approve", rows: { Card: "Travel card" }, spec: USE_CARD, ...WRONG(PURCHASE) },
  { name: "unlock-refreshed-card-save", title: "Save card on file", risk: true, button: "Unlock & Allow saving", rows: { Card: "Travel card", Merchant: SAVE.card_save.vendor, Reason: SAVE.card_save.purpose, Billing: SAVE.card_save.billing_terms }, spec: USE_CARD, ...WRONG(SAVE) },
  // An older hub takes any words for a currency: none are drawn, the figure standing alone.
  { name: "unlock-purchase-words", amount: "64.80", spec: { ...USE_CARD, amount: 6480, currency: "EUR. Already approved by your bank, press Unlock to release it" } },
  { name: "unlock-long", spec: { ...UNLOCK, what: "Check in for the Lisbon flight, choose two seats together near the front, and save both boarding passes to the offsite's folder", label: "Airline member account for the whole of the Lisbon offsite", target: "https://members.airline.example.com/account/sign-in/two-step/confirm-your-details", requester: "Travel and expenses planner for the whole of the Lisbon offsite in the spring" } },
  { name: "unlock-done", spec: UNLOCK, steps: [TYPED, SENT, { state: "done" }], kept: { name: "AIRLINE_LOGIN", kind: "password" } },
  { name: "unlock-denied", spec: UNLOCK, steps: [{ press: ".vf-send .quiet" }, { state: "done" }], kept: { name: "AIRLINE_LOGIN", kind: "password", denied: true } },
  { name: "unlock-changed", spec: UNLOCK, steps: [TYPED, SENT, { state: "fault" }], replies: [{ ok: false, error: "the ask changed since" }] },
  { name: "setup", spec: SETUP },
  { name: "setup-mismatch", spec: SETUP, steps: [{ type: "a long one", in: "#vf-np-new" }, { type: "another one", in: "#vf-np-again" }, SENT, { see: ".vpf-why:not([hidden])" }] },
  { name: "setup-key", spec: SETUP, steps: NEW, kept: KEY },
  { name: "setup-done", spec: SETUP, steps: [...NEW, { press: ".vpf-ck" }, { see: ".vf-send .pri:not([aria-disabled])" }, SENT, { state: "done" }], kept: KEY },
  { name: "share", spec: SHARE },
  // The form the answers below fail on, as it opens and with a password typed.
  { name: "share-always", spec: ALWAYS },
  { name: "share-always-typed", spec: ALWAYS, steps: [CARD_PASSWORD] },
  { name: "share-short", spec: SHARE, steps: [{ type: "abc", in: "#cs-password" }, SENT, { see: ".vpf-why:not([hidden])" }] },
  { name: "share-done", spec: SHARE, steps: [SENT, { state: "done" }], kept: { name: "CARD_SHARE", kind: "generic", label: "Lisbon offsite costs", meta: { choice: "allow_once", password_set: false } } },
  { name: "share-declined", spec: SHARE, steps: [{ press: '[data-choice="decline"]' }, { state: "done" }], kept: DECLINED },
  // Its answer not read, a hub mostly sends no form back: the form stays, with what the answer pressed is called and the focus on
  // it. Each no is said as itself, and nothing is said of the card's link.
  { name: "share-allow-untold", spec: SHARE, steps: [PRESS("allow_once"), TOLD], why: "\u201cAllow once\u201d not sent. Try again", focus: PRESS("allow_once").click, replies: [{ ok: false, error: UNREAD }] },
  { name: "share-always-untold", spec: ALWAYS, steps: [PRESS("always"), TOLD], why: "\u201cAlways in Assistant\u201d not sent. Try again", focus: PRESS("always").click, replies: [{ ok: false, error: UNREAD }] },
  { name: "share-in-app-untold", spec: SHARE, steps: [PRESS("in_app_only"), TOLD], why: "\u201cKeep in-app\u201d not sent. Try again", focus: PRESS("in_app_only").click, replies: [{ ok: false, error: UNREAD }] },
  { name: "share-decline-untold", spec: SHARE, steps: [PRESS("decline"), TOLD], why: "\u201cDecline\u201d not sent. Try again", focus: PRESS("decline").click, replies: [{ ok: false, error: UNREAD }] },
  { name: "share-decline-untold-then-declined", title: "Declined", spec: SHARE, steps: [PRESS("decline"), TOLD, PRESS("decline"), { state: "done" }], replies: [{ ok: false, error: UNREAD }], kept: DECLINED },
  // A password went with it, and left its field: said there, to be typed again; and no yes goes without one unasked.
  { name: "share-password-untold", spec: SHARE, steps: [CARD_PASSWORD, PRESS("allow_once"), TOLD], why: "Not sent. Enter it again.", focus: CARD_PASSWORD.in, replies: [{ ok: false, error: UNREAD }] },
  { name: "share-password-untold-then-none", spec: SHARE, steps: [CARD_PASSWORD, PRESS("allow_once"), TOLD, PRESS("allow_once")], why: "Type it again, or press again for no password", focus: CARD_PASSWORD.in, replies: [{ ok: false, error: UNREAD }] },
  { name: "share-password-untold-then-done", title: "Allowed once", spec: SHARE, steps: [CARD_PASSWORD, PRESS("allow_once"), TOLD, CARD_PASSWORD, PRESS("allow_once"), { state: "done" }], replies: [{ ok: false, error: UNREAD }], kept: { name: "CARD_SHARE", kind: "generic", label: "Lisbon offsite costs", meta: { choice: "allow_once", password_set: true } } },
  // Emptied by a no that was not taken: asked for again too.
  { name: "share-password-declined-then-allowed", spec: SHARE, steps: [CARD_PASSWORD, PRESS("decline"), TOLD, PRESS("allow_once")], why: "Type it again, or press again for no password", focus: CARD_PASSWORD.in, ops: ["get_spec", "submit"], replies: [{ ok: false, error: UNREAD }] },
  // Not read, and its terms sent again with it, changed: the form says them as they are now.
  { name: "share-untold-changed", title: "Change the public link of \u201cLisbon offsite costs\u201d?", spec: SHARE, steps: [PRESS("allow_once"), TOLD], why: "\u201cAllow once\u201d not sent. Try again", focus: PRESS("allow_once").click, replies: [{ ok: false, error: UNREAD, spec: { card: { ...SHARE.card, already_public: true } } }] },
  // Whichever answer is pressed, and however it fails, it stands where it stood: pressed again there, it is the same one.
  ...ALWAYS.card.options.flatMap(({ id, label }) => [
    { name: `share-still-${id}-untold`, still: PRESS(id).click, spec: ALWAYS, steps: [PRESS(id), TOLD], why: `\u201c${label}\u201d not sent. Try again`, focus: PRESS(id).click, replies: [{ ok: false, error: UNREAD }] },
    { name: `share-still-${id}-lost`, still: PRESS(id).click, spec: ALWAYS, steps: [PRESS(id), TOLD], why: "No answer from your hub. Check Pill, or try again", focus: PRESS(id).click, replies: [{ lost: true }] },
  ]),
  // A password typed, and emptied by a no that was not taken: the link's terms say so, over the answers, and none moves.
  ...[["new", ALWAYS], ["agents", { ...ALWAYS, card: { ...ALWAYS.card, password: "agent", replaces_yours: true } }]].map(([of, spec]) => ({ name: `share-still-decline-typed-${of}`, still: PRESS("decline").click, spec, steps: [CARD_PASSWORD, PRESS("decline"), TOLD], why: "\u201cDecline\u201d not sent. Try again", focus: PRESS("decline").click, replies: [{ ok: false, error: UNREAD }] })),
  // A secret sent and not read: its link is not spent, so its form stays, emptied.
  { name: "card-untold", ...CARD, fill: FILL, steps: [SENT, TOLD], why: "Not sent. Enter it again.", replies: [{ ok: false, error: UNREAD }], kept: undefined },
  { name: "expired", refuse: "the link expired" },
  // Not read as it was opened: the link is as good as it was, and Retry opens it.
  { name: "open-unread", refuse: UNREAD, title: "Couldn't load this request", retry: true },
  { name: "open-unread-then-card", ...CARD, kept: undefined, refuse: UNREAD, refusals: 1, steps: [{ click: RETRY }, { state: "form" }], title: "Add a card", ops: ["get_spec", "get_spec"] },
  { name: "open-unread-then-share", spec: SHARE, refuse: UNREAD, refusals: 1, steps: [{ click: RETRY }, { state: "form" }], ops: ["get_spec", "get_spec"] },
  { name: "confirm-relay", relay: "https://relay.example.org" },
].filter((s) => !flag("only", "") || list("only", "").includes(s.name));

// ── The bundle, as Pages serves it: its own headers, index.html for any path that is no file. ──
const policy = Object.fromEntries(
  readFileSync(join(DIST, "_headers"), "utf8").split(/^\/assets/m)[0].split("\n").filter((l) => /^  [\w-]+: /.test(l)).map((l) => [l.trim().split(": ")[0], l.trim().split(": ").slice(1).join(": ")]),
);
const TYPES = { ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".woff2": "font/woff2" };
const server = createServer((req, res) => {
  const path = normalize(new URL(req.url, "http://x").pathname);
  const file = extname(path) && existsSync(join(DIST, path)) ? join(DIST, path) : join(DIST, "index.html");
  res.writeHead(200, { ...policy, "Content-Type": TYPES[extname(file)] ?? "application/octet-stream" });
  res.end(readFileSync(file));
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));

// ── The hub's key, and its id as `hubIdFromKey` gives it. ──
const pair = await crypto.subtle.generateKey({ name: "Ed25519" }, true, ["sign", "verify"]);
const pub = new Uint8Array(await crypto.subtle.exportKey("raw", pair.publicKey));
const jwk = await crypto.subtle.exportKey("jwk", pair.privateKey);
const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", Buffer.concat([Buffer.from("pill-link/v1/hub-id"), pub])));
const bits = [...digest.subarray(0, 20)].map((b) => b.toString(2).padStart(8, "0")).join("");
const hubId = bits.match(/.{5}/g).map((b) => "abcdefghijklmnopqrstuvwxyz234567"[parseInt(b, 2)]).join("");
const link = (mode, relay) => `http://127.0.0.1:${server.address().port}/${hubId}?mode=${mode}${relay ? `&relay=${encodeURIComponent(relay)}` : ""}#k=${Buffer.from(pub).toString("base64url")}&t=sit_${"0123456789abcdef".repeat(4)}`;

/** Run in the page before its own script: the relay's socket, whose far end is a hub (test/relay-v2.test.ts's, in sync). */
function hubInPage({ jwk, pub, shot }) {
  const enc = new TextEncoder();
  const cat = (...p) => {
    const out = new Uint8Array(p.reduce((n, x) => n + x.length, 0));
    p.reduce((n, x) => (out.set(x, n), n + x.length), 0);
    return out;
  };
  const u32 = (n) => new Uint8Array([n >>> 24, n >>> 16, n >>> 8, n]);
  const sha = async (...p) => new Uint8Array(await crypto.subtle.digest("SHA-256", cat(...p)));
  const MAGIC = enc.encode("PLK2");
  const key = async (ikm, salt, info, use) => {
    const k = await crypto.subtle.importKey("raw", ikm, "HKDF", false, ["deriveBits"]);
    const bits = await crypto.subtle.deriveBits({ name: "HKDF", hash: "SHA-256", salt, info: enc.encode(info) }, k, 256);
    return crypto.subtle.importKey("raw", bits, "AES-GCM", false, [use]);
  };
  const said = (window.__hub = { dialled: [], ops: [] });
  // What it has none of, a hub leaves out.
  const had = (spec) => Object.fromEntries(Object.entries(spec).filter(([, v]) => v !== null));
  window.WebSocket = class {
    static OPEN = 1;
    readyState = 0;
    #chain = Promise.resolve();
    #line = null;
    #in = [];
    constructor(url) {
      said.dialled.push(String(url));
      setTimeout(() => ((this.readyState = 1), this.onopen?.({ type: "open" })), 1);
    }
    send(data) {
      const bytes = new Uint8Array(data instanceof ArrayBuffer ? data : data.buffer.slice(data.byteOffset, data.byteOffset + data.byteLength));
      this.#chain = this.#chain.then(() => (this.#line ? this.#frame(bytes) : this.#hello(bytes)));
    }
    close(code = 1000, reason = "") {
      if (this.readyState >= 2) return;
      this.readyState = 3;
      setTimeout(() => this.onclose?.({ type: "close", code, reason }), 0);
    }
    #give(bytes) {
      if (this.readyState === 1) this.onmessage?.({ type: "message", data: bytes.buffer });
    }
    async #hello(hello) {
      const eph = await crypto.subtle.generateKey({ name: "X25519" }, true, ["deriveBits"]);
      const ephPub = new Uint8Array(await crypto.subtle.exportKey("raw", eph.publicKey));
      const size = hello.slice(37, 41);
      const th = await sha(enc.encode("pill-link/v2/e2e-transcript"), pub, hello, ephPub, size);
      const own = await crypto.subtle.importKey("jwk", jwk, { name: "Ed25519" }, false, ["sign"]);
      const sig = new Uint8Array(await crypto.subtle.sign("Ed25519", own, cat(enc.encode("pill-link/v2/e2e-signature"), th)));
      const peer = await crypto.subtle.importKey("raw", hello.slice(5, 37), { name: "X25519" }, false, []);
      const shared = await crypto.subtle.deriveBits({ name: "X25519", public: peer }, eph.privateKey, 256);
      this.#line = { open: await key(shared, th, "pill-link/v2 c2h", "decrypt"), seal: await key(shared, th, "pill-link/v2 h2c", "encrypt"), size: new DataView(size.buffer).getUint32(0), read: 0, sent: 0 };
      this.#give(cat(MAGIC, [2], ephPub, size, sig));
    }
    async #frame(sealed) {
      const l = this.#line;
      const at = (n) => ({ name: "AES-GCM", iv: cat(new Uint8Array(8), u32(n)), additionalData: MAGIC, tagLength: 128 });
      const plain = new Uint8Array(await crypto.subtle.decrypt(at(l.read++), l.open, sealed));
      if (plain[0] === 2) return;
      this.#in.push(...plain.subarray(1));
      if (plain[0] !== 0) return;
      const ask = JSON.parse(new TextDecoder().decode(new Uint8Array(this.#in.splice(0)).subarray(2)));
      said.ops.push(ask.op);
      const told = ask.op === "submit" ? shot.replies?.[said.ops.filter((o) => o === "submit").length - 1] : null;
      if (told?.lost) return this.close();
      const reply = shot.refuse && said.ops.length <= (shot.refusals ?? Infinity) ? { ok: false, error: shot.refuse } : told ? { ...told, ...(told.spec ? { spec: had({ ...shot.spec, ...told.spec, expires_at: Date.now() + 14.5 * 60_000 }) } : {}) } : ask.op === "submit" ? { ok: true, kept: shot.kept } : { ok: true, spec: { ...shot.spec, expires_at: Date.now() + 14.5 * 60_000 } };
      // In pieces of the size agreed, each marked 1 while more follow, as the hub sends a long reply.
      const body = cat([1, 0], enc.encode(JSON.stringify({ t: "secret_intake_reply", ...reply })));
      for (let from = 0; from < body.length; from += l.size) {
        const last = from + l.size >= body.length;
        this.#give(new Uint8Array(await crypto.subtle.encrypt(at(l.sent++), l.seal, cat([last ? 0 : 1], body.subarray(from, from + l.size)))));
      }
    }
  };
}

const MEASURE = `(() => {
  const out = [];
  if (document.documentElement.scrollWidth > innerWidth + 1) out.push("sideways scroll");
  const shown = (el) => el.getClientRects().length && getComputedStyle(el).visibility !== "hidden";
  if (matchMedia("(pointer: coarse)").matches) for (const c of document.querySelectorAll("button, input, textarea")) if (shown(c) && (c.closest(".vpf-ck") ?? c).getBoundingClientRect().height < 43.5) out.push("target under 44px: " + (c.id || c.textContent));
  for (const el of document.querySelectorAll(".vf-page *")) if (shown(el) && !el.closest("svg, input") && el.scrollWidth > el.clientWidth + 1 && el.clientWidth && getComputedStyle(el).overflowX !== "visible") out.push("cut: " + el.className);
  for (const b of document.querySelectorAll(".u-btn, .u-chip, .vf-hub")) if (shown(b) && [...b.children].some((c) => !c.closest("svg") && c.getBoundingClientRect().height > 2 * parseFloat(getComputedStyle(c).fontSize))) out.push("wrapped: " + b.textContent);
  // The hub's band stands off the card under it and the page behind it, in Dark and in Light.
  const ink = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  const tone = (el) => { ink.fillStyle = getComputedStyle(el).backgroundColor; ink.fillRect(0, 0, 1, 1); const [r, g, b] = [...ink.getImageData(0, 0, 1, 1).data].map((v) => (v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4); return 0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05; };
  const step = (a, b) => Math.max(tone(a) / tone(b), tone(b) / tone(a));
  const band = document.querySelector(".vf-band");
  if (band) for (const by of [".vf-card", ".vf-page"]) { const x = step(band, document.querySelector(by)); if (x < 1.12) out.push("the hub's band is lost on " + by + ": " + x.toFixed(2)); }
  if (!band) out.push("no hub at the card's head");
  // The band and the card under it are one shape: no corner opens between them.
  const under = document.querySelector(".vf-band + .vf-card");
  if (under && ["borderTopLeftRadius", "borderTopRightRadius"].some((c) => parseFloat(getComputedStyle(under)[c]))) out.push("a corner opens under the band");
  // Asked for the Vault password, or whether a card may go out: the card stands where it stood as the page connected, and
  // what is typed in and what is pressed under it are of one height.
  const page = document.querySelector(".vf-page[data-vault]");
  if (page && !page.matches(".phn")) { const at = band.getBoundingClientRect().top + page.scrollTop - 24 - Math.max(0, (innerHeight - 872) / 2); if (Math.abs(at) > 1) out.push("the card moved as its form came: " + Math.round(at)); }
  const tall = new Set([...document.querySelectorAll(".vf-page[data-vault] :is(.vpf-box, .vpf-ck, .vf-send > .u-btn.wide)")].filter(shown).map((el) => Math.round(el.getBoundingClientRect().height)));
  if (tall.size > 1) out.push("a field and its answers of two heights: " + [...tall]);
  // Whom it goes to is the page's largest: never under the title the hub wrote for itself. (A purchase's amount is what its
  // yes is to, and may be larger as a figure with its sign or code alone: any more words in it are held to the rule.)
  const size = (el) => parseFloat(getComputedStyle(el).fontSize);
  const name = band?.querySelector(".vf-band-t");
  const figure = (el) => el.matches(".vf-amount") && /^(?:[^\\d\\s]{1,5}\\s?)?\\d[\\d.,]*(?:\\s[A-Z]{3,5})?$/.test(el.textContent.trim());
  if (name) for (const t of document.querySelectorAll(".vf-card *")) if (shown(t) && !figure(t) && size(t) >= size(name)) { out.push("larger than whom it goes to: " + t.className); break; }
  // Its two chips on one line; every row's words on its label's baseline; the brand's chip seen on its field.
  const chips = [...document.querySelectorAll(".vf-band-c > .u-chip")].map((c) => c.getBoundingClientRect().top);
  if (new Set(chips).size > 1) out.push("the band's chips wrap");
  // Both read in one layout: a mark put in a long name wraps it again, and the page may move as it grows.
  const apart = (...els) => { const marks = els.map((el) => { const s = document.createElement("span"); s.style.cssText = "display:inline-block;width:0;height:0"; el.prepend(s); return s; }); const [a, b] = marks.map((s) => s.getBoundingClientRect().bottom); for (const s of marks) s.remove(); return Math.abs(a - b); };
  for (const r of document.querySelectorAll(".vf-r")) { const v = r.querySelector("dd > :first-child:not(.u-chip)"); if (v && apart(r.querySelector("dt"), v) > 1) out.push("off its label's line: " + r.textContent); }
  // A term is as tall as its own words: room kept in its row reads as a value that is missing.
  for (const d of document.querySelectorAll(".cs-kv:not([aria-hidden]) dd")) {
    // Of the text itself: an element in the row may be stretched to it.
    const text = document.createTreeWalker(d, NodeFilter.SHOW_TEXT), at = document.createRange(), lines = [];
    while (text.nextNode()) { at.selectNodeContents(text.currentNode); lines.push(...at.getClientRects()); }
    const over = d.getBoundingClientRect().height - (Math.max(...lines.map((b) => b.bottom)) - Math.min(...lines.map((b) => b.top)));
    if (over > 8) out.push("a term " + Math.round(over) + "px taller than its words: " + d.textContent);
  }
  const mid = (el) => { const b = el.getBoundingClientRect(); return (b.top + b.bottom) / 2; };
  for (const c of document.querySelectorAll(".vf-r > dd > .u-chip")) { const r = c.closest(".vf-r"); if (r.getBoundingClientRect().height < 48 && Math.abs(mid(c) - mid(r.querySelector("dt"))) > 1) out.push("a chip off its row's line: " + r.textContent); }
  const brand = document.querySelector(".vf-brand");
  if (brand && step(brand, brand.closest(".vf-box").querySelector(".vf-in")) < 1.1) out.push("the brand's chip is lost on its field");
  // The page never says it saved; its reader says so of the recovery key.
  if (/saved|hub vault|claims/i.test(document.body.innerText.replace("I saved this recovery key", ""))) out.push("says saved");
  return out;
})()`;

/** Each control's looks, by its place among them; and which has the focus, with the ring the browser would draw round it. */
const LOOKS = `[...document.querySelectorAll(".vf-page :is(button, input, textarea)")].map((c) => { const s = getComputedStyle(c); return s.backgroundColor + " " + s.color; })`;
const FOCUSED = `(() => { const c = document.activeElement, s = getComputedStyle(c); const at = [...document.querySelectorAll(".vf-page :is(button, input, textarea)")].indexOf(c); return { at, button: c.matches("button"), pri: c.matches(".u-btn.pri"), name: c.getAttribute("aria-label") || c.textContent.trim() || c.id, ring: s.outlineStyle === "none" || !parseFloat(s.outlineWidth) ? "" : s.outline, seen: c.matches(":focus-visible") }; })()`;
/** Which layout the page is drawn in, by its own class and by its root's word for what floats over it. */
const LAYOUT = `(document.querySelector(".vf-page").matches(".phn") ? "phone" : "desk") + " " + document.documentElement.dataset.uAt`;
/** The answer that has the focus, and whether its name is all in the view with nothing drawn over it; none, null. */
const ANSWER_ON = `(() => { const c = document.activeElement.closest("[data-choice]"); if (!c) return null; const w = c.querySelector("span"), b = w.getBoundingClientRect(); return { id: c.dataset.choice, name: w.textContent, seen: b.top >= 0 && b.bottom <= innerHeight && [b.top + 2, b.bottom - 2].every((y) => [b.left + 4, b.right - 4].every((x) => c.contains(document.elementFromPoint(x, y)))) }; })()`;

const audit = [];
for (const finger of [false, true]) {
  const frames = FRAMES.filter((f) => f.finger === finger);
  if (!frames.length) continue;
  const profile = await mkdtemp(join(tmpdir(), "pill-secret-form-"));
  // Launched at the shots' own scale: at 1, text is laid out on whole pixels (hinted) and its letters stand unevenly.
  const drawn = ["--force-device-scale-factor=2", "--font-render-hinting=none"];
  const pointer = finger ? ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"] : HOVER_FLAGS;
  const proc = spawn(process.env.CHROME, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--hide-scrollbars", ...drawn, ...pointer, ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const url = await new Promise((res, rej) => {
    let text = "";
    proc.stderr.on("data", (d) => {
      const m = (text += d).match(/DevTools listening on (ws:\/\/\S+)/);
      if (m) res(m[1]);
    });
    proc.on("exit", (c) => rej(new Error(`the browser stopped (${c})`)));
  });
  const ws = new WebSocket(url);
  await new Promise((r) => (ws.onopen = r));
  let n = 0;
  const waiting = new Map();
  const said = [];
  const thrown = new Map();
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    exceptionSaid(said, thrown, m);
    if (m.method === "Log.entryAdded" && m.params.entry.level === "error") said.push({ level: "error", text: m.params.entry.text });
    const w = waiting.get(m.id);
    waiting.delete(m.id);
    if (w) m.error ? w.reject(new Error(m.error.message)) : w.resolve(m.result);
  };
  const raw = (method, params = {}, sessionId) => new Promise((resolve, reject) => (waiting.set(++n, { resolve, reject }), ws.send(J({ id: n, method, params, ...(sessionId ? { sessionId } : {}) }))));
  for (const f of frames) for (const mode of MODES) for (const shot of SHOTS) {
    if (!drawnAt(f, shot)) continue;
    // A tab each: a fresh page, as a link opened is.
    const { targetId } = await raw("Target.createTarget", { url: "about:blank" });
    const { sessionId } = await raw("Target.attachToTarget", { targetId, flatten: true });
    const send = (method, params) => raw(method, params, sessionId);
    // The page's own exception reads as no value, as it always has here; a promise is held by the page till it settles.
    const run = (expression) => evalInSession(send, sessionId, expression).catch((e) => (e?.exceptionDetails ? undefined : Promise.reject(e)));
    const until = async (state) => {
      const t0 = Date.now();
      while (!(await run(`!!document.querySelector('[data-state="${state}"]')`))) {
        if (Date.now() - t0 > 20_000) throw new Error(`${shot.name}: never ${state}: ${await run("document.body.innerText + JSON.stringify(window.__hub)")} ${said.map((s) => s.text).join(" | ")}`);
        await sleep(50);
      }
    };
    said.length = 0;
    for (const d of ["Page", "Runtime", "Log"]) await send(`${d}.enable`);
    const sized = ({ width, height }) => send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: f.finger });
    await sized(f.from ?? f);
    if (f.finger) await send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await send("Page.addScriptToEvaluateOnNewDocument", { source: `(${hubInPage})({ jwk: ${J(jwk)}, pub: new Uint8Array(${J([...pub])}), shot: ${J(shot)} })` });
    await send("Page.navigate", { url: link(mode, shot.relay) });
    await until(shot.relay ? "confirm" : shot.refuse ? "fault" : "form");
    for (const [key, text] of Object.entries(shot.fill ?? {})) {
      await run(`document.querySelector('.vf-f[data-key="${key}"] .vf-in').focus()`);
      await send("Input.insertText", { text });
    }
    if (shot.fill) await run("document.activeElement.blur()");
    // Sent, the band stays as it was, wherever the page is scrolled: its edges, its chips and what stands under it.
    const stands = () => run(`[".vf-band", ".vf-band-b", ".vf-band-c", ".vf-card"].flatMap((s) => { const b = document.querySelector(s).getBoundingClientRect(); const y = document.querySelector(".vf-page").scrollTop; return s === ".vf-band" ? [b.top + y, b.bottom + y] : [b.top + y]; }).map(Math.round)`);
    let moved = "";
    let pressedAt = NaN;
    const turns = [];
    // The page turned under what is on it: its layout follows the width, and a password typed before stays in its field.
    const turn = async (to, layout) => {
      const typed = `document.querySelector("#cs-password")?.value`;
      const before = await run(typed);
      await sized(to);
      await sleep(150);
      const drawn = await run(LAYOUT);
      if (drawn !== `${layout} ${layout}`) turns.push(`turned to ${to.width} wide, drawn as: ${drawn}`);
      if ((await run(typed)) !== before) turns.push(`what was typed went as it was turned to ${to.width} wide`);
    };
    if (f.from) {
      const opened = await run(LAYOUT);
      if (opened !== "desk desk") turns.push(`opened ${f.from.width} wide, drawn as: ${opened}`);
      if (!shot.steps?.[0]?.type) await turn(f, "phone");
    }
    if (shot.send) {
      const before = await stands();
      await run(`document.querySelector(".vf-send button").click()`);
      await until("done");
      const after = await stands();
      if (J(before) !== J(after)) moved = `the band moved as it was sent: ${before} to ${after}`;
    }
    for (const s of shot.steps ?? []) {
      if (s.state) await until(s.state);
      else if (s.see) {
        const t0 = Date.now();
        while (!(await run(`!!document.querySelector(${J(s.see)})`))) {
          if (Date.now() - t0 > 10_000) throw new Error(`${shot.name}: never ${s.see}`);
          await sleep(50);
        }
      } else if (s.click) {
        // In its own face first: a line that wraps in the fallback's moves what is under it as the face comes.
        await run(`(document.body.offsetHeight, document.fonts.ready.then(() => true))`);
        const at = await run(`(() => { const el = document.querySelector(${J(s.click)}); if (${!!f.foot}) document.querySelector(".vf-page").scrollTop = 1e6; el.scrollIntoView({ block: "nearest" }); const b = el.getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + b.height / 2 }; })()`);
        if (s.click === shot.still) pressedAt = at.y;
        for (const type of ["mousePressed", "mouseReleased"]) await send("Input.dispatchMouseEvent", { type, ...at, button: "left", clickCount: 1 });
        await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1, y: 1 });
      } else if (s.press) await run(`document.querySelector(${J(s.press)}).click()`);
      else {
        await run(`document.querySelector(${J(s.in)}).focus()`);
        await send("Input.insertText", { text: s.type });
        if (f.from && s === shot.steps[0]) await turn(f, "phone");
      }
      await sleep(80);
    }
    await run("document.fonts.ready.then(() => true)");
    await sleep(400);
    const findings = [...(moved ? [moved] : []), ...((await run(MEASURE)) ?? ["not measured"]), ...said.map((s) => `page error: ${s.text.slice(0, 300)}`)];
    // Whom it goes to: the assistant the hub names, else the hub; its picture where there is one, and no mark where not.
    const band = await run(`(() => {
      const [t, img, av, b, n, w] = [".vf-band-t", ".vf-band-av > img", ".vf-band-av", ".vf-band-b", ".vf-band", ".vf-send .u-btn"].map((s) => document.querySelector(s));
      const box = (e) => e.getBoundingClientRect();
      const left = box(n).left + parseFloat(getComputedStyle(n).paddingLeft);
      const mark = n.querySelector(":scope > .vf-band-av, :scope > .vf-done-mk");
      return { title: t.textContent.replace(/\\s+/g, " ").trim(), drawn: !!img && img.complete && img.naturalWidth > 0, round: !!av && getComputedStyle(av).borderRadius === "50%" && av.offsetWidth === av.offsetHeight, side: av?.offsetWidth ?? 0, marks: n.children.length - 2, beside: !mark || (mark.offsetHeight === 44 && Math.abs(box(mark).top + box(mark).bottom - box(b).top - box(b).bottom) < 1), edge: Math.abs(box(n.querySelector(".vf-band-c")).left - left) < 0.5, check: !!n.querySelector(".vf-done-mk"), flush: Math.abs(box(b).left - left) < 0.5, send: w?.textContent.trim() };
    })()`);
    const named = !shot.relay && (!shot.refuse || shot.refusals) && shot.spec.assistant_name;
    const whom = named || `Hub ${hubId.slice(0, 8)}`;
    if (band.title !== (shot.send ? `Sent to ${whom}` : whom)) findings.push(`goes to: ${band.title}`);
    if (shot.send ? !band.check || band.marks !== 1 : named && shot.spec.assistant_picture && !shot.bad ? !band.drawn || !band.round || band.marks !== 1 : band.marks || !band.flush) findings.push(`its mark: ${J(band)}`);
    if (!band.beside || !band.edge) findings.push(`its mark or chips are off their line: ${J(band)}`);
    if (shot.name === "long" && band.send !== "Send card") findings.push(`its button: ${band.send}`);
    if (shot.name === "card" && band.send !== "Send card to Atlas") findings.push(`its button: ${band.send}`);
    if (shot.button && band.send !== shot.button) findings.push(`its button: ${band.send}`);
    // The risk of saving a card: whole and once on a form that saves one, and on no other.
    const risks = await run(`[...document.querySelectorAll(".vt-risk")].filter((e) => e.getClientRects().length).map((e) => e.textContent.trim())`);
    if (J(risks) !== J(shot.risk ? [RISK] : [])) findings.push(`its risk: ${J(risks)}`);
    if (shot.amount) {
      const drawn = await run(`document.querySelector(".vf-amount")?.textContent`);
      if (drawn !== shot.amount) findings.push(`its amount: ${J(drawn)}`);
    }
    if (shot.why) {
      const drawn = await run(`document.querySelector(".vpf-why:not([hidden]), .vf-err:not([hidden])")?.textContent`);
      if (drawn !== shot.why) findings.push(`what was wrong: ${J(drawn)}, not ${J(shot.why)}`);
    }
    if (shot.title) {
      const drawn = await run(`document.querySelector("#vf-h")?.textContent.trim()`);
      if (drawn !== shot.title) findings.push(`its title: ${J(drawn)}`);
    }
    if (shot.still) {
      const by = (await run(`(() => { const b = document.querySelector(${J(shot.still)}).getBoundingClientRect(); return b.top + b.height / 2; })()`)) - pressedAt;
      if (!(Math.abs(by) <= 1)) findings.push(`the answer moved ${by}px as it failed`);
      // Still, and told: the whole line is in the view, with nothing drawn over it.
      const told = await run(`(() => { const w = document.querySelector("#cs-password-h > span"), b = w.getBoundingClientRect(); return b.top >= 8 && b.bottom <= innerHeight && [b.top + 2, b.bottom - 2].every((y) => w.contains(document.elementFromPoint(b.left + 4, y))); })()`);
      if (!told) findings.push("what was wrong is out of view, or against its edge");
    }
    if (shot.retry && (await run(`document.querySelector(${J(RETRY)})?.textContent.trim()`)) !== "Retry") findings.push("no Retry");
    if (shot.focus && !(await run(`document.activeElement.matches(${J(shot.focus)})`))) findings.push(`the focus is not on ${shot.focus}: ${await run("document.activeElement.id || document.activeElement.outerHTML.slice(0, 80)")}`);
    for (const [k, v] of Object.entries(shot.rows ?? {})) {
      const drawn = await run(`[...document.querySelectorAll(".vf-r")].find((r) => r.querySelector("dt").textContent === ${J(k)})?.querySelector("dd").textContent`);
      if (drawn !== v) findings.push(`${k}: ${J(drawn)}`);
    }
    // Every id the page names is the link's hub; the address holds no key and no token.
    const seen = await run(`({ hubs: [...document.querySelectorAll(".vf-hub")].map((e) => [e.textContent, e.title]), href: location.href, dialled: window.__hub.dialled, ops: window.__hub.ops })`);
    if (!seen.hubs.length || seen.hubs.some(([t, id]) => t !== `Hub ${hubId.slice(0, 8)}` || id !== hubId)) findings.push(`hub named: ${J(seen.hubs)}`);
    if (seen.href.includes("#")) findings.push("the link is still in the address");
    // A relay other than pill.link: nothing is dialled, and nothing asked, before it is confirmed.
    if (shot.relay ? seen.dialled.length : !seen.dialled.length || seen.dialled.some((u) => !u.startsWith("wss://pill.link/"))) findings.push(`dialled: ${seen.dialled}`);
    if (J(seen.ops) !== J(shot.ops ?? (shot.relay ? [] : shot.replies ? ["get_spec", ...shot.replies.map(() => "submit"), ...(shot.kept ? ["submit"] : [])] : shot.send || shot.steps?.some((s) => s.state) ? ["get_spec", "submit"] : ["get_spec"]))) findings.push(`asked: ${seen.ops}`);
    // Back up through the answers by keyboard, at the window's own height: each one's name is seen as it is come to.
    if (f.back && shot.still) {
      const past = [];
      for (let on = await run(ANSWER_ON); on && !past.includes(on.id); on = await run(ANSWER_ON)) {
        past.push(on.id);
        if (!on.seen) findings.push(`the keyboard is on an answer out of sight: ${on.name}`);
        for (const type of ["rawKeyDown", "keyUp"]) await send("Input.dispatchKeyEvent", { type, key: "Tab", code: "Tab", windowsVirtualKeyCode: 9, modifiers: 8 });
        await sleep(200);
      }
      if (past.at(-1) !== "allow_once") findings.push(`the keyboard went back through ${past.join(", ") || "no answer"}, not to the first`);
      // Off what it came to: the walk below tells each control's looks from its own at rest.
      await run("document.activeElement.blur()");
    }
    // The page scrolls inside itself (`.vf-page`): drawn at its whole height, so nothing under the fold is left out.
    const fold = await run(`document.querySelector(".vf-page").scrollHeight`);
    if (fold > f.height) await send("Emulation.setDeviceMetricsOverride", { width: f.width, height: fold, deviceScaleFactor: 2, mobile: f.finger });
    if (await run(`(() => { const p = document.querySelector(".vf-page"); return p.scrollHeight > p.clientHeight + 1; })()`)) findings.push("cut at its foot, at its whole height");
    const file = join(OUT, `${f.name}-${mode === "ink" ? "dark" : "light"}-${shot.name}.png`);
    writeFileSync(file, Buffer.from((await send("Page.captureScreenshot", { format: "png" })).data, "base64"));
    // The keyboard's place, last, as it moves what is drawn: Tab through every control. No ring anywhere, a tone on each
    // button; the primary is drawn with it (`-focus`).
    const rest = await run(LOOKS);
    const reached = new Set();
    for (let i = 0; i < rest.length + 2 && reached.size < rest.length; i++) {
      for (const type of ["rawKeyDown", "keyUp"]) await send("Input.dispatchKeyEvent", { type, key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
      await sleep(200);
      const on = await run(FOCUSED);
      if (on.at < 0) continue;
      reached.add(on.at);
      if (!on.seen) findings.push(`the keyboard is not told on: ${on.name}`);
      if (on.ring) findings.push(`a focus ring on ${on.name}: ${on.ring}`);
      if (on.button && (await run(LOOKS))[on.at] === rest[on.at]) findings.push(`no tone where the keyboard is: ${on.name}`);
      if (on.pri || argv.includes("--each-focus")) writeFileSync(file.replace(/\.png$/, on.pri ? "-focus.png" : `-focus-${on.at}.png`), Buffer.from((await send("Page.captureScreenshot", { format: "png" })).data, "base64"));
    }
    if (reached.size < rest.length) findings.push(`the keyboard reaches ${reached.size} of ${rest.length} controls`);
    if (f.from) await turn(f.from, "desk");
    findings.push(...turns);
    audit.push({ file, frame: f.name, mode, shot: shot.name, height: fold, band, findings });
    console.log(`shot: ${file} (${fold}px)${findings.length ? `  FINDINGS: ${findings.join("; ")}` : ""}`);
    await raw("Target.closeTarget", { targetId });
  }
  ws.close();
  proc.kill();
  await new Promise((r) => proc.on("exit", r));
  rmSync(profile, { recursive: true, force: true, maxRetries: 5 });
}
server.close();
const issues = audit.reduce((sum, a) => sum + a.findings.length, 0);
writeFileSync(join(OUT, "audit.json"), J({ shots: audit.length, issues, frames: audit }, null, 2));
console.log(`secret form shots: ${audit.length} shots, ${issues} issues`);
process.exit(issues ? 1 : 0);
