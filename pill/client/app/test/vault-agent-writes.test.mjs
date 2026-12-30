// What Settings' Vault shows and changes of the credentials agents keep (AVW-2; wiki `security/agent-vault-writes`), on the
// real app and a real hub that offers it (`agent_vault_writes`), and on one told not to. Pinned here:
// - with the feature off, nothing of it is drawn, and `secret.history` is never asked for;
// - the list says whose agents made each, what is kept by hand and what is synced, and filters to those agents made;
// - an entry says who made it and who wrote it last, each thread a press away; never a value;
// - Home's grant is drawn and changed, and changing another never takes it away;
// - a key's scope is changed, and says why where the hub refuses;
// - what is typed into Edit login stands while the vault is read again under it;
// - an earlier version is restored after a yes, as a new version, its own place in the history kept;
// - with a Vault password on, all of it waits for the unlock, and is read and changed with it.
//
//   CHROME=… node --test test/vault-agent-writes.test.mjs   (needs target/release/pill-hub, stand_in_node and a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { J, PASSWORD, cmd, openVault, press, rows, setPassword, keySaved, sleep, unlockSettings } from "./vault-password-world.mjs";
import { HUB, waitFor } from "./asks-interactive-world.mjs";
import { agentVaultApp, policyKeptFor, stockAgents, store } from "./vault-agent-world.mjs";

const text = (app, sel) => app.run(`document.querySelector(${J(sel)})?.innerText.replace(/\\s+/g, " ").trim() ?? ""`);
const all = (app, sel) => app.run(`[...document.querySelectorAll(${J(sel)})].filter((e) => e.getClientRects().length).map((e) => e.innerText.replace(/\\s+/g, " ").trim())`);
const listed = (app, name) => {
  const out = cmdRead(app, "secrets.list");
  return out.secrets.find((s) => s.name === name);
};
/** A read, as the owner's screen makes it. */
const cmdRead = (app, name, args = {}) => JSON.parse(execFileSync(HUB, ["read", name, J(args), "--data", app.hub]).toString()).result;
/** The names of what the page reads and sends, in `__asked`. */
const HEAR = `(() => { const p = __pill.the(); window.__asked = []; for (const how of ["read", "send"]) { const real = p[how]; p[how] = function (name, args, ...rest) { window.__asked.push([name, { ...args }]); return real.call(p, name, args, ...rest); }; } return true; })()`;
const asked = (app, name) => app.run(`window.__asked.filter(([n]) => n === ${J(name)}).map(([, a]) => a)`);
const seg = (grant, words) => `(() => { const b = [...document.querySelectorAll('[data-grant=${grant}] .vt-seg button')].find((x) => x.textContent.trim() === ${J(words)}); b.click(); return true; })()`;
const chosen = (grant) => `document.querySelector('[data-grant=${grant}] .vt-seg button[aria-checked=true]')?.textContent.trim()`;
const pickScope = (value) => `(() => { const s = document.querySelector('.vt-scope select'); s.value = ${J(value)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`;

test("a hub that does not offer it: nothing of it is drawn or asked for", { timeout: 180_000 }, async (t) => {
  const app = await agentVaultApp({ offered: false, signal: t.signal });
  try {
    cmd(app.hub, "secret.save", { name: "DEPLOY_KEY", kind: "api_key", label: "Deploy key", value: "made-up-deploy-key" });
    cmd(app.hub, "secret.save", { name: "GITHUB_LOGIN", kind: "password", label: "GitHub", value: J({ username: "a-member", password: "made-up", urls: ["https://github.com"] }) });
    await app.run(HEAR);
    await openVault(app);
    await app.until("document.querySelectorAll('.vt-r').length >= 2", 20_000);
    assert.equal(await app.run("document.querySelectorAll('.vt-author, .vt-c-src, .vt-filter-d').length"), 0);
    for (const name of ["DEPLOY_KEY", "GITHUB_LOGIN"]) {
      await openVault(app, name);
      await app.until("!!document.querySelector('[data-vault=facts]')", 20_000);
      await sleep(300);
      assert.equal(await app.run("document.querySelectorAll('[data-vault=origin], [data-vault=updated], [data-vault=scope], [data-vault=history], [data-grant=home]').length"), 0, name);
    }
    // A grant changed there: what goes out has no word of Home, which that hub may not know.
    await app.run(seg("assistant", "Always allow"));
    await waitFor("the Assistant allowed", () => policyKeptFor(app, "GITHUB_LOGIN")?.assistant?.mode === "blanket");
    const [policy, ...more] = await asked(app, "secret.set_policy");
    assert.equal(more.length, 0);
    assert.ok(policy.secret === "GITHUB_LOGIN" && !("home" in policy), J(policy));
    for (const name of ["secret.history", "secret.set_owner", "secret.restore_version"]) assert.deepEqual(await asked(app, name), [], name);
  } finally {
    await app.close();
  }
});

