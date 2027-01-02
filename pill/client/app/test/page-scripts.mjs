// What `app.send` does besides sending: a page's own scripts kept for the tab it is renewed in, and a page left for
// about:blank waited on till it is. It starts no browser and no hub, so its test, which drives a stand-in for Chrome,
// runs where there is neither (tools/list-unit-tests.mjs); browser.mjs, which starts both, passes it on.

/** How long `toBlank` waits for the page to be left. */
export const BLANK_MS = 30_000;

/**
 * The tab `session` at about:blank, answered once it is there, not as Chrome answers, which is sooner: a page that asks
 * before it is left (`beforeunload`, a save still out) is on its way out then, and Chrome never answers a second
 * `Page.navigate` sent meanwhile, so a test that went blank and straight on to its page hung till the runner gave up.
 */
export async function toBlank(send, session, { ms = BLANK_MS, every = 25 } = {}) {
  const answer = await send("Page.navigate", { url: "about:blank" }, session);
  for (const end = Date.now() + ms; ; await new Promise((r) => setTimeout(r, every))) {
    const seen = await send("Runtime.evaluate", { expression: "location.href", returnByValue: true }, session).catch((e) => {
      // The document went as it was asked: asked again. A call never answered, or a browser gone, is told of as it is.
      if (e?.stalled || /debugging socket/.test(e?.message)) throw e;
      return null;
    });
    if (seen?.result?.value === "about:blank") return answer;
    if (Date.now() > end) throw new Error(`Page.navigate: the page was not left for about:blank in ${ms} ms${answer?.errorText ? ` (${answer.errorText})` : ""}`);
  }
}

/**
 * A page's own scripts (`Page.addScriptToEvaluateOnNewDocument`), kept for its next tab: Chrome holds them by the tab, so
 * a `renew`ed one starts with none, and a walk that stood something in before it waited for ever on what was never put
 * there (layout-lint's Memory step, `__mem`, at its first mouse width after a finger's). `send` is `app.send`'s, on the
 * tab `session()` names; `again` adds what is still held to that tab, in the order it was added. A script is known to
 * its caller by a name of its own (`kept-1`): Chrome numbers them anew in each tab, so its own would name another there.
 * A `Page.navigate` to about:blank is `toBlank`'s.
 */
export function pageScripts(send, session) {
  const held = new Map();
  let n = 0;
  const add = async (params) => (await send("Page.addScriptToEvaluateOnNewDocument", params, session())).identifier;
  return {
    async send(method, params) {
      if (method === "Page.addScriptToEvaluateOnNewDocument") {
        const now = await add(params);
        const identifier = `kept-${++n}`;
        held.set(identifier, { params, now });
        return { identifier };
      }
      if (method === "Page.navigate" && params?.url === "about:blank") return toBlank(send, session());
      const script = method === "Page.removeScriptToEvaluateOnNewDocument" ? held.get(params?.identifier) : undefined;
      if (!script) return send(method, params, session());
      const answer = await send(method, { identifier: script.now }, session());
      held.delete(params.identifier);
      return answer;
    },
    async again() {
      for (const script of held.values()) script.now = await add(script.params);
    },
  };
}
