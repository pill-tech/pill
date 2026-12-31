// Every `<details>` the app draws, as markup: what portaled-overlays-and-icons.test.mjs measures. Each is its component's
// own parts (named beside it) in the place it is drawn, so a rule that reaches it in the app reaches it here.

const ic = (i, cls = "ic s") => `<svg class="${cls}" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><use href="#${i}"></use></svg>`;
// settings/Form.tsx: FormRow, its Help (the mark, and its tip open), its hint and its Why; TextIn
const help = `<button type="button" class="inf" aria-label="Help">${ic("i-tip", "ic")}</button><div class="tipp upop">The most tokens it reads.</div>`;
const row = (label, field, more = "") => `<div class="stfr"><span class="ilb"${more ? ' data-has-inf=""' : ""}><span class="kl">${label}</span>${more}</span><div class="stfv" role="group">${field}</div></div>`;
const hint = `<span class="stfh">Kept on the hub</span>`;
const why = `<p class="q why" role="alert">Not a token.</p>`;
const text = (type = "text", cls = "fld cd") => `<label class="${cls}"><input type="${type}" placeholder="Optional"></label>`;
const seg = (cls, words, item = "") => `<div class="${cls}" role="radiogroup" data-slot="segmented-control">${words.map((w, i) => `<button type="button" class="${item}" role="radio" data-slot="segmented-control-item" aria-checked="${!i}">${w}</button>`).join("")}</div>`;
// settings/Auth.tsx: CapsFields
const caps = `<div class="acx-capw"><div class="acx-caps"><label class="acx-cap"><button type="button" class="u-switch" role="switch" aria-checked="true"><i></i></button><span class="kl">Tools</span></label></div></div>`;
const select = `<span class="sel pd-sel"><select><option>One</option></select>${ic("i-down")}</span>`;
const psx = (words, body) => `<details class="psx" open><summary>${ic("i-chev")}${words}</summary><div class="psxb">${body}</div></details>`;
const fields = row("Token file", text("password") + why, help) + `<p class="q">Shared with every harness.</p>` + row("Refresh token", text("password"), hint);
const capsFields = row("Supports", caps) + row("Context window", text("text", "fld num acx-ctx"), help);
const said = `<p>It said <b>why</b> and <code>pill run</code>.</p><ul><li>One</li></ul>`;

const settings = (html) => `<div class="main us-main"><section class="u-page us-page"><div class="u-body"><div class="u-col"><div class="us-col">${html}</div></div></div></section></div>`;
const thread = (html) => `<div class="th"><div class="msgs"><div class="ag">${html}</div></div></div>`;
const ask = (html) => `<div class="main"><article class="ask">${html}</article></div>`;

