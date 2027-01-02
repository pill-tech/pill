// Which commands are kept off the device: those that carry a pasted secret (a key, a token, a sign-in's value) are
// sent from memory only, never put in the outbox; those naming a kept secret, or carrying none, are kept as usual.

import { test } from "node:test";
import assert from "node:assert/strict";

import { ALWAYS_SECRET, carriesSecret, keptOffDevice } from "../src/disk.js";
import { PREDICT, drawnValue, keepsSecret } from "../src/predict.js";

const SECRET = "pasted-and-kept-nowhere";

test("a pasted key, token or sign-in value keeps the command off the device", () => {
  assert.ok(carriesSecret("account.add", { name: "OpenAI", kind: "key", key: SECRET }));
  assert.ok(carriesSecret("dictation.set_transcription", { provider: "openai", key: SECRET }));
  assert.ok(carriesSecret("tts.set_config", { provider: "openai", key: SECRET }));
  assert.ok(carriesSecret("sandbox_provider.add", { kind: "integrated", plugin: "boat.dev", key: SECRET }));
  assert.ok(carriesSecret("sandbox_provider.add", { kind: "custom", plugin: "/opt/pill-sandbox-x", key: SECRET }));
  assert.ok(carriesSecret("api_provider.add", { name: "openrouter", preset: "openrouter", models: { "claude-opus-5-5": "anthropic/claude-opus-5.5" }, verify: true, key: "sk-or-v1-" + SECRET }));
  assert.ok(carriesSecret("api_provider.update", { name: "openrouter", key: "sk-or-v1-" + SECRET, verify: true }), "a rotated key");
  assert.ok(carriesSecret("sandbox_provider.update", { provider: "sbx", key: SECRET }));
  assert.ok(carriesSecret("plugin.attach", { kind: "sandbox", path: "/opt/p", key: SECRET }));
  const signIn = { kind: "app", secret_ref: "", how: "token" };
  assert.ok(carriesSecret("git_account.add", { forge: "github", login: "octo", sign_in: signIn, token: SECRET }));
  assert.ok(carriesSecret("git_account.update", { git_account: "gac", sign_in: signIn, token: SECRET }));
  assert.ok(carriesSecret("channel.add", { name: "iMessage", plugin: "dev.pill.sendblue", secrets: [{ name: "api_key_id", value: SECRET }] }));
  assert.ok(
    carriesSecret("channel.update", { channel: "iMessage", secrets: [{ name: "api_key_id", secret_ref: "channel:iMessage:api_key_id" }, { name: "api_secret", value: SECRET }] }),
    "one pasted value among kept names",
  );
});

test("a command naming a kept secret, or carrying none, is kept", () => {
  assert.ok(!carriesSecret("account.add", { name: "OpenAI", kind: "key", credential: "openai" }));
  assert.ok(!carriesSecret("account.add", { name: "OpenAI", kind: "key", key: "" }), "an empty key is no key");
  assert.ok(!carriesSecret("dictation.set_transcription", { provider: "openai" }));
  assert.ok(!carriesSecret("tts.set_config", { provider: "openai" }));
  assert.ok(!carriesSecret("sandbox_provider.add", { kind: "integrated", plugin: "boat.dev", credential: "boat-api-key" }));
  assert.ok(!carriesSecret("sandbox_provider.add", { kind: "custom", plugin: "/opt/pill-sandbox-x" }));
  assert.ok(!carriesSecret("api_provider.update", { name: "openrouter", label: "Router", harnesses: ["claude-code"] }), "an update with no key");
  assert.ok(!carriesSecret("api_provider.update", { name: "openrouter", key: "" }), "an empty key is no key");
  assert.ok(!carriesSecret("sandbox_provider.update", { provider: "sbx", use_for_heavy_jobs: true }));
  assert.ok(!carriesSecret("plugin.attach", { kind: "channel", path: "/opt/p" }));
  assert.ok(!carriesSecret("api_provider.add", { name: "mine", preset: "custom", base_url: "https://models.example", wire: "anthropic", credential: "api:mine" }));
  assert.ok(!carriesSecret("git_account.add", { forge: "github", login: "octo", sign_in: { kind: "app", secret_ref: "git:github.com", how: "token" } }));
  assert.ok(!carriesSecret("git_account.add", { forge: "github", login: "octo", sign_in: { kind: "cli", node: "n", program: "gh" } }));
  assert.ok(!carriesSecret("git_account.update", { git_account: "gac", login: "octo" }));
  assert.ok(!carriesSecret("channel.add", { name: "iMessage", plugin: "dev.pill.sendblue", secrets: [{ name: "api_key_id", secret_ref: "sendblue-api-key-id" }] }));
  assert.ok(!carriesSecret("channel.update", { channel: "iMessage", secrets: [{ name: "api_key_id", secret_ref: "channel:iMessage:api_key_id", value: "" }] }), "an empty value is none");
  assert.ok(!carriesSecret("channel.update", { channel: "iMessage", settings: { assistant_name: "Pip" } }), "no secrets given");
  assert.ok(!carriesSecret("channel.update", { channel: "iMessage", secrets: null }));
  // A `key` elsewhere is not a pasted secret.
  assert.ok(!carriesSecret("thread.send", { thread: "t", text: "the key is under the mat", key: "k1" }));
});

