// The console's one script. What to sign is always fetched before the button
// that signs it can be pressed: Safari gives a security key only to a press,
// and a wait for the network in between loses it.
"use strict";

const main = document.querySelector("main");
const $ = (id) => document.getElementById(id);

const toBytes = (text) => Uint8Array.from(atob(text.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
const toText = (buffer) => btoa(Array.from(new Uint8Array(buffer), (b) => String.fromCharCode(b)).join("")).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");

async function post(path, body) {
  const answer = await fetch(path, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
  const text = await answer.text();
  let said;
  try {
    said = JSON.parse(text);
  } catch {
    said = { error: text || `The console answered ${answer.status}` };
  }
  if (!answer.ok) throw Object.assign(new Error(said.error), { status: answer.status });
  return said;
}

// Makes one of its steps the page's turn, those before it done, and offers
// only what it asks for.
function turn(at) {
  main.querySelectorAll(".step").forEach((step, n) => {
    step.classList.toggle("done", n < at);
    if (n === at) step.setAttribute("aria-current", "step");
    else step.removeAttribute("aria-current");
    step.querySelector(".actions, .ask").hidden = n !== at;
  });
}

const busy = (button, is) => button.setAttribute("aria-busy", String(is));

const make = (tag, text) => Object.assign(document.createElement(tag), { textContent: text });

// As pages.rs writes one: cut in its middle where it does not fit.
const hash = (code, text) => code.replaceChildren(make("span", text.slice(0, -8)), text.slice(-8));

// Said in the step it is of: the one pressed, or the one whose turn it is.
function fault(error, step = main.querySelector("[aria-current]")) {
  const said = { NotAllowedError: "The YubiKey was not used: cancelled, or it took too long", InvalidStateError: "This YubiKey is registered already", SecurityError: "This browser refuses a security key on this address" };
  if (error) step?.append($("fault"));
  // A sentence starts with a capital; a file's or a tag's name is left as it is.
  const text = error ? said[error.name] || error.message : "";
  $("fault").querySelector("span").textContent = text.replace(/^(?!gh )[a-z](?=[a-z]* )/, (first) => first.toUpperCase());
  $("fault").hidden = !error;
}

// Runs what a button does, once at a time, and says what went wrong.
function on(button, run) {
  button.addEventListener("click", async () => {
    if (button.disabled) return;
    fault(null);
    button.disabled = true;
    busy(button, true);
    try {
      await run();
    } catch (error) {
      button.disabled = false;
      busy(button, false);
      fault(error, button.closest(".step"));
    }
  });
}

// Copies the hash beside each of these buttons; where the browser will not,
// selects it instead.
for (const button of document.querySelectorAll("[data-copy]")) {
  button.addEventListener("click", async () => {
    const code = button.parentElement.querySelector(".hash");
    try {
      await navigator.clipboard.writeText(code.textContent);
      button.classList.add("copied");
      setTimeout(() => button.classList.remove("copied"), 1500);
    } catch {
      getSelection().selectAllChildren(code);
    }
  });
}

async function tap(ask) {
  const made = await navigator.credentials.get({
    publicKey: {
      challenge: toBytes(ask.challenge),
      allowCredentials: ask.credentials.map((id) => ({ type: "public-key", id: toBytes(id), transports: ["usb", "nfc"] })),
      userVerification: "required",
      hints: ["security-key"],
      timeout: 120000,
    },
  });
  return {
    credential_id: toText(made.rawId),
    authenticator_data: toText(made.response.authenticatorData),
    client_data: toText(made.response.clientDataJSON),
    signature: toText(made.response.signature),
  };
}

function enroll() {
  let begun = null;
  let trial = null;
  const begin = async () => {
    begun = await post("/api/enroll/begin", {});
    $("register").disabled = false;
  };
  // An enrollment is used by being answered, well or not: the next needs
  // another.
  const again = async (error) => {
    begun = trial = null;
    $("register").disabled = $("test").disabled = true;
    turn(0);
    $("new").querySelector(".chip").hidden = true;
    fault(error);
    await begin().catch(fault);
  };

  $("register").addEventListener("click", async () => {
    if (!begun) return;
    const { session, challenge, user, known } = begun;
    fault(null);
    $("register").disabled = true;
    busy($("register"), true);
    let made;
    try {
      made = await navigator.credentials.create({
        publicKey: {
          challenge: toBytes(challenge),
          rp: { name: "Pill releases" },
          user: { id: toBytes(user), name: $("id").value, displayName: $("id").value },
          pubKeyCredParams: [{ type: "public-key", alg: -7 }],
          excludeCredentials: known.map((id) => ({ type: "public-key", id: toBytes(id) })),
          authenticatorSelection: { authenticatorAttachment: "cross-platform", residentKey: "discouraged", userVerification: "required" },
          hints: ["security-key"],
          attestation: "none",
          timeout: 120000,
        },
      });
    } catch (error) {
      $("register").disabled = false;
      busy($("register"), false);
      return fault(error);
    }
    try {
      trial = await post("/api/enroll/finish", {
        session,
        id: $("id").value,
        attestation_object: toText(made.response.attestationObject),
        client_data: toText(made.response.clientDataJSON),
      });
      begun = null;
      $("id").disabled = true;
      $("test").disabled = false;
      const named = $("new").querySelector(".chip");
      named.textContent = $("id").value;
      named.hidden = false;
      turn(1);
    } catch (error) {
      await again(error);
    } finally {
      busy($("register"), false);
    }
  });

  $("test").addEventListener("click", async () => {
    if (!trial) return;
    fault(null);
    $("test").disabled = true;
    busy($("test"), true);
    let assertion;
    try {
      assertion = await tap(trial.ask);
    } catch (error) {
      $("test").disabled = false;
      busy($("test"), false);
      return fault(error);
    }
    try {
      const { key, fingerprint } = await post("/api/enroll/selftest-finish", { session: trial.session, assertion });
      hash($("fingerprint"), fingerprint);
      $("entry").textContent = JSON.stringify(key, null, 2);
      $("done").hidden = $("add").querySelector(".chip").hidden = false;
      turn(2);
    } catch (error) {
      $("id").disabled = false;
      await again(error);
    } finally {
      busy($("test"), false);
    }
  });

  $("copy").addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText($("entry").textContent);
      $("copy").textContent = "Copied";
      setTimeout(() => ($("copy").textContent = "Copy entry"), 1500);
    } catch (error) {
      fault(error);
    }
  });

  begin().catch(fault);
}

