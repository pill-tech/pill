// The composer's one Attach button, a source contract: a single Attach (+) in the composer's tools at every width,
// which is the system file chooser itself (`FileInput`, many files, each uploaded at the caret); no Attach window
// (`RefPicker`) in the composer, no second attachment button, and the onboarding preview draws the same one.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (p) => readFileSync(resolve(SRC, p), "utf8");

/** The composer's tools: from `<span class="tools">` to the model and place chips after them, on the row under the words. */
function toolsOf(src) {
  const at = src.indexOf('<span class="tools">');
  assert.ok(at >= 0, "the composer's tools");
  assert.ok(src.lastIndexOf("<RichEditor", at) > 0 && src.indexOf("<RichEditor", at) < 0, "the words' field before the tools");
  const end = src.indexOf("<Picker", at);
  assert.ok(end > at, "the chips after the tools");
  return src.slice(at, end);
}

test("Composer: one Attach (+) at every width, the file chooser itself", () => {
  const src = read("thread/Composer.tsx");
  const tools = toolsOf(src);
  assert.equal(tools.match(/<FileInput\b/g)?.length, 1, `one file input in the tools: ${tools}`);
  assert.equal(tools.match(/<FileInputTrigger\b/g)?.length, 1, `one trigger in the tools: ${tools}`);
  // The one other button is a finger's way to the @ list, only where the hub offers what it lists.
  assert.equal(tools.match(/<button\b/g)?.length, 1, `one other button in the tools: ${tools}`);
  assert.match(tools, /<Show when=\{uxV2\(\) && touchOnly\(\) && !editing\(\)\}>\s*<button type="button" class="ib comp-at" aria-label="Tag or cite"/);
  assert.match(tools, /<FileInput\s+class="atf"\s+controller=\{fileInput\}\s+multiple\s+disabled=\{!!editing\(\)\}/, "many files, disabled while a queued message is edited");
  assert.match(tools, /<FileInputTrigger class="ib" aria-label="Attach" title="Upload files">\s*<Ic i="i-plus" \/>\s*<\/FileInputTrigger>/);
  assert.match(tools, /onValueChange=\{\(files: File\[\], d: \{ cancel: \(\) => void \}\) => \{[\s\S]*?for \(const f of files\) field\?\.upload\(f\);\s*d\.cancel\(\);/, "each file uploaded at the caret, then the input cleared");
  for (const gone of ["i-link", "i-clip", "Attach reference", "Attach file", "setPicking", "phone()"]) {
    assert.ok(!tools.includes(gone), `no ${gone} in the composer's tools: ${tools}`);
  }
});

test("Composer: no Attach window; a paste, Attach and a drop each upload", () => {
  const src = read("thread/Composer.tsx");
  assert.match(src, /import \{ FileInput, FileInputTrigger, createFileInputController \} from "@ui-sdk\/solid\/file-input";/);
  assert.match(src, /const fileInput = createFileInputController\(\);/);
  assert.match(src, /import \{ AttachedChips, carriesChips \} from "\.\.\/attach\/Chips";/, "the chips kept, no RefPicker");
  assert.ok(!/RefPicker|picking|setPicking/.test(src), "no Attach window or its open state");
  // Exactly three ways in, each named: a paste on the page, Attach's file chooser, a drop on the box.
  assert.equal(src.match(/field\?\.upload\(f\)/g)?.length, 3, "a paste, Attach and a drop each upload into the words");
  assert.match(src, /take: \(files\) => \{\s*for \(const f of files\) field\?\.upload\(f\);/, "a paste on the page uploads");
  assert.match(src, /onDrop=\{[\s\S]*?if \(!editing\(\)\) for \(const f of files\) field\?\.upload\(f\);/, "a drop on the box uploads, unless a queued message is being edited");
  // References still come in by a drag onto the composer.
  assert.match(src, /refDropTarget/, "a reference dropped on the composer");
  assert.match(src, /<AttachedChips draft=\{draftKey\(\)\} \/>/, "the attached chips");
});

test("CSS: the `.atf` wrapper adds no room, the tools' comment says one Attach, the ask's window kept", () => {
  const css = read("design/mobile-composer-fixes.css");
  assert.match(css, /\.bd form\.comp \.comp-t>\.tools>\.atf\{display:inline-flex;align-items:center;flex:none;position:relative\}/);
  assert.ok(!/Attach reference and Attach file/.test(css), "no comment on two buttons");
  assert.match(css, /the composer's tools at every width: one Attach/);
  assert.match(css, /\.bd \.rfw \.pal\.rfp\{/, "the ask's Attach window keeps its rules");
});

test("Ask notes keep the Attach window", () => {
  assert.match(read("asks/NoteAttach.tsx"), /RefPicker/);
  assert.match(read("attach/Chips.tsx"), /export function RefPicker\b/);
});

test("Onboarding preview: one decorative Attach (+), no link or clip", () => {
  const src = read("onboarding/MiniPreview.tsx");
  const at = src.indexOf('<div class="onb-cpr">');
  assert.ok(at >= 0, "the preview's composer row");
  const row = src.slice(at, src.indexOf("<Show", at));
  assert.equal(row.match(/<span class="onb-ib" aria-hidden="true">/g)?.length, 1, row);
  assert.match(row, /<I i="i-plus" \/>/);
  assert.ok(!/i-link|i-clip/.test(row), row);
});