test("an integration profile's secrets never touch the device", () => {
  // Setting a profile's secret: off the device whatever it carries, none at all too.
  assert.ok(carriesSecret("integration.profile_secret_set", { profile: "ipr_1", secrets: { TOKEN: SECRET } }));
  assert.ok(carriesSecret("integration.profile_secret_set", { profile: "ipr_1" }), "whatever it carries");
  assert.ok(carriesSecret("integration.profile_secret_set", null), "no arguments at all");
  assert.ok(keptOffDevice("integration.profile_secret_set", { profile: "ipr_1", secrets: { TOKEN: SECRET } }));
  // `secrets` by name, on any command: one named is enough, whatever its value.
  assert.ok(carriesSecret("integration.profile_add", { integration_id: "github", name: "Work", secrets: { TOKEN: SECRET } }));
  assert.ok(carriesSecret("integration.connect", { integration_id: "aws", secrets: { AWS_SECRET_ACCESS_KEY: "" } }), "named, even empty");
  assert.ok(!carriesSecret("integration.profile_add", { integration_id: "github", name: "Work", secrets: {} }), "none named");
  assert.ok(!carriesSecret("integration.profile_add", { integration_id: "github", name: "Work", secrets: null }));
  // `secrets` as a list, on any command: one pasted `value` is enough.
  assert.ok(carriesSecret("integration.profile_update", { profile: "ipr_1", secrets: [{ key: "a", value: "b" }] }));
  assert.ok(carriesSecret("wiki.write", { secrets: [{ name: "x", value: "words" }] }), "a pasted value on any command");
  assert.ok(!carriesSecret("integration.profile_update", { profile: "ipr_1", secrets: [{ key: "a" }] }), "names alone");
  assert.ok(!carriesSecret("integration.profile_update", { profile: "ipr_1", secrets: [] }));
  // A `secret` argument, on any command.
  assert.ok(carriesSecret("integration.profile_update", { profile: "ipr_1", secret: "x" }));
  // Clearing names no value, and an unrelated command carries none.
  assert.ok(!carriesSecret("integration.profile_secret_clear", { keys: ["A"] }));
  assert.ok(!keptOffDevice("integration.profile_secret_clear", { keys: ["A"] }));
  assert.ok(!carriesSecret("integration.set_access", { place: { kind: "home" }, integration_id: "github", all_profiles: true }));
});

test("a file's bytes (`attachment.upload`, whole or a piece) are sent from memory only; other commands as before", () => {
  assert.ok(keptOffDevice("attachment.upload", { data: "AAAA", name: "shot.png", mime: "image/png" }));
  assert.ok(keptOffDevice("attachment.upload", { upload_id: "ul_1", offset: 0, done: false, data: "AAAA" }));
  // A wiki's picture inline (up to 8 MiB), and one named by its kept attachment alike.
  assert.ok(keptOffDevice("wiki.asset_upload", { project: "prj_1", data_base64: "AAAA", filename: "logo.png" }));
  assert.ok(keptOffDevice("wiki.asset_upload", { project: "prj_1", attachment: "att_1" }));
  assert.ok(!keptOffDevice("wiki.write", { project: "prj_1", slug: "brand", summary: "s", body: "![logo](pill-wiki-asset://was_1)" }));
  assert.ok(keptOffDevice("account.add", { name: "OpenAI", kind: "key", key: SECRET }), "a secret still");
  assert.ok(!keptOffDevice("thread.send_attached", { thread: "thr_1", text: "[[pill:att:att_1:shot.png]]" }));
  assert.ok(!keptOffDevice("account.add", { name: "OpenAI", kind: "key", credential: "openai" }));
});

