// Folder access, walked in a browser against a real hub: the workspace's switch on File access and what each machine
// says beside it; a machine's own choice, made while it is offline; a project's choice, its Machine overrides sheet; and
// the Folders sheet after the list changed elsewhere (saved on a second press, closed when its folder is gone). On a
// hub that does not say the part, none of it is drawn.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const settle = async (ok, ms = 10_000) => {
  for (let i = 0; i < ms / 100 && !ok(); i++) await new Promise((r) => setTimeout(r, 100));
  return ok();
};
const TITLE = `(document.querySelector('.us-page #us-t')?.textContent ?? '')`;
const section = (name, page = ".us-page") => `document.querySelector(${J(`${page} section[data-sec-name="${name}"]`)})`;
const rowIn = (scope, name) => `[...(${scope}?.querySelectorAll('.us-rows > li') ?? [])].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
const lineOf = (row) => `(${row}?.querySelector('.us-row-s')?.textContent ?? '').trim()`;
const valueOf = (row) => `(${row}?.querySelector('.us-row-v')?.textContent ?? '').trim()`;
const choice = (row, name) => `[...(${row}?.querySelectorAll('.u-seg > button') ?? [])].find((b) => b.textContent.trim() === ${J(name)})`;
const taken = (row) => `(${row}?.querySelector('.u-seg > button[aria-checked=true]')?.textContent ?? '').trim()`;
const SHEET = (title) => `[...document.querySelectorAll('.u-sheet')].find((s) => s.querySelector('.u-sheet-h > :first-child')?.textContent.trim() === ${J(title)})`;
const button = (scope, name) => `[...(${scope}?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === ${J(name)})`;
const click = (app, el) => app.run(`(${el}.click(), true)`);
const places = async (app, title, ...path) => {
  await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "places", path: ${J(path)} } })`);
  await app.until(`${TITLE} === ${J(title)}`, 20_000);
};

async function appOn(features, t) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J(features ? { PILL_HUB_FEATURES: features } : {});
  try {
    return await openApp({ remoteCommands: true, signal: t.signal });
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
}