function release() {
  const version = main.dataset.version;
  const path = (what) => `/api/release/${version}/${what}`;
  const stages = { checking: "Checking", sign_manifest: "Ready to sign", sign_whats_new: "1 of 2 signed", signed: "2 of 2 signed", publishing: "Publishing", published: "Published", failed: "Failed" };
  const turns = { checking: 0, sign_manifest: 1, sign_whats_new: 2, signed: 3, publishing: 3, published: 4, failed: 0 };
  // The oldest iOS and Android app the release's web UI runs in, when this
  // page's address says one: /r/1.2.3?min_native_version=1.0.2. The console
  // checks it, and it is shown before anything is signed.
  const oldest = new URLSearchParams(location.search).get("min_native_version");
  let now = null;

  const signed = (step, by) => {
    const chip = $(step).querySelector(".chip");
    chip.hidden = !by;
    chip.textContent = chip.title = by ? `Signed by ${by}` : "";
  };

  const mb = (bytes) => `${(bytes / 1e6).toFixed(1)} MB`;

  const facts = (summary) => {
    $("facts").hidden = !summary;
    if (!summary) return;
    hash($("commit"), summary.commit);
    $("seq").textContent = summary.seq;
    const { min, max } = summary.protocol_range;
    $("protocol").textContent = min === max ? min : `${min} to ${max}`;
    $("oldest-app").textContent = summary.min_native_version ?? "Any";
    $("expires").textContent = new Date(summary.expires_at * 1000).toLocaleDateString(undefined, { dateStyle: "medium" });
    const { files } = summary;
    $("files").querySelector("b").textContent = `${files.length} files, ${mb(files.reduce((sum, file) => sum + file.size, 0))}`;
    $("files").querySelector("ul").replaceChildren(
      ...files.map((file) => {
        const item = make("li", "");
        item.append(make("span", file.name), make("span", mb(file.size)));
        return item;
      }),
    );
    notes(summary.notes);
  };

  // What's New, from the few forms of line pill-release writes it in
  // (whats_new.rs `render_release_markdown`). A line of any other is shown as
  // it is: nothing of it is left out.
  const notes = (text) => {
    const plain = (html) => html.replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&");
    const out = [];
    let title = "";
    for (const line of text.split("\n")) {
      if (!line || line === "<details>" || line === "</details>") continue;
      const head = /^#{2,3} (.+)$/.exec(line);
      const section = /^<summary>(.*)<\/summary>$/.exec(line);
      const item = /^- \*\*(.+?)\*\*: (.*)$/.exec(line);
      if (head && !title && line.startsWith("## ")) title = head[1];
      else if (head || section) out.push(make("h3", head ? head[1] : plain(section[1])));
      else if (item) {
        const point = make("p", "");
        point.append(make("b", item[1]), item[2]);
        out.push(point);
      } else out.push(make("p", line.replace(/^_(.*)_$/, "$1").replace(/^\\>/, ">")));
    }
    $("notes").querySelector("b").textContent = title;
    $("notes").querySelector(".notes").replaceChildren(...out);
  };

  const show = (said) => {
    now = said;
    const stage = said.stage;
    const working = stage === "checking" || stage === "publishing";
    $("stage").textContent = stages[stage];
    $("step").textContent = said.step ?? "";
    $("step").hidden = !said.step;
    if (stage !== "publishing" && stage !== "published" && !(stage === "failed" && said.kept)) {
      facts(said.summary);
      signed("manifest", said.signed_by?.manifest);
      signed("whats-new", said.signed_by?.whats_new);
    }
    // The next button is offered, never focused: a YubiKey touched once too
    // often types a code and Enter, which would press it.
    turn(said.kept ? 3 : turns[stage]);
    $("prepare").textContent = "Check again";
    $("prepare").classList.toggle("pri", stage === "failed" && !said.kept);
    $("prepare").disabled = working || stage === "published";
    $("prepare").parentElement.hidden = working || stage === "published";
    $("sign-manifest").disabled = stage !== "sign_manifest";
    $("sign-whats-new").disabled = stage !== "sign_whats_new";
    $("go").disabled = $("dry").disabled = stage !== "signed";
    $("go").parentElement.hidden = stage !== "signed" && stage !== "publishing";
    for (const id of ["prepare", "sign-manifest", "sign-whats-new", "dry"]) busy($(id), false);
    busy($("go"), stage === "publishing");
    if (stage === "failed") fault(new Error(said.kept ? `${said.error}\nSigned files kept in ${said.kept}` : said.error));
    if (working) setTimeout(follow, 1500);
  };

  const follow = async () => {
    const { session } = now;
    try {
      const said = await post(path("prepare"), { session });
      if (now.session !== session) return;
      fault(null);
      show(said);
    } catch (error) {
      if (now.session !== session) return;
      // A tablet that slept or lost the network asks again; a release that
      // is gone is not there to ask for.
      if (!error.status) return void setTimeout(follow, 3000);
      $("step").hidden = true;
      $("prepare").parentElement.hidden = $("prepare").disabled = false;
      busy($("go"), false);
      fault(error);
    }
  };

  on($("prepare"), async () => {
    $("plan").hidden = true;
    show(await post(path("prepare"), oldest === null ? {} : { manifest: { min_native_version: oldest } }));
  });
  for (const what of ["sign-manifest", "sign-whats-new"]) {
    on($(what), async () => show(await post(path(what), { session: now.session, assertion: await tap(now.ask) })));
  }
  on($("dry"), async () => {
    const { dry_run } = await post(path("publish"), { session: now.session, dry_run: true });
    $("plan").replaceChildren(...dry_run.trimEnd().split("\n").map((line) => make("span", line)));
    $("plan").hidden = false;
    $("dry").disabled = false;
    busy($("dry"), false);
  });
  on($("go"), async () => {
    $("plan").hidden = true;
    try {
      show(await post(path("publish"), { session: now.session, dry_run: false }));
    } catch (error) {
      // It may have begun all the same, its answer lost on the way here.
      if (!error.status || error.status === 409) setTimeout(follow, 1500);
      throw error;
    }
  });
}

({ enroll, release })[main.dataset.page]?.();
