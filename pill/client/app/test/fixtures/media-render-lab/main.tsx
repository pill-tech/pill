// The media renders lab's page (test/media-render-lab.mjs): one surface as its address says, drawn by the real
// components inside the markup of the screen they live in. `?surface=thread` the thread's flow with its render cards and
// its background group opened (`tray=1`); `surface` the Deliverable Surface's banner region, a working asset's banner over
// a Deliverable's working-assets strip; `mode=` ink or paper. `window.__mrlLab` says what it drew once it is drawn.

import { render } from "@solidjs/web";
import { Show, createSignal } from "solid-js";
import "virtual:mrl-lab-css";
import sprite from "../../../src/design/sprite.svg?raw";
import { MediaRenderCards, useThreadRenders } from "../../../src/thread/MediaRenderCard";
import { Tray } from "../../../src/thread/Tray";
import { createFootRoom } from "../../../src/thread/footRoom";
import { renderTrayItems } from "../../../src/thread/mediaRender";
import { WorkingAssetBanner, WorkingAssetsStrip, useDeliverableName, useWorkingAssets } from "../../../src/deliverables/WorkingAssets";
import { Ic } from "../../../src/ui";
import { MASTER, STEM, THREAD, deliverables, renders } from "./fixtures";

const q = new URLSearchParams(location.search);
const surface = q.get("surface") ?? "thread";
// The surface's frames drawn one at a time (`banner`, `strip`): on a phone each fills the screen.
const part = q.get("part") ?? "both";
const mode = q.get("mode") === "paper" ? "paper" : "ink";
const phone = innerWidth <= 600;

document.documentElement.dataset.mode = mode;
// The app locks its document to one screen for iOS: the lab draws the whole column instead.
Object.assign(document.documentElement.style, { height: "auto", overflow: "visible" });
Object.assign(document.body.style, { position: "static", inset: "auto", height: "auto", overflow: "visible" });
const rootEl = document.getElementById("root");
if (rootEl) Object.assign(rootEl.style, { height: "auto", overflow: "visible" });
if (phone) document.documentElement.dataset.uAt = "phone";
const world = { renders: renders(), deliverables: deliverables(), sent: [] as unknown[], reads: [] as unknown[], went: [] as unknown[], refuse: {} as Record<string, string> };
(globalThis as { __mrl?: unknown }).__mrl = world;

const holder = document.createElement("div");
holder.style.display = "none";
holder.innerHTML = sprite;
document.body.prepend(holder);

const Shell = (p: { children: unknown }) => (
  <div class="bd" style={{ height: "auto", overflow: "visible" }}>
    <div class={phone ? "scr pd app r27 phn" : "scr pd app r27"} data-mode={mode} style={{ display: "block", height: "auto", "min-height": "100dvh", overflow: "visible" }}>
      {p.children as never}
    </div>
  </div>
);

/** The thread: the member's ask, the agent's turn, the render cards at the flow's end, and the background group. */
const ThreadFlow = () => {
  // The thread's own reads (the hub stood in): the newest renders and those under way, as the thread asks for them.
  const renders = useThreadRenders(
    () => THREAD,
    () => 0,
  );
  const list = renders.list;
  const refresh = renders.refresh;
  const [focused, setFocused] = createSignal("", { ownedWrite: true });
  // Where the group's list opens, measured in this pane as the thread's own is.
  let pane: HTMLElement | undefined;
  const room = createFootRoom({ pane: () => pane, has: (line) => line === "tray" && renderTrayItems(list()).length > 0 });
  return (
    <section ref={(el: HTMLElement) => (pane = el)} class="th pane" style={{ "min-height": "100dvh", height: "auto", overflow: "visible", display: "flex", "flex-direction": "column" }}>
      <div class="msgs" style={{ height: "auto", overflow: "visible", flex: "1 1 auto" }}>
        <div class="tl" style={{ "max-width": "768px", "margin-inline": "auto", padding: phone ? "12px 16px" : "16px 24px", display: "grid", gap: "16px" }}>
          <div class="me">
            <p class="bub">Make the Harbor launch film: key art, a horn sting, the pier lookdev stills and a three-clip teaser</p>
          </div>
          <div class="ag">
            <p>Key art and the horn stem are done. The pier stills render on the studio GPU, and the teaser waits on your Approve.</p>
          </div>
          <MediaRenderCards
            renders={list()}
            open={(id, compare) => world.went.push({ deliverable: id, compare })}
            revisionsOf={(id) => world.deliverables.find((d) => d.id === id)?.revision_count ?? 0}
            onChanged={refresh}
          />
        </div>
      </div>
      <div class="th-foot" style={{ "max-width": "768px", width: "100%", "margin-inline": "auto" }}>
        <Tray
          thread="thr_lab"
          items={renderTrayItems(list())}
          ready
          onJob={() => undefined}
          onShow={(b) => {
            const id = b.replace(/^render:/, "");
            const el = document.querySelector<HTMLElement>(`[data-render-key="${CSS.escape(id)}"]`);
            el?.scrollIntoView({ block: "center" });
            el?.focus({ preventScroll: true });
            setFocused(id);
          }}
          onGone={() => undefined}
          room={room}
          field={() => null}
        />
        <span data-focused={focused()} hidden />
      </div>
    </section>
  );
};

