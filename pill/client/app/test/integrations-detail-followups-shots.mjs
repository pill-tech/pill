// Pictures of the integration pages' follow-ups (itm_01MAYYQSG0QS95T3E2DS3RKEGB, itm_01MAZ7D3C934Y1CFT0QF2MA0JN), in the real
// app against its own hub (integrations-gallery.mjs has the sizes, the modes and the sheets). Not a test: it says what it
// could not reach, or did not find as asked, and exits 1 for it.
//
//   1-detail    signed-out: Linear, one profile signed out as the hub says it, one kept at an Admin it no longer offers:
//               no Last error, no Admin; signed-out-says: signed out for a reason of its own, with no way to this very page
//   2-offer     preload: AWS before the machines have come, Connect in its place and waiting; ready: come (nothing under it
//               has moved); none: come, and none connected
//   3-browser   preload, preload-rest: Your Browser while its profiles are on their way; machines: while the machines are;
//               settled, settled-rest: both come; unpaired: no browser paired, the machines on their way: Pair browser
//   4-profile   access: every Dia profile; last: Disconnect Dia; confirm: its question; one-of-two: Remove profile;
//               gone: Dia disconnected on its own page after Your Browser's Disconnect stopped at it
//   5-request   card: a request with a long title in its thread; page: its page in Inbox
//
//   CHROME=… node test/integrations-detail-followups-shots.mjs <folder>     SHOTS_VIEWS=desktop,tablet,phone SHOTS_ONLY=1,4

import { execFileSync } from "node:child_process";
import { resolve } from "node:path";
import { DIALOGS, HUB, J, MAC_OS, browser, connect, conns, dia, go, imessage, letGo, madeId, must, pageOf, press, profs, refusedOnceLeft, rows, signIn, until } from "./integrations-browser-minors-lib.mjs";
import { DIALOG, PAGE, SEC, TOASTS, gallery } from "./integrations-gallery.mjs";

const { scene, shot, missed, finish } = gallery(resolve(process.argv[2] ?? "integrations-detail-followups-shots"));
const HERE = "sign in again in Settings → Integrations";
const LAST = ".us-page .us-danger";
const BUTTON = `document.querySelector('${LAST} button')`;

/** What a check found, as the hub keeps it (integrations-signed-in.mjs). */
const checked = (hub, profile, found) => void execFileSync(HUB, ["cmd", "hub.integration_profile_checked", J({ profile, ...found }), "--as-hub", "--data", hub], { stdio: ["ignore", "pipe", "pipe"] });
const access = (hub, project, integration, o) => must(hub, "integration.set_access", { place: { kind: "project", project }, integration_id: integration, max_capability_tier: "standard", ...o });

/** In the page: one profile's row as the hub kept it before its integration stopped offering Admin (it writes none now). */
const oldAdmin = (id) => `(() => {
  const Real = globalThis.Worker;
  const walk = (v) => {
    if (!v || typeof v !== "object") return;
    if (v.id === ${J(id)} && "capability_tier" in v) v.capability_tier = "admin";
    for (const x of Array.isArray(v) ? v : Object.values(v)) walk(x);
  };
  globalThis.Worker = class extends Real {
    constructor(...a) {
      super(...a);
      this.addEventListener("message", (ev) => ev.data?.op === "values" && walk(ev.data.values));
    }
  };
})()`;

await scene("1", {
  seed: ({ hub }, studio) => {
    connect(hub, "linear", studio);
    const add = (name) => madeId(must(hub, "integration.profile_add", { integration_id: "linear", name, account_label: `${name.toLowerCase()}@northfield.dev`, capability_tier: "standard" }));
    const [work, team] = ["Work", "Team"].map(add);
    signIn(hub);
    return { work, team };
  },
  script: ({ team }) => oldAdmin(team),
  draw: async ({ app, tag, seeded, load }) => {
    const out = (reason) => checked(app.hub, seeded.work, { auth_state: "expired", reason: `${reason} — ${HERE}` });
    const told = `/Status\\s+Signed out\\s+Needs attention/.test(${SEC("Health")}) && !/in Settings/.test(${PAGE})`;
    const level = `/Access level\\s+Standard/.test(${SEC("Health")}) && /Team[^]*Standard/.test(${SEC("Profiles")}) && !/Admin/.test(${SEC("Health")} + ${SEC("Profiles")})`;
    out("Linear is not signed in");
    await load();
    await pageOf(app, "Linear", "linear");
    await shot(app, "1-detail-signed-out", tag, `${told} && ${level} && !/Last error/.test(${PAGE})`);
    checked(app.hub, seeded.work, { auth_state: "ok" });
    out("Linear moved to hosted sign-in");
    await shot(app, "1-detail-signed-out-says", tag, `${told} && ${level} && /Last error: Work\\s+Linear moved to hosted sign-in/.test(${PAGE})`);
  },
});

