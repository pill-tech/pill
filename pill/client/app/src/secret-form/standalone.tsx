// The secret intake form's own bundle (VC-3, Spec Addendum: `secrets.pill.link`): the form and the end-to-end client
// alone, on an origin of its own, built by `vite.secrets.config.ts` into `dist-secrets/`. Opened at
// `https://secrets.pill.link/<hub_id>#k=<hub key>&t=<token>` (through pill.link unless `?relay=` names another, which
// the form confirms first), or as `/secret?relay=&hub=` where a relay redirects here. No app code, no storage, no
// worker: the link leaves the address before anything else runs, and lives in memory for this page alone.

import { render } from "@solidjs/web";
import { takeSecretLink } from "../home/relayLink";
import { SecretForm } from "./SecretForm";
import sprite from "../design/sprite.svg?raw";
import "./standalone.css";
import "../design/unified.css";
import "../design/vault.css";
import "../design/vault-password.css";
import "../design/card-share.css";

// First, before anything is drawn: the fragment's key and token leave the address bar and the tab's history.
const parts = takeSecretLink(location, (url) => history.replaceState(null, "", url), { defaultRelay: "https://pill.link" });

const asked = new URLSearchParams(location.search).get("mode");
const mode: "ink" | "paper" = asked === "paper" || asked === "ink" ? asked : matchMedia("(prefers-color-scheme: light)").matches ? "paper" : "ink";
const phone = matchMedia("(max-width: 600px)").matches;
document.documentElement.dataset.mode = mode;
document.documentElement.dataset.uAt = phone ? "phone" : "desk";
document.body.insertAdjacentHTML("afterbegin", sprite);
render(() => <SecretForm parts={parts} mode={mode} phone={phone} />, document.getElementById("root")!);
