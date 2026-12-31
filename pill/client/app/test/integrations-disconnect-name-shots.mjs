// Pictures of what a browser's own Disconnect calls what goes (itm_01MB3KF6W68JEQ587MM98A1QEV), in the real app against its
// own hub (integrations-gallery.mjs has the sizes, the modes and the sheets). Not a test: it says what it could not reach,
// or did not find as asked, and exits 1 for it.
//
//   1-chrome    Chrome's page with Dia connected too. button: Disconnect Chrome; confirm: its question, Chrome never said to
//               be the only browser; done: Chrome disconnected, on Your Browser's page, Dia still on it
//   2-alone     the same page with no other browser connected: Your Browser goes, as before, and the list is next
//   3-plugin    confirm: a plugin's Approve before the machines have come, Runs on begun as the values beside it;
//               details: the same with Technical details open (a Machine row is a hosted plugin's alone: unit tests hold it);
//               settled: the machines come, its machine by name
//   4-dia       Dia's page with Chrome connected too. done: Dia disconnected, on Your Browser's page, Chrome still on it
//
//   CHROME=… node test/integrations-disconnect-name-shots.mjs <folder>     SHOTS_VIEWS=desktop,tablet,phone SHOTS_ONLY=1,3

import { resolve } from "node:path";
import { DIALOGS, J, browser, connect, conns, dia, letGo, pageOf, press, profs, signIn, sleep } from "./integrations-browser-minors-lib.mjs";
import { DIALOG, PAGE, SEC, TOASTS, gallery } from "./integrations-gallery.mjs";

const { scene, shot, finish } = gallery(resolve(process.argv[2] ?? "integrations-disconnect-name-shots"));
const LAST = ".us-page .us-danger";
const BUTTON = `document.querySelector('${LAST} button')`;
const TITLE = `document.querySelector('.us-page #us-t')?.textContent.trim()`;
/** Your Browser's page, `stays` still on it and `went` not. */
const beside = (stays, went) => `${TITLE} === 'Your Browser' && ${SEC("Profiles")}.includes(${J(stays)}) && !${SEC("Profiles")}.includes(${J(went)})`;

/** Chrome paired, and Dia connected beside it or not: put back for each mode, as a picture before may have let it go. */
const paired = (hub, studio, also) => {
  if (!conns(hub, "your-browser").length) connect(hub, "your-browser", studio);
  if (!profs(hub, "your-browser").length) browser(hub, studio, "Chrome", "chrome-shot");
  if (also && !conns(hub, "dia").length) {
    connect(hub, "dia", studio);
    dia(hub, studio);
  }
  signIn(hub);
};

for (const [group, name, also] of [["1", "Chrome", true], ["2", "Your Browser", false]]) {
  await scene(group, {
    draw: async ({ app, tag, studio, load }) => {
      const at = `${group}-${also ? "chrome" : "alone"}`;
      paired(app.hub, studio, also);
      await load({ stay: true });
      await pageOf(app, "Chrome", "your-browser", profs(app.hub, "your-browser")[0].slug);
      await shot(app, `${at}-button`, tag, `${BUTTON}?.textContent.trim() === ${J(`Disconnect ${name}`)} && !${BUTTON}.disabled`, LAST);
      await press(app, ".us-page", new RegExp(`^Disconnect ${name}$`));
      await shot(app, `${at}-confirm`, tag, `${DIALOG}.trim().startsWith(${J(`Disconnect ${name}?`)}) && /only browser/.test(${DIALOG}) === ${!also}`);
      await press(app, DIALOGS, /^Disconnect$/);
      await shot(app, `${at}-done`, tag, `${TOASTS}.trim() === ${J(`${name} disconnected`)} && ${also ? beside("Dia", "Chrome") : `${TITLE} === 'Integrations'`}`);
    },
  });
}

const PLUGIN = "com.example.weatherdesk";
/** In the page: a plugin of the member's own in test on `node`, given in the hub's answer (the stand-in reads no plugin files). */
const plugin = (node) => `(() => {
  const row = ${J({ id: PLUGIN, name: "Weatherdesk", line: "Deploys and their status, for agents and routines.", cat: "software_cloud", group: "app_hosting", aliases: [], type: "cli", program: "example", file: "/Users/sam/weatherdesk/pill-plugin.json", state: "test", from: "file", levels: ["read_only", "standard"], level: "standard", manifest_sha256: `sha256:${"3f0c9a1e".repeat(8)}`, execution: { mode: "cli", command: "example", args: [], env_overrides: {}, proxy_allowed: true, network_hosts: ["api.example.com"], install: { strategy: "system_binary", downloads: [], constraints: [] }, triggers: [], setup: [], seed_files: [], extra_envs: [], secret_envs: [] } })};
  row.node = ${J(node)};
  const asked = new Set();
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    constructor(...a) {
      super(...a);
      this.addEventListener("message", (ev) => {
        const d = ev.data;
        if (d?.op !== "reply" || !asked.delete(d.req) || !d.value || typeof d.value !== "object" || d.value.only) return;
        d.value.plugins = [...(Array.isArray(d.value.plugins) ? d.value.plugins : []), row];
      });
    }
    postMessage(m, ...rest) {
      if (m?.op === "get" && m.ask?.what === "read" && m.ask.name === "integration.catalog") asked.add(m.req);
      return super.postMessage(m, ...rest);
    }
  };
})()`;

await scene("3", {
  seed: (_app, studio) => ({ node: studio.id }),
  script: ({ node }) => plugin(node),
  draw: async ({ app, tag, load }) => {
    const said = (value) => `new RegExp(${J(`Runs on\\s+${value}\\s`)}).test(${DIALOG})`;
    await load({ held: "node" });
    await pageOf(app, "Weatherdesk", "plugins", PLUGIN);
    await press(app, ".us-page", /^Approve$/);
    await shot(app, "3-plugin-confirm", tag, `${said("Its machine")} && !/Runs on\\s+its machine/.test(${DIALOG})`);
    await press(app, DIALOGS, /^Technical details$/);
    await sleep(400);
    await shot(app, "3-plugin-details", tag, `${said("Its machine")} && /What it runs/.test(${DIALOG})`);
    await press(app, DIALOGS, /^Cancel$/);
    await letGo(app);
    await app.until(`/Studio server/.test(${PAGE})`, 10_000);
    await press(app, ".us-page", /^Approve$/);
    await shot(app, "3-plugin-settled", tag, said("Studio server"));
  },
});

await scene("4", {
  draw: async ({ app, tag, studio, load }) => {
    paired(app.hub, studio, true);
    await load({ stay: true });
    await pageOf(app, "Dia", "dia", profs(app.hub, "dia")[0].slug);
    await press(app, ".us-page", /^Disconnect Dia$/);
    await press(app, DIALOGS, /^Disconnect$/);
    await shot(app, "4-dia-done", tag, `${TOASTS}.trim() === 'Dia disconnected' && ${beside("Chrome", "Dia")}`);
  },
});

await finish();
