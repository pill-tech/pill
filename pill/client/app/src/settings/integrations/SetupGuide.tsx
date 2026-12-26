// Settings → Integrations: how an integration is set up, in its manifest's own words (`setup_note`, `setup_url`,
// `setup_steps`). One flat panel, the same over the sign-in sheet's fields and on the page of one not connected yet: the
// line, then its steps folded under a pill toggle beside the way to its page. That page is linked only where the member
// connects to somebody's service (a brand's own page: Stripe, GitHub), never a tool's repository or manual (`guideLink`,
// the owner's rule). An address is a link only where it is one to send a member to (`setupHref`); a step whose address is
// not keeps its words. A sign-in with the member's own app
// has its steps in its own body, beside the redirect address they need (SetupKinds.tsx): the sheet draws none here then
// (`hasInlineSetupGuide`).

import { For, Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import { CopyButton } from "../../kit";
import { Ic } from "../../ui";
import { OutLink } from "../DetailParts";
import { captureOffered } from "../accountCapture";
import { caughtSteps, caughtWords } from "../oauthCapture";
import { brokered, count, hubSignIn, linkLabel, pastesCode, setupHref } from "./catalog";
import type { Entry, RawWay } from "./types";

type Guided = Pick<Entry, "setupNote" | "setupUrl" | "setupStepItems"> & Partial<Pick<Entry, "plugin">> & Branded;
/** What says whose page a setup page is. Left out, nothing is known against it. */
type Branded = Partial<Pick<Entry, "id" | "name" | "auth" | "runs">>;

/**
 * Whether there is anything to say. A page alone is a guide for a member's own plugin only, and only where it is linked
 * (`guideLink`), so not where the form under the guide links to it already (`formLinks`): a built-in has to name one
 * (`setup_url`), so one that writes no line and no steps says its ways guide themselves (Email's providers, AWS's two).
 */
export const guided = (e: Guided, formLinks: readonly string[] = []): boolean => !!e.setupNote || !!e.setupStepItems.length || (!!e.plugin && !!guideLink(e, formLinks));

/**
 * Whether the kind's own body draws the steps (waves/active #57526): a hosted server's sign-in with the member's own
 * client, or a program's own OAuth that the hub runs or that asks for something. One that asks nothing, a key, a code or
 * a machine's setting has none of its own, nor one signed in with Pill's own client (`brokered`). The same rule as the
 * kinds' `showsInlineSetupGuide` (held to it by integrations-wave-4a.test.mjs).
 */
export function hasInlineSetupGuide(e: Pick<Entry, "setupStepItems">, way: RawWay): boolean {
  if (!e.setupStepItems.length) return false;
  if (way.flow === "remote_mcp_oauth") return !!way.remote_mcp_oauth?.client_id;
  return way.flow === "oauth_pkce" && !brokered(way) && (hubSignIn(way) || !!way.fields?.length || !!way.secrets?.length);
}

/** Kinds whose own body leads the member through it: a code, a QR, a permission, a browser. */
const LED: ReadonlySet<string> = new Set(["device_code", "qr_code", "local_permission", "browser_session", "extension_pair"]);

/**
 * What the sign-in sheet draws of the guide: all of it, its line alone, or nothing ("").
 * - Nothing for a profile that has signed in before (`before`): it is set up.
 * - Where the kind's body leads the member through it (a code to paste back from its page too), the line alone, and only
 *   until it waits (`working`): what it shows then (the code, the QR, the code's field) is the one thing to look at.
 * - Nothing where the kind draws the steps. Asked after the one above: a code pasted back is `oauth_pkce` as well.
 * - Nothing where its page is all there is and the way's form links to it (`formLinks`).
 */
export function guideOnSheet(e: Guided, way: RawWay, at: { working: boolean; before: boolean }, formLinks: readonly string[] = []): "whole" | "line" | "" {
  if (at.before) return "";
  if (LED.has(way.flow ?? "") || pastesCode(way)) return e.setupNote && !at.working ? "line" : "";
  if (hasInlineSetupGuide(e, way)) return "";
  return guided(e, formLinks) ? "whole" : "";
}

/** Where a link goes, by its site: "Open docs.stripe.com". */
const openSays = (href: string): string => `Open ${linkLabel(href).host.replace(/^www\./, "")}`;

/** An address as a link, or "" where it is not safe or the form under the guide links to it already (`formLinks`). */
function pageLink(url: string | undefined, formLinks: readonly string[]): string {
  const href = setupHref(url);
  return href && !formLinks.some((l) => setupHref(l) === href) ? href : "";
}

/** Ways in with no account anywhere: a tool on the machine, a permission of it, its own browser. */
const NO_ACCOUNT: ReadonlySet<string> = new Set(["none", "local_permission", "extension_pair"]);

/** Where code and packages are kept, each with the integration it is the brand of, where there is one. */
const CODE_HOSTS: Readonly<Record<string, string>> = { "github.com": "github", "gitlab.com": "gitlab", "codeberg.org": "codeberg", "npmjs.com": "", "pypi.org": "", "crates.io": "" };

const letters = (s: string): string => s.toLowerCase().replace(/[^a-z0-9]/g, "");
/** An address to compare by: no slash at its end, capitals aside. */
const plainUrl = (u: string): string => u.trim().toLowerCase().replace(/\/+$/, "");

/**
 * Whether a setup page is the tool's, not a brand's the member connects to: nobody signs in anywhere, or it is where the
 * tool's code is kept, or the entry is named by its job ("Calendar & Contacts") and the page is its program's
 * (`vdirsyncer.pimutils.org`), its shown name nowhere in it ("Nextcloud Files" is at `docs.nextcloud.com`).
 */
function toolsPage(e: Branded, href: string): boolean {
  if (e.auth && NO_ACCOUNT.has(e.auth)) return true;
  const at = plainUrl(href);
  const source = plainUrl(e.runs?.source ?? "");
  if (source && at.startsWith(source) && /^(?:$|[/?#])/.test(at.slice(source.length))) return true;
  const host = new URL(href).hostname.replace(/^www\./, "");
  const forge = CODE_HOSTS[host];
  if (forge !== undefined) return !forge || forge !== e.id;
  if (!e.runs?.name) return false;
  const where = letters(host);
  const holds = (words: readonly (string | undefined)[]) => words.some((w) => letters(w ?? "").length > 2 && where.includes(letters(w ?? "")));
  return holds([e.runs.name, e.runs.program]) && !holds((e.name ?? "").split(/\s+/));
}

/** The setup page's address, or "" where it is no link (`pageLink`) or the tool's own page (`toolsPage`). */
export function guideLink(e: Pick<Entry, "setupUrl"> & Branded, formLinks: readonly string[] = []): string {
  const href = pageLink(e.setupUrl, formLinks);
  return href && !toolsPage(e, href) ? href : "";
}

/**
 * A step as it is said here. A value the sheet fills in as it signs in (`{redirect_uri}`) is not known on the page: the
 * step says where it is shown, never the placeholder.
 */
export const stepSays = (s: { text: string; copy?: string }): { text: string; copy?: string } =>
  s.copy && /\{[^{}]*\}/.test(s.copy) ? { text: s.text.replace(/:\s*$/, ", shown when you connect.") } : { text: s.text, copy: s.copy };

/** The guide, or nothing where it has nothing to say. `formLinks`: the pages the form under it links to. `brief`: its line alone. */
export function SetupGuide(props: { entry: Guided; formLinks?: readonly string[]; brief?: boolean }): JSX.Element {
  // On a hub that catches returns, in its words: nothing is carried back by hand.
  const caught = () => captureOffered() === true && !!props.entry.name;
  const steps = () => (props.brief ? [] : caught() ? caughtSteps(props.entry.setupStepItems, props.entry.name!) : props.entry.setupStepItems);
  const note = () => (caught() ? caughtWords(props.entry.setupNote ?? "", props.entry.name!) : props.entry.setupNote);
  const link = () => (props.brief ? "" : guideLink(props.entry, props.formLinks));
  // A page is linked once: by the form, else beside the steps, else in its step. A step says what to do at its page, so
  // it keeps its link whoever's page that is.
  const stepLink = (url: string | undefined) => {
    const href = pageLink(url, props.formLinks ?? []);
    return href === link() ? "" : href;
  };
  return (
    <Show when={note() || steps().length || link()}>
      <div class={steps().length ? "um-int-setup-guide um-int-setup-guide-steps" : "um-int-setup-guide"}>
        <Show when={note()}>{(n) => <p class="um-int-setup-guide-n">{n()}</p>}</Show>
        <Show when={steps().length || link()}>
          <div class="um-int-setup-guide-a">
            <Show when={steps().length}>
              <details class="um-int-setup-guide-x">
                <summary class="um-int-why-t">
                  <span>{count(steps().length, "step")}</span>
                  <Ic i="i-chev" class="ic s um-int-why-i" />
                </summary>
                <ol class="um-int-steps">
                  <For each={steps()}>
                    {(s) => (
                      <li>
                        <div>
                          <span>{stepSays(s).text}</span>
                          <Show when={stepSays(s).copy}>
                            {(v) => (
                              <span class="um-int-setup-guide-v">
                                <code dir="ltr">{v()}</code>
                                <CopyButton text={v} label="Copy" />
                              </span>
                            )}
                          </Show>
                          <Show when={stepLink(s.url)}>
                            {(href) => (
                              <OutLink class="um-int-setup-guide-l" href={href()}>
                                <span title={href()}>{openSays(href())}</span>
                              </OutLink>
                            )}
                          </Show>
                        </div>
                      </li>
                    )}
                  </For>
                </ol>
              </details>
            </Show>
            <Show when={link()}>
              {(href) => (
                <OutLink class="um-int-setup-guide-l um-int-setup-guide-u" href={href()}>
                  <span title={href()}>{openSays(href())}</span>
                </OutLink>
              )}
            </Show>
          </div>
        </Show>
      </div>
    </Show>
  );
}
