// The AppDrop release lab's page (lab.mjs): one release deliverable in one place, as its address says, drawn by the real
// Deliverable Surface and release adapter inside the markup of the screen it stands in.
//
//   ?surface= thread (a thread's card) | panel (beside a thread) | fullpage (Expanded) | mobile (the phone's Full
//             screen) | compare (Rev 1 against Rev 2) | notice (a Notice's page in Inbox)
//   &state=   ios (Update #2 with its icon) | ios-setup (its first-time setup and relay open) | android (Build #1, no
//             icon) | macos (Update #3) | visionos (an Apple Vision Pro build on the iPhone
//             app's link, Build #1) | bad (a share link that is a manage link: no card)
//   &mode=    ink | paper;  &tailscale= on | off;  &device= ios | android (the app's shell, set in index.html)
//   &ua=      iphone | android (a browser's own system, set in index.html)
//   &menu=    empty (a host that gives the surface no Copy link, so More would have nothing in it) | files (one that opens
//             it in Files too, so More has two groups)
//
// `window.__rlLab` says what it drew once the card (or its refusal) is on the page.

import { render } from "@solidjs/web";
import { Show } from "solid-js";
import "virtual:rl-lab-css";
import sprite from "../../../src/design/sprite.svg?raw";
import { bootDeliverables } from "../../../src/deliverables/boot";
import { DeliverableSurface } from "../../../src/deliverables/DeliverableSurface";
import { holdLocalFile } from "../../../src/deliverables/localBytes";
import { RELEASE_MEDIA_TYPE } from "../../../src/deliverables/release/releaseTypes";

const q = new URLSearchParams(location.search);
const surface = q.get("surface") ?? "thread";
const state = q.get("state") ?? "ios";
const mode = q.get("mode") === "paper" ? "paper" : "ink";
const tailscale = q.get("tailscale") === "on" || state === "ios-setup";
// A phone as the app's frame says it (route.ts): a window 600px wide or less, or a finger with a phone's short side (a
// phone on its side, 844x390, is a phone).
const phone = innerWidth <= 600 || (matchMedia("(pointer: coarse)").matches && Math.min(innerWidth, innerHeight) <= 600);
const theme = mode === "paper" ? "light" : "dark";

document.documentElement.dataset.mode = mode;
document.documentElement.dataset.uAt = phone ? "phone" : "desk";
document.body.insertAdjacentHTML("afterbegin", `<div hidden>${sprite}</div>`);
// The app locks its document to one screen for iOS: the lab draws the whole column for a thread or a notice.
const scrolls = surface === "thread" || surface === "notice";
if (scrolls) {
  Object.assign(document.documentElement.style, { height: "auto", overflow: "visible" });
  Object.assign(document.body.style, { position: "static", inset: "auto", height: "auto", overflow: "visible" });
}
document.body.style.margin = "0";
document.body.style.background = "var(--u-ground)";
document.body.style.color = "var(--u-text)";

// What the hub's copy holds: the workspace's connection, Tailscale found or not.
(globalThis as Record<string, unknown>).__rl = {
  list: { workspace: [{ id: "ws", connection: { tailscale: tailscale ? { found: "hub.tail1234.ts.net", on: true } : { on: true } } }], integration_connection: [] },
  status: { activeRouteKind: "relay", routes: [] },
};

