// Home's overview on a phone, whose Home is its list: opened from More (`#/overview`), a root with no Back, and titled
// as its row there is. In a pop-out as narrow as a phone, which has no list, it is Home too, with a Back (`rootBack`).
// The same parts as the desktop's Home, without the threads the list already holds.

import { Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { SyncChromeStatus, SyncOfflineBar } from "../shell/InitialSync";
import { rootBack, rootBackTo } from "../shell/wideBack";
import { Ic } from "../ui";
import { Notices, WaitingOnYou, WorkingNow } from "./Glance";

export function HomeOverview(): JSX.Element {
  // The bar's line shows once something is under it, as every root's does (`kit/Page.tsx`).
  const [under, setUnder] = createSignal(false);
  return (
    <div class="main nar dk s10e pjo" aria-labelledby="ho-t" onScroll={(e) => setUnder(e.currentTarget.scrollTop > 2)}>
      <header class="pgh wrh ho-bar" data-under={under() ? "1" : undefined}>
        <Show when={rootBack()}>
          <button type="button" class="ib" aria-label={`Back to ${rootBackTo()}`} title={`Back to ${rootBackTo()}`} onClick={() => rootBack()?.()}>
            <Ic i="i-back" />
          </button>
        </Show>
        <h1 class="tt who" id="ho-t">
          Overview
        </h1>
        <SyncChromeStatus />
      </header>
      <SyncOfflineBar />
      <div class="gl pj-gl">
        <WaitingOnYou project={null} most={4} />
        <WorkingNow project={null} most={5} />
        <Notices project={null} most={5} />
      </div>
    </div>
  );
}