await scene("2", {
  draw: async ({ app, tag, load }) => {
    const drawn = `/Tool/.test(${SEC("What runs")})`;
    const top = () => app.run(`document.querySelector('.us-page section[data-sec-name="What runs"]').getBoundingClientRect().top`);
    await load({ held: "node" });
    await pageOf(app, "AWS", "aws");
    await shot(app, "2-offer-preload", tag, `${drawn} && document.querySelector('.um-int-intro-act .u-btn')?.disabled === true && !document.querySelector('.um-int-stuck')`);
    const was = await top();
    await letGo(app);
    await shot(app, "2-offer-ready", tag, `${drawn} && document.querySelector('.um-int-intro-act .um-int-connect')?.disabled === false`);
    if ((await top()) !== was) missed.push(`2-offer-ready-${tag}: the page moved ${(await top()) - was}px as the machines came`);
  },
});
await scene("2", {
  // The only machine connected taken away; the Home server, which is not connected, stays.
  seed: ({ hub }, studio) => void must(hub, "node.revoke", { node: studio.id }),
  draw: async ({ app, tag, load }) => {
    await load();
    await pageOf(app, "AWS", "aws");
    await shot(app, "2-offer-none", tag, `/AWS needs a connected Mac or Linux machine\\./.test(${PAGE}) && /Add a machine/.test(${PAGE})`);
  },
});

const both = (hub, studio) => {
  if (!conns(hub, "your-browser").length) connect(hub, "your-browser", studio);
  if (!profs(hub, "your-browser").length) browser(hub, studio, "Chrome", "chrome-shot");
  if (!conns(hub, "dia").length) connect(hub, "dia", studio);
  if (!profs(hub, "dia").length) dia(hub, studio);
  signIn(hub);
};

await scene("3", {
  seed: (app, studio) => {
    both(app.hub, studio);
    access(app.hub, app.world.projects[0], "your-browser", { all_profiles: false, profiles: [{ profile: profs(app.hub, "your-browser")[0].id, max_capability_tier: "standard" }] });
  },
  draw: async ({ app, tag, load }) => {
    const REST = 'section[data-sec-name="Access"]';
    const none = `!/Other browsers|gone|Not answering/.test(${PAGE})`;
    const given = `(document.querySelector('[data-acc-place=${J(app.world.projects[0])}] .us-row-v')?.innerText ?? '')`;
    await load({ held: "integration_profile" });
    await pageOf(app, "Your Browser", "your-browser");
    await shot(app, "3-browser-preload", tag, `${none} && !!document.querySelector('[data-acc-place]') && ${given} === ''`);
    await shot(app, "3-browser-preload-rest", tag, none, REST);
    await letGo(app);
    const settled = `${none} && ${given} === 'Chrome, standard' && /Chrome[^]*Dia/.test(${SEC("Runs on")})`;
    await shot(app, "3-browser-settled", tag, `${settled} && /Status\\s+Connected/.test(${SEC("Health")})`, 'section[data-sec-name="Health"]');
    await shot(app, "3-browser-settled-rest", tag, settled, REST);
    await load({ held: "node" });
    await pageOf(app, "Your Browser", "your-browser");
    await shot(app, "3-browser-machines", tag, `${none} && /Status\\s+Connected/.test(${SEC("Health")})`);
  },
});
await scene("3", {
  seed: ({ hub }, studio) => connect(hub, "your-browser", studio),
  draw: async ({ app, tag, load }) => {
    await load({ held: "node" });
    await pageOf(app, "Your Browser", "your-browser");
    await shot(app, "3-browser-unpaired", tag, `/Pair browser[^]*Status\\s+Not paired\\s+Disconnected/.test(${SEC("Health")}) && !/gone/.test(${PAGE})`);
  },
});

