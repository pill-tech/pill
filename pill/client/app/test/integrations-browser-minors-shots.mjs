// Pictures of Your Browser's follow-up minors and the offer's machine guard (itm_01MAXQMK95RBD1P68YK0AF2D79,
// itm_01MAWTH882ECH4H3YF2MDDHSYE), in the real app against its own hub, for the UI quality gate
// (engineering/ui-quality-gate): desktop 1440x900 (a mouse), tablet 834x1194 and phone 390x844 (a finger), each in Ink
// (dark) and Paper (light), and a sheet for each group and size. Not a test: it says what it could not reach, and exits 1 for it.
//
//   1-health       unpaired-dia: Dia works and no other browser is paired; unpaired-alone: Your Browser on its own
//   2-disconnect   preload: Disconnect while the profiles are on their way; loaded: once they have come; refused: what
//                  Dia's own Disconnect was refused, over what an earlier one left behind; done: Your Browser disconnected,
//                  with what that one left; done-clean: with nothing left behind
//   3-remove       profile: Remove profile on a profile named after its Mac; confirm: its question; removed: its toast
//   4-asks         request: an access request in its thread; suggest: a suggestion connected; inbox: the Inbox's rows;
//                  page: the request's page; signin: a sign-in ask. All of iMessage on a Mac renamed since
//   5-retired      refused: a retired integration's Disconnect, refused
//   6-offer        preload: AWS before the machines have come; none: come, and none connected; ready: one that can keep it
//
//   CHROME=… node test/integrations-browser-minors-shots.mjs <folder>     SHOTS_VIEWS=desktop,tablet,phone SHOTS_ONLY=1,4

import { resolve } from "node:path";
import { DIALOGS, J, MAC_OS, browser, connect, conns, dia, go, imessage, letGo, must, pageOf, press, profs, refusedOnceLeft, seedAsks, settings, signIn, toastsOf, until } from "./integrations-browser-minors-lib.mjs";
import { DIALOG, PAGE, SEC, TOASTS, gallery } from "./integrations-gallery.mjs";

const { scene, shot, missed, finish } = gallery(resolve(process.argv[2] ?? "integrations-browser-minors-shots"));

await scene("1", {
  seed: ({ hub }, studio) => connect(hub, "your-browser", studio),
  draw: async ({ app, tag, studio, load }) => {
    if (conns(app.hub, "dia").length) must(app.hub, "integration.disconnect", { connection: conns(app.hub, "dia")[0].id });
    await load();
    await pageOf(app, "Your Browser", "your-browser");
    await shot(app, "1-health-unpaired-alone", tag, `/Not paired/.test(${SEC("Health")}) && !/Affects/.test(${SEC("Health")})`);
    connect(app.hub, "dia", studio);
    dia(app.hub, studio);
    signIn(app.hub);
    await shot(app, "1-health-unpaired-dia", tag, `/Status\\s+Not paired\\s+Disconnected/.test(${SEC("Health")}) && /Affects\\s+Other browsers/.test(${SEC("Health")}) && /Dia/.test(${SEC("Profiles")})`);
  },
});

await scene("2", {
  draw: async ({ app, tag, studio, load }) => {
    const { hub } = app;
    const both = () => {
      connect(hub, "your-browser", studio);
      browser(hub, studio, "Chrome", "chrome-shot");
      connect(hub, "dia", studio);
      dia(hub, studio);
      signIn(hub);
    };
    both();
    const END = ".us-page .us-danger";
    const off = `document.querySelector('${END} button')?.disabled`;
    await load({ held: "integration_profile", stay: true });
    await pageOf(app, "Your Browser", "your-browser");
    await shot(app, "2-disconnect-preload", tag, `${off} === true && !/Dia/.test(${SEC("Profiles")})`, END);
    await letGo(app);
    await shot(app, "2-disconnect-loaded", tag, `${off} === false && /Chrome/.test(${SEC("Profiles")})`, END);
    await app.run(`(globalThis.__wbFail = { "integration.profile_secret_clear": "Studio server is not connected" }, globalThis.__wbRefuse["integration.disconnect"] = { connection: ${J(conns(hub, "dia")[0].id)} }, true)`);
    await refusedOnceLeft(app, /^Disconnect Your Browser$/, /^Disconnect$/, "integration.disconnect");
    if (!(await until(async () => (await toastsOf(app)).includes("Dia is still connected.")))) throw new Error(`no toast: ${await toastsOf(app)}`);
    await app.run(`(globalThis.__wbFail = {}, globalThis.__wbRefuse = {}, true)`);
    await pageOf(app, "Dia", "dia", "dia");
    await refusedOnceLeft(app, /^Disconnect Dia$/, /^Disconnect$/, "integration.disconnect", "Studio server is not connected");
    await app.until(`/Dia did not disconnect\\. Studio server is not connected\\./.test(${TOASTS})`, 10_000);
    await app.run(`(globalThis.__wbFail = {}, true)`);
    await pageOf(app, "Your Browser", "your-browser");
    await shot(app, "2-disconnect-refused", tag, `/Dia did not disconnect\\./.test(${TOASTS})`);
    await press(app, ".us-page", /^Disconnect Your Browser$/);
    await press(app, DIALOGS, /^Disconnect$/);
    await shot(app, "2-disconnect-done", tag, `/^Your Browser disconnected Chrome's sign-in is still on Studio server, which is not connected\\.$/.test(${TOASTS}.trim())`);
    both();
    await load({ stay: true });
    await pageOf(app, "Your Browser", "your-browser");
    await press(app, ".us-page", /^Disconnect Your Browser$/);
    await press(app, DIALOGS, /^Disconnect$/);
    await shot(app, "2-disconnect-done-clean", tag, `/^Your Browser disconnected$/.test(${TOASTS}.trim())`);
  },
});