// §15.3: an integration's own sign-in step, one-shot or live, is answered once by the hub and never kept in the outbox,
// so nothing replays a sign-in or a poll of a session long gone after a reload.
test("an integration's sign-in step and a live sign-in's start, polls and cancel are sent from memory only", () => {
  for (const name of ["integration.owner_step", "integration.owner_step_start", "integration.owner_step_poll", "integration.owner_step_cancel"]) {
    assert.ok(keptOffDevice(name, { integration_id: "github", session_id: "ostep_1", after_seq: 0, wait_ms: 4000 }), name);
    assert.ok(!carriesSecret(name, { integration_id: "github", session_id: "ostep_1" }), `${name} carries no secret: it is kept off for what it is`);
  }
  // The two that carry the code a sign-in's page showed.
  assert.ok(keptOffDevice("integration.owner_step_input", { session_id: "ostep_1", code: "4/0AbCdEf" }));
  assert.ok(carriesSecret("integration.owner_step_input", { session_id: "ostep_1", code: "4/0AbCdEf" }), "a secret whatever it is called");
  assert.ok(carriesSecret("integration.owner_step", { integration_id: "firebase", step: "login_complete", code: "4/0AbCdEf" }), "the code its page showed");
  assert.ok(!carriesSecret("integration.owner_step", { integration_id: "firebase", step: "login_complete", code: "" }), "no code");
  assert.ok(carriesSecret("integration.remote_mcp_oauth_finish", { session_id: "ostep_1", returned_url: "https://a.example/cb?code=4%2F0AbCdEf" }));
  assert.ok(!carriesSecret("integration.remote_mcp_oauth_finish", { session_id: "ostep_1" }), "no address");
  assert.ok(keptOffDevice("integration.owner_step", { integration_id: "firebase", step: "login_complete", code: "4/0AbCdEf" }));
  assert.ok(!keptOffDevice("integration.owner_step_x", {}), "only those");
  assert.ok(!keptOffDevice("integration.profile_test", { integration_id: "github", profile_id: "ipr_1" }));
});

// Two of an integration's setup name their secret in words of their own: OpenBao's token as its check is run, and the
// token of the machine this app is on, which shows it runs there.
test("a vault's token checked and a machine's own proof are secrets, never written to the device", () => {
  for (const [name, args, field] of [
    ["integration.owner_step", { integration_id: "openbao", step: "probe" }, "verify_token"],
    ["integration.extension_pair", { integration: "your-browser", step: "start" }, "host_proof"],
  ] as const) {
    assert.ok(carriesSecret(name, { ...args, [field]: SECRET }), `${name} ${field}`);
    assert.ok(keptOffDevice(name, { ...args, [field]: SECRET }), `${name} ${field}`);
    for (const none of [{}, { [field]: "" }, { [field]: null }]) assert.ok(!carriesSecret(name, { ...args, ...none }), `${name} with none`);
  }
  assert.ok(!keptOffDevice("integration.extension_pair", { integration: "your-browser", step: "start" }), "without its proof it is kept, as ever");
});

// Telegram's sign-in asks for a phone number, a code and a password: what is typed is a secret whatever it is, and is
// never written to the device.
test("a live sign-in's prompt answered is a secret, sent from memory only", () => {
  const args = { session_id: "ostep_1", kind: "password", value: SECRET };
  assert.ok(carriesSecret("integration.owner_step_input", args));
  assert.ok(keptOffDevice("integration.owner_step_input", args));
  assert.ok(keptOffDevice("integration.owner_step_input", {}));
});

// A built-in's one-click sign-in (Flighty on a Mac): the machine reads the account's token itself on the owner's click.
// It carries no secret, yet is never kept in the outbox, so a reload never reads the token again with nobody watching.
test("a profile's secret read on its machine from an app is sent from memory only", () => {
  const args = { integration_id: "dev.pill.flighty", profile_id: "ipr_1", node_id: "nod_1", provider: "macos_app" };
  assert.ok(keptOffDevice("integration.profile_secret_import", args));
  assert.ok(!carriesSecret("integration.profile_secret_import", args), "it carries no secret: it is kept off for what it does");
  assert.ok(!keptOffDevice("integration.profile_secret_importx", args), "only that one");
});

