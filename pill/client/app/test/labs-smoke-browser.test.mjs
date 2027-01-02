// The labs only a contact sheet (test/*-shots.mjs, run by hand) opens in a browser, each opened here in a real headless
// Chrome: the page loads, draws what it is a lab of, and says no error. A module the app grew that a lab's stand-ins do
// not have stops its page from loading, which no other test sees.
//
//   CHROME=/path/to/chrome node --test test/labs-smoke-browser.test.mjs

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { labServer as asksLab } from "./asks-interactive-lab.mjs";
import { freePort } from "./browser.mjs";
import { labServer as cuaLab } from "./cua-lab.mjs";
import { labServer as dataSourcesLab } from "./data-sources-lab.mjs";
import { labServer as mediaLab } from "./media-render-lab.mjs";
import { launchBrowser } from "./playwright-launch.mjs";

if (!process.env.CHROME && !process.env.PLAYWRIGHT_DIR) throw new Error("CHROME is not set: the path to a headless Chrome");

let browser;
before(async () => {
  browser = await launchBrowser();
});
after(() => browser?.close());

// Each lab: its server, the folder of its page, what the page sets once it has drawn, and the addresses opened, each
// with what must be on the screen there.
const LABS = [
  {
    server: asksLab,
    page: "asks-interactive-lab",
    flag: "__akiLab",
    draws: [
      ["surface=inbox&scene=model", ".aki-model"],
      ["surface=inbox&scene=text&edited=1", ".aki-prop textarea"],
      ["surface=inbox&scene=bundle&edited=1", ".aki-ed-box"],
      ["surface=row&scene=model", "li.akr"],
      ["surface=card&scene=setup-eng&mode=paper", ".aki-ps"],
    ],
  },
  {
    server: cuaLab,
    page: "cua-ask-lab",
    flag: "__cuaLab",
    draws: [
      ["surface=inbox&state=needs", ".cua-ap"],
      ["surface=row&state=needs", "li.akr"],
      ["surface=card&state=off", ".cua-ap"],
      ["surface=recovery&state=driver_error&err=unavailable&mode=paper", ".cua-rc"],
    ],
  },
  {
    server: dataSourcesLab,
    page: "data-sources-lab",
    flag: "__dsLab",
    draws: [
      ["state=kept", ".vw-sources .vw-src"],
      ["state=refused&mode=paper", ".vw-sources .vw-why"],
    ],
  },
  {
    server: mediaLab,
    page: "media-render-lab",
    flag: "__mrlLab",
    draws: [
      ["surface=thread", ".mrc"],
      ["surface=surface&mode=paper", ".dlv-wa"],
      ["surface=surface&part=strip", ".dlv-was"],
    ],
  },
];

/** Opens `url` in a context of its own and waits for its lab to have drawn `want`; then what the page said was wrong. */
async function drawn(url, flag, want) {
  const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  try {
    const page = await ctx.newPage();
    const wrong = [];
    page.on("pageerror", (e) => wrong.push(`uncaught: ${e.stack || e}`));
    page.on("console", (m) => m.type() === "error" && wrong.push(`console: ${m.text()}`));
    page.on("response", (r) => r.status() >= 400 && wrong.push(`HTTP ${r.status()}: ${r.url()}`));
    await page.goto(url);
    const what = (e) => assert.fail(`${url} did not draw ${want}: ${[e.message, ...wrong].join("\n")}`);
    // The page has loaded by here, so this waits only for it to draw. Five pages that never do take under 110 s, well
    // within the runner's 180 s for the whole lab, so each still says what stopped it.
    await page.waitForFunction((f) => !!globalThis[f], flag, { timeout: 20_000 }).catch(what);
    await page.locator(want).first().waitFor({ state: "visible", timeout: 10_000 }).catch(what);
    const words = await page.locator(want).first().evaluate((e) => (e instanceof HTMLTextAreaElement ? e.value : e.innerText));
    assert.notEqual(words.trim(), "", `${url}: ${want} is empty`);
    // What it still had to load, and what that says as it lands.
    await page.waitForLoadState("networkidle");
    return wrong;
  } finally {
    await ctx.close();
  }
}

for (const { server: serve, page, flag, draws } of LABS)
  test(`${page}: each surface draws, with no error`, async (t) => {
    const port = await freePort();
    const server = await serve({ port });
    try {
      await server.listen();
      for (const [query, want] of draws)
        await t.test(query, async () => {
          assert.deepEqual(await drawn(`http://127.0.0.1:${port}/test/fixtures/${page}/index.html?${query}`, flag, want), []);
        });
    } finally {
      await server.close();
    }
  });