await scene("3", {
  also: `Second Mac|${MAC_OS}`,
  seed: ({ hub }, studio) => {
    connect(hub, "imessage", studio);
    imessage(hub, studio, "mac-1");
    must(hub, "node.rename", { node: studio.id, name: "Editing Mac" });
  },
  draw: async ({ app, tag, second, load }) => {
    if (profs(app.hub, "imessage").length < 2) imessage(app.hub, second, "mac-2");
    signIn(app.hub);
    await load();
    await pageOf(app, "Editing Mac", "imessage", "mac-1");
    await shot(app, "3-remove-profile", tag, `document.querySelector('.us-page .us-danger button')?.textContent.trim() === 'Remove profile'`, ".us-page .us-danger");
    await pageOf(app, "Second Mac", "imessage", "mac-2");
    await press(app, ".us-page", /^Remove profile$/);
    await shot(app, "3-remove-confirm", tag, `/Remove the Second Mac profile\\?/.test(${DIALOG})`);
    await press(app, DIALOGS, /^Remove$/);
    await shot(app, "3-remove-removed", tag, `/Second Mac profile removed/.test(${TOASTS}) && !${DIALOG}`);
  },
});

await scene("4", {
  seed: (app, studio) => seedAsks(app, studio),
  draw: async ({ app, tag, seeded, load }) => {
    const { im, gh, ask, project } = seeded;
    await load();
    const CARD = `document.querySelector('details[data-kind="ask"][data-id="${im.request}"]')`;
    const SUGGEST = `document.querySelector('details[data-kind="integration_suggest"]')`;
    await go(app, { kind: "thread", id: im.thread }, project);
    await app.until(`!!${CARD} && ${SUGGEST}?.dataset.state === 'connected'`, 20_000);
    await app.run(`(${SUGGEST}.open || ${SUGGEST}.querySelector('summary').click(), true)`);
    await shot(app, "4-asks-suggest", tag, `${SUGGEST}.querySelector('.um-int-made .ue-kid-n')?.innerText === 'iMessage on Editing Mac' && !/Studio server/.test(${SUGGEST}.innerText)`, 'details[data-kind="integration_suggest"]');
    await shot(app, "4-asks-request", tag, `/use iMessage's Editing Mac profile/.test(${CARD}.innerText) && !/Studio server/.test(${CARD}.innerText)`, `details[data-id="${im.request}"]`);
    await go(app, { kind: "needs" }, project);
    const ROW = (id) => `(document.querySelector('li[data-request-id="${id}"]')?.innerText ?? '')`;
    await shot(app, "4-asks-inbox", tag, `/use iMessage's Editing Mac profile/.test(${ROW(im.request)}) && /use GitHub's Northfield profile/.test(${ROW(gh.request)})`);
    await go(app, { kind: "needs", ask: im.request }, project);
    await shot(app, "4-asks-page", tag, `/Profile\\s+Editing Mac\\s+Level/.test(document.querySelector('.um-int-rqp')?.innerText ?? '')`);
    await go(app, { kind: "needs", ask }, project);
    await shot(app, "4-asks-signin", tag, `/Editing Mac[^]*iMessage on Editing Mac/.test(document.querySelector('.cnp-kv')?.innerText ?? '')`);
  },
});

await scene("5", {
  seed: ({ hub }, studio) => {
    connect(hub, "docusign", studio);
    must(hub, "integration.profile_add", { integration_id: "docusign", name: "Legal", capability_tier: "standard" });
    signIn(hub);
  },
  draw: async ({ app, tag, load }) => {
    await load();
    await settings(app);
    await app.run(`(globalThis.__wbFail["integration.disconnect"] = "Studio server is not connected", true)`);
    await press(app, ".us-page", /^Disconnect Docusign$/);
    await press(app, DIALOGS, /^Disconnect$/);
    await shot(app, "5-retired-refused", tag, `[...document.querySelectorAll('.u-confirm [role=alert]')].some((x) => x.innerText.trim() === 'Studio server is not connected.')`);
  },
});

await scene("6", {
  draw: async ({ app, tag, load }) => {
    const READY = `!!document.querySelector('.us-page .um-int-connect')`;
    const drawn = `/Tool/.test(${SEC("What runs")})`;
    await load({ held: "node" });
    await pageOf(app, "AWS", "aws");
    await shot(app, "6-offer-preload", tag, `${drawn} && !document.querySelector('.um-int-stuck') && !/Add a machine/.test(${PAGE})`);
    await letGo(app);
    await shot(app, "6-offer-ready", tag, `${drawn} && ${READY}`);
    if ((await app.run("globalThis.__stuckSaid")).length) missed.push(`6-offer-ready-${tag}: said none is connected on the way`);
  },
});
await scene("6", {
  // The only machine connected taken away; the Home server, which is not connected, stays.
  seed: ({ hub }, studio) => void must(hub, "node.revoke", { node: studio.id }),
  draw: async ({ app, tag, load }) => {
    await load();
    await pageOf(app, "AWS", "aws");
    await shot(app, "6-offer-none", tag, `/AWS needs a connected Mac or Linux machine\\./.test(${PAGE}) && /Add a machine/.test(${PAGE})`);
  },
});

await finish();