/** A surface's bar and banner region over a stand-in body, in the surface's own markup (`.dlv`, its named regions). */
const Frame = (p: { name: string; ext: string; children: unknown; body: string }) => (
  <section class="dlv" data-placement={phone ? "mobile" : "fullpage"} data-context="thread" aria-label={p.name + p.ext} style={{ height: "auto", "border-radius": "var(--u-r-panel)", border: "1px solid var(--u-rule)", overflow: "hidden" }}>
    <header class="dlv-bar">
      <div class="dlv-bar-slot" data-slot="left">
        <h2 class="dlv-title" title={p.name + p.ext}>
          <span class="dlv-title-stem">{p.name}</span>
          <span class="dlv-title-ext">{p.ext}</span>
        </h2>
        <span class="dlv-rev">Rev 1</span>
      </div>
      <div class="dlv-bar-slot" data-slot="right">
        <button type="button" class="dlv-btn">Notes</button>
        <button type="button" class="dlv-icon-btn" aria-label="More">
          <Ic i="i-more" />
        </button>
      </div>
    </header>
    <div class="dlv-banner-stack">{p.children as never}</div>
    {/* A stand-in for the media itself: the banner region is what these shots are of. */}
    <div class="dlv-body">
      <div style={{ height: phone ? "120px" : "160px", display: "grid", "place-items": "center", margin: "12px", "border-radius": "var(--u-r-panel)", background: "var(--u-panel)", color: "var(--u-text-2)", font: "var(--u-t-small)" }}>
        <span>{p.body}</span>
      </div>
    </div>
  </section>
);

const Surface = () => {
  const stem = world.deliverables.find((d) => d.id === STEM)!;
  const parentName = useDeliverableName(() => stem.parent_deliverable);
  const assets = useWorkingAssets(() => MASTER);
  return (
    <div style={{ display: "grid", gap: "24px", "max-width": "1100px", "margin-inline": "auto", padding: phone ? "12px" : "24px" }}>
      <Show when={part !== "strip"}>
      <Frame name="Harbor horn SFX stem" ext=".wav" body="Audio">
        <WorkingAssetBanner parentName={parentName()} hasParent onOpenParent={() => world.went.push({ deliverable: MASTER })} />
      </Frame>
      </Show>
      <Show when={part !== "banner"}>
      <Frame name="Harbor launch film master" ext=".mp4" body="Video">
        <WorkingAssetsStrip assets={assets()} open onPreview={(id) => world.went.push({ deliverable: id })} />
      </Frame>
      </Show>
    </div>
  );
};

const root = document.getElementById("root")!;
render(() => <Shell>{surface === "surface" ? <Surface /> : <ThreadFlow />}</Shell>, root);
setTimeout(() => requestAnimationFrame(() => requestAnimationFrame(() => ((window as { __mrlLab?: unknown }).__mrlLab = { surface, part, mode, phone }))), 300);