/** `[name, markup]`, each put in `.bd > .scr.pd.app.r27`. */
export const DETAILS = [
  // onboarding/HarnessesStep.tsx > settings/Auth.tsx, "Use a token or auth file"
  ["onboarding sign-in", `<div class="onbw oflw"><div class="onb ofl"><div class="onb-hx"><div class="stk s10g acx"><form class="stf">${psx("Use a token or auth file", fields)}</form></div></div></div></div>`],
  // settings/Auth.tsx: Renewal, Capabilities, ID and capabilities
  ["settings sign-in", settings(`<div class="stk s10g acx"><form class="stf">${psx("Renewal", row("Token URL", text("url")) + row("Model", select) + capsFields)}</form></div>`)],
  ["onboarding provider", `<div class="onbw oflw"><div class="onb ofl"><div class="onb-hx"><div class="stk s10g acx"><form class="stf">${psx("Capabilities", capsFields)}</form></div></div></div></div>`],
  // settings/Updates.tsx: a release's folded group
  ["release notes", settings(`<div class="upr"><div class="pfnb upnb"><details class="pfn-g" open><summary><span class="pfn-gt"><bdi>Fixes</bdi></span><span class="pfn-n num"><span>3</span><span class="sr">, 3 items</span></span>${ic("i-chev", "ic s pfn-cv")}</summary><div class="pfn-gb"><h4 class="pfn-h"><bdi>Head</bdi></h4><p class="pfn-p"><bdi>Words</bdi></p><ul class="pfn-l"><li><b><bdi>One</bdi></b><span><bdi>words</bdi></span></li></ul><ul class="wn-is upw-is"><li><b><bdi>One</bdi></b><span><bdi>words</bdi></span></li></ul></div></details></div></div>`)],
  // settings/Devices.tsx: TailscaleSetup, LanSetup
  ["reach the hub", settings(`<div class="plc"><details class="ptsu" open><summary><span>Only this computer can reach the hub</span><span class="lk">How to open it to your network</span></summary><p class="q">Set this where the hub starts.</p><div class="pcm"><code><span>PILL_HUB_CLIENTS=0.0.0.0</span></code><button type="button" class="ib">${ic("i-copy")}</button></div></details></div>`)],
  // settings/AddModelsModal.tsx: Custom ID
  ["add a model", settings(`<details class="am-custom" open><summary>${ic("i-chev", "u-ic")}Custom ID</summary><form><input class="u-input mono am-id" type="text"><button type="submit" class="u-btn">Add</button></form></details>`)],
  // settings/vaultForm.tsx: Fold
  ["vault fold", settings(`<details class="vt-fold" open><summary class="us-row vt-fold-s"><span class="vt-set-n">Notes</span><span class="vt-set-e"><span class="vt-val">None</span>${ic("i-chev", "ic s vt-fold-c")}</span></summary><div class="vt-fold-b"><div class="vt-tf"><label>Only these</label><input class="u-input"></div><div class="u-field vf-f"><label>Export file</label><div class="vf-box"><input class="u-input mono vf-in"></div></div></div></details>`)],
  // settings/integrations: parts.tsx WhyDetails, SetupGuide.tsx, ThreadSuggestCard.tsx, AccessRequestCard.tsx
  ["integration, why", settings(`<details class="um-int-why" open><summary class="um-int-why-t"><span>Details</span>${ic("i-chev", "ic s um-int-why-i")}</summary><pre class="um-int-why-raw">x</pre></details>`)],
  ["integration, steps", settings(`<div class="um-int-setup-guide-a"><details class="um-int-setup-guide-x" open><summary class="um-int-why-t"><span>2 steps</span>${ic("i-chev", "ic s um-int-why-i")}</summary><ol class="um-int-steps"><li><div><span>Open it</span><span class="um-int-setup-guide-v"><code dir="ltr">x</code><button type="button" class="u-btn">Copy</button></span></div></li></ol></details></div>`)],
  ["access request in a thread", thread(`<details class="ue-card u-on-panel um-int-card" data-state="open" open><summary class="ue-card-h">${ic("i-ask", "ic s ue-card-i")}<span class="ue-card-t"><span class="u-sr">Question for you: </span>Asked you</span><span class="ue-card-s">Answered</span>${ic("i-chev", "ic s ue-chev")}</summary><div class="ue-card-b"><p class="ue-card-meta">Question for you</p><div class="ue-qa"><span class="ue-k">You answered</span><div class="ue-qa-t"><p>Yes</p></div></div><ul class="ue-kids um-int-made"><li><a class="ue-kid" href="#x"><span class="ue-kid-n">GitHub</span><span class="u-chip ue-kid-s">Read</span>${ic("i-chev", "ic s ue-kid-go")}</a></li></ul><div class="ue-acts"><button type="button" class="u-btn pri">Allow</button><button type="button" class="u-btn">Not now</button></div><p class="ask-err" role="alert">${ic("i-fault")}<span>Not saved</span></p></div></details>`)],
  // thread/Thread.tsx: a brief, a failed turn
  ["a message's brief", `<div class="th"><div class="msgs"><div class="me"><details class="brs" open><summary>Brief</summary>${said}</details></div></div></div>`],
  ["a failed turn", thread(`<div class="tfail"><details class="tfail-d" open><summary>Error details</summary><pre class="tfail-o">exit 1</pre></details></div>`)],
  // asks/AskCard.tsx, asks/Ledger.tsx
  ["an ask's full words", ask(`<details class="ak-raw" open><summary><span>Full change</span>${ic("i-down", "ic s ak-raw-c")}</summary><dl class="kv"><div><dt>Now</dt><dd class="akm chg">x</dd></div></dl></details>`)],
  ["an ask's changes", ask(`<details class="aupd" open><summary>Show changes</summary><ol><li><p class="aupd-r">Why</p><ul><li>One</li></ul><span class="q num">Just now</span></li></ol></details>`)],
  ["an ask in a thread", `<div class="th"><article class="ask ak"><details class="ak-raw" open><summary><span>Full text</span>${ic("i-down", "ic s ak-raw-c")}</summary><dl class="kv"><div><dt>Does</dt><dd class="akm chg">x</dd></div></dl></details></article></div>`],
  // usage/UsageSettings.tsx
  ["dated prices", settings(`<div class="r5p"><details class="r5p-more" open><summary><span>Dated prices</span><span class="num q">2</span></summary><div class="r5p-body"><ul class="r5p-dated"><li><span class="num r5p-dd">2026-01-01</span><span class="q num r5p-dr"><bdi>1 in, 2 out</bdi></span><button type="button" class="u-btn quiet r5p-open">Open</button><button type="button" class="ib">${ic("i-x")}</button></li></ul><button type="button" class="btn ton r5p-add">Add a dated price</button></div></details><details class="r5p-more" open><summary><span>Context-length tiers</span></summary><div class="r5p-body"><ul class="r5p-rules"><li class="r5p-rule"><div class="r5p-rh"><label class="r5p-f r5p-above"><span class="kl">Above</span><span class="fld num"><input type="text" placeholder="200K"></span><span class="q">tokens</span></label><button type="button" class="ib">${ic("i-x")}</button></div><div class="r5p-days" role="group"><button type="button" class="r5p-day" aria-pressed="true">Mo</button><button type="button" class="r5p-day" aria-pressed="false">Tu</button><span class="q r5p-dw">Mondays</span></div><div class="r5p-when"><label class="r5p-f"><span class="kl">From</span><span class="fld num"><input type="time"></span></label><label class="r5p-f r5p-tz"><span class="kl">Time zone</span>${select}</label></div>${seg("seg r5p-mode", ["Multiplier", "Own rates"])}<div class="r5p-grid"><label class="r5p-f"><span class="kl">Input</span><span class="fld num r5p-in"><span class="r5p-cur" aria-hidden="true">$</span><input type="text"></span></label></div><p class="why" role="alert">Two windows meet.</p></li></ul><button type="button" class="btn ton r5p-add">Add tier</button></div></details></div>`)],
  // shell/WhatsNew.tsx, deliverables
  ["what's new", `<div class="u-sheet u-sheet-in u-kit u-on-panel"><details class="wnx-s" open><summary><span class="wnx-st">Fixes</span><span class="wnx-n num">3</span>${ic("i-chev", "u-ic wnx-cv")}</summary><div class="wnx-sb"><ul><li>One</li></ul></div></details></div>`],
  ["app build", thread(`<div class="rlc"><details class="rlc-more" open><summary class="rlc-sum"><span><bdi>Checks</bdi></span>${ic("i-chev", "u-ic rlc-chev")}</summary><div class="rlc-more-in"><p class="rlc-why"><bdi>Why</bdi></p><div class="rlc-cmd"><code>x</code><button type="button" class="u-btn">Copy</button></div><ol class="rlc-steps"><li><span>One <strong>two</strong></span><span class="rlc-note"><bdi>note</bdi></span></li></ol></div></details></div>`)],
  ["office changes", `<div class="main"><div class="dlv"><div class="dlv-compare"><details class="dlv-office-diff" open><summary>Changes<span class="dlv-office-diff-sum"><bdi>3</bdi></span>${ic("i-down", "ic dlv-office-diff-i")}</summary><ul><li><bdi><strong>A1</strong> set</bdi></li></ul><p class="dlv-office-diff-more"><bdi>And 3 more</bdi></p></details></div></div></div>`],
];
