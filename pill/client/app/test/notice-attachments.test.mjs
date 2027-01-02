// Notices that deliver several files and carry links (itm_01MAACWTR3THAZQK10E1KEKQ81): what a notice's row says of
// them (`noticeAttachLine`), which links are drawn (`noticeLinks`), and, by the source, that every surface reads every
// file (Notice Focus, the Inbox's rows on the desktop, the tablet and the phone, the notice's sheet) and draws the links
// with the one link card. The pictures are `notice-multi-shots.mjs`.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"));
/** The code alone: comments taken out, so a comment that names a thing is never read as doing it. */
const code = (text) => text.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:\\])\/\/.*$/gm, "$1");
const A = await load("asks/noticeAttachments");

describe("the one link a notice is for", () => {
  const link = { url: "https://app.link.com/spend-requests/lsrq_1", title: "Open in Link" };
  const told = { from: { kind: "hub" }, for_member: true, past: false, pinned_deliverables_count: 0, links: [link] };
  const view = code(read("asks/NoticeView.tsx"));
  const sheet = code(read("asks/NoticeDetailSheet.tsx"));

  test("Pill's own, for the member, with one named link: its first action", () => {
    assert.equal(A.noticePrimaryLink(told), link);
    const { pinned_deliverables_count: _, ...older } = told;
    assert.equal(A.noticePrimaryLink(older), link, "a row that says nothing of files");
  });

  test("never anyone else's link, nor where there is a choice of what to open", () => {
    for (const from of [{ kind: "thread", thread: "thr_a" }, { kind: "routine" }, { kind: "outside", name: "Pill" }, { kind: "member" }, undefined]) {
      assert.equal(A.noticePrimaryLink({ ...told, from }), null, JSON.stringify(from));
    }
    for (const more of [{ for_member: false }, { for_member: undefined }, { past: true }, { pinned_deliverables_count: 1 }, { links: [] }, { links: [link, link] }, { links: [{ url: link.url }] }, { links: [{ ...link, title: "  " }] }, { links: [{ ...link, url: "javascript:alert(1)" }] }]) {
      assert.equal(A.noticePrimaryLink({ ...told, ...more }), null, JSON.stringify(more));
    }
    assert.equal(A.noticePrimaryLink(null), null);
  });

  test("the ask a denied payment's notice is about is opened from it, on its page and in its sheet, past or not", () => {
    const ask = "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV";
    for (const start of ["spend-not-cancelled", "spend-cancel-unconfirmed"]) {
      assert.equal(A.noticeAsk({ ...told, key: `${start}:${ask}` }), ask);
      assert.equal(A.noticeAsk({ ...told, key: `${start}:${ask}`, past: true, for_member: undefined }), ask);
      // Anyone else's is kept under their own name, and is never taken for the hub's.
      assert.equal(A.noticeAsk({ ...told, key: `@thread:thr_a/${start}:${ask}` }), null);
      assert.equal(A.noticeAsk({ ...told, key: `${start}:${ask}`, from: { kind: "thread", thread: "thr_a" } }), null);
      for (const id of ["", "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV", `${ask}/x`, "ask_1"]) assert.equal(A.noticeAsk({ ...told, key: `${start}:${id}` }), null, id);
    }
    for (const n of [null, undefined, told, { ...told, key: `stuck:${ask}` }]) assert.equal(A.noticeAsk(n), null);
    const modules = resolve(SRC, "../../../crates/proto/src/rows");
    const rows = [`${modules}.rs`, ...readdirSync(modules).map((f) => resolve(modules, f))].map((p) => readFileSync(p, "utf8")).join("\n");
    for (const start of ["spend-not-cancelled:", "spend-cancel-unconfirmed:"]) assert.ok(rows.includes(`_NOTICE: &str = "${start}";`), start);
    assert.match(view, /<Show when=\{noticeAsk\(notice\(\)\)\}>\s*\{\(ask\) => \(\s*<button type="button" class="btn" onClick=\{\(\) => openAsk\(ask\(\), \{ fromList: false \}\)\}>/);
    assert.match(sheet, /<Show when=\{noticeAsk\(n\(\)\)\}>\s*\{\(ask\) => \(\s*<Btn\s*onClick=\{\(\) => \{\s*const id = ask\(\);\s*props\.onClose\(\);\s*openAsk\(id, \{ fromList: false \}\);/);
    // In the sheet with a thread or none, and in the place of that thread's own button, never beside it.
    assert.ok(sheet.indexOf("<Show when={noticeAsk(n())}>") < sheet.indexOf("<Show when={from.opens()}>"), "asks nothing of a thread");
    assert.match(sheet, /<Show when=\{!noticeAsk\(n\(\)\)\}>\s*<Btn\s*onClick=\{\(\) => \{\s*const thread = x\(\);\s*props\.onClose\(\);\s*openThread\(thread,/);
  });

  test("the sheet and Notice Focus draw it once, as the one filled button; any other notice keeps its card and a filled Dismiss", () => {
    assert.match(sheet, /const links = createMemo\(\(\) => \(primary\(\) \? \[\] : noticeLinks\(n\(\)\)\)\);/);
    assert.match(view, /const links = createMemo\(\(\) => \(primary\(\) \? \[\] : noticeLinks\(notice\(\)\)\)\);/);
    assert.match(sheet, /<Btn kind=\{primary\(\) \|\| \(replies\(\) && comment\.draft\(\)\.trim\(\)\) \? undefined : "pri"\} onClick=\{\(\) => n\(\) && dismiss\(\)/);
    assert.match(view, /class=\{sendsBack\(\) \|\| primary\(\) \|\| \(line && !!comment\.draft\(\)\.trim\(\)\) \? "btn" : "btn pri"\} onClick=\{dismiss\}/);
    // After Dismiss in the sheet's foot (a phone draws it from its end), before it on the page.
    const at = (src, a, b) => assert.ok(src.indexOf(a) > 0 && src.indexOf(a) < src.indexOf(b), `${a} before ${b}`);
    at(sheet, 'kind={primary() || (replies() && comment.draft().trim()) ? undefined : "pri"}', '<a class={replies() && comment.draft().trim() ? "u-btn" : "u-btn pri"} href={safeWeb(l().url)!} target="_blank" rel="noopener noreferrer">');
    at(view, '<a class={line && comment.draft().trim() ? "btn" : "btn pri"} href={safeWeb(l().url)!} target="_blank" rel="noopener noreferrer">', "onClick={dismiss}");
  });
});

describe("a notice's links", () => {
  test("only web addresses are drawn, in the order posted, twelve at most", () => {
    const links = [
      { url: " https://example.com/a ", title: "A" },
      { url: "javascript:alert(1)", title: "Bad" },
      { url: "data:text/html,<b>x</b>" },
      { url: "http://example.org" },
      { url: "ftp://example.com/f" },
      { url: "" },
      null,
      "https://example.com/string",
      { url: "HTTPS://EXAMPLE.COM/B" },
    ];
    assert.deepEqual(
      A.noticeLinks({ links }).map((l) => l.url),
      [" https://example.com/a ", "http://example.org", "HTTPS://EXAMPLE.COM/B"],
    );
    assert.deepEqual(A.noticeLinks({}), []);
    assert.deepEqual(A.noticeLinks({ links: null }), []);
    assert.deepEqual(A.noticeLinks(null), []);
    const many = Array.from({ length: 20 }, (_, n) => ({ url: `https://example.com/${n}` }));
    assert.equal(A.noticeLinks({ links: many }).length, A.NOTICE_LINKS_MOST);
    assert.equal(A.NOTICE_LINKS_MOST, 12);
  });

  test("a link card says its host once: under a title, never under the host itself", () => {
    assert.deepEqual(A.linkCardLines({ url: "https://example.com/x", title: " Proof ", note: " Page 3 " }), { head: "Proof", note: "Page 3", host: "example.com" });
    assert.deepEqual(A.linkCardLines({ url: "https://example.com/x" }), { head: "example.com", note: "", host: "" }, "untitled: the host is the head alone");
    assert.deepEqual(A.linkCardLines({ url: "https://example.com/x", title: "example.com" }), { head: "example.com", note: "", host: "" }, "titled by its host: once");
    assert.equal(A.linkCardLines({ url: "javascript:alert(1)", title: "x" }), null);
    const card = code(read("asks/LinkCard.tsx"));
    assert.match(card, /<Show when=\{lines\(\)\?\.host\}>\s*<span class="q one num">\{lines\(\)!\.host\}<\/span>/);
  });

  test("a link's name: its title, else its host, else its address", () => {
    assert.equal(A.linkName({ url: "https://example.com/x", title: "  Proof " }), "Proof");
    assert.equal(A.linkName({ url: "https://example.com/x" }), "example.com");
    assert.equal(A.safeWeb("javascript:void(0)"), null);
    assert.equal(A.safeWeb("https://a.b/c d"), null);
    assert.equal(A.hostOf("not a url"), "");
  });
});

describe("a notice's row: one line of tokens, never a sentence", () => {
  const files = (n) => Array.from({ length: n }, (_, i) => ({ name: `File ${i + 1}.md` }));
  const links = (n) => Array.from({ length: n }, (_, i) => ({ url: `https://example.com/${i}`, title: i === 0 ? "Proof" : "" }));
  test("one file: its name and its card word, as before", () => {
    assert.deepEqual(A.noticeAttachLine({ files: files(1), links: [], cardWord: "Rev 6, delivered" }), { icon: "i-doc", name: "File 1.md", tokens: ["Rev 6, delivered"], meta: "Rev 6, delivered" });
  });
  test("several files: the first one's name and +N more", () => {
    assert.deepEqual(A.noticeAttachLine({ files: files(3), links: [], cardWord: "Rev 6, delivered" }), { icon: "i-doc", name: "File 1.md", tokens: ["+2 more"], meta: "+2 more" });
    assert.equal(A.noticeAttachLine({ files: files(12), links: [] }).meta, "+11 more");
  });
  test("files and links: the links counted after the files", () => {
    assert.equal(A.noticeAttachLine({ files: files(3), links: links(2) }).meta, "+2 more, 2 links");
    assert.equal(A.noticeAttachLine({ files: files(1), links: links(1), cardWord: "Rev 2, delivered" }).meta, "Rev 2, delivered, 1 link");
  });
  test("links alone: the first link's name, then +N more, else its host", () => {
    assert.deepEqual(A.noticeAttachLine({ files: [], links: links(3) }), { icon: "i-link", name: "Proof", tokens: ["+2 more"], meta: "+2 more" });
    assert.deepEqual(A.noticeAttachLine({ files: [], links: links(1) }), { icon: "i-link", name: "Proof", tokens: ["example.com"], meta: "example.com" });
    assert.deepEqual(A.noticeAttachLine({ files: [], links: [{ url: "https://example.com/x" }] }), { icon: "i-link", name: "example.com", tokens: [], meta: "" });
  });
  test("nothing attached: no line", () => {
    assert.equal(A.noticeAttachLine({ files: [], links: [] }), null);
  });
  test("files not read yet: no line at all, so a row of links and files never shows its link first", () => {
    assert.equal(A.noticeAttachLine({ files: undefined, links: links(2) }), null);
    assert.equal(A.noticeAttachLine({ files: undefined, links: [] }), null);
    assert.equal(A.noticeAttachLine({ files: [], links: links(2) }).icon, "i-link", "once read with none, the links");
  });
  test("an unnamed file reads Untitled", () => {
    assert.equal(A.noticeAttachLine({ files: [{ name: "  " }], links: [] }).name, "Untitled");
  });
});

describe("every surface reads every file and the links (source)", () => {
  const view = code(read("asks/NoticeView.tsx"));
  const sheet = code(read("asks/NoticeDetailSheet.tsx"));
  const needs = code(read("asks/NeedsYou.tsx"));
  const phone = code(read("asks/MobileInbox.tsx"));

  test("the Inbox's pins are read whole, many notices in one read, each notice's files in order", () => {
    assert.match(view, /export function pinsOfNotice\(notice: string\): Promise<readonly DeliverablePinRecord\[\]>/);
    assert.match(view, /readManyPins\(\{ notices \}\)/);
    assert.match(view, /by\.set\(read\.subject\.notice, read\.deliverables \?\? NO_PINS\)/);
    assert.doesNotMatch(view, /deliverables\?\.\[0\]/, "never only the first file");
    assert.doesNotMatch(view + sheet + needs + phone, /pinOfNotice|useNoticePin\b/);
    assert.match(sheet, /export function useNoticePins\(notice: \(\) => string, pinsKey\?: \(\) => unknown\)/);
  });

  test("Notice Focus draws each file in order, each with its own placement, close steps and save state", () => {
    assert.match(view, /<For each=\{pins\(\)!\.map\(\(p\) => p\.deliverable\)\}>/);
    assert.match(view, /<NoticeFile\s/);
    assert.match(view, /aria-label=\{many\(\) \? "Delivered files" : "Delivered file"\}/);
    assert.match(view, /const \[open, setOpen\] = createSignal<\{ deliverable: string; placement: DeliverablePlacement \} \| null>/);
    assert.match(view, /const \[loaded, setLoaded\] = createSignal<ReadonlyMap<string, DeliverableLoaded>>/);
    assert.match(view, /closeCheck=\{\(c\) => void \(c \? checks\.set\(id, c\) : checks\.delete\(id\)\)\}/);
    assert.match(view, /saveCheck=\{\(c\) => void \(c \? saves\.set\(id, c\) : saves\.delete\(id\)\)\}/);
  });

  test("one file is in view at a time, by its tab; the rest are there out of sight, read as the files come near the screen", () => {
    assert.match(view, /<For each=\{pins\(\)!\.map\(\(p\) => p\.deliverable\)\}>\s*\{\(id\) => \(\s*<Show when=\{pins\(\)\?\.find\(/);
    assert.match(view, /data-away=\{tabbed\(\) && fileAt\(\) !== id \? "" : undefined\}/);
    assert.match(view, /const v2 = createMemo\(\(\) => hasFeature\("asks_notices_ux_v2"\)\);[\s\S]*?const tabbed = \(\) => v2\(\) && many\(\);/, "where not offered, each under the last, none away");
    assert.match(view, /eager=\{looked\(\)\.has\(id\)\}/, "the first at once, and any its tab opened");
    assert.match(read("asks/ask-stage.css"), /\.akp-slot\[data-away\]\{position:absolute;[^}]*visibility:hidden;pointer-events:none\}/, "never seen, pressed or reached by Tab");
    assert.match(view, /const near = useNearViewport\(slot\);\s*const drawn = createMemo<boolean>\(\(was\) => was \|\| props\.eager \|\| props\.placement !== "panel" \|\| near\(\)\);/, "and once drawn it stays (#59658)");
    assert.match(view, /<div class="akn-file" data-deliverable=\{props\.pin\.deliverable\} ref=\{\(el\) => setSlot\(el\)\}>/);
    assert.match(view, /<Show\s+when=\{drawn\(\)\}\s+fallback=\{\s*<div class="akn-file-wait">\s*<CropWait \/>/);
    assert.match(read("asks/ask-view.css"), /\.akn-file-wait\{[^}]*min-height:280px/);
  });

  test("Dismiss runs every file's close steps and asks while any file holds something unsent", () => {
    assert.match(view, /for \(const check of \[\.\.\.checks\.values\(\)\]\) if \(!\(await check\(\)\)\) return false;/);
    assert.match(view, /const dismiss = async \(\) => \{[\s\S]*?if \(!\(await closeAll\(\)\)\) return;[\s\S]*?if \(!sendsBack\(\)\) return dismissNow\(\);\s*setDismissing\(true\);/);
    assert.match(view, /const sendsBack = \(\) => \(pins\(\) \?\? \[\]\)\.some\(\(p\) => sendsBackOf\(p\.deliverable\)\);/);
  });

  test("the head's More names one file only when there is one; several keep Open in Files and the pin on each file's bar", () => {
    const memo = view.slice(view.indexOf("const menuItems = createMemo<MenuLine[]>"), view.indexOf("const onMenuSelect"));
    assert.match(memo, /const one = sole\(\);\s*if \(!one\) return items;/);
    assert.match(view, /sidebarPin=\{placementOf\(id\) !== "panel" \|\| many\(\) \? sidebarPin\(id\) : undefined\}/);
    assert.match(view, /filesInBar=\{many\(\)\}/);
    assert.match(code(read("deliverables/DeliverableSurface.tsx")), /const offersFiles = \(\) => !!props\.onOpenInFiles && context\(\) !== "files" && \(!inNoticeHead\(\) \|\| !!props\.filesInBar\);/);
  });

  test("Start thread speaks for the file open or the one file; several in the column start one thread about all", () => {
    assert.match(view, /const focus = \(\) => opened\(\) \?\? sole\(\);/);
    assert.match(view, /if \(all\.length > 1\) openFilesBrief\(all\);/);
    assert.match(view, /discussBrief\(\s*noticeFilesBrief\(\{/);
  });

  test("links: the one link card, on Notice Focus and in the sheet; a notice of links is never title-only", () => {
    assert.match(code(read("asks/ReviewBlocks.tsx")), /import \{ LinkCard, safeWeb \} from "\.\/LinkCard";/);
    assert.match(view, /<section class="akn-links" aria-label="Links">\s*<For each=\{links\(\)\}>\{\(l\) => <LinkCard block=\{l\} \/>\}<\/For>/);
    assert.match(sheet, /<section class="mbi-links" aria-label="Links">\s*<For each=\{links\(\)\}>\{\(l\) => <LinkCard block=\{l\} \/>\}<\/For>/);
    assert.match(sheet, /class=\{!body\(\) && links\(\)\.length === 0 && \(replies\(\) \|\| !\(comment\.open\(\) && from\.opens\(\)\)\) \? "mbi-sheet mbi-solo" : "mbi-sheet"\}/);
  });

  test("the one link in a notice's foot is a button, never underlined, on its page and in its sheet", () => {
    assert.match(read("asks/ask-view.css"), /\.akn-actions>a\.btn\{[^}]*text-decoration:none[^}]*\}/);
    assert.match(read("asks/notice-sheet.css"), /\.u-sheet\.mbi-sheet a\.u-btn \{\s*text-decoration: none;\s*\}/);
  });

  test("the desktop's, the tablet's and the phone's rows say files and links in one line; links alone open the sheet", () => {
    for (const [src, cls] of [
      [needs, "akno-att"],
      [phone, "mbi-att"],
    ]) {
      assert.match(src, /const pins = useNoticePins\(id, \(\) => noticePinsKey\(n\(\)\)\);/);
      // The files as read, undefined while they are: no line until they are known (never a link, then a file).
      assert.match(src, /noticeAttachLine\(\{ files: pins\(\), links: noticePrimaryLink\(n\(\)\) \? \[\] : noticeLinks\(n\(\)\),/);
      assert.match(src, new RegExp(`<span class="${cls}-s">\\s*<bdi>\\{a\\(\\)\\.meta\\}</bdi>\\s*</span>`));
      assert.match(src, /props\.onRead\(id\(\)\)/);
    }
    assert.ok(!phone.includes("·") && !phone.includes("\\u00b7"), "the phone's row joins with commas, never a mid-dot");
    // The phone's line names what it opens: the file or the new device, else (links alone, opening the sheet) the notice.
    assert.match(phone, /aria-label=\{device\(\) \? `Open \$\{\[a\(\)\.name, a\(\)\.meta\]\.filter\(Boolean\)\.join\(", "\)\}` : pin\(\) \? `Open \$\{a\(\)\.name\}` : noticeTitleWords\(\) \? `Open notice: \$\{noticeTitleWords\(\)\}` : "Open notice"\}/);
    // The notice's own title alone (#38740 m1): a notice with no words (links only) is "Open notice", never
    // "Open notice: Notice" (`noticeLead`'s fallback stays the row's title and Dismiss's).
    assert.match(phone, /const noticeTitleWords = \(\) => parts\(\)\.title;/);
    assert.doesNotMatch(phone, /const noticeTitleWords = [^\n]*noticeLead/);
  });
});