const FILE: Record<string, string> = { ios: "ios-r2", "ios-setup": "ios-r2", android: "android-r1", macos: "macos-r3", visionos: "visionos-r1", bad: "bad-share" };
const file = FILE[state] ?? "ios-r2";
const at = (name: string) => `/test/fixtures/appdrop-release-lab/${name}.json`;
const DROP: Record<string, string> = { "ios-r2": "k7Qm2xLp9a", "android-r1": "Rz4nW8cTq2", "macos-r3": "Mc9vE3hYb7", "visionos-r1": "k7Qm2xLp9a", "bad-share": "k7Qm2xLp9a" };
const NAME: Record<string, string> = { "ios-r2": "Tideline", "android-r1": "Tideline", "macos-r3": "Tideline for Mac", "visionos-r1": "Tideline (Vision Pro)", "bad-share": "Tideline" };
const SEQ: Record<string, number> = { "ios-r2": 2, "android-r1": 1, "macos-r3": 3, "visionos-r1": 1, "bad-share": 2 };
const PROJECT = "prj_01ARZ3NDEKTSV4RRFFQ69G5FAW";
const AGENT = { kind: "thread" as const, thread: "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV" };
const ME = { kind: "member" as const, member: "mem_1" };
const seq = SEQ[file] ?? 1;
const deliverable = {
  id: "del_01MA9F00000000000000000001",
  name: NAME[file] ?? "Tideline",
  media_type: RELEASE_MEDIA_TYPE,
  source: { kind: "provider" as const, provider: "appdrop", external_id: DROP[file] ?? "k7Qm2xLp9a", url: `https://appdrop.app/d/${DROP[file] ?? "k7Qm2xLp9a"}` },
  scope: "work" as const,
  project: PROJECT,
  thread: AGENT.thread,
  revision_count: seq,
  head_revision: `rev_${seq}`,
  archived: false,
  created_at: 1797700000000,
  updated_at: 1797760000000,
  created_by: AGENT,
  rev: 1,
  created_rev: 1,
};
const revision = (n: number, summary: string) => ({
  id: `rev_${n}`,
  deliverable: deliverable.id,
  seq: n,
  parents: n > 1 ? [`rev_${n - 1}`] : [],
  state: "committed" as const,
  content_ref: { kind: "attachment" as const, attachment: `att_${n}` },
  sha256: `${n}`.repeat(64).slice(0, 64),
  byte_size: 1500,
  actor: AGENT,
  summary,
  created_at: 1797700000000 + n * 60_000,
  rev: n,
  created_rev: n,
});
const head = revision(seq, seq > 1 ? `Update #${seq}, 1.4 (42)` : "1.4.0 (1042)");

/** Compare's earlier side: Rev 1, its snapshot held on this device (a `blob:`), as a relay's read leaves it. */
async function earlier(): Promise<{ revision: ReturnType<typeof revision>; fileUrl: string }> {
  const bytes = await (await fetch(at("ios-r1"))).blob();
  return { revision: revision(1, "1.4 (41)"), fileUrl: holdLocalFile(new Blob([bytes], { type: RELEASE_MEDIA_TYPE }), { name: "ios-r1.json", type: RELEASE_MEDIA_TYPE }) };
}

bootDeliverables();
const root = document.getElementById("root")!;

function Surface(p: { placement: "inline" | "panel" | "fullpage" | "mobile" | "compare"; compare?: { revision: ReturnType<typeof revision>; fileUrl: string } | null; notice?: boolean }) {
  return (
    <DeliverableSurface
      deliverable={deliverable as never}
      revision={head as never}
      fileUrl={at(file)}
      placement={p.placement}
      theme={theme}
      me={ME}
      notes={[]}
      latestSeq={seq}
      thread={AGENT.thread}
      compare={(p.compare ?? null) as never}
      canCompare={seq > 1}
      context={p.notice ? "notice" : "thread"}
      delivered={!!p.notice}
      sendCommand={async () => ({})}
      // As DeliverableView hands any other file's: the surface itself keeps a release's Download and Upload away.
      onDownload={() => {}}
      onUploadRevision={async () => {}}
      onCopyLink={q.get("menu") === "empty" ? undefined : () => {}}
      onOpenInFiles={q.get("menu") === "files" ? () => {} : undefined}
      onPlacementChange={() => {}}
      onClose={() => {}}
      authorName={(a: { kind: string }) => (a.kind === "member" ? "You" : "Agent")}
    />
  );
}

/** The agent's words above the card, as a turn ends with them. */
const said = <p style="margin:0 0 12px;font:var(--u-t-read);color:var(--u-text)">Published Tideline to AppDrop. Testers who installed the last build are offered this one.</p>;

/** A thread's card, as `thread/DeliverableCard.tsx` draws a release's: its head says what it is, its crop is live. Its
 *  surface is the app's own CSS, never one given here: the lab once drew a panel the app did not have. */
