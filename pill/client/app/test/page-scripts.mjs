// A page's own scripts, kept for the tab it is renewed in. It starts no browser and no hub, so its test, which drives a
// stand-in for Chrome, runs where there is neither (tools/list-unit-tests.mjs); browser.mjs, which starts both, passes
// it on.

/**
 * A page's own scripts (`Page.addScriptToEvaluateOnNewDocument`), kept for its next tab: Chrome holds them by the tab, so
 * a `renew`ed one starts with none, and a walk that stood something in before it waited for ever on what was never put
 * there (layout-lint's Memory step, `__mem`, at its first mouse width after a finger's). `send` is `app.send`'s, on the
 * tab `session()` names; `again` adds what is still held to that tab, in the order it was added. A script is known to
 * its caller by a name of its own (`kept-1`): Chrome numbers them anew in each tab, so its own would name another there.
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
