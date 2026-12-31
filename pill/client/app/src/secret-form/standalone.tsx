// The secret intake form's own bundle (VC-3, Spec Addendum: `secrets.pill.link`): the form and the end-to-end client
// alone, on an origin of its own, built by `vite.secrets.config.ts` into `dist-secrets/`. Opened at
// `https://secrets.pill.link/<hub_id>#k=<hub key>&t=<token>` (through pill.link unless `?relay=` names another, which
// the form confirms first), or as `/secret?relay=&hub=` where a relay redirects here. No app code, no storage, no
// worker: the link leaves the address before anything else runs, and lives in memory for this page alone.

import { render } from "@solidjs/web";
import { takeSecretLink } from "../home/relayLink";
import { htmlLangFor } from "../i18n/detect";
import { resolveStaticLocale, speakWith } from "../i18n/standalone";
import type { Catalog, LazyLocale } from "../i18n/types";
import { SecretForm, narrowWindow } from "./SecretForm";
import { installTips } from "../kit/tooltip";
import { say } from "./say";
import sprite from "../design/sprite.svg?raw";
import "./standalone.css";
import "../design/unified.css";
import "../design/hover-fill.css";
import "../design/vault.css";
import "../design/vault-password.css";
import "../design/card-share.css";
// Last, as in the app: no focus rings but Windows' High Contrast's. Where the keyboard is, is a tone (vault-password.css).
import "../design/no-focus-outline.css";

// First, before anything is drawn: the fragment's key and token leave the address bar and the tab's history.
const parts = takeSecretLink(location, (url) => history.replaceState(null, "", url), { defaultRelay: "https://pill.link" });

/**
 * Whether this build speaks the app's languages (`vite.secrets.config.ts`). It has no hub to ask for `feat:i18n_chinese`,
 * so it is English, and brings no other language, until a build says otherwise.
 */
declare const __PILL_SECRETS_I18N__: boolean;

/** The form's words in one language, by namespace, a chunk of their own; null where it did not come, and the page is English. */
async function wordsIn(locale: LazyLocale): Promise<Readonly<Record<string, Catalog>> | null> {
  try {
    const [form, early] = await (locale === "zh-CN"
      ? Promise.all([import("../i18n/catalogs/zh-CN/secretForm"), import("../i18n/catalogs/zh-CN/vault")])
      : Promise.all([import("../i18n/catalogs/zh-TW/secretForm"), import("../i18n/catalogs/zh-TW/vault")]));
    return { ...form, ...early };
  } catch {
    return null;
  }
}

/** Speaks the device's language, once its words are in: before the form is drawn, so it never shows two. */
async function speakDevice(): Promise<void> {
  const locale = resolveStaticLocale(__PILL_SECRETS_I18N__);
  const words = locale === "en" ? null : await wordsIn(locale);
  if (!words) return;
  speakWith(() => ({ locale, own: (namespace) => words[namespace] }));
  document.documentElement.lang = htmlLangFor(locale);
  document.title = say("page.title");
}

const asked = new URLSearchParams(location.search).get("mode");
const mode: "ink" | "paper" = asked === "paper" || asked === "ink" ? asked : matchMedia("(prefers-color-scheme: light)").matches ? "paper" : "ink";
document.documentElement.dataset.mode = mode;
// Pill Default's grounds alone here: each mode's is its own tone (design/vault.css draws the wordmark by it).
document.documentElement.dataset.ground = mode;
const phone = narrowWindow((narrow) => void (document.documentElement.dataset.uAt = narrow ? "phone" : "desk"));
document.body.insertAdjacentHTML("afterbegin", sprite);
installTips();
const draw = () => void render(() => <SecretForm parts={parts} mode={mode} phone={phone()} />, document.getElementById("root")!);
// Said by the build itself, so one that offers no other language holds none of this.
if (__PILL_SECRETS_I18N__) void speakDevice().then(draw);
else draw();