// A sign-in already on a machine (localAdopt.ts): looked for as a sheet opens and used on the member's press alone.
test("a sign-in on a machine is looked for and used from memory only", () => {
  for (const name of ["integration.local_signin_detect", "integration.profile_local_signin_adopt", "integration.profile_local_signin_cancel"]) {
    assert.ok(keptOffDevice(name, { integration_id: "github", profile_id: "ipr_1", node_id: "nod_1" }), name);
    assert.ok(!keptOffDevice(`${name}x`, {}), "only that one");
  }
});

test("a profile set up from another one's sign-in is sent from memory only", () => {
  const args = { integration_id: "vdirsyncer", profile_id: "ipf_1", provider: "icloud", source_profile_id: "ipf_2" };
  assert.ok(keptOffDevice("integration.profile_import", args));
  assert.ok(!carriesSecret("integration.profile_import", args), "it names profiles, never a secret");
});

// A metered session's stop is meant for the session running now: kept in the outbox and sent again after a reload, it
// would stop one started since.
test("a live session's stop is sent from memory only", () => {
  const args = { session_id: "ise_1" };
  assert.ok(keptOffDevice("integration.session_stop", args));
  assert.ok(!carriesSecret("integration.session_stop", args), "it carries no secret: it is kept off for what it does");
  assert.ok(!keptOffDevice("integration.session_stopx", args), "only that one");
});

// A machine's cleanup or fresh measure is meant for the moment it is pressed: kept in the outbox and sent again after a
// reload, a cleanup would delete files hours later with nobody watching. Its settings stand whenever they arrive.
test("a machine's cleanup and fresh storage look are sent from memory only; its cleanup's settings are kept", () => {
  for (const name of ["node.gc_run", "node.storage_refresh"]) {
    assert.ok(keptOffDevice(name, { node: "nod_1" }), name);
    assert.ok(!carriesSecret(name, { node: "nod_1" }), `${name} carries no secret: it is kept off for what it does`);
    assert.ok(!keptOffDevice(`${name}x`, { node: "nod_1" }), "only that one");
  }
  assert.ok(!keptOffDevice("node.retention_configure", { node: "nod_1", harness_max_mb: 4096 }));
  assert.ok(!keptOffDevice("node.retention_configure", { node: "nod_1", reset: true }));
});

// So is a fresh look at a Mac's Spotlight exclusions; which folders are excluded stands whenever it arrives.
test("a fresh look at a Mac's Spotlight is sent from memory only; which folders it excludes is kept", () => {
  assert.ok(keptOffDevice("node.spotlight_refresh", { node: "nod_1" }));
  assert.ok(!carriesSecret("node.spotlight_refresh", { node: "nod_1" }));
  assert.ok(!keptOffDevice("node.spotlight_configure", { node: "nod_1", enabled: true }));
});

// Bridge 2: a hosted MCP server's sign-in run by the hub is sent from memory only: its start carries the member's own
// OAuth client secret, its finish the one-time code the vendor sent back, and a replay after a reload means nothing.
test("a hosted MCP server's sign-in start, polls, finish and cancel are sent from memory only", () => {
  for (const name of ["integration.remote_mcp_oauth_start", "integration.remote_mcp_oauth_poll", "integration.remote_mcp_oauth_finish", "integration.remote_mcp_oauth_cancel"]) {
    assert.ok(keptOffDevice(name, { integration_id: "better-stack", flow_id: "rmf_1" }), name);
  }
  assert.ok(carriesSecret("integration.remote_mcp_oauth_start", { integration_id: "docusign", secrets: { secret_key: SECRET } }), "its client secret is a secret too");
  assert.ok(keptOffDevice("integration.remote_mcp_oauth_finish", { flow_id: "rmf_1", returned_url: "http://localhost:51124/callback?code=abc&state=xyz" }));
  assert.ok(!keptOffDevice("integration.remote_mcp_oauth_x", {}), "only those");
});