await scene("4", {
  also: `Second Mac|${MAC_OS}`,
  seed: (app, studio, second) => {
    both(app.hub, studio);
    connect(app.hub, "imessage", studio);
    imessage(app.hub, studio, "mac-1");
    imessage(app.hub, second, "mac-2");
    signIn(app.hub);
  },
  draw: async ({ app, tag, studio, load }) => {
    const { hub } = app;
    both(hub, studio);
    access(hub, app.world.projects[0], "dia", { all_profiles: true, profiles: [] });
    await load({ stay: true });
    await pageOf(app, "Dia", "dia", "dia");
    await shot(app, "4-profile-access", tag, `/every Dia profile/.test(${SEC("Access")}) && !/Dia Browser/.test(${PAGE})`, 'section[data-sec-name="Access"]');
    await shot(app, "4-profile-last", tag, `${BUTTON}?.textContent.trim() === 'Disconnect Dia' && !${BUTTON}.disabled`, LAST);
    await press(app, ".us-page", /^Disconnect Dia$/);
    await shot(app, "4-profile-confirm", tag, `/Disconnect Dia\\?\\s+Its sign-in is removed from Studio server\\./.test(${DIALOG}) && !/only profile/.test(${DIALOG})`);
    await press(app, DIALOGS, /^Cancel$/);
    await pageOf(app, "Second Mac", "imessage", "mac-2");
    await shot(app, "4-profile-one-of-two", tag, `${BUTTON}?.textContent.trim() === 'Remove profile' && !${BUTTON}.disabled`, LAST);
    // Your Browser's Disconnect stops at Dia, its page left; then Dia goes by its own.
    await app.run(`(globalThis.__wbFail = { "integration.profile_secret_clear": "Studio server is not connected" }, globalThis.__wbRefuse["integration.disconnect"] = { connection: ${J(conns(hub, "dia")[0].id)} }, true)`);
    await pageOf(app, "Your Browser", "your-browser");
    await refusedOnceLeft(app, /^Disconnect Your Browser$/, /^Disconnect$/, "integration.disconnect");
    await app.until(`/Dia is still connected\\./.test(${TOASTS})`, 10_000);
    await app.run(`(globalThis.__wbFail = {}, globalThis.__wbRefuse = {}, true)`);
    await pageOf(app, "Dia", "dia", "dia");
    await press(app, ".us-page", /^Disconnect Dia$/);
    await press(app, DIALOGS, /^Disconnect$/);
    await shot(app, "4-profile-gone", tag, `/^Dia disconnected Chrome's sign-in is still on Studio server, which is not connected\\.$/.test(${TOASTS}.trim())`);
  },
});

await scene("5", {
  seed: async (app, studio) => {
    const { hub } = app;
    const project = app.world.projects[0];
    connect(hub, "github", studio);
    must(hub, "integration.profile_add", { integration_id: "github", name: "Northfield release engineering", slug: "release", account_label: "northfield-release", capability_tier: "standard" });
    signIn(hub);
    const thread = madeId(must(hub, "thread.create", { project, title: "Release notes", harness: "claude-code" }));
    must(hub, "thread.send", { thread, text: "show me integrations github release" });
    const request = await until(() => rows(hub, "integration_access_request").find((r) => r.thread === thread), 60_000);
    if (!request?.profile) throw new Error(`no request for the one profile: ${J(request)}`);
    return { project, thread, request: request.id };
  },
  draw: async ({ app, tag, seeded: { project, thread, request }, load }) => {
    await load();
    const CARD = `document.querySelector('details[data-kind="ask"][data-id="${request}"]')`;
    await go(app, { kind: "thread", id: thread }, project);
    await shot(app, "5-request-card", tag, `/release engineering profile/.test(${CARD}?.innerText ?? '')`, `details[data-id="${request}"]`);
    await go(app, { kind: "needs", ask: request }, project);
    // Whole as it comes, at every width.
    const TITLE = `document.querySelector('.um-int-rqp h1')`;
    await shot(app, "5-request-page", tag, `/release engineering profile/.test(${TITLE}?.innerText ?? '') && ${TITLE}.scrollWidth <= ${TITLE}.clientWidth`);
  },
});

await finish();