function Card() {
  return (
    <article class="ue-card dlc" data-release="true" data-deliverable="del_01MA9F00000000000000000001">
      <header class="dlc-head">
        <span class="dlc-name">App build</span>
        <button type="button" class="btn dlc-act">
          Open
        </button>
      </header>
      <div class="dlc-crop dlc-live">
        <div class="dlc-crop-in">
          <Surface placement="inline" />
        </div>
      </div>
    </article>
  );
}

async function draw() {
  const compare = surface === "compare" ? await earlier() : null;
  // Inside the app's frame (`App.tsx`: `.bd > .scr.pd.app.r27`, `.phn` on a phone), as every screen is: its type, its
  // buttons, its mode. The frame's own grid and one-screen height are let go: the lab draws one screen's column.
  render(
    () => (
      <div class="bd">
        <div class={["scr pd app r27", { phn: phone }]} data-mode={mode} style="display:block;height:auto;min-height:100vh;overflow:visible;background:var(--u-ground);color:var(--u-text)">
          {screen()}
        </div>
      </div>
    ),
    root,
  );
  function screen() {
    if (surface === "thread")
      return (
        <main class="lab-thread" style={`box-sizing:border-box;max-width:${phone ? "none" : "760px"};margin:0 auto;padding:${phone ? "16px" : "32px 16px"}`}>
          {said}
          <div class="dlc-list">
            <Card />
          </div>
        </main>
      );
    if (surface === "panel")
      return (
        <div style="position:fixed;inset:0;display:flex;background:var(--u-ground)">
          <main style="flex:1;min-width:0;padding:32px 24px;box-sizing:border-box">{said}</main>
          <aside class="dlp" style="flex:none;width:480px;height:100%;display:grid;border-left:1px solid var(--u-rule)">
            <Surface placement="panel" />
          </aside>
        </div>
      );
    if (surface === "notice")
      return (
        <div class="main nar akv akn-focus" style="box-sizing:border-box;grid-area:auto;padding-top:24px;padding-bottom:24px">
          <article class="akv-a" aria-labelledby="akn-h">
            <header class="akv-h akn-h">
              <h1 id="akn-h" class="akv-t">
                Tideline 1.4 (42) is ready to install
              </h1>
              <span class="akn-chip">Delivered</span>
            </header>
            <dl class="akn-facts">
              <dt>Thread</dt>
              <dd>Ship Tideline 1.4 to testers</dd>
              <dt>When</dt>
              <dd>2 min ago</dd>
            </dl>
            <section class="akpin" aria-label="Delivered file">
              <div class="akp-file" data-placement="panel">
                <Surface placement="panel" notice />
              </div>
            </section>
            <footer class="akn-foot">
              <div class="akn-actions" role="group" aria-label="Notice">
                <button type="button" class="btn pri">
                  Dismiss
                </button>
                <button type="button" class="btn">
                  Start new thread
                </button>
              </div>
            </footer>
          </article>
        </div>
      );
    const placement = surface === "compare" ? "compare" : surface === "mobile" ? "mobile" : "fullpage";
    return (
      <div style="position:fixed;inset:0;display:grid;background:var(--u-ground)">
        <Show when={placement === "compare"} fallback={<Surface placement={placement as "fullpage" | "mobile"} />}>
          <Surface placement="compare" compare={compare} />
        </Show>
      </div>
    );
  }
}

void draw();

// Drawn once the card (or the adapter's refusal) is there; the first-time setup and relay opened for `ios-setup`.
const t0 = Date.now();
const until = setInterval(() => {
  const card = document.querySelector(".rbc");
  const refused = document.querySelector(".rba .dla-notice");
  const wantsDelta = surface === "compare";
  const delta = document.querySelector(".rlc-delta");
  if ((card && (!wantsDelta || delta)) || refused || Date.now() - t0 > 20_000) {
    clearInterval(until);
    if (state === "ios-setup") for (const d of document.querySelectorAll<HTMLDetailsElement>(".rlc-more")) d.open = true;
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        (window as unknown as Record<string, unknown>).__rlLab = { surface, state, mode, card: !!card, refused: !!refused, delta: !!delta };
      }),
    );
  }
}, 50);