// NI-W7: a metered render's Approve, Cancel and seed are answered once by the hub: a replay after a reload could start
// a render (and spend) the member no longer sees waiting.
test("a render's approve, cancel and upsert are sent from memory only", () => {
  for (const name of ["media_render.approve", "media_render.cancel", "media_render.upsert"]) {
    assert.ok(keptOffDevice(name, { render: "rnd_01JD0000000000000000000001" }), name);
  }
  assert.ok(!keptOffDevice("media_render.status", {}), "only those");
});

// SEC-1: a View's action is approved as it was shown. Kept on the device, a yes pressed offline would be sent after a
// reload for an action published again since, which the owner never saw.
test("a yes to a View's action is sent from memory only", () => {
  const yes = { page: "spg_01JD0000000000000000000001", action: "prs", expected_closure_sha256: `sha256:${"a".repeat(64)}`, expected_schedule_ms: 60_000 };
  assert.ok(keptOffDevice("sidebar_page.action_approve", yes));
  assert.ok(!keptOffDevice("sidebar_page.archive", { page: yes.page }), "what else is done to a View is kept");
});

// B28: a `secret` part's answer carries the value pasted (or a saved secret named) in `given`, on its way to the hub's
// key store: never written to the device, and never drawn in the copy (only the name it is kept under).
test("a secret ask's answer is kept off the device and drawn by the name alone", () => {
  const value = { kind: "given", secret: SECRET };
  assert.ok(carriesSecret("ask.answer", { ask: "ask_1", part: "token", value, through: "web" }));
  assert.ok(keptOffDevice("ask.answer", { ask: "ask_1", part: "token", value, through: "web" }));
  assert.ok(carriesSecret("ask.answer", { ask: "ask_1", part: "token", value: { kind: "given", saved: "deploy-key" } }), "a saved one named");
  assert.ok(carriesSecret("ask.answer_many", { answers: [{ ask: "ask_1", part: "p1", value: { kind: "yes" } }, { ask: "ask_1", part: "token", value }] }), "in a batch");
  assert.ok(!carriesSecret("ask.answer", { ask: "ask_1", part: "token", value: { kind: "given" } }), "a bare given carries none");
  assert.ok(!carriesSecret("ask.answer", { ask: "ask_1", part: "p1", value: { kind: "text", text: "the secret is under the mat" } }));
  assert.ok(!carriesSecret("ask.answer", { ask: "ask_1", part: "token", value: { kind: "given", secret: "" } }), "an empty one is none");

  const part = { id: "token", spec: { kind: "secret", name: "github-token", what: "A token" } };
  assert.deepEqual(drawnValue(value, part), { kind: "given", kept: "github-token" });
  assert.deepEqual(drawnValue({ kind: "given", saved: "deploy-key" }, part), { kind: "given", kept: "deploy-key" });
  assert.ok(!JSON.stringify(drawnValue(value, part)).includes(SECRET));
  // On any other part, never a value either.
  const priv = { id: "p1", spec: { kind: "private", what: "The code" } };
  assert.deepEqual(drawnValue(value, priv), { kind: "given" });
  assert.deepEqual(drawnValue({ kind: "yes" }, part), { kind: "yes" });
});

test("channel.check with a pasted key is sent from memory only; the resume check with no keys is kept", () => {
  const check = { plugin: "dev.pill.telegram", settings: {}, secrets: [{ name: "bot_token", value: SECRET }] };
  assert.ok(carriesSecret("channel.check", check));
  assert.ok(keptOffDevice("channel.check", check), "the wizard's Connect never writes the pasted key to the outbox");
  assert.ok(keptOffDevice("channel.check", { plugin: "dev.pill.linq", channel: "iMessage", settings: { from_number: "+14155550100" }, secrets: [{ name: "api_token", value: SECRET }] }), "changing a made channel's key");
  assert.ok(!keptOffDevice("channel.check", { plugin: "dev.pill.telegram", channel: "Telegram", settings: {}, secrets: [] }), "a half-made channel's resume check carries no key");
  assert.ok(!keptOffDevice("channel.check", { plugin: "dev.pill.telegram", channel: "Telegram", settings: {}, secrets: [{ name: "bot_token", value: "" }] }), "a blank value is none");
});

