// Whether connecting to another device's Pill is offered on this screen: the quiet line on the guide's first screen, its
// connect screen, and Settings' Change while Pill runs here.

import { hasFeature } from "../../features";
import { REVIEW } from "../../kit/pieces";
import { getPlatform } from "../../platform";
import { hubIsThisComputer } from "../../shell/link";
import { desktopWorkspace } from "../../shell/workspace";
import { flowOn } from "./on";

/**
 * The desktop app while Pill runs on its computer, or a browser on that computer. Any other screen is on another device
 * already; nor by a shell from before it could.
 */
export function joinOffered(): boolean {
  if (!flowOn() || !(REVIEW || hasFeature("onboarding_join"))) return false;
  const ws = desktopWorkspace();
  return ws ? ws.mode === "local" : getPlatform().kind === "web" && hubIsThisComputer();
}
