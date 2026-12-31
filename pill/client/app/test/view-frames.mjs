// What the browser tests ask of a view's own page: Chrome draws each sandboxed view (`/sandbox/frame`) in a process of
// its own, a devtools target apart from the app's page.

import { evalInSession } from "./eval-in-session.mjs";

/** How long a view's frame has to answer before it counts as gone. */
export const FRAME_ANSWERS_MS = 10_000;

/** The session attached to each frame, by its target, for a caller that keeps none of its own. */
const shared = new Map();

/**
 * Evaluates `expression` in every view's frame open now: what each said. A frame that has gone since it was listed is
 * passed over, and so is one that does not answer in `ms` (logged; attached anew when next asked).
 *
 * Without that limit one lost answer held a test until its own timeout, seen now and then just after the view was drawn
 * again. A new frame is made for Light or Dark, full screen or another palette (`basis` in src/viz/HtmlView.tsx), not
 * for Mobile, which only narrows the one there. That the call lost is one the replaced frame's process was asked as it
 * went is inferred from when it happens, not proven.
 */
export async function inViewFrames(app, expression, sessions = shared, ms = FRAME_ANSWERS_MS) {
  const out = [];
  const { targetInfos } = await app.cdp("Target.getTargets", {});
  for (const t of targetInfos.filter((x) => x.type === "iframe" && x.url.includes("/sandbox/frame"))) {
    const givenUp = new AbortController();
    const asked = (async () => {
      let session = sessions.get(t.targetId);
      if (!session) {
        ({ sessionId: session } = await app.cdp("Target.attachToTarget", { targetId: t.targetId, flatten: true }));
        sessions.set(t.targetId, session);
      }
      // The page's own exception reads as no value; a promise is held by the page till it settles (evalInSession).
      return { said: await evalInSession(app.cdp, session, expression, { signal: givenUp.signal }).catch((e) => (e?.exceptionDetails ? undefined : Promise.reject(e))) };
    })();
    let timer;
    try {
      const answer = await Promise.race([asked, new Promise((r) => (timer = setTimeout(r, ms, null)))]);
      if (answer) out.push(answer.said);
      else {
        givenUp.abort();
        sessions.delete(t.targetId);
        console.log(`a view's frame did not answer in ${ms} ms, taken as gone: ${expression.slice(0, 80)}`);
      }
    } catch {
      // A frame gone since it was listed.
    } finally {
      clearTimeout(timer);
    }
  }
  return out;
}