// Open point 20 (Secret ask, Track 5): a `secret` part is the one answer never drawn ahead of the hub. The copy keeps the
// ask open and the part unanswered until the hub has kept the value, so no screen says "Saved as NAME" while the value
// is on its way, and nothing of the value reaches the drawn copy. An answer in words to the same part is drawn as any.
test("a secret part's value is never drawn answered before the hub takes it", () => {
  const part = { id: "token", spec: { kind: "secret", name: "github-token", what: "A token" } };
  const other = { id: "p2", spec: { kind: "approve" } };
  const ask = { id: "ask_1", state: "open", parts: [part, other] };
  const only = { id: "ask_2", state: "open", parts: [part] };
  const rows: Record<string, Record<string, unknown>> = { ask_1: ask, ask_2: only };
  const ctx = { get: (_k: string, id: string) => rows[id], member: "mem_1", now: 1, id: "cmd_1" } as never;
  const given = { kind: "given", secret: SECRET };

  assert.ok(keepsSecret(ask, { part: "token", value: given }));
  assert.ok(keepsSecret(ask, { part: "token", value: { kind: "given", saved: "deploy-key" } }), "a saved one used");
  assert.ok(keepsSecret(ask, { part: "token", value: { kind: "given", secret: SECRET, replace: true } }), "a replace");
  assert.ok(!keepsSecret(ask, { part: "token", value: { kind: "text", text: "not today" } }), "words are drawn as any");
  assert.ok(!keepsSecret(ask, { part: "p2", value: { kind: "yes" } }));

  for (const value of [given, { kind: "given", saved: "deploy-key" }, { kind: "given", secret: SECRET, replace: true }]) {
    assert.deepEqual(PREDICT["ask.answer"]!({ ask: "ask_2", part: "token", value, through: "web" } as never, ctx), [], "nothing drawn: the ask stays open");
    const many = PREDICT["ask.answer_many"]!({ answers: [{ ask: "ask_1", part: "token", value }], through: "web" } as never, ctx) as Array<{ row: Record<string, unknown> | null }>;
    for (const d of many) {
      assert.ok(d.row, "the ask stays in the copy");
      assert.ok(!JSON.stringify(d.row).includes(SECRET), "no value in the drawn copy");
      const p = (d.row!.parts as Array<Record<string, unknown>>).find((x) => x.id === "token")!;
      assert.equal(p.answer, undefined, "the secret part is not drawn answered");
    }
  }
  // Words for a secret part are drawn at once.
  const words = PREDICT["ask.answer"]!({ ask: "ask_2", part: "token", value: { kind: "text", text: "Ask Sam for it" }, through: "web" } as never, ctx) as Array<{ row: unknown }>;
  assert.equal(words.length, 1);
  assert.equal(words[0]!.row, null, "answered whole: it leaves the copy");
});

// A Mac's Privacy & Security opened from an integration's setup: a press of now, never one sent again after a reload.
test("a pane of a Mac's settings is opened from memory only", () => {
  const args = { node: "nod_1", pane: "calendars" };
  assert.ok(keptOffDevice("integration.open_privacy_pane", args));
  assert.ok(!carriesSecret("integration.open_privacy_pane", args));
  assert.ok(!keptOffDevice("integration.open_privacy_panes", args), "only that one");
});

test("the Vault password's commands, and all that may carry Settings' unlock, are never kept on the device (VP-2)", () => {
  const each = [
    "vault.lock_status", "vault.password_enable", "vault.password_change", "vault.password_disable", "vault.password_set_options",
    "vault.settings_unlock", "vault.settings_lock", "vault.unlock_for_ask", "vault.replace_secret_for_ask", "vault.source_add", "vault.source_update",
    "vault.source_delete", "vault.source_sync", "vault.conflict_resolve", "vault.item_retake", "secret.save", "secret.delete", "secret.set_policy",
  ];
  for (const name of each) {
    assert.ok(ALWAYS_SECRET.includes(name), name);
    // Whatever they carry, nothing included.
    for (const args of [{}, { settings_token: "vsu_x" }, { ask: "a", part: "p", deny: true }]) assert.equal(keptOffDevice(name, args), true, name);
  }
  // And whatever command one of these is given on.
  for (const k of ["settings_token", "recovery_key", "current_password", "new_password"]) assert.ok(carriesSecret("anything.else", { [k]: "x" }), k);
});