test("what agents keep: listed, told apart, granted, scoped and put back", { timeout: 420_000 }, async (t) => {
  const app = await agentVaultApp({ password: true, restartable: true, signal: t.signal });
  await app.listen();
  try {
    const { names, threads, cobalt, harbor, audit, source } = await stockAgents(app);
    const cobaltName = rows(app.hub, "project").find((p) => p.id === cobalt).name;
    const row = (name) => text(app, `tr[data-secret=${J(name)}] .vt-c-src`);
    await app.run(HEAR);

    await t.test("the list says where each came from, and filters to those agents made", async () => {
      await openVault(app);
      await app.until("document.querySelectorAll('.vt-r').length >= 10", 20_000);
      assert.equal(await row(names.login), `Agent ${cobaltName}`);
      assert.equal(await row(names.home), "Agent Home");
      assert.equal(await row(names.own), "Manual");
      assert.deepEqual(await all(app, "tr[data-sync] .vt-src-t"), ["Team 1Password", "Team 1Password"]);
      await app.run("(document.querySelector('.vt-filter-d').click(), true)");
      await app.until("[...document.querySelectorAll('[role^=menuitem]')].some((x) => x.textContent.includes('Agent-created'))", 5_000);
      await app.run("([...document.querySelectorAll('[role^=menuitem]')].find((x) => x.textContent.includes('Agent-created')).click(), true)");
      await app.until("document.querySelector('.vt-on')?.innerText.trim() === 'Agent-created'", 5_000);
      assert.equal((await all(app, ".vt-r")).length, 7);
      assert.equal(await app.run("[...document.querySelectorAll('.vt-r')].every((r) => r.querySelector('.vt-author[data-by=agent]'))"), true);
      await app.run("(document.querySelector('.vt-filter-d').click(), true)");
      await app.until("[...document.querySelectorAll('[role^=menuitem]')].some((x) => x.textContent.includes('All sources'))", 5_000);
      await app.run("([...document.querySelectorAll('[role^=menuitem]')].find((x) => x.textContent.includes('All sources')).click(), true)");
      await app.until("document.querySelectorAll('.vt-r').length >= 10", 5_000);
    });

    await t.test("an entry says who made it and who wrote it last, and never a value", async () => {
      await openVault(app, names.login);
      await app.until("document.querySelectorAll('.vt-by .ech').length === 2", 20_000);
      assert.match(await text(app, "[data-vault=origin]"), new RegExp(`^Agent ${cobaltName} Just now Set up the metrics dashboard`));
      assert.match(await text(app, "[data-vault=updated]"), /^Agent v3 Just now Rotate the staging credentials/);
      assert.equal(await app.run("document.querySelector('[data-vault=origin] .ech').dataset.entity"), threads.metrics);
      await app.until("document.querySelectorAll('[data-version]').length === 2", 10_000);
      assert.deepEqual(await app.run("[...document.querySelectorAll('[data-version]')].map((r) => r.dataset.version)"), ["2", "1"]);
      assert.match(await text(app, "[data-version='1']"), /v1 Agent Just now Username setup@northwind\.example Restore/, "whose it was then");
      assert.doesNotMatch(await text(app, "[data-version='2']"), /@/, "as it is now but for its value");
      assert.doesNotMatch(await app.run("document.documentElement.outerHTML"), /made-up-[a-d]\b/);
      // The owner's own has none of it but what every key has.
      await openVault(app, names.own);
      await app.until("!!document.querySelector('[data-vault=scope]')", 20_000);
      assert.equal(await app.run("document.querySelectorAll('[data-vault=origin], [data-vault=history]').length"), 0);
    });

    await t.test("Restore says what it brings back, what it replaces and what goes, in rows a screen reader is given", async () => {
      await openVault(app, names.login);
      await app.until("!!document.querySelector('[data-version=\"1\"] .vt-restore')", 20_000);
      await app.run("(document.querySelector('[data-version=\"1\"] .vt-restore').click(), true)");
      await app.until("!!document.querySelector('.u-confirm .vt-re')", 5_000);
      assert.deepEqual(await app.run("[...document.querySelectorAll('.u-confirm .vt-re > div')].map((d) => [d.querySelector('dt').textContent, d.querySelector('dd').innerText.replace(/\\s+/g, ' ').trim()])"), [
        ["Restores", "v1 Agent Just now"],
        ["Replaces", "v3 Agent Just now"],
        ["Username", "setup@northwind.example"],
        ["Removes", "One-time code"],
      ]);
      assert.equal(await app.run("document.getElementById(document.querySelector('.u-confirm').getAttribute('aria-describedby'))?.matches('.vt-re')"), true);
      await app.run(press(".u-confirm", "Cancel"));
      await app.until("!document.querySelector('.u-confirm')", 5_000);
    });

    await t.test("a project allowed is still said, with its way back, once projects are not told of it", async () => {
      await openVault(app, names.long);
      const row = "document.querySelectorAll('[data-vault=access] [data-project]').length";
      await app.until(`${row} === 1 && !!document.querySelector('.vt-allow')`, 20_000);
      await app.run("(document.querySelector('#vt-pl-n').closest('.us-row').querySelector('input, [role=switch]').click(), true)");
      await waitFor("projects not told", () => policyKeptFor(app, names.long)?.allow_projects_list === false);
      await app.until("!document.querySelector('.vt-allow')", 5_000);
      assert.equal(await app.run(row), 1, "it uses it unasked all the same");
      await app.run(press("[data-vault=access] [data-project]", "Ask each time"));
      await waitFor("it asks", () => !Object.values(policyKeptFor(app, names.long).projects ?? {}).some((g) => g.mode === "blanket"));
    });

    await t.test("a sealed project's login: that project's grant alone, taken back and given again", async () => {
      await openVault(app, names.sealed);
      const at = `[data-vault=access] [data-project=${J(audit)}]`;
      await app.until(`!!document.querySelector(${J(at)})`, 20_000);
      assert.equal(await app.run("document.querySelectorAll('[data-vault=access] [data-grant], #vt-pl-n, .vt-allow').length"), 0, "nothing that would do nothing");
      const mode = () => policyKeptFor(app, names.sealed)?.projects?.[audit]?.mode ?? "ask_each_time";
      assert.equal(mode(), "blanket");
      for (const [words, is] of [["Ask each time", "ask_each_time"], ["Always allow", "blanket"]]) {
        await app.run(press(at, words));
        await waitFor(words, () => mode() === is);
      }
      assert.equal(policyKeptFor(app, names.sealed).allow_projects_list, false, "still told to no other");
    });

    await t.test("one the owner gave a sealed project, kept from its list: the switch that lets the project use it is there, and can be taken back", async () => {
      cmd(app.hub, "secret.save", { name: "audit/by-hand", kind: "password", label: "Audit archive", owner: `project:${audit}`, value: J({ username: "auditor@northwind.example", password: "made-up-i", urls: ["https://archive.northwind.example"] }) });
      cmd(app.hub, "secret.set_policy", { secret: "audit/by-hand", allow_projects_list: false });
      await openVault(app, "audit/by-hand");
      const at = `[data-vault=access] [data-project=${J(audit)}]`;
      const flip = "(document.querySelector('#vt-pl-n').closest('.us-row').querySelector('input, [role=switch]').click(), true)";
      await app.until(`!!document.querySelector(${J(at)}) && !!document.querySelector('#vt-pl-n')`, 20_000);
      assert.equal(await app.run("document.querySelectorAll('[data-vault=access] [data-grant], .vt-allow').length"), 0, "and nothing else");
      const told = () => policyKeptFor(app, "audit/by-hand")?.allow_projects_list !== false;
      assert.equal(told(), false);
      await app.run(flip);
      await waitFor("told", told);
      await sleep(300);
      assert.equal(await app.run("!!document.querySelector('#vt-pl-n')"), true, "still there to take back");
      await app.run(flip);
      await waitFor("not told again", () => !told());
    });

    await t.test("what is typed into Edit login stands as the vault is read again; opened anew, it has what is there now", async () => {
      await openVault(app, names.long);
      await app.until("document.querySelectorAll('[data-version]').length === 1 && !!document.querySelector('.vt-edit-b')", 20_000);
      const value = (sel) => app.run(`document.querySelector(${J(sel)}).value`);
      const typeInto = async (sel, words) => {
        await app.run(`(() => { const f = document.querySelector(${J(sel)}); f.focus(); f.select(); return true; })()`);
        await app.send("Input.insertText", { text: words });
      };
      const edit = async () => {
        await app.run("(document.querySelector('.vt-edit-b').click(), true)");
        await app.until("!!document.querySelector('#vt-ed-user') && !!document.querySelector('#vt-ed-urls')", 5_000);
      };
      await edit();
      assert.equal(await value("#vt-ed-user"), "registry-bot@northwind.example");
      await typeInto("#vt-ed-user", "typed@northwind.example");
      await typeInto("#vt-ed-urls", "https://typed.northwind.example");
      // Another version is written elsewhere, and a source that syncs has the vault read again: the page under it follows.
      cmd(app.hub, "secret.save", { name: names.long, kind: "password", label: "Package registry", replace: true, value: J({ username: "registry-bot-2@northwind.example", password: "made-up-j", urls: ["https://registry-2.northwind.example"] }) });
      cmd(app.hub, "vault.source_sync", { id: source, mode: "pull" });
      await app.until("/^Owner v3/.test(document.querySelector('[data-vault=updated]')?.innerText.replace(/\\s+/g, ' ') ?? '')", 20_000);
      await sleep(200);
      assert.equal(await value("#vt-ed-user"), "typed@northwind.example");
      assert.equal(await value("#vt-ed-urls"), "https://typed.northwind.example");
      await app.run(press(".vt-edit", "Cancel"));
      await app.until("!document.querySelector('#vt-ed-user')", 5_000);
      await edit();
      assert.equal(await value("#vt-ed-user"), "registry-bot-2@northwind.example");
      await app.run(press(".vt-edit", "Cancel"));
      await app.until("!document.querySelector('#vt-ed-user')", 5_000);
    });

    await t.test("its versions are asked for once as it opens, and not again as the vault is read with nothing new of it", async () => {
      const asks = async () => (await asked(app, "secret.history")).filter((a) => a.name === names.code).length;
      const lists = async () => (await asked(app, "secrets.list")).length;
      const before = await asks();
      await openVault(app, names.code);
      await app.until("document.querySelectorAll('[data-version]').length === 3", 20_000);
      await sleep(500);
      assert.equal((await asks()) - before, 1);
      const read = await lists();
      cmd(app.hub, "vault.source_sync", { id: source, mode: "pull" });
      for (let i = 0; i < 100 && (await lists()) === read; i++) await sleep(100);
      assert.ok((await lists()) > read, "the premise: the vault was read again");
      await sleep(500);
      assert.equal((await asks()) - before, 1);
    });

    await t.test("Home's grant is drawn and changed; another changed leaves it", async () => {
      await openVault(app, names.home);
      await app.until(`${chosen("home")} === 'Always allow'`, 20_000);
      await app.run(seg("assistant", "Ask each time"));
      await waitFor("the Assistant's asks", () => policyKeptFor(app, names.home)?.assistant?.mode === "ask_each_time");
      assert.equal(policyKeptFor(app, names.home).home?.mode, "blanket", "Home's stands");
      await app.run(seg("home", "Ask each time"));
      await waitFor("Home's asks", () => policyKeptFor(app, names.home)?.home?.mode !== "blanket");
      await app.until(`${chosen("home")} === 'Ask each time'`, 5_000);
      // An agent's one-time code has its grants too, with no websites to narrow.
      await openVault(app, names.code);
      await app.until("!!document.querySelector('[data-vault=access] [data-grant=home]')", 20_000);
      assert.equal(await app.run(`!!document.querySelector('[data-vault=access] [data-project=${J(cobalt)}]')`), true);
      assert.equal(await app.run("!!document.querySelector('#vt-ad')"), false);
    });

    await t.test("a key's scope is changed, and a refusal says why", async () => {
      await openVault(app, names.key);
      await app.until(`document.querySelector('.vt-scope select')?.value === ${J(`project:${cobalt}`)}`, 20_000);
      assert.equal(await app.run("!!document.querySelector('[data-vault=access]')"), false, "it has no grants");
      await app.run(pickScope(`project:${harbor}`));
      await waitFor("Harbor's", () => listed(app, names.key).owner === `project:${harbor}`);
      // Two picks close together: the last one stands.
      await app.run(pickScope("home"));
      await app.run(pickScope("workspace"));
      await waitFor("the workspace's", () => listed(app, names.key).owner === "workspace");
      await sleep(500);
      assert.equal(await app.run("document.querySelector('.vt-scope select').value"), "workspace");
      assert.equal(listed(app, names.key).owner, "workspace");
      // Taken, and the vault not read again: the pick stands, and says so, till a read brings it.
      await app.run(`(() => { const p = __pill.the(); const real = p.read; window.__readAgain = () => (p.read = real); p.read = function (name, ...rest) { return name === "secrets.list" ? Promise.reject(new Error("not now")) : real.call(p, name, ...rest); }; return true; })()`);
      await app.run(pickScope("home"));
      await app.until("/Couldn't refresh/.test(document.querySelector('[data-vault=scope] [role=alert]')?.innerText ?? '')", 5_000);
      assert.equal(listed(app, names.key).owner, "home");
      assert.equal(await app.run("document.querySelector('.vt-scope select').value"), "home", "never the scope before it");
      await app.run("(window.__readAgain(), true)");
      await app.run(pickScope("workspace"));
      await waitFor("the workspace's again", () => listed(app, names.key).owner === "workspace");
      await app.until("!document.querySelector('[data-vault=scope] [role=alert]')", 5_000);
      await app.run(`(() => { const p = __pill.the(); const real = p.send; p.send = function (name, ...rest) { if (name !== "secret.set_owner") return real.call(p, name, ...rest); p.send = real; return { id: "x", answer: Promise.resolve({ ok: false, reason: "only the owner may" }) }; }; return true; })()`);
      await app.run(pickScope("home"));
      await app.until("!!document.querySelector('[data-vault=scope] [role=alert]')", 5_000);
      assert.equal(await app.run("document.querySelector('.vt-scope select').value"), "workspace", "back to what stands");
    });

    await t.test("a key deleted while its scope is on its way: that it was not changed is still said", async () => {
      cmd(app.hub, "secret.save", { name: "SHORT_LIVED", kind: "api_key", label: "Short lived", value: "made-up-short" });
      await openVault(app, "SHORT_LIVED");
      await app.until("!!document.querySelector('.vt-scope select')", 20_000);
      await app.run(`(() => { const p = __pill.the(); const real = p.send; p.send = function (name, ...rest) { if (name !== "secret.set_owner") return real.call(p, name, ...rest); p.send = real; return { id: "x", answer: new Promise((r) => (window.__refuse = () => r({ ok: false, reason: "no secret is kept there" }))) }; }; return true; })()`);
      await app.run(pickScope("home"));
      await app.until("typeof window.__refuse === 'function'", 5_000);
      cmd(app.hub, "secret.delete", { name: "SHORT_LIVED" });
      cmd(app.hub, "vault.source_sync", { id: source, mode: "pull" });
      await app.until("!document.querySelector('[data-vault=scope]')", 20_000);
      await app.run("(window.__refuse(), true)");
      await app.until("document.body.innerText.includes('Scope of SHORT_LIVED not changed')", 5_000);
      await openVault(app, names.key);
      await app.until("document.querySelector('.vt-scope select')?.value === 'workspace'", 20_000);
    });

    await t.test("an earlier version is put back after a yes, as a new one", async () => {
      await app.until("document.querySelectorAll('[data-version]').length === 5", 10_000);
      await app.run(press("[data-vault=history]", "Show all 7"));
      await app.until("document.querySelectorAll('[data-version]').length === 7", 5_000);
      await app.run("(document.querySelector('[data-version=\"3\"] .vt-restore').click(), true)");
      await app.until("/Restore v3\\?/.test(document.querySelector('.u-confirm')?.innerText ?? '')", 5_000);
      assert.equal((await asked(app, "secret.restore_version")).length, 0, "nothing is sent before a yes");
      await app.run(press(".u-confirm", "Restore"));
      await waitFor("version 9", () => listed(app, names.key).version === 9);
      await app.until("!document.querySelector('.u-confirm') && document.querySelectorAll('[data-version]').length === 8", 10_000);
      assert.match(await text(app, "[data-vault=updated]"), /^Owner v9/);
      assert.deepEqual(await asked(app, "secret.restore_version"), [{ name: names.key, version: 3 }]);
    });

    await t.test("with a Vault password on, it is read and changed only with the unlock", async () => {
      await setPassword(app);
      await keySaved(app);
      await openVault(app, names.login);
      await app.until("document.querySelectorAll('[data-version]').length === 2", 20_000);
      assert.match((await asked(app, "secret.history")).at(-1).settings_token, /^vsu_/);
      assert.equal(await app.run(`!!document.querySelector('[data-project=${J(cobalt)}][data-paused]') && document.querySelectorAll('.vt-paused').length === 1`), true, "its grant is paused");
      // Its unlock ended at the hub: the next thing asked shuts the vault here, and nothing of it is left drawn.
      const token = (await asked(app, "secret.history")).at(-1).settings_token;
      cmd(app.hub, "vault.settings_lock", { settings_token: token });
      await app.run("(document.querySelector('[data-version=\"1\"] .vt-restore').click(), true)");
      await app.until("!!document.querySelector('.u-confirm')", 5_000);
      await app.run(press(".u-confirm", "Restore"));
      await app.until("!!document.querySelector('[data-vault=gate]') && !document.querySelector('.vt-by, [data-version], .u-confirm')", 10_000);
      await unlockSettings(app);
      await openVault(app, names.login);
      await app.until("document.querySelectorAll('[data-version]').length === 2", 20_000);
      await app.run("(document.querySelector('[data-version=\"1\"] .vt-restore').click(), true)");
      await app.until("!!document.querySelector('.u-confirm')", 5_000);
      await app.run(press(".u-confirm", "Restore"));
      await app.until("/^Owner v4/.test(document.querySelector('[data-vault=updated]')?.innerText.replace(/\\s+/g, ' ') ?? '')", 20_000);
    });

    // An agent's next version, stored meanwhile, is there as its page opens, though the list was not gone through.
    await t.test("a version written in the background is shown as its page opens; no error is said by the page", async () => {
      await openVault(app, names.own);
      await app.until("!!document.querySelector('[data-vault=scope]')", 20_000);
      store(app, threads.rotate, names.login, "password", J({ username: "metrics-bot@northwind.example", password: "made-up-e", urls: ["https://grafana.northwind.example"] }), { replace: true });
      await openVault(app, names.login);
      await app.until("/^Agent v5/.test(document.querySelector('[data-vault=updated]')?.innerText.replace(/\\s+/g, ' ') ?? '')", 20_000);
      const errors = app.said.filter((s) => s.level === "error").map((s) => s.text).filter((e) => !/favicon|ResizeObserver|net::ERR/.test(e));
      assert.deepEqual(errors, []);
    });

    await t.test("password manager sync off on that hub: nothing is said of a synced login's manager or its grants", async () => {
      cmd(app.hub, "vault.password_disable", { password: PASSWORD });
      // The hub goes by the source's default whether or not the app may show it.
      cmd(app.hub, "vault.source_update", { id: source, default_policy: "blanket" });
      const synced = cmdRead(app, "secrets.list").secrets.find((s) => s.source_id).name;
      await openVault(app, synced);
      await app.until(`${chosen("assistant")} === 'Always allow'`, 20_000);
      // Its source's page is no page inside its own, yet Back from it lands on what opened it.
      const opener = `.vt-stat-b[data-detail-key=${J(`vault:src:${source}`)}]`;
      await app.run(`(document.querySelector(${J(opener)}).click(), true)`);
      await app.until("!!document.querySelector('.vt-sync-b')", 20_000);
      await app.run("(history.back(), true)");
      await app.until(`document.activeElement?.matches(${J(opener)})`, 10_000);
      await app.restartHub(undefined, { PILL_HUB_FEATURES: "agent_vault_writes,-vault_sync_ui" });
      await app.send("Page.reload");
      await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col, .main')", 30_000);
      await openVault(app);
      await app.until("document.querySelectorAll('.vt-r').length >= 10", 30_000);
      assert.equal(await row(synced), "", "neither its manager nor Manual");
      assert.equal(await row(names.own), "Manual");
      assert.equal(await row(names.home), "Agent Home");
      await openVault(app, synced);
      await app.until("!!document.querySelector('[data-vault=facts]')", 20_000);
      await sleep(300);
      assert.equal(await app.run("document.querySelectorAll('[data-vault=access], [data-vault=provenance]').length"), 0);
      await openVault(app, "GITHUB_LOGIN");
      await app.until("!!document.querySelector('[data-vault=access] [data-grant=home]')", 20_000);
    });
  } finally {
    await app.close();
  }
});