test("folder access is set for the workspace, a machine that is offline, a project and one machine of a project", { skip: !process.env.CHROME && "CHROME is not set", timeout: 300_000 }, async (t) => {
  const app = await appOn("sent_folder_machines,folder_access_policy", t);
  try {
    const { home, studio, cobalt } = app.world.remote;
    const node = (id) => rows(app.hub, "node").find((n) => n.id === id);
    const project = () => rows(app.hub, "project").find((p) => p.id === cobalt);
    const workspace = () => rows(app.hub, "workspace")[0];

    await places(app, "File access", "file-access");
    const all = rowIn(section("Folder access"), "All folders");
    await app.until(`!!${all}?.querySelector('[role=switch]')`, 15_000);
    assert.equal(await app.run(`${all}.querySelector('[role=switch]').getAttribute('aria-checked')`), "true", "on from the start");
    assert.equal(await app.run(lineOf(all)), "Read & write");
    const listed = (name) => valueOf(rowIn(section("Machines"), name));
    assert.equal(await app.run(listed(node(home).name)), "Offline, All folders");
    await app.until(`${listed(node(studio).name)}.startsWith("All folders")`, 15_000);
    await click(app, `${all}.querySelector('[role=switch]')`);
    assert.ok(await settle(() => workspace().folder_access === "fine_grained"), "workspace.set_folder_access took");
    await app.until(`${lineOf(all)} === "Fine-grained" && ${listed(node(studio).name)}.startsWith("Fine-grained")`, 15_000);

    // The offline machine's own word.
    await places(app, "File access", home, "file-access");
    const agents = rowIn(section("Folder access"), "Agent access");
    await app.until(`${taken(agents)} === "Inherit" && ${lineOf(agents)} === "Inherited, Fine-grained"`, 15_000);
    assert.equal(await app.run(`document.querySelector('.us-page').innerText.includes("Offline")`), true, "the premise: it is offline");
    assert.equal(await app.run(`${section("Drives and folders")}?.innerText.includes("Offline") && !${section("Folder access")}.innerText.includes("Offline")`), true, "said of its drives, never of the choice");
    await click(app, choice(agents, "All folders"));
    assert.ok(await settle(() => node(home).folder_access === "all_folders"), "node.set_folder_access took");
    await app.until(`${taken(agents)} === "All folders" && ${lineOf(agents)} === ""`, 15_000);
    await click(app, choice(agents, "Inherit"));
    assert.ok(await settle(() => node(home).folder_access === undefined), "cleared");

    // A project's, and its sheet of machines.
    cmd(app.hub, "project.set_sent", { project: cobalt, sent: { folders: ["~/work/one", "~/work/two"] } });
    await app.run(`(location.hash = ${J(`#/settings/projects/${cobalt}`)}, true)`);
    const folders = section("Folders", ".pjp");
    const own = rowIn(folders, "Agent access");
    await app.until(`${taken(own)} === "Inherit" && ${lineOf(own)} === "Inherited, Fine-grained"`, 20_000);
    await click(app, choice(own, "All folders"));
    assert.ok(await settle(() => project().settings.folder_access === "all_folders"), "project.set_folder_access took");
    const overrides = rowIn(folders, "Machine overrides");
    assert.equal(await app.run(valueOf(overrides)), "None");
    await click(app, `${overrides}.querySelector('button.us-row')`);
    const sheet = SHEET("Machine overrides");
    const machine = `${sheet}?.querySelector('li[data-machine="${studio}"]')`;
    await app.until(`${taken(machine)} === "Inherit" && ${lineOf(machine)} === "Inherited, All folders"`, 15_000);
    await click(app, choice(machine, "Fine-grained"));
    assert.ok(await settle(() => project().settings.folder_access_machines?.some((o) => o.node === studio && o.mode === "fine_grained")), "for that machine alone");
    await app.until(`${taken(machine)} === "Fine-grained"`, 15_000);
    assert.doesNotMatch(await app.run(`${sheet}.innerText`), /\bnode|nod_/i);
    await click(app, button(sheet, "Done"));
    await app.until(`${valueOf(overrides)} === ${J(`Fine-grained on ${node(studio).name}`)} && ${lineOf(own)} === ${J(`Fine-grained on ${node(studio).name}`)}`, 15_000);

    // The Folders sheet, the list changed elsewhere while it is open.
    const ledger = (path) => `[...(${folders}?.querySelectorAll('.pjfo-r button') ?? [])].find((b) => b.textContent.includes(${J(path)}))`;
    const edit = SHEET("Edit folder");
    const type = async (text) => {
      await app.run(`(() => { const i = ${edit}.querySelector('.u-input'); i.focus(); i.select(); return true; })()`);
      await app.send("Input.insertText", { text });
    };
    await click(app, ledger("~/work/two"));
    await app.until(`!!${edit}?.querySelector('.u-input')`, 10_000);
    await type("~/work/two-b");
    cmd(app.hub, "project.set_sent", { project: cobalt, sent: { folders: ["~/work/new", "~/work/one", "~/work/two"] } });
    await app.until(`!!${ledger("~/work/new")}`, 15_000);
    await click(app, button(edit, "Save"));
    await app.until(`${edit}.innerText.includes("Changed elsewhere")`, 15_000);
    assert.equal(await app.run(`${edit}.querySelector('.u-input').value`), "~/work/two-b", "what was typed is kept");
    await app.until(`!${button(edit, "Save")}.disabled`, 10_000);
    await click(app, button(edit, "Save"));
    assert.ok(await settle(() => J(project().settings.sent.folders) === J(["~/work/new", "~/work/one", "~/work/two-b"])), `saved on the second press, nothing of the other change lost: ${J(project().settings.sent.folders)}`);
    await app.until(`!${edit}`, 10_000);
    // Its folder removed elsewhere: nothing left to edit.
    await click(app, ledger("~/work/one"));
    await app.until(`!!${edit}?.querySelector('.u-input')`, 10_000);
    await type("~/work/one-b");
    cmd(app.hub, "project.set_sent", { project: cobalt, sent: { folders: ["~/work/new"] } });
    await app.until(`!${ledger("~/work/one")}`, 15_000);
    await click(app, button(edit, "Save"));
    await app.until(`!${edit}`, 15_000);
    assert.deepEqual(project().settings.sent.folders, ["~/work/new"], "not put back");
  } finally {
    await app.close();
  }
});

test("a hub that does not say the part draws none of it", { skip: !process.env.CHROME && "CHROME is not set", timeout: 180_000 }, async (t) => {
  const app = await appOn("-folder_access_policy", t);
  try {
    const { home, cobalt } = app.world.remote;
    await places(app, "File access", "file-access");
    await app.until(`!!${section("Machines")}`, 15_000);
    assert.equal(await app.run(`!!${section("Folder access")}`), false);
    await places(app, "File access", home, "file-access");
    assert.equal(await app.run(`!!${section("Folder access")}`), false);
    await app.run(`(location.hash = ${J(`#/settings/projects/${cobalt}`)}, true)`);
    await app.until(`!!${section("Folders", ".pjp")}`, 20_000);
    assert.equal(await app.run(`!!${rowIn(section("Folders", ".pjp"), "Agent access")}`), false);
  } finally {
    await app.close();
  }
});
