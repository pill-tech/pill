// A pop-out window's one bar (Wave N3, `?popout=1`): what it shows as a token (Deliverable, Inbox Ask, Thread) and the
// project it is in (not on the project's own page, whose title says it), then "Open in main". The system's own title bar is above it (the desktop app keeps the native
// chrome), so the bar has no close button and no title of its own; the surface under it is the screen itself.

import { Show, createMemo } from "solid-js";
import type { JSX } from "@solidjs/web";
import { hashOf, place } from "../route";
import { useModel } from "../model";
import { Ic, ProjectIcon, str } from "../ui";
import { POPOUT_KIND_WORD, openInMainWindow, popoutKindOf } from "./popout";

export function PopoutBar(): JSX.Element {
  const m = useModel();
  const route = () => hashOf(place());
  const kind = () => popoutKindOf(route());
  const project = createMemo(() => {
    const { project: id, screen } = place();
    if (screen.kind === "overview" || screen.kind === "none" || screen.kind === "onboarding") return null;
    return id ? (m.projects().find((p) => str(p.id) === id) ?? null) : null;
  });
  return (
    <header class="pob" aria-label="Window">
      <div class="pob-ctx">
        <Show when={kind()}>{(k) => <span class="pob-tok">{POPOUT_KIND_WORD[k()]}</span>}</Show>
        <Show when={project()}>
          {(p) => (
            <span class="pob-tok pob-prj">
              <ProjectIcon name={str(p().name) || "Project"} icon={p().icon} class="pob-pi" />
              <span class="one">{str(p().name) || "Project"}</span>
            </span>
          )}
        </Show>
      </div>
      <button type="button" class="btn pob-main" onClick={() => void openInMainWindow(route())}>
        <Ic i="i-open" class="ic s" />
        Open in main
      </button>
    </header>
  );
}
