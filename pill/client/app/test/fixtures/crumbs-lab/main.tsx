// The trail's lab page (test/crumbs-lab.mjs): one header with a trail and a title, as a screen will hold them, over the real
// router. `?shape=` inline or stacked; `dir=rtl`; `bar=dlv` inside a file bar's class; `leaf=` the title as the last crumb; `mode=` ink or paper. The screen is
// the address's; `__crumbsLab` hands the test the router and how wide the header stands.

import { render } from "@solidjs/web";
import { Show, createSignal } from "solid-js";
import "virtual:crumbs-lab-css";
import sprite from "../../../src/design/sprite.svg?raw";
import { Crumbs } from "../../../src/kit/Crumbs";
import * as route from "../../../src/route";
import { installNavKeys } from "../../../src/shell/navKeys";
import { shownPlace } from "../../../src/shell/shownPlace";
import { useTrail } from "../../../src/shell/useTrail";
import { liveRows } from "../../../src/shell/breadcrumbs";

const q = new URLSearchParams(location.search);
const shape = q.get("shape") === "inline" ? "inline" : "stacked";
document.documentElement.dataset.mode = q.get("mode") === "paper" ? "paper" : "ink";
if (q.get("dir") === "rtl") document.documentElement.dir = "rtl";

const holder = document.createElement("div");
holder.style.display = "none";
holder.innerHTML = sprite;
document.body.prepend(holder);

const [width, setWidth] = createSignal<string>("100%", { ownedWrite: true });

function Lab() {
  const trail = useTrail();
  const title = () => {
    const s = shownPlace().screen;
    return (s.kind === "thread" && liveRows.names.thread?.(s.id)) || s.kind;
  };
  const tools = () => (
    <div class="u-trail-tools" style={{ display: "flex" }}>
      <button type="button" class="u-ib" aria-label="More">
        <svg class="u-ic" aria-hidden="true">
          <use href="#i-more" />
        </svg>
      </button>
    </div>
  );
  return (
    <div class="bd">
      <div class={route.phone() ? "scr pd app r27 phn" : "scr pd app r27"} style={{ display: "block" }}>
        <main class={q.get("bar") === "dlv" ? "dlv-page" : ""} style={{ width: width(), "box-sizing": "border-box" }}>
          <header id="lab-h" class="u-trail-h" style={{ padding: "8px 16px", ...(shape === "inline" ? { display: "flex", "align-items": "center", gap: "4px" } : {}) }}>
            <Crumbs trail={trail.drawn()} shape={shape} leaf={q.get("leaf") ?? undefined} />
            <div class="u-trail-who" style={{ "min-width": "0", flex: "1 1 auto" }}>
              <h1 id="lab-t" tabindex={-1} style={{ margin: "0", font: "var(--u-t-title)", overflow: "hidden", "text-overflow": "ellipsis", "white-space": "nowrap" }} aria-current={trail.drawn().length ? "page" : undefined}>
                {title()}
              </h1>
            </div>
            {tools()}
          </header>
          <Show when={q.get("field")}>
            <input id="lab-f" />
          </Show>
        </main>
      </div>
    </div>
  );
}

installNavKeys(window, document, { back: route.back, forward: route.goForward, canBack: route.canGoBack, canForward: route.canGoForwardHistory });
render(() => <Lab />, document.getElementById("root")!);
(globalThis as { __crumbsLab?: unknown }).__crumbsLab = { route, setWidth };
