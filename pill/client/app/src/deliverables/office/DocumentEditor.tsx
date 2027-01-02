// The built-in document editor (`.docx`): the paragraphs and tables `crates/office` numbers, drawn with the runs the
// drawing engine gives where they read the same. A click puts the caret in a paragraph and edits it in place; Enter
// splits it, Backspace on an empty one removes it; a selection takes bold, italic, underline and strike, and anchors a
// note. Every edit is staged as typed operations on the session (`officeOps.ts`): only the changed span of a
// paragraph is replaced, so the runs around it keep their formatting. Places the capability map keeps as they are
// (fields, locked content controls) are drawn but never edited.
//
// Where the hub offers it (`docx_track_changes_ui`), a file's tracked changes and margin comments are drawn on the page
// and reviewed beside it (`RedlineRail.tsx`, `redlineModel.ts`). Words struck are drawn by the stylesheet from an
// attribute, never as text of the page: every offset, selection, copy, Find and note counts the document's own words.
//
// Beside it, Pages (`PaginatedDocView.tsx`): the same bytes as Word prints them, page by page, drawn by F-Office in a
// worker of its own, fetched only when Pages is first chosen. Edit (Text, where nothing can be edited) stays the
// default and the only view of a card. Choosing Pages stages what an edit box holds first, so the pages show every
// edit; Undo, Redo and saves redraw them; going back ends the worker and leaves the edits and their history as they were.
//
// Expanded or beside a thread it is drawn the way Google Docs and Word are (`docs-parity.css`): a sheet of paper on the
// workspace, a ruler over it, the menu bar (File, Edit, View, Insert, Format, Tools) and the formatting toolbar every
// word processor shares (style, size, B I U S, text colour, the four alignments, lists, clear formatting), their
// keyboard shortcuts, and a status bar with the word count. Undo, Redo and Save stay the surface's own (`OfficeView`):
// the menus and shortcuts reach them, the toolbar does not draw them twice. A card stays the plain page it was.

import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, untrack } from "solid-js";
import { Toggle } from "@ui-sdk/solid/toggle";
import { Menu, MenuCheckboxItem, MenuContent, MenuItem, MenuItemIndicator, MenuRadioGroup, MenuRadioItem, MenuSeparator, MenuSub, MenuSubContent, MenuSubTrigger, MenuTrigger } from "@ui-sdk/solid/menu";
import { Menubar } from "@ui-sdk/solid/menubar";
import { Popover, PopoverContent, PopoverTrigger } from "@ui-sdk/solid/popover";
import { Portal, type JSX } from "@solidjs/web";
import { Ic } from "../../ui";
import type { DeliverableSurfaceNote } from "../adapterContract";
import { boxFollowed, type BoxPlace, type PlacedDoc } from "./boxPlace";
import { commitChain, idleStage } from "./idleStage";
import { IconTool, StripHome, ToolGroup, ToolSep, watchScrollEnds } from "../ChromeTools";
import { useDeliverableHost } from "../hostContext";
import { noteSelectorFor } from "../types";
import { blockFor, compareTarget, markChange, selectorKey } from "../compareMark";
import { stepMatch } from "../findInFile";
import { revealRange } from "../../thread/search/highlight";
import { lessMotion } from "../../appearance/motion";
import { isRtl } from "../../kit/ContextMenu";
import { anchorFromText } from "./anchors";
import { altPanelPlace, dragCorner, pictureToolsPlace, shiftInside, type AltPlace } from "./pictureChrome";
import {
  DOC_STYLES,
  FONT_SIZES,
  HIGHLIGHTS,
  LINE_SPACINGS,
  TABLE_PICK,
  TEXT_COLORS,
  ZOOMS,
  alignBlocks,
  alignmentShown,
  blockLocked,
  bodyFontCss,
  bodySizePt,
  cellBidi,
  cellEdited,
  cellSymbols,
  columnsRtl,
  countWord,
  countWords,
  docFindKey,
  docOutline,
  docsShortcut,
  docsStyleLabel,
  documentRtl,
  docxFacts,
  editableCellText,
  findCountWord,
  findInDocument,
  firstMatchFrom,
  fontCss,
  apple,
  clearFormat,
  indentOf,
  keepSame,
  isRule,
  keptSymbols,
  keyTip,
  lineSpacingShown,
  leansRtl,
  listMarker,
  nextParagraphStyle,
  ownFormat,
  ownRunValue,
  paragraphBidi,
  paragraphCss,
  paragraphEditStyle,
  paragraphHeld,
  editBoxStyleSizePt,
  replaceOps,
  sameParagraph,
  selectionFont,
  selectionFormat,
  selectionHighlight,
  selectionLook,
  setAside,
  shownRuns,
  splitAt,
  stepFontSize,
  stepIndent,
  styleColor,
  styleIds,
  styleSizePt,
  tabAppendsRow,
  tabCell,
  tableFontCss,
  cellAfterTableTool,
  tableCellDrawn,
  tableCells,
  tableOverflow,
  tableOverflowWords,
  tablePickStep,
  tableShape,
  tableView,
  textDirection,
  unworded,
  verticalCell,
  wordAt,
  wordStats,
  zoomWord,
  linkAt,
  linkedPieces,
  paragraphLinks,
  cellParas,
  docxPictures,
  docxPictureRefs,
  docxTextWidthEmu,
  drawnLinkAt,
  linkHeld,
  pictureUrl,
  savedOffset,
  uprightJpeg,
  IMAGE_WORDS,
  readyOnceSettled,
  sidewaysWords,
  type DocMatch,
  type DrawnRun,
  type DrawnSymbol,
  type DocPlace,
  type DrawnOf,
  type DocStyleKey,
  type DocsAction,
  type DocxFacts,
  type DocTableWithCells,
  type EngineDocBlock,
  type LinkedPiece,
  planCellEdit,
} from "./docModel";
import { SESSION_MOST_OPS } from "./editSession";
import { createEngineProjection } from "./engineProjection";
import { FoldedMenus } from "./FoldedMenus";
import type { OfficeEditorProps } from "./officeEditor";
import { OFFICE_FONT_CHOICES } from "./officeFonts";
import {
  alignmentOps,
  deleteParagraphOps,
  fontName,
  highlightName,
  editLinkOps,
  DOC_IMAGE_MAX_HEIGHT_EMU,
  DOC_TEXT_WIDTH_EMU,
  EMU_PER_PX,
  IMAGE_MOST,
  base64Of,
  imageFacts,
  imageFitEmu,
  insertImageOps,
  updateImageOps,
  deleteImageOps,
  pictureSizeEmu,
  altReopens,
  keptAltFit,
  keptAltTwinned,
  paraIdAt,
  pictureFollowed,
  withoutBlock,
  type DocPictures,
  type KeptPicture,
  pictureColumn,
  pictureCssWidth,
  altTextOf,
  ALT_TEXT_MOST,
  type PictureTarget,
  jpegOrientation,
  horizontalRuleOps,
  linkFromInput,
  removeLinkOps,
  safeLinkUrl,
  setLinkOps,
  indentOps,
  insertParagraphOps,
  insertTableOps,
  lineSpacingOps,
  listOps,
  paragraphStyleOps,
  paragraphTextOps,
  runFormatOps,
  tableColOps,
  tableRowOps,
  type CellSpan,
} from "./officeOps";
import type { DocBlock, DocComment, OfficePatch, RunFormat } from "./officeTypes";
import RedlineRail, { type ReviewTab } from "./RedlineRail";
import {
  REDLINE_WORDS,
  addCommentOps,
  authorColours,
  authorName,
  cardAgain,
  cellParaAt,
  changeCards,
  commentPlace,
  commentThreads,
  redlineMarks,
  goesWithMark,
  redlinePieces,
  replyOps,
  sameMarks,
  settleAllOps,
  settleCardOps,
  stampOf,
  stepCard,
  summaryTokens,
  type ChangeCard,
  type CommentPlace,
  type CommentThread,
  type Mark,
  type MarkupView,
  type PlaceMarks,
  type RedlinePiece,
  type TableMarks,
} from "./redlineModel";
import { SESSION_WORDS } from "./refusalWords";
import { blockNotes, headingLevel } from "./sheetModel";
import PaginatedDocView, { type PagesPosition } from "./PaginatedDocView";
import MobileFind from "./MobileFind";
import { bodyLang } from "../../viz/bodyLang";
import "../../i18n/catalogs/en/deliverables";
import { t } from "../../i18n/t";
import "./css/document.css";
import "./docs-parity.css";
import "./css/redline.css";

/** Blocks drawn at most; longer documents say so. */
export const DOC_BLOCKS_MOST = 5000;
/** From this surface width the outline, once shown, stands beside the page; under it, it is a list over the page. */
export const OUTLINE_BESIDE_MIN = 900;
/** From this surface width the review stands beside the page (`css/redline.css`); under it, over the page. */
export const REVIEW_BESIDE_MIN = 1120;
/** Up to this surface width it is a sheet from the foot (`css/redline.css`). */
export const REVIEW_SHEET_MAX = 599;
/** Up to this surface width, and under a finger at any, the menu bar is one button in the strip (`docs-parity.css`). */
export const MENUS_FOLD_MAX = 1024;
/** From this surface width a file opened in full, under a mouse, opens its review when it holds changes or open comments. */
export const REVIEW_OPENS_MIN = 1280;

const keptWords = () => t("deliverables.write.keptInWord");

const FORMAT_LABELS: Readonly<Record<"bold" | "italic" | "underline" | "strike", string>> = {
  get bold() { return t("deliverables.ed.bold"); },
  get italic() { return t("deliverables.ed.italic"); },
  get underline() { return t("deliverables.ed.underline"); },
  get strike() { return t("deliverables.ed.strikethrough"); },
};

/** A paragraph's alignments, each a tool of its own: its glyph, and its name (the tip). */
const ALIGNMENTS = [
  { id: "left", get label() { return t("deliverables.sheet.alignLeft"); }, icon: "i-al-l" },
  { id: "center", get label() { return t("deliverables.ed.center"); }, icon: "i-al-c" },
  { id: "right", get label() { return t("deliverables.sheet.alignRight"); }, icon: "i-al-r" },
  { id: "justify", get label() { return t("deliverables.ed.justify"); }, icon: "i-al-j" },
] as const;

type Range16 = { block: number; from: number; to: number };
type DocMenuId = "file" | "edit" | "view" | "insert" | "format" | "tools";

/** How long words just formatted are selected again as the engine draws their paragraph anew. */
export const RESELECT_MS = 2000;

/** The words of the menu bar, the toolbar and the status bar: Google Docs' and Word's own, so nothing is learnt anew. */
export const DOCS_WORDS = {
  get menubar() { return t("deliverables.ed.menuBar"); },
  get menus() { return t("deliverables.ed.menus"); },
  get viewOnly() { return t("deliverables.grid.viewOnly"); },
  get file() { return t("deliverables.file"); },
  get edit() { return t("deliverables.edit"); },
  get view() { return t("deliverables.viewWord"); },
  get insert() { return t("deliverables.ed.insert"); },
  get format() { return t("deliverables.ed.format"); },
  get tools() { return t("deliverables.bar.tools"); },
  get download() { return t("deliverables.download"); },
  get undo() { return t("deliverables.undo"); },
  get redo() { return t("deliverables.redo"); },
  get selectAll() { return t("deliverables.ed.selectAll"); },
  get find() { return t("deliverables.bar.findInFile"); },
  get deleteParagraph() { return t("deliverables.write.deleteParagraph"); },
  get editMode() { return t("deliverables.edit"); },
  get printPreview() { return t("deliverables.write.printPreview"); },
  get outline() { return t("deliverables.write.showOutline"); },
  get ruler() { return t("deliverables.write.showRuler"); },
  get zoom() { return t("deliverables.zoom.zoom"); },
  get paragraphBelow() { return t("deliverables.write.paragraphBelow"); },
  get bulletItem() { return t("deliverables.write.bulletedItem"); },
  get numberItem() { return t("deliverables.write.numberedItem"); },
  get text() { return t("deliverables.ed.text"); },
  get styles() { return t("deliverables.write.styles"); },
  get align() { return t("deliverables.ed.align"); },
  get lists() { return t("deliverables.write.lists"); },
  get bulleted() { return t("deliverables.write.bulleted"); },
  get numbered() { return t("deliverables.write.numbered"); },
  get noList() { return t("deliverables.write.noList"); },
  get clear() { return t("deliverables.ed.clearFormatting"); },
  get sizeUp() { return t("deliverables.ed.increaseFontSize"); },
  get sizeDown() { return t("deliverables.ed.decreaseFontSize"); },
  get size() { return t("deliverables.ed.fontSize"); },
  get color() { return t("deliverables.sheet.textColour"); },
  get wordCount() { return t("deliverables.write.wordCount"); },
  get noBullets() { return t("deliverables.write.noBullets"); },
  get noNumbers() { return t("deliverables.write.noNumbers"); },
  get noStyle() { return t("deliverables.write.noStyle"); },
  get selectFirst() { return t("deliverables.write.selectWords"); },
  get font() { return t("deliverables.ed.font"); },
  get highlight() { return t("deliverables.write.highlight"); },
  get noHighlight() { return t("deliverables.pr.none"); },
  get lineSpacing() { return t("deliverables.write.lineSpacing"); },
  get indentMore() { return t("deliverables.write.indentMore"); },
  get indentLess() { return t("deliverables.write.indentLess"); },
  get paragraph() { return t("deliverables.write.paragraph"); },
  get insertGroup() { return t("deliverables.ed.insert"); },
  get table() { return t("deliverables.ed.table"); },
  get insertTable() { return t("deliverables.write.insertTable"); },
  get rule() { return t("deliverables.write.rule"); },
  get image() { return t("deliverables.ed.imageEllipsis"); },
  get insertImage() { return t("deliverables.ed.insertImage"); },
  get picture() { return t("deliverables.ed.picture"); },
  get pictureTools() { return t("deliverables.write.pictureTools"); },
  get altText() { return t("deliverables.write.altText"); },
  get altPlaceholder() { return t("deliverables.write.describe"); },
  get altSave() { return t("deliverables.save"); },
  get altCancel() { return t("deliverables.cancel"); },
  get deleteImage() { return t("deliverables.write.deleteImage"); },
  get resizeImage() { return t("deliverables.write.resizeImage"); },
  get pictureChanged() { return t("deliverables.write.pictureChanged"); },
  get pictureRetry() { return t("deliverables.write.pictureNot"); },
  get pictureViewOnly() { return t("deliverables.write.pictureViewOnly"); },
  get imageTooBig() { return IMAGE_WORDS.tooBig; },
  get imageKind() { return IMAGE_WORDS.kind; },
  get link() { return t("deliverables.write.link"); },
  get linkField() { return t("deliverables.write.linkAddress"); },
  get linkApply() { return t("deliverables.sheet.apply"); },
  get linkOpen() { return t("deliverables.write.openLink"); },
  get linkRemove() { return t("deliverables.remove"); },
  get linkEdit() { return t("deliverables.write.editLink"); },
  get linkRemoved() { return t("deliverables.write.removeLink"); },
  get rowAbove() { return t("deliverables.ed.insertRowAbove"); },
  get rowBelow() { return t("deliverables.ed.insertRowBelow"); },
  get rowDelete() { return t("deliverables.grid.deleteRow"); },
  get colLeft() { return t("deliverables.ed.insertColumnLeft"); },
  get colRight() { return t("deliverables.ed.insertColumnRight"); },
  get colDelete() { return t("deliverables.write.deleteColumn"); },
  get findReplace() { return t("deliverables.ed.findAndReplace"); },
  get findField() { return t("deliverables.bar.find"); },
  get replaceField() { return t("deliverables.find.replaceWith"); },
  get replaceOne() { return t("deliverables.find.replace"); },
  get replaceAll() { return t("deliverables.find.replaceAll"); },
  get matchCase() { return t("deliverables.ed.matchCase"); },
  get prevMatch() { return t("deliverables.bar.previousMatch"); },
  get nextMatch() { return t("deliverables.bar.nextMatch"); },
  get closeFind() { return t("deliverables.close"); },
  get showReplace() { return t("deliverables.write.toggleReplace"); },
  kept: "kept",
  left: "left",
} as const;

/**
 * Find's matches on the paper (Iter 3B), painted with the CSS Custom Highlight API under names of their own
 * (`dlv-docfind`, the one stepped onto `dlv-docfind-on`: `css/document.css`), in the paper's own colours, so they read
 * on white paper in a dark theme too. Each editor paints under its own key, the page holds the union, and one clearing
 * its own never clears another's.
 */
const findPainted = new Map<string, { all: Range[]; on: Range | null }>();
type HighlightRegistry = { set: (name: string, h: unknown) => void; delete: (name: string) => void };
/**
 * On the elements whose own words a match stepped onto runs through, while it is painted, for Windows' High Contrast alone
 * (`css/document.css`), as the surface's Find marks its own (`findInFile.ts`). Nothing else reads it.
 */
const FIND_ON = "data-dlv-docfind-current";
let findMarked = new Set<Element>();
function markFindOn(on: readonly Range[]): void {
  const now = new Set<Element>();
  for (const r of on) {
    const root = r.commonAncestorContainer;
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    // A match inside one text node has nothing under it to walk.
    for (let n = (root.nodeType === Node.TEXT_NODE ? root : walker.nextNode()) as Text | null; n; n = walker.nextNode() as Text | null) {
      const from = n === r.startContainer ? r.startOffset : 0;
      const to = n === r.endContainer ? r.endOffset : n.length;
      if (n.parentElement && to > from && r.intersectsNode(n)) now.add(n.parentElement);
    }
  }
  for (const el of findMarked) if (!now.has(el)) el.removeAttribute(FIND_ON);
  for (const el of now) if (!el.hasAttribute(FIND_ON)) el.setAttribute(FIND_ON, "");
  findMarked = now;
}
function repaintFind(): void {
  const g = globalThis as { CSS?: { highlights?: HighlightRegistry }; Highlight?: new (...r: Range[]) => unknown };
  const reg = g.CSS?.highlights;
  const H = g.Highlight;
  if (!reg || !H) return;
  const all = [...findPainted.values()].flatMap((p) => p.all);
  const on = [...findPainted.values()].map((p) => p.on).filter((r): r is Range => !!r);
  if (all.length) reg.set("dlv-docfind", new H(...all));
  else reg.delete("dlv-docfind");
  if (on.length) reg.set("dlv-docfind-on", new H(...on));
  else reg.delete("dlv-docfind-on");
  markFindOn(on);
}
let findKeys = 0;

/** The words a Link panel works on, painted while its address is typed (`dlv-doclink-target`), per editor as Find's are. */
const linkPainted = new Map<string, Range>();
function repaintLinkTarget(): void {
  const g = globalThis as { CSS?: { highlights?: HighlightRegistry }; Highlight?: new (...r: Range[]) => unknown };
  const reg = g.CSS?.highlights;
  const H = g.Highlight;
  if (!reg || !H) return;
  const all = [...linkPainted.values()];
  if (all.length) reg.set("dlv-doclink-target", new H(...all));
  else reg.delete("dlv-doclink-target");
}

/** The words a new margin comment is being written on, painted meanwhile (`dlv-doccomment-target`), per editor too. */
const commentPainted = new Map<string, Range>();
function repaintCommentTarget(): void {
  const g = globalThis as { CSS?: { highlights?: HighlightRegistry }; Highlight?: new (...r: Range[]) => unknown };
  const reg = g.CSS?.highlights;
  const H = g.Highlight;
  if (!reg || !H) return;
  const all = [...commentPainted.values()];
  if (all.length) reg.set("dlv-doccomment-target", new H(...all));
  else reg.delete("dlv-doccomment-target");
}

/** A table's row and column tools, in Docs' order: what each stages, its words and its glyph. */
const TABLE_TOOLS = [
  { id: "row-above", get label() { return DOCS_WORDS.rowAbove; }, icon: "i-row-above" },
  { id: "row-below", get label() { return DOCS_WORDS.rowBelow; }, icon: "i-row-below" },
  { id: "row-delete", get label() { return DOCS_WORDS.rowDelete; }, icon: "i-row-del" },
  { id: "col-left", get label() { return DOCS_WORDS.colLeft; }, icon: "i-col-left" },
  { id: "col-right", get label() { return DOCS_WORDS.colRight; }, icon: "i-col-right" },
  { id: "col-delete", get label() { return DOCS_WORDS.colDelete; }, icon: "i-col-del" },
] as const;
type TableTool = (typeof TABLE_TOOLS)[number]["id"];

/** The ruler's ticks over a letter page (816 px): an eighth of an inch short, a half inch longer; the inches are numbered. */
const RULER_TICKS = Array.from({ length: 67 }, (_, k) => {
  const x = (k + 1) * 12 + 0.5;
  return `M${x} 16v${(k + 1) % 4 === 0 ? -6 : -3}`;
}).join("");

/** The input-method check every key handler here makes first (Safari says keyCode 229 after a word is confirmed). */
const composing = (e: KeyboardEvent) => e.isComposing || e.keyCode === 229;

const COUNTED = {
  word: ["deliverables.count.wordOne", "deliverables.count.wordMany"],
  character: ["deliverables.write.characterOne", "deliverables.write.characterMany"],
  heading: ["deliverables.write.headingOne", "deliverables.write.headingMany"],
  table: ["deliverables.write.tableOne", "deliverables.write.tableMany"],
  change: ["deliverables.write.changeOne", "deliverables.write.changeMany"],
  comment: ["deliverables.write.commentOne", "deliverables.write.commentMany"],
} as const;
const plural = (n: number, what: keyof typeof COUNTED): string => t(COUNTED[what][n === 1 ? 0 : 1], { n: countWord(n) });

export const VIEW_WORDS = {
  get group() { return t("deliverables.doc.documentView"); },
  get edit() { return t("deliverables.edit"); },
  get text() { return t("deliverables.ed.text"); },
  get pages() { return t("deliverables.pdf.pages"); },
  get toEdit() { return t("deliverables.write.toEdit"); },
  get toText() { return t("deliverables.write.toText"); },
} as const;

/** A picture as Edit draws it: its object URL, its size in the file (EMU), what it is said to show, and where it is. */
interface DrawnPicture {
  url: string;
  cx: number;
  cy: number;
  alt: string;
  /** Its own description (`wp:docPr@descr`): what Alt text shows and edits, never the title. */
  descr: string;
  /** The text width of the section it stands in (EMU), as the file says it: what it is drawn against, and a drag's most. */
  textWidthEmu: number | null;
  part: string;
  /** Its place among its paragraph's pictures as the engine counts them (`DocPictureRef.imageIndex`). */
  imageIndex: number;
}

/**
 * The picture picked: its paragraph (its number, and its id where the file gives one), its place there and its part, as
 * they are in `seen`, the document it was picked in or last followed to: what tells it from another copy of its image.
 */
interface PickedAt {
  block: number;
  imageIndex: number;
  part: string;
  paraId: string | null;
  seen: DocPictures;
}
/** A picture resized, and the width it is drawn at until the file holds it (`landed`: the edit is in, its drawing to come). */
interface HeldSize {
  at: PickedAt;
  width_emu: number;
  landed: boolean;
}
/** Whether two picks are one picture at one place: never another copy that has come to stand where it did. */
const samePicture = (a: PickedAt | null, b: PickedAt | null) => {
  if (!a || !b || a.block !== b.block || a.imageIndex !== b.imageIndex || a.part !== b.part) return false;
  if (a.seen === b.seen) return true;
  const to = pictureFollowed(b.seen, b, a.seen);
  return to?.block === a.block && to.imageIndex === a.imageIndex;
};
/**
 * What became of a pick with nobody letting go of it: the one that took its place as its picture was followed, or null
 * where the picture had gone, or there was no telling which it is. One let go of on purpose is not here.
 */
const pickBecame = new WeakMap<PickedAt, PickedAt | null>();
/** Whether `s`, no longer the pick (`now`), was moved or lost with the document, never let go of: `now` is what it became. */
const pickMoved = (s: PickedAt, now: PickedAt | null): boolean => {
  let at: PickedAt | null | undefined = pickBecame.get(s);
  while (at && at !== now) at = pickBecame.get(at);
  return at === null || (!!at && at === now);
};

/** An open box: its place, and the document that place was read in (`whereNow`). */
type ParagraphBox = { block: number; caret: number; end?: number; doc?: PlacedDoc | null };
type CellBox = { block: number; row: number; col: number; doc?: PlacedDoc | null };
const samePlaced = (a: BoxPlace, b: BoxPlace) => a.block === b.block && a.row === b.row && a.col === b.col;
const sameBox = <T extends BoxPlace & { caret?: number; end?: number }>(a: T | null | undefined, b: T | null | undefined) => a === b || (!!a && !!b && samePlaced(a, b) && a.caret === b.caret && a.end === b.end);

export default function DocumentEditor(props: OfficeEditorProps) {
  const projection = createEngineProjection();
  /** The drawing engine's last finished drawing, kept while the next is made (`draw`); the first one as it comes. */
  const [engineBlocks, setEngineBlocks] = createSignal<EngineDocBlock[]>([], { ownedWrite: true });
  /** The next drawing is on its way: what is kept is the page's to show, and says nothing of the document now. */
  const [redrawing, setRedrawing] = createSignal(false, { ownedWrite: true });
  /** The bytes the last drawing was made from. */
  const [drawnBytes, setDrawnBytes] = createSignal<Uint8Array | null>(null, { ownedWrite: true });
  const [editingAt, setEditing] = createSignal<ParagraphBox | null>(null, { ownedWrite: true });
  /** The paragraph whose box is drawn: found again in the document as it is drawn, so it never shows over another (`whereNow`). */
  const editing = createMemo(() => {
    const at = editingAt();
    return at && whereNow(at, doc());
  }, { equals: sameBox });
  const [draft, setDraft] = createSignal("", { ownedWrite: true });
  const [cellEditAt, setCellEdit] = createSignal<CellBox | null>(null, { ownedWrite: true });
  /** The same for a cell's. */
  const cellEdit = createMemo(() => {
    const at = cellEditAt();
    return at && whereNow(at, doc());
  }, { equals: sameBox });
  const [cellDraft, setCellDraft] = createSignal("", { ownedWrite: true });
  const [current, setCurrent] = createSignal<number | null>(null, { ownedWrite: true });
  const [sel, setSel] = createSignal<Range16 | null>(null, { ownedWrite: true });
  const [outlineOpen, setOutlineOpen] = createSignal(false, { ownedWrite: true });
  /** `flow`: the editable (or plain) text; `pages`: the printed pages. Never `pages` on a card. */
  const [view, setView] = createSignal<"flow" | "pages">("flow", { ownedWrite: true });
  const [position, setPosition] = createSignal<PagesPosition | null>(null, { ownedWrite: true });
  /** The file's own styles, lists and sizes, read from its parts: what the style menu, lists and sizes offer. */
  const [facts, setFacts] = createSignal<DocxFacts | null | undefined>(undefined, { ownedWrite: true });
  /** View › Zoom, as a fraction; the paper and the pages both take it. */
  const [zoom, setZoom] = createSignal(1, { ownedWrite: true });
  const [rulerOn, setRulerOn] = createSignal(true, { ownedWrite: true });
  /**
   * View › Show outline unchecked: the outline is hidden at every width (beside the page too). It starts hidden at every
   * width, a desktop's included (Iter 1.6, canvas first): the Outline tool in the strip or View › Show outline opens it.
   */
  const [outlineHidden, setOutlineHidden] = createSignal(true, { ownedWrite: true });
  const [wordCountOpen, setWordCountOpen] = createSignal(false, { ownedWrite: true });
  /** A paragraph the person picked (clicked, selected in or typed in): Delete paragraph never acts on the opening default. */
  const [chosen, setChosen] = createSignal(false, { ownedWrite: true });
  /** The edit box's selection as it moves (the tools read their state from it while the box is open). */
  const [boxSel, setBoxSel] = createSignal<Range16 | null>(null, { ownedWrite: true });
  /**
   * The table cell the caret was last put in (Iter 2C): its row and column tools act on it. It outlives the cell's own
   * box (a tool pressed blurs that box), and goes when a paragraph is picked.
   */
  const [tableAt, setTableAt] = createSignal<{ block: number; row: number; col: number } | null>(null, { ownedWrite: true });
  /** The size the table picker shows, as the pointer or the keys move over it. */
  const [pick, setPick] = createSignal<{ rows: number; cols: number }>({ rows: 1, cols: 1 }, { ownedWrite: true });
  /** The selection in a table cell's box as it moves (Track 5A: whether the Link tool shows as on there). */
  const [cellSel, setCellSel] = createSignal<{ from: number; to: number } | null>(null, { ownedWrite: true });
  /**
   * The pictures each body paragraph shows in Edit and Text (Track 5A), drawn from the file's own media: each with the
   * part it shows, its place among the paragraph's pictures as the engine counts them, and its own description.
   */
  const [pictures, setPictures] = createSignal<ReadonlyMap<number, readonly DrawnPicture[]>>(new Map(), { ownedWrite: true });
  /**
   * The picture picked in Edit (a click or a tap on it): its paragraph, its place as the engine counts it and the part it
   * shows. Its ring, its bar (Alt text, Delete) and its resize handle are drawn; its paragraph's box never opens.
   */
  const [picSel, setPicSel] = createSignal<PickedAt | null>(null, { ownedWrite: true });
  /** The picked picture's size in the file while its corner is dragged (EMU): drawn at once, staged once on release. */
  const [picDrag, setPicDrag] = createSignal<{ width_emu: number; height_emu: number } | null>(null, { ownedWrite: true });
  const [altOpen, setAltOpen] = createSignal(false, { ownedWrite: true });
  const [altDraft, setAltDraft] = createSignal("", { ownedWrite: true });
  /** Where the Alt text panel stands, in the editor's own scrolled space (a phone's is in the bar at its foot). */
  const [altAt, setAltAt] = createSignal<AltPlace | null>(null, { ownedWrite: true });
  /**
   * A finger is the pointer (`(pointer: coarse)`, live as it changes): the strip's Link sits beside Bold, Italic and
   * Underline, never a long scroll away at the strip's far end (Track 5A).
   */
  const coarseQuery = typeof matchMedia === "function" ? matchMedia("(pointer: coarse)") : null;
  const [coarse, setCoarse] = createSignal(!!coarseQuery?.matches, { ownedWrite: true });
  if (coarseQuery) {
    const onPointer = () => setCoarse(coarseQuery.matches);
    coarseQuery.addEventListener?.("change", onPointer);
    onCleanup(() => coarseQuery.removeEventListener?.("change", onPointer));
  }

  let article: HTMLElement | undefined;
  let wrap: HTMLDivElement | undefined;
  const [toolRowEl, setToolRowEl] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  let editor: HTMLTextAreaElement | undefined;
  /** The inline edit being committed (a tool waits for it, then reads the paragraph as it now is). */
  let pendingCommit: Promise<unknown> = Promise.resolve();
  /** The tool last run (`keep`), which a cell pressed while it is being written waits for. */
  let toolRun: Promise<unknown> = Promise.resolve();
  /** A closed box's commit still being staged: the draft flag stays up until it lands (`#48240` m-a). */
  const commits = commitChain(() => syncDraft());
  /** The edit box's selection, taken as a tool is pressed (before the box loses focus and commits). */
  let captured: Range16 | null = null;
  /** The same for a table cell's box: what Comment goes on. */
  let capturedCell: { block: number; row: number; col: number; from: number; to: number } | null = null;
  /** Words just formatted, selected again as the engine draws them anew, until the person selects or types elsewhere. */
  let pendingSel: { r: Range16; until: number } | null = null;
  /** Presses on the page so far: a tool whose edit lands after a new one leaves the selection to that press. */
  let presses = 0;
  /** The press being held: where it went down, and the page as it was drawn then. */
  let pressAt: { x: number; y: number; page: unknown; drawn: unknown } | null = null;
  /**
   * The edit in progress as plain values: Solid batches signal writes, so the logic reads these, never a signal it has
   * just set. The signals only draw.
   */
  let editNow: ParagraphBox | null = null;
  let draftNow = "";
  let cellNow: CellBox | null = null;
  let cellDraftNow = "";
  /**
   * The words a refusal last put back in the open box, and the document that refused them. Left again unchanged, by
   * Escape, a press elsewhere or a key that moves on, they go: the engine will not take them, so committing them again
   * would only bring the box back, a trap. Once the document has changed they are words like any other: it may take them.
   */
  let refusedDraft: { text: string; doc: PlacedDoc | null | undefined } | null = null;
  /** The refused words a press now under way leaves for the second time (`leftBy`). */
  let leaving: { text: string; doc: PlacedDoc | null | undefined } | null = null;
  /** The block an open box's own stage holds as drawn (`blocks`), until the box closes or its place moves. */
  const [heldAt, setHeldBlock] = createSignal<number | null>(null, { ownedWrite: true });
  const heldBlock = createMemo(() => {
    const at = heldAt();
    if (at === null) return null;
    const [was, now] = [editingAt() ?? cellEditAt(), editing() ?? cellEdit()];
    return was && now && samePlaced(was, now) ? at : null;
  });
  /** Where a box opened at `e` stands in the document now (`boxFollowed`): null where it is gone, or there is no telling. */
  function whereNow<T extends BoxPlace & { doc?: PlacedDoc | null }>(e: T, now: PlacedDoc | null | undefined = liveDoc()): T | null {
    if (!now || !e.doc || e.doc === now) return e;
    const at = boxFollowed(e.doc, now, e);
    return at && { ...e, ...at, doc: now };
  }
  const edit = (v: ParagraphBox | null, text = "") => {
    // The box closed (or moved): its block is drawn from the view again.
    if (!v || v.block !== editNow?.block) setHeldBlock(null);
    editNow = v && { ...v, doc: liveDoc() };
    draftNow = text;
    refusedDraft = null;
    setDraft(text);
    setEditing(editNow);
  };
  const editCell = (v: CellBox | null, text = "") => {
    if (!v || v.block !== cellNow?.block) setHeldBlock(null);
    cellNow = v && { ...v, doc: liveDoc() };
    cellDraftNow = text;
    refusedDraft = null;
    setCellDraft(text);
    setCellEdit(cellNow);
    if (!v) setCellSel(null);
  };
  /** A cell box's selection, kept as it moves (the Link tool reads it). */
  const trackCell = (el: HTMLInputElement) => setCellSel({ from: el.selectionStart ?? el.value.length, to: el.selectionEnd ?? el.value.length });

  const viewNow = createMemo(() => props.api.view());
  const doc = () => props.api.view().inspection.document;
  /** Every edit brings the whole document anew: a block that reads as it did is the same object, so it is not drawn again. */
  let readBlocks: DocBlock[] = [];
  const allBlocks = createMemo<DocBlock[]>(() => (readBlocks = keepSame(readBlocks, doc()?.blocks ?? [])));
  /**
   * The blocks drawn. While a box is open (a paragraph's, or a table cell's), its block keeps the object it was drawn
   * from (#43660 Step 4b P1-B): the box's own auto-save stages its words and the view moves on, but the block holding
   * the focused box is never drawn again under it (no remount, no blur, the caret and an input method's word kept).
   * Every other block follows the view; the open one takes the view's again the moment its box closes. What edits
   * read is never this (`blockAt` reads the session's own view).
   */
  let shownBlocks: DocBlock[] = [];
  /**
   * The block held as drawn: set by the open box's own stage (its words), let go when the box closes, which is also
   * what a look or a structure (a font, a list) does first, so those are drawn from the view as before. Only this
   * signal and the view make the blocks drawn anew: opening a box or moving its caret never does.
   */
  /** Holds the open box's block (or the table of its cell) as drawn from its own first stage until the box closes. */
  const holdWhile = <T,>(p: Promise<T>): Promise<T> => {
    const open = editNow?.block ?? cellNow?.block ?? null;
    if (open !== null) setHeldBlock(open);
    return p;
  };
  const blocks = createMemo(() => {
    // A table keeps its block whatever its cells say (`table` reads them for itself): typing in one, or a press on the
    // next, never takes its cells away.
    let next = allBlocks().slice(0, DOC_BLOCKS_MOST).map((b, i) => (b.kind === "table" && shownBlocks[i]?.kind === "table" && shownBlocks[i]!.block_index === b.block_index ? shownBlocks[i]! : b));
    const open = heldBlock();
    if (open !== null) {
      const was = shownBlocks.find((b) => b.block_index === open);
      const at = next.findIndex((b) => b.block_index === open);
      if (was && at >= 0 && next[at]?.kind === was.kind) next = next.map((b, i) => (i === at ? was : b));
    }
    shownBlocks = next;
    return next;
  });
  /** The tables drawn, the one holding an open cell's box kept as drawn while it is open (as `blocks`). */
  let shownTables = new Map<number, DocTableWithCells>();
  const tables = createMemo(() => {
    const next = new Map<number, DocTableWithCells>((doc()?.tables ?? []).map((t) => [t.block_index, t as DocTableWithCells]));
    const open = heldBlock();
    const was = open !== null ? shownTables.get(open) : undefined;
    if (open !== null && was && next.has(open)) next.set(open, was);
    shownTables = next;
    return next;
  });
  /**
   * The engine's drawing of each block for the page to show, matched to the document's words as they stand now, never to
   * the open block's as held (`blocks`): the engine draws what the box's own auto-save staged, and a held block would
   * match nothing. While the engine draws again every block keeps what was last drawn of it, so no list blinks as an edit
   * lands; a paragraph whose words changed keeps its marker, its indent and its side, its words plain until drawn; the
   * open one keeps it all under the caret.
   */
  let shownEngine: ReadonlyMap<number, EngineDocBlock | null> = new Map();
  let shownLive: readonly DocBlock[] = [];
  const shownOf = createMemo(() => {
    const live = allBlocks().slice(0, DOC_BLOCKS_MOST);
    const aligned = alignBlocks(live, engineBlocks());
    const late = drawnBytes() !== viewNow().bytes;
    const moved = live.length !== shownLive.length;
    const m = new Map<number, EngineDocBlock | null>(live.map((b, i) => [b.block_index, aligned[i] ?? (late && sameParagraph(shownLive[i], b, moved) ? unworded(shownEngine.get(b.block_index)) : null)]));
    const open = heldBlock();
    const was = open !== null ? shownEngine.get(open) : undefined;
    if (open !== null && was && m.has(open) && !aligned[live.findIndex((b) => b.block_index === open)]) m.set(open, was);
    shownEngine = m;
    shownLive = live;
    return m;
  });
  /**
   * The same for what acts on the document (the tools, Find and Replace): nothing of a block while its next drawing is on
   * its way, but the open one's, so no tool reads a list, a size or a side an edit has just changed.
   */
  const engineOf = createMemo<ReadonlyMap<number, EngineDocBlock | null>>(() => {
    const shown = shownOf();
    if (!redrawing()) return shown;
    const open = heldBlock();
    return new Map([...shown.keys()].map((i) => [i, i === open ? (shown.get(i) ?? null) : null]));
  });
  /** Whether the document mostly reads right to left: what a number alone, or nothing yet, takes its side from. */
  const docRtl = createMemo(() => documentRtl(allBlocks()));
  /** Whether each table drawn sets its columns right to left, as the file says (`w:bidiVisual`), never the app. */
  const rtlTables = createMemo(() => {
    const rtl = facts()?.rtlTables ?? [];
    const drawn = allBlocks().filter((b) => b.kind === "table");
    return new Set(drawn.filter((_, k) => rtl[k]).map((b) => b.block_index));
  });
  /**
   * How a paragraph is laid out: by the file's word for it, else its words, or those in its box while it is open.
   * Never `dir="auto"`: that reads a picked picture's tools ("Alt text") and never a box's words, so an Arabic
   * paragraph's pictures and bar would go to the left.
   */
  const directionOf = (b: DocBlock) => textDirection(shownOf().get(b.block_index)?.ps?.bidi, (editing()?.block === b.block_index && draft()) || b.text, docRtl());
  /**
   * The document as the session holds it now (a plain value, current the moment an edit is staged): what edits read,
   * never a memo that may not have redrawn yet.
   */
  const liveDoc = () => props.api.session.view.inspection.document;
  const blockAt = (index: number) => (liveDoc()?.blocks ?? []).find((b) => b.block_index === index);
  const editable = () => props.api.canEdit() && !props.compact;
  /** Which chrome is drawn (Iter 1.5 P2-1): the edit tools where the file may be edited here at all, a save on its way included. */
  const chromeEdit = () => props.api.mayEdit() && !props.compact;
  const lockedAt = (index: number) => blockLocked(props.api.locked(), index, shownOf().get(index));
  const outline = createMemo(() => docOutline(allBlocks()));
  const pagesOn = () => !props.compact && view() === "pages";
  /**
   * Edit while the document can be edited here, or while an edit or a save it started is in flight (so a save never
   * flickers the word); Text when it cannot: read-only, Compare, or locked by a conflict or held edits.
   */
  const flowWord = () => (editable() || (props.api.busy() && !props.readOnly && props.placement !== "compare") ? VIEW_WORDS.edit : VIEW_WORDS.text);

  // ------------------------------------------------------------------------------------------------ drawing engine

  /** Each open is a turn: a later one supersedes it. Blocks streamed by an older document never match by text. */
  let turn = 0;
  const heard = new WeakSet<object>();
  /** The drawing on its way, block by block; shown as it comes only until one was ever finished. */
  let coming: EngineDocBlock[] = [];
  let finished = false;
  async function draw(bytes: Uint8Array): Promise<void> {
    const t = ++turn;
    try {
      const info = await projection.open(bytes, untrack(() => props.deliverable.name));
      if (!info || t !== turn) return;
      // The projection's client is a signal: a write may land a tick after the open resolves.
      let c = untrack(projection.client);
      for (let k = 0; !c && k < 3; k++) {
        await new Promise((r) => setTimeout(r, 0));
        c = untrack(projection.client);
      }
      if (!c || t !== turn) return;
      if (!heard.has(c)) {
        heard.add(c);
        c.on("docx:blocks", (b) => {
          if (coming.length >= DOC_BLOCKS_MOST) return;
          coming = [...coming, ...(b as unknown as EngineDocBlock[])].slice(0, DOC_BLOCKS_MOST);
          if (!finished && coming.length > untrack(engineBlocks).length) setEngineBlocks(coming);
        });
      }
      coming = [];
      setRedrawing(finished);
      // It answers once every block is streamed (each sent before the answer): the whole drawing takes the last one's
      // place at once, a block drawn as it was staying the same object, so the page draws again only what changed.
      await c.call("docx.start").catch(() => undefined);
      if (t !== turn) return;
      finished = true;
      setEngineBlocks((prev) => keepSame(prev, coming));
    } finally {
      if (t === turn) {
        setRedrawing(false);
        setDrawnBytes(bytes);
      }
      settle(t, bytes);
    }
  }
  /** The bytes the drawing last finished for (drawn, or found it cannot be): what Replace waits on (`drawnNow`). */
  let drawnFor: Uint8Array | null = null;
  const drawWaiters: (() => void)[] = [];
  function settle(t: number, bytes: Uint8Array): void {
    if (t !== turn) return;
    drawnFor = bytes;
    for (const w of drawWaiters.splice(0)) w();
  }
  /**
   * Waits (a few seconds at most) for the drawing of the document as the session holds it now, so what Replace reads of
   * its runs (links, fields, a cell's formatting) is the document's, never the one before an edit.
   */
  async function drawnNow(): Promise<void> {
    const until = Date.now() + 4000;
    while (drawnFor !== props.api.session.view.bytes && Date.now() < until) {
      await new Promise<void>((res) => {
        const timer = setTimeout(res, 250);
        drawWaiters.push(() => {
          clearTimeout(timer);
          res();
        });
      });
    }
  }
  // Keyed on memos of the view (effects never compare, `engineering/solid-2-ui-hazards` §1): a session update that keeps
  // the view (a save landing by itself) never draws the document again nor reads its styles, lists or pictures again.
  /** The view's bytes, for what only a full editor reads (its styles and lists, its pictures); null on a card. */
  const viewBytes = createMemo(() => (props.compact ? null : viewNow().bytes));
  createEffect(viewNow, (view) => void draw(view.bytes));

  createEffect(outline, (items) => {
    props.onOutlineChange?.(items);
  });

  // The file's styles, lists and table directions, read again whenever the bytes change (a card draws only the last of
  // them, so it reads them where it has a table). An older read that ends after a newer one began is dropped.
  const factsBytes = createMemo(() => (props.compact && !viewNow().inspection.document?.tables?.length ? null : viewNow().bytes));
  let factsTurn = 0;
  createEffect(
    factsBytes,
    (bytes) => {
      if (!bytes) return;
      const t = ++factsTurn;
      void docxFacts(bytes)
        .then((f) => {
          if (t === factsTurn) setFacts(f);
        })
        .catch(() => undefined);
    },
  );

  // The pictures each paragraph shows, read again from the file's media whenever the bytes change (Track 5A): a picture
  // already drawn keeps its object URL (keyed by its part, CRC and size), so an edit elsewhere never redraws it; one no
  // longer in the file gives its URL back. A card keeps the plain page it always had. An older read is dropped.
  const pictureUrls = new Map<string, string>();
  let picturesTurn = 0;
  createEffect(
    viewBytes,
    (bytes) => {
      if (!bytes) return;
      const t = ++picturesTurn;
      const { base_hash, document: doc } = untrack(viewNow).inspection;
      const seen: DocPictures = { hash: base_hash, pictures: new Map(), blocks: doc?.blocks ?? [] };
      const read = (refs: DocPictures["pictures"]) => {
        seen.pictures = refs;
        // Before a reading that a newer one has passed is dropped: a twin it saw is never drawn, yet it was there.
        markAllTwinned(seen);
      };
      void docxPictures(bytes, (key) => pictureUrls.has(key), read)
        .then((found) => {
          if (t !== picturesTurn) return;
          if (!found) return picturesRead(bytes);
          fitPictures();
          const used = new Set<string>();
          const next = new Map<number, DrawnPicture[]>();
          for (const [block, list] of found) {
            const drawn: DrawnPicture[] = [];
            for (const p of list) {
              let url = pictureUrls.get(p.key);
              if (!url && p.bytes) {
                url = pictureUrl(p.bytes, p.mime);
                pictureUrls.set(p.key, url);
              }
              if (!url) continue;
              used.add(p.key);
              drawn.push({ url, cx: p.cx, cy: p.cy, alt: p.alt, descr: p.descr, textWidthEmu: p.textWidthEmu, part: p.part, imageIndex: p.imageIndex });
            }
            if (drawn.length) next.set(block, drawn);
          }
          for (const [key, url] of pictureUrls) {
            if (used.has(key)) continue;
            URL.revokeObjectURL(url);
            pictureUrls.delete(key);
          }
          setPictures(next);
          picturesRead(bytes);
          docSeen = seen;
          pictureRedrawn(next);
        })
        .catch(() => {
          if (t === picturesTurn) picturesRead(bytes);
        });
    },
  );
  onCleanup(() => {
    picturesTurn += 1;
    for (const url of pictureUrls.values()) URL.revokeObjectURL(url);
    pictureUrls.clear();
  });

  /** The document's body font as the drawing engine draws its paragraphs: what a table with no runs of its own is set in. */
  const bodyFont = createMemo(() => bodyFontCss(engineBlocks()));
  /** The document's body size (points), for an empty or new paragraph's edit box. */
  const bodySize = createMemo(() => bodySizePt(engineBlocks()));
  /**
   * A paragraph's edit box look: an empty heading takes no size (its `.is-hN` size, as drawn, holds); an empty one in
   * another style of its own (Quote, Caption) the size its style gives; body text the document's body size.
   */
  const editStyle = (b: DocBlock) =>
    paragraphEditStyle(shownOf().get(b.block_index), ownFormat(b), bodyFont(), editBoxStyleSizePt(facts() ?? null, b.style_id, !!headingLevel(b.style_id ?? undefined), bodySize()));

  /** The counts the status bar and Tools › Word count give. */
  const stats = createMemo(() => wordStats(allBlocks()));
  /** The language its own words are in, by its first paragraphs. */
  const wordsLang = createMemo(() => bodyLang(allBlocks().slice(0, 80).map((b) => ("text" in b ? b.text : "")).join("\n")));
  /** Words in the selection, when there is one (Docs' "12 of 340 words"). */
  const selectedWords = createMemo(() => {
    const s = sel();
    if (!s) return null;
    const text = allBlocks().find((b) => b.block_index === s.block)?.text ?? "";
    return countWords(text.slice(Math.min(s.from, s.to), Math.max(s.from, s.to)));
  });
  /** Undo depth, redo depth and unsaved edits, read again whenever the document or the busy flag changes. */
  const history = createMemo(() => {
    props.api.view();
    props.api.busy();
    const s = props.api.session;
    return { undo: s.state.staged, redo: s.state.redo, dirty: s.dirty };
  });

  // ------------------------------------------------------------------------------------------------ editing text

  /** Puts a paragraph in its edit box, the caret at a UTF-16 offset. */
  function startEdit(index: number, caret: number, waited = false, end?: number): void {
    // An edit still being staged (the box just left): the caret goes in once it lands, on the text as it is then.
    if (!waited && untrack(props.api.busy)) {
      void pendingCommit.then(() => startEdit(index, caret, true, end));
      return;
    }
    const b = blockAt(index);
    if (!b || b.kind !== "paragraph" || !untrack(editable) || untrack(() => lockedAt(index)) || staysWithWords()) return;
    pendingSel = null;
    setSel(null);
    setTableAt(null);
    setCurrent(index);
    setChosen(true);
    const at = Math.max(0, Math.min(caret, b.text.length));
    edit({ block: index, caret: at, ...(end === undefined ? {} : { end: Math.max(at, Math.min(end, b.text.length)) }) }, b.text);
  }

  /** The direction a paragraph after block `index` takes (`docx_insert_paragraph_after`'s `bidi`). */
  const bidiAfter = (index: number | null): boolean => {
    const list = liveDoc()?.blocks ?? [];
    const b = index === null ? undefined : list.find((x) => x.block_index === index);
    return paragraphBidi(index === null ? null : engineOf().get(index), b?.text, documentRtl(list));
  };

  /**
   * Puts a refused edit's words back in their box: the person's typing is never lost to a refusal (the notice says why).
   */
  const keepDraft = (e: BoxPlace & { doc?: PlacedDoc | null }, text: string) => {
    const at = whereNow(e);
    if (!at) return props.api.say(REDLINE_WORDS.wordsMoved);
    if (!givesWay()) return;
    edit({ block: at.block, caret: text.length }, text);
    refusedDraft = { text, doc: liveDoc() };
    setCurrent(at.block);
  };
  /** The same for a cell's: back in its box, the table's tools on it again. */
  const keepCellDraft = (e: CellBox, text: string) => {
    const at = whereNow(e);
    if (!at) return props.api.say(REDLINE_WORDS.wordsMoved);
    if (!givesWay()) return;
    cellPlace = "end";
    editCell(at, text);
    refusedDraft = { text, doc: liveDoc() };
    setTableAt({ block: at.block, row: at.row, col: at.col });
    setCurrent(at.block);
  };
  /** A box opened meanwhile gives way to words refused, its own staged first; one that holds refused words itself never does. */
  function givesWay(): boolean {
    if ((editNow || cellNow) && refusedDraft) return false;
    if (cellNow) commitCell();
    void commitEdit();
    return true;
  }
  /** Whether the open box holds words the document as it is refused, nothing typed in them since. */
  const wordsBack = () => !!refusedDraft && (editNow ? draftNow : cellNow ? cellDraftNow : null) === refusedDraft.text && refusedDraft.doc === liveDoc();
  /** Lets go of refused words left for the second time. True where it did. */
  function letGo(): boolean {
    const on = leaving;
    leaving = null;
    if (!on || on !== refusedDraft || !wordsBack()) return false;
    boxStage.cancel();
    cellStage.cancel();
    edit(null);
    editCell(null);
    // The box is gone with its words: the view is told so, never left asking about a draft no box holds (`#52765` m4).
    syncDraft();
    return true;
  }
  /**
   * Whether refused words keep their box, and the keys, from a press that came while they were on their way back: it was
   * made before the person could know. The next press elsewhere lets them go (a finger has no Escape).
   */
  function staysWithWords(): boolean {
    const at = editNow ?? cellNow;
    if (!at || !refusedDraft || letGo()) return false;
    if (cellNow) setTableAt({ block: cellNow.block, row: cellNow.row, col: cellNow.col });
    setCurrent(at.block);
    (cellNow ? article?.querySelector<HTMLElement>(".dlv-office-cell-edit") : editor)?.focus({ preventScroll: true });
    return true;
  }
  /**
   * The open box goes with its paragraph or its cell as the document changes round it: a change accepted above it, an
   * Undo, a row put in. Where that is gone, or cannot be told, the box closes and says so, its words written nowhere.
   */
  createEffect(viewNow, () => {
    const was = editNow ?? cellNow;
    const at = was && whereNow(was);
    if (!was || at === was) return;
    if (!at) {
      const t = cellNow && (was.doc?.tables.find((x) => x.block_index === was.block) as DocTableWithCells | undefined);
      const typed = cellNow ? editableCellText(t ?? undefined, cellNow.row, cellNow.col) !== cellDraftNow : was.doc?.blocks.find((b) => b.block_index === was.block)?.text !== draftNow;
      boxStage.cancel();
      cellStage.cancel();
      edit(null);
      editCell(null);
      syncDraft();
      if (typed) props.api.say(REDLINE_WORDS.wordsMoved);
      return;
    }
    const moved = !samePlaced(was, at);
    if (moved) {
      // Drawn anew where it stands now: the caret where it was.
      setHeldBlock(null);
      setCurrent(at.block);
    }
    if (editNow) {
      editNow = at as ParagraphBox;
      setEditing((v) => v && { ...v, block: at.block, doc: at.doc });
      if (moved) syncDraft();
      return;
    }
    cellNow = at as CellBox;
    setCellEdit(cellNow);
    if (!moved) return;
    const place = (cellPlace = untrack(cellSel) ?? "end");
    requestAnimationFrame(() => cellPlace === place && (cellPlace = null));
    setTableAt({ block: cellNow.block, row: cellNow.row, col: cellNow.col });
    syncDraft();
  });

  /**
   * Stages what the edit box holds (the changed span only); `split` also moves the text after the caret to a new paragraph.
   * Numbered as the box closes (`asked`), never as it comes to be staged: a picture's edit asked for after it and refused
   * is then known to be the later one, and Undo leaves these words alone. So is every commit that waits its turn.
   */
  function commitEdit(split?: { caret: number }): Promise<unknown> {
    const e = editNow;
    if (!e || (!split && letGo())) return pendingCommit;
    boxStage.cancel();
    const after = draftNow;
    const entered = props.api.asked?.();
    edit(null);
    // Behind any stage still being applied (the box's own auto-save): the ops are made against the view it leaves, so
    // the words are never written twice and a cell's `expect_text` never meets text that moved on (Step 4b P1-A).
    pendingCommit = commits.after(pendingCommit, () => {
      const at = whereNow(e);
      const b = at && blockAt(at.block);
      // Its paragraph gone meanwhile: the words are refused, not staged.
      if (!b) {
        props.api.refused?.(entered);
        if (!at) props.api.say(REDLINE_WORDS.wordsMoved);
        return;
      }
      if (split) {
        const { head, tail } = splitAt(after, split.caret);
        const ops = [...paragraphTextOps(b.block_index, b.text, head), ...insertParagraphOps(b.block_index, tail, nextParagraphStyle(b.style_id), bidiAfter(b.block_index))];
        return props.api.stage("New paragraph", ops, entered).then((ok) => {
          if (ok) startEdit(b.block_index + 1, 0, true);
          else keepDraft(at, after);
        });
      }
      const ops = paragraphTextOps(b.block_index, b.text, after, paragraphHeld(b, liveDoc()?.comments));
      if (!ops.length) return;
      return props.api.stage("Edit text", ops, entered).then((ok) => {
        if (!ok) keepDraft(at, after);
      });
    });
    syncDraft();
    return pendingCommit;
  }

  /**
   * What the open box holds committed, for a tool about to stage an edit of its own, and that edit's number (`asked`):
   * taken as the tool is pressed, after the box's words and before anything is waited for. A tool that then finds nothing
   * to do leaves its number unused, nothing refused: the words before it are still what Undo undoes. Everything asked
   * before the tool has run once this answers; waiting on `pendingCommit` again would wait for what was asked after it.
   */
  async function behindWords(): Promise<number | undefined> {
    const words = commitEdit();
    const entered = props.api.asked?.();
    await words;
    return entered;
  }

  // Cmd/Ctrl+S, leaving the page, closing and Send updates commit what a box holds first (paragraph or table cell), and
  // wait for it to be staged; the save by itself between edits never cuts a box being typed in.
  onCleanup(
    props.api.onFlush(async () => {
      if (cellNow) commitCell();
      await commitEdit();
      await pendingCommit;
    }),
  );

  // ------------------------------------------------------------------------------------------------ views

  /** To Pages: what a paragraph or cell box holds is staged first, so the pages are drawn from every edit. */
  /**
   * The latest choice of view: Pages waits for a draft to be staged, and a press of Edit or Text meanwhile (or a newer
   * press of Pages) supersedes it.
   */
  let viewIntent = 0;
  let flowButton: HTMLButtonElement | undefined;

  async function showPages(): Promise<void> {
    if (untrack(view) === "pages" || props.compact) return;
    const mine = ++viewIntent;
    if (cellNow) commitCell();
    await commitEdit();
    await pendingCommit;
    // Edit was pressed meanwhile, or the draft was refused and is back in its box (`keepDraft`): stay with the text.
    if (mine !== viewIntent || editNow || cellNow) return;
    setSel(null);
    showOutline(false);
    setView("pages");
  }

  /**
   * Back to Edit or Text: Pages ends its worker as it goes; the edits and their history were never its. From Pages' own
   * notice (`focus`), the focus goes to the Edit or Text button rather than to the page.
   */
  function showFlow(focus = false): void {
    viewIntent += 1;
    setPosition(null);
    setView("flow");
    if (focus) queueMicrotask(() => flowButton?.focus({ preventScroll: true }));
  }

  const onEditKey = (e: KeyboardEvent) => {
    const ta = e.currentTarget as HTMLTextAreaElement;
    const at = editNow;
    if (!at) return;
    // An input method's keys are its own (Safari says keyCode 229): Escape cancels the word, never the box, and Enter
    // confirms it, never a new paragraph. Let them through untouched.
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === "Escape") {
      // Leaves the box keeping what was typed (as a cell's Escape does, and Docs): Tab indents here, so Escape is the
      // keyboard's way out, never a way to lose the words. Undo takes them back.
      e.preventDefault();
      leaving = refusedDraft;
      void commitEdit();
      return;
    }
    if (e.key === "Enter") {
      // A paragraph holds no line of its own: Enter starts the next paragraph, from the caret on.
      e.preventDefault();
      void commitEdit({ caret: ta.selectionEnd });
      return;
    }
    if (e.key === "Tab" && !e.altKey && !e.ctrlKey && !e.metaKey) {
      // Docs' and Word's Tab: the paragraph in by half an inch, Shift+Tab out (never past the margin); the caret and
      // the words selected stay where they were. Escape leaves the box (its words kept), and so the keys.
      e.preventDefault();
      if (e.repeat || (e.shiftKey && toolIndent() <= 0)) return;
      void keep(() => indentBy(e.shiftKey ? -1 : 1));
      return;
    }
    if (e.key === "Backspace" && ta.value === "" && ta.selectionStart === 0) {
      e.preventDefault();
      boxStage.cancel();
      const entered = props.api.asked?.();
      edit(null);
      // Behind the box's own pause-save still being applied (`#52765` m4): the paragraph is read as that save left it, so
      // the delete's `expect_text` holds, and the draft flag stays up until the delete lands (`commits`).
      pendingCommit = commits.after(pendingCommit, () => {
        const b = blockAt(at.block);
        if (b) return props.api.stage("Delete paragraph", deleteParagraphOps(b.block_index, b.text), entered);
        props.api.refused?.(entered);
      });
      syncDraft();
    }
  };

  /**
   * The box's lines are as tall as the paragraph's drawn: words smaller than the page's own size (11pt on a phone's
   * 16px) stand in its taller lines, so opening the box never draws them closer.
   */
  const lineAsDrawn = (ta: HTMLTextAreaElement) => {
    const drawn = ta.closest(".dlv-para");
    if (!drawn) return;
    ta.style.lineHeight = "";
    const line = parseFloat(getComputedStyle(drawn).lineHeight);
    if (line > parseFloat(getComputedStyle(ta).lineHeight)) ta.style.lineHeight = `${line}px`;
    // A list item's marker stands on a line as tall, so it keeps the words' baseline.
    drawn.querySelector<HTMLElement>(".dlv-list-marker")?.style.setProperty("--_line", getComputedStyle(ta).lineHeight);
  };
  const grow = (ta: HTMLTextAreaElement) => {
    lineAsDrawn(ta);
    ta.style.height = "auto";
    ta.style.height = `${ta.scrollHeight}px`;
  };

  // The open box grows again when its paragraph's font or size changes (a toolbar choice while it is open), so the
  // words are never cut off at the height the old size grew it to.
  createEffect(
    () => {
      const at = editing();
      const b = at ? blockAt(at.block) : undefined;
      return b ? JSON.stringify(editStyle(b)) : null;
    },
    (look) => {
      if (look === null) return;
      queueMicrotask(() => {
        if (editor?.isConnected) grow(editor);
      });
    },
  );

  const mountEditor = (ta: HTMLTextAreaElement) => {
    editor = ta;
    queueMicrotask(() => {
      const at = editNow;
      if (!at || editor !== ta) return;
      grow(ta);
      ta.focus({ preventScroll: true });
      ta.setSelectionRange(at.caret, at.end ?? at.caret);
      trackBox(ta);
    });
  };

  // ------------------------------------------------------------------------------------------------ table cells

  /**
   * A cell pressed: the table's row and column tools act on it from now on, a cell kept as it is (`text` null: cut or
   * left out by the engine, `cellReadOnly`) included; only a cell that may be written opens its box.
   */
  function startCellEdit(index: number, row: number, col: number, text: string | null): void {
    // Where a key put the caret is for this box only: a cell that opens none leaves no caret place for the next.
    const place = cellPlace;
    cellPlace = null;
    if (!untrack(editable) || untrack(() => lockedAt(index)) || staysWithWords()) return;
    setTableAt({ block: index, row, col });
    setCurrent(index);
    if (text === null || untrack(props.api.busy)) return;
    void commitEdit();
    cellPlace = place;
    editCell({ block: index, row, col }, text);
  }
  /**
   * A cell pressed on the page. The press has just closed the box typed in before it, whose words may still be on their
   * way, or a tool is still being written: the cell is marked at once and opens as soon as they have landed (as
   * `moveCell` waits), on what it holds then, unless another place was pressed or opened meanwhile. A press in the
   * cell's own open box only moves its caret.
   */
  let cellPressed: object | null = null;
  async function pressCell(block: number, row: number, col: number): Promise<void> {
    if (cellNow && cellNow.block === block && cellNow.row === row && cellNow.col === col) return;
    if (struckPressed) return;
    const text = () => editableCellText(liveTable(block), row, col);
    const press = {};
    cellPressed = press;
    const waits = untrack(props.api.busy);
    startCellEdit(block, row, col, text());
    if (!waits) return;
    await toolRun.catch(() => undefined);
    for (let behind: Promise<unknown> | null = null; behind !== pendingCommit; ) {
      behind = pendingCommit;
      await behind.catch(() => undefined);
    }
    if (cellPressed === press && !cellNow && !editNow) startCellEdit(block, row, col, text());
  }
  /** A cell opened for typing (`startCellEdit`), or false where it opened none. */
  function openCell(index: number, row: number, col: number, text: string | null): boolean {
    startCellEdit(index, row, col, text);
    return !!cellNow && cellNow.block === index && cellNow.row === row && cellNow.col === col;
  }

  /** The cell last written in place and its stretches then: where its symbols stand while the drawing is still behind. */
  let cellLeftAs: { block: number; row: number; col: number; spans: CellSpan[] } | null = null;
  /** What writes `after` over a cell that reads `before` (`planCellEdit`), tracked where `OfficeView` stages it so. */
  const writeCell = (at: { block: number; row: number; col: number }, before: string, after: string) => {
    const tracking = untrack(() => props.api.redline?.() === true) && liveDoc()?.tracked_changes?.track_revisions_enabled === true;
    const w = cellLeftAs;
    const left = w && w.block === at.block && w.row === at.row && w.col === at.col ? w.spans : null;
    return planCellEdit(at, untrack(shownOf).get(at.block), tableCells(liveTable(at.block))[at.row]?.length ?? 0, before, after, tracking, left, liveDoc()?.comments);
  };
  /** Whether a cell's box holds words the cell does not: asked at each key (`cellEdited`). */
  const cellUnsaved = (at: { block: number; row: number; col: number }, before: string, after: string) => cellEdited(before, after, () => writeCell(at, before, after));
  function commitCell(): void {
    const e = cellNow;
    if (!e || letGo()) return;
    cellStage.cancel();
    const after = cellDraftNow;
    const entered = props.api.asked?.();
    editCell(null);
    // Behind any stage still being applied (Step 4b P1-A): the cell's text read once it has, so `expect_text` holds.
    pendingCommit = commits.after(pendingCommit, () => {
      // The cell's whole text as the engine now gives it, checked as `expect_text`: a cell it cut or left out is never
      // written (its text would come back short), and no `expected_hash` is ever sent for it (Iter 3E).
      const at = whereNow(e);
      const before = at && editableCellText(liveTable(at.block), at.row, at.col);
      if (before === null) {
        props.api.refused?.(entered);
        if (!at) props.api.say(REDLINE_WORDS.wordsMoved);
        return;
      }
      return stageCell(at!, before, after, entered)?.then((ok) => {
        if (!ok) keepCellDraft(at!, after);
      });
    });
    syncDraft();
  }
  /** Stages `after` over the cell that reads `before`, where that writes anything; whether it was taken. */
  function stageCell(e: CellBox, before: string, after: string, entered: number | undefined): Promise<boolean> | undefined {
    const { ops, inPlace, left } = writeCell(e, before, after);
    if (!ops.length) return;
    return props.api.stage("Edit cell", ops, entered, inPlace).then((ok) => {
      if (ok) cellLeftAs = left && { block: e.block, row: e.row, col: e.col, spans: left };
      return ok;
    });
  }

  /**
   * Instant auto-save for a box still open (`idleStage`): what the paragraph box holds is staged a pause after the last
   * key, the box left open and never drawn again (`blocks` keeps its block while it is open), so the caret, the focus
   * and an input method's word stay. The view then holds the words, so the box's own commit (blur, Escape, Enter)
   * stages only what came after. In its turn as any commit is: behind a Replace or a picture's edit still waiting, which
   * whatever waits for `pendingCommit` (closing, a save) then waits for too. The words are the ones held at the pause,
   * staged against the paragraph as its turn finds it; one gone by then is the box's own commit's to refuse.
   */
  const boxStage = idleStage({
    busy: () => untrack(props.api.busy),
    stage: () => {
      const e = editNow;
      const b = e ? blockAt(e.block) : null;
      if (!e || !b) return null;
      const words = draftNow;
      if (!paragraphTextOps(b.block_index, b.text, words).length) return null;
      const entered = props.api.asked?.();
      pendingCommit = commits.after(pendingCommit, () => {
        const at = whereNow(e);
        const now = at && blockAt(at.block);
        const ops = now ? paragraphTextOps(now.block_index, now.text, words, paragraphHeld(now, liveDoc()?.comments)) : [];
        if (ops.length) return holdWhile(props.api.stage("Edit text", ops, entered));
      });
      syncDraft();
      return pendingCommit;
    },
  });
  /** The same for a table cell's box: its text against the cell's as the engine gives it now (`expect_text`). */
  const cellStage = idleStage({
    busy: () => untrack(props.api.busy),
    stage: () => {
      const e = cellNow;
      if (!e) return null;
      const words = cellDraftNow;
      const was = editableCellText(liveTable(e.block), e.row, e.col);
      if (was === null || !cellUnsaved(e, was, words)) return null;
      const entered = props.api.asked?.();
      pendingCommit = commits.after(pendingCommit, () => {
        const at = whereNow(e);
        const before = at && editableCellText(liveTable(at.block), at.row, at.col);
        const staged = before === null ? undefined : stageCell(at!, before, words, entered);
        if (staged) return holdWhile(staged);
      });
      syncDraft();
      return pendingCommit;
    },
  });
  // The page hidden: the open box's words staged now, the box left open (Step 4b P2-B).
  onCleanup(props.api.onStageOpen?.(() => Promise.all([boxStage.now(), cellStage.now()])) ?? (() => undefined));
  /** Tells the view whether an open box holds words not yet staged (leaving the page asks first meanwhile). */
  function syncDraft(): void {
    const e = editNow;
    const c = cellNow;
    const para = !!e && draftNow !== (blockAt(e.block)?.text ?? draftNow);
    const before = c ? editableCellText(liveTable(c.block), c.row, c.col) : null;
    // A box already closed whose commit is still being staged is a draft too, until it lands (`#48240` m-a).
    props.api.draft?.(commits.active() || para || (!!c && before !== null && cellUnsaved(c, before, cellDraftNow)) || altUnsaved() !== null);
  }

  /** A table as the session holds it now. */
  const liveTable = (block: number) => (liveDoc()?.tables ?? []).find((t) => t.block_index === block) as DocTableWithCells | undefined;

  /**
   * Where a key moves from the cell being typed in (Iter 3B): Tab to the next cell that may be written, Shift+Tab to the
   * one before, ArrowUp and ArrowDown to the one above or below; Tab from the table's last cell appends a row. Null
   * where there is nowhere to go (the key does what it always did).
   */
  function cellTarget(move: "next" | "prev" | "up" | "down"): { row: number; col: number } | "append" | null {
    const at = cellNow;
    if (!at) return null;
    const t = liveTable(at.block);
    const grid = tableView(t);
    if (move === "up" || move === "down") return verticalCell(grid, at.row, at.col, move === "up" ? -1 : 1);
    const next = tabCell(grid, at.row, at.col, move === "next" ? 1 : -1);
    if (next) return next;
    return move === "next" && !lockedAt(at.block) && tabAppendsRow(t, grid, at.row, at.col) ? "append" : null;
  }

  /**
   * The cell being typed in committed (and staged), then the caret in the cell `to`, read as the session now holds it;
   * `append` stages a new last row first (one undo step of its own) and puts the caret in its first cell.
   */
  async function moveCell(to: { row: number; col: number } | "append", place: "all" | "end" = "all"): Promise<void> {
    const at = cellNow;
    if (!at) return;
    // Words refused, and nothing typed in them since: a second Tab or arrow lets them go.
    leaving = refusedDraft;
    commitCell();
    const entered = to === "append" ? props.api.asked?.() : undefined;
    await pendingCommit;
    // Refused, they are back in their box: the caret stays with them.
    if (cellNow || editNow) return;
    // Nowhere to go after all (a row refused, a new row past what the engine inspects, a cell now kept): the caret back
    // in the cell it left, at its end, never lost to the page.
    const stay = () => {
      cellPlace = "end";
      startCellEdit(at.block, at.row, at.col, editableCellText(liveTable(at.block), at.row, at.col));
    };
    let target = to;
    if (target === "append") {
      const t = liveTable(at.block);
      if (!t || lockedAt(at.block)) return stay();
      const rows = tableShape(t).rows;
      const ops = tableRowOps("insert", at.block, rows, rows);
      if (!ops.length || !(await props.api.stage(DOCS_WORDS.rowBelow, ops, entered))) return stay();
      target = { row: rows, col: 0 };
    }
    cellPlace = place;
    if (!openCell(at.block, target.row, target.col, editableCellText(liveTable(at.block), target.row, target.col))) stay();
  }
  /**
   * Where the caret goes in a cell a key moved to: Tab selects its words, as Word and Docs do (typing replaces them); an
   * arrow puts the caret at their end. A cell pressed keeps the browser's own caret.
   */
  let cellPlace: "all" | "end" | { from: number; to: number } | null = null;
  const mountCell = (el: HTMLInputElement) => {
    queueMicrotask(() => {
      const how = cellPlace;
      cellPlace = null;
      el.focus({ preventScroll: !how });
      if (how) el.scrollIntoView({ block: "nearest", inline: "nearest" });
      if (how === "all") el.select();
      else if (how === "end") el.setSelectionRange(el.value.length, el.value.length);
      else if (how) el.setSelectionRange(Math.min(how.from, el.value.length), Math.min(how.to, el.value.length));
      trackCell(el);
    });
  };

  // ------------------------------------------------------------------------------------------------ selections

  /** The UTF-16 offset of a DOM point inside a paragraph's text. */
  const offsetIn = (text: Element, node: Node, offset: number) => {
    const r = document.createRange();
    r.setStart(text, 0);
    r.setEnd(node, offset);
    return r.toString().length;
  };

  /**
   * A link is followed at a bare tap or click: the file may only be read here (a card never: it opens the file). There
   * a safe link is a link to the keys too (Track 5A Minor 2): `role="link"`, reached by Tab, followed by Enter or Space.
   */
  const followTap = () => !props.compact && !props.api.mayEdit();
  /** What on the page keeps its own clicks: a press there never places a caret, opens a box nor takes the selection. */
  const OWN_CLICKS = "textarea, input, button, .dlv-marker, .dlv-doc-table, .dlv-doc-picwrap";
  /**
   * A press on the page while words are selected there (a toolbar format leaves a whole paragraph's words selected):
   * where it was and the selection as it stood. The browser collapses that selection only after the mouseup, so a
   * click into those words would read as the selection again, never the caret, and open no box on the first click.
   */
  let pressInSel: { x: number; y: number; anchor: Node | null; anchorOffset: number; focus: Node | null; focusOffset: number } | null = null;
  /**
   * What a press went down on. A press closes the box typed in before it, and that paragraph's tracked changes are drawn
   * again: a line longer, it moves the page under the finger before it is up. The press stays with what it went down on.
   */
  let pressOn: { x: number; y: number; el: Element } | null = null;
  /** The press now ending was spent on words struck: the click it makes on their cell opens no box. */
  let struckPressed = false;
  const pressedElement = (ev: MouseEvent): Element | null => {
    const at = pressOn;
    pressOn = null;
    const steady = at && at.el.isConnected && Math.abs(ev.clientX - at.x) <= 3 && Math.abs(ev.clientY - at.y) <= 3;
    return steady ? at.el : (ev.target as Element | null);
  };
  /**
   * The refused words a press on `ev` leaves, where they were back in their box to be seen. A button never leaves them:
   * what it does (a change accepted) may be what they wait for.
   */
  const leftBy = (ev: MouseEvent) => (ev.button === 0 && wordsBack() && !(ev.target as Element).closest?.(".dlv-office-edit, td.is-editing, button") ? refusedDraft : null);
  /**
   * The same for a press outside the page (the review, Find, the chat box). Only the keys it takes as it goes down count:
   * one that takes none (a scrollbar) leaves nothing for a later save to let go of.
   */
  const onPressOutside = (ev: MouseEvent) => {
    if (article?.contains(ev.target as Node)) return;
    const left = (leaving = leftBy(ev));
    if (left) setTimeout(() => leaving === left && (leaving = null));
  };
  if (typeof document !== "undefined") {
    document.addEventListener("mousedown", onPressOutside, true);
    onCleanup(() => document.removeEventListener("mousedown", onPressOutside, true));
  }
  const onDocMouseDown = (ev: MouseEvent) => {
    pressOn = redlineOn() && ev.button === 0 && ev.target instanceof Element ? { x: ev.clientX, y: ev.clientY, el: ev.target } : null;
    pressInSel = null;
    cellPressed = null;
    // Before the press takes the keys from the box: whether its refused words were there to be seen, and are now left.
    leaving = leftBy(ev);
    // From the button going down the selection is the person's: words selected again under a held press would be what
    // its release finds, and the click would open no box.
    if (ev.button === 0) {
      presses++;
      pendingSel = null;
      pressAt = { x: ev.clientX, y: ev.clientY, page: untrack(blocks), drawn: untrack(engineBlocks) };
    }
    if (ev.button !== 0 || ev.detail > 1 || ev.shiftKey) return;
    const s = window.getSelection();
    if (!s || s.rangeCount === 0 || s.isCollapsed) return;
    pressInSel = { x: ev.clientX, y: ev.clientY, anchor: s.anchorNode, anchorOffset: s.anchorOffset, focus: s.focusNode, focusOffset: s.focusOffset };
  };
  /**
   * Whether this mouseup ends a bare click into words already selected: the pointer stayed put (no drag that selected
   * anew) and the selection is the one the press found. Then the caret goes where the click landed, as a plain click.
   * The page drawn again under the press (`redrawn`) moves the ends that stood in the words it took away: across two
   * paragraphs the selection is left open then, and is still the one the press found.
   */
  const clickedIntoSelection = (ev: MouseEvent, s: Selection | null, redrawn: boolean): boolean => {
    const press = pressInSel;
    pressInSel = null;
    if (!press || !s || s.isCollapsed || ev.button !== 0 || ev.shiftKey) return false;
    if (Math.abs(ev.clientX - press.x) > 3 || Math.abs(ev.clientY - press.y) > 3) return false;
    if (redrawn) return true;
    return s.anchorNode === press.anchor && s.anchorOffset === press.anchorOffset && s.focusNode === press.focus && s.focusOffset === press.focusOffset;
  };
  /** The caret position under a point, where the browser says (`caretPositionFromPoint`, else WebKit's `caretRangeFromPoint`). */
  const caretFromPoint = (x: number, y: number): { node: Node; offset: number } | null => {
    const d = document as Document & {
      caretPositionFromPoint?: (x: number, y: number) => { offsetNode: Node; offset: number } | null;
      caretRangeFromPoint?: (x: number, y: number) => Range | null;
    };
    const p = d.caretPositionFromPoint?.(x, y);
    if (p) return { node: p.offsetNode, offset: p.offset };
    const r = d.caretRangeFromPoint?.(x, y);
    return r ? { node: r.startContainer, offset: r.startOffset } : null;
  };
  /**
   * Whether the page was drawn again under a press held still: its words may be new ones then, and the caret the
   * press put in the old ones gone with them.
   */
  const drawnUnder = (ev: MouseEvent): boolean => {
    const at = pressAt;
    pressAt = null;
    if (!at || ev.button !== 0 || Math.abs(ev.clientX - at.x) > 3 || Math.abs(ev.clientY - at.y) > 3) return false;
    return at.page !== untrack(blocks) || at.drawn !== untrack(engineBlocks);
  };
  const onDocMouseUp = (ev: MouseEvent) => {
    captured = null;
    pendingSel = null;
    const redrawn = drawnUnder(ev);
    const target = pressedElement(ev);
    // A cell the page moved from under the press gets no click of its own: this is it.
    const cell = target !== ev.target ? target?.closest<HTMLElement>("td[data-cell]") : null;
    if (cell && !cell.contains(ev.target as Node)) return target!.closest("del[data-rev]") && pressMark(target!) ? undefined : cell.click();
    // A bare click into words still selected (Review 2 note 4): the selection goes to a caret where it landed first, so
    // the click opens the paragraph's box at once, as it does anywhere else on the page.
    // Never a press on what keeps its own clicks (a box, a button, a note's marker, a table): the words stay selected
    // there, as the page's own selection (`sel`) still says. The press is read either way, so it never outlives it.
    const pressed = window.getSelection();
    const into = clickedIntoSelection(ev, pressed, redrawn);
    if (editable() && into && !target?.closest?.(OWN_CLICKS)) {
      const at = caretFromPoint(ev.clientX, ev.clientY);
      if (at) pressed!.collapse(at.node, at.offset);
      else pressed!.collapseToStart();
    }
    // ⌘-click (Ctrl elsewhere) on a link follows it, a safe address only, in a tab of its own; no box opens. Where the
    // file may only be read (Track 5A) there is no caret to place: a bare tap or click follows it too, never the end of
    // a drag that selected words.
    const modified = (apple() ? ev.metaKey : ev.ctrlKey) && ev.button === 0;
    const tapped = !modified && ev.button === 0 && followTap() && (window.getSelection()?.isCollapsed ?? true);
    const link = modified || tapped ? target?.closest?.("[data-link]") : null;
    if (link) {
      ev.preventDefault();
      followLink(link.getAttribute("data-link"));
      return;
    }
    if (ev.button === 0 && target && (window.getSelection()?.isCollapsed ?? true) && pressMark(target)) return;
    if (!target || target.closest(OWN_CLICKS)) return;
    // Anywhere on the page but a table: its row and column tools go.
    setTableAt(null);
    const s = window.getSelection();
    const el = target.closest("[data-block]");
    if (s && s.rangeCount > 0 && !s.isCollapsed) {
      const range = s.getRangeAt(0);
      const host = (range.startContainer.nodeType === 1 ? (range.startContainer as Element) : range.startContainer.parentElement)?.closest("[data-block]");
      if (!host || !host.contains(range.endContainer)) return;
      const text = host.querySelector("[data-text]");
      if (!text || !text.contains(range.startContainer)) return;
      const start = offsetIn(text, range.startContainer, range.startOffset);
      const end = start + range.toString().length;
      const index = Number(host.getAttribute("data-block"));
      setSel({ block: index, from: start, to: end });
      setCurrent(index);
      setChosen(true);
      const anchor = anchorFromText(text.textContent ?? "", start, end);
      if (anchor) props.onSelectAnchor(anchor);
      return;
    }
    if (!el) return;
    const index = Number(el.getAttribute("data-block"));
    setSel(null);
    setCurrent(index);
    setChosen(true);
    // A plain click puts the caret where it landed.
    const text = el.querySelector("[data-text]");
    let caret = blockAt(index)?.text.length ?? 0;
    const put = text && s && s.rangeCount > 0 && text.contains(s.getRangeAt(0).startContainer) ? s.getRangeAt(0) : null;
    if (text && put) caret = offsetIn(text, put.startContainer, put.startOffset);
    // Its words drawn anew under the press took the caret with them (it falls to where they began): it goes where the
    // press is. One still in its words stays, as the page may have moved under the press.
    if (text && redrawn && !(put && put.startContainer.nodeType === Node.TEXT_NODE && put.startOffset > 0)) {
      const point = caretFromPoint(ev.clientX, ev.clientY);
      if (point && text.contains(point.node)) caret = offsetIn(text, point.node, point.offset);
    }
    startEdit(index, caret);
  };

  /**
   * Undo and redo from the menus and the keyboard (an edit box keeps its own while it is open): the bar's own
   * (`OfficeView` `history`), which stages words typed and not staged yet first. A box holding nothing new is closed
   * here instead, never committed: its paragraph is about to change, and left open it would write the old words back.
   */
  function undoRedo(redo: boolean): void {
    if (!editable()) return;
    const e = editNow;
    if (e && draftNow === (blockAt(e.block)?.text ?? draftNow)) {
      boxStage.cancel();
      edit(null);
    }
    const c = cellNow;
    const held = c ? editableCellText(liveTable(c.block), c.row, c.col) : null;
    if (c && (held === null || !cellUnsaved(c, held, cellDraftNow))) {
      cellStage.cancel();
      editCell(null);
    }
    void props.api.history(redo);
  }

  // ------------------------------------------------------------------------------------------------ tools

  /** The paragraph a tool acts on: the one being edited, selected in, or last clicked (on opening, the first). */
  const toolBlock = () => editing()?.block ?? sel()?.block ?? current();
  const toolParagraph = () => {
    const i = toolBlock();
    const b = i === null ? undefined : allBlocks().find((x) => x.block_index === i);
    return b && b.kind === "paragraph" && !lockedAt(b.block_index) ? b : undefined;
  };
  /**
   * The words the tools read their state from: the edit box's own selection while it is open (a caret: the word it is
   * in), else the words selected on the page, else the whole paragraph.
   */
  const toolRange = createMemo(() => {
    const b = toolParagraph();
    if (!b) return null;
    const e = editing();
    const s = e && e.block === b.block_index ? boxSel() : sel();
    if (!s || s.block !== b.block_index) return { from: 0, to: 0 };
    if (s.from !== s.to) return { from: Math.min(s.from, s.to), to: Math.max(s.from, s.to) };
    // While typing, the caret counts in the words typed, not the ones last staged.
    return wordAt(e && e.block === b.block_index ? draft() : b.text, s.from) ?? { from: s.from, to: s.from };
  });
  const toolFormat = createMemo(() => {
    const b = toolParagraph();
    const r = toolRange();
    if (!b || !r) return null;
    // A caret between words has nothing of its own: no tool shows as on.
    if (r.from === r.to && editing()) return null;
    return selectionFormat(engineOf().get(b.block_index), r.from, r.to);
  });
  /** The alignment of the paragraph the tools act on, for the tool that is on. */
  const toolAlign = createMemo(() => {
    const b = toolParagraph();
    return b ? alignmentShown(engineOf().get(b.block_index), directionOf(b).dir) : null;
  });

  /** The edit box's selection, kept as it moves, so the tools show what it holds. */
  const trackBox = (ta: HTMLTextAreaElement) => {
    const at = editNow;
    if (!at || editor !== ta) return;
    setBoxSel({ block: at.block, from: ta.selectionStart, to: ta.selectionEnd });
    // Where the caret is now: the box drawn again by its own auto-save opens it there (`mountEditor`).
    editNow = { ...at, caret: ta.selectionStart, end: ta.selectionEnd };
  };

  const capture = () => {
    const at = editNow;
    if (at && editor) captured = { block: at.block, from: editor.selectionStart, to: editor.selectionEnd };
    capturedCell = cellNow ? { ...cellNow, ...(untrack(cellSel) ?? { from: 0, to: 0 }) } : null;
  };

  /**
   * A run format on the words the tools act on: the edit box's selection (taken as the tool was pressed), else the
   * words selected on the page. A caret formats the word it is in, as Word does; a caret between words, or a paragraph
   * merely clicked, formats nothing. `patch` may read the words first (Clear formatting sends only what they carry).
   * Returns the words it applied to (null when nothing was staged).
   */
  async function runFormat(label: string, patch: RunFormat | ((engine: EngineDocBlock | null, from: number, to: number) => RunFormat | null)): Promise<Range16 | null> {
    const origin = captured ?? sel();
    captured = null;
    if (!origin) {
      props.api.say(DOCS_WORDS.selectFirst);
      return null;
    }
    // A caret between words formats nothing: the box (and the typing in it) is left exactly as it is.
    if (origin.from === origin.to && !wordAt(editNow?.block === origin.block ? draftNow : (blockAt(origin.block)?.text ?? ""), origin.from)) return null;
    const entered = await behindWords();
    const b = blockAt(origin.block);
    if (!b || b.kind !== "paragraph" || lockedAt(b.block_index)) return null;
    // Offsets past the text (it changed meanwhile) are not guessed at.
    if (origin.to > b.text.length || origin.from > b.text.length) return null;
    const lo = Math.min(origin.from, origin.to);
    const hi = Math.max(origin.from, origin.to);
    const words = lo === hi ? wordAt(b.text, lo) : { from: lo, to: hi };
    if (!words) return null;
    const range = { block: b.block_index, ...words };
    const fmt = typeof patch === "function" ? patch(engineOf().get(b.block_index) ?? null, range.from, range.to) : patch;
    if (!fmt) return null;
    const ok = await props.api.stage(label, runFormatOps(b.block_index, b.text, range.from, range.to, fmt), entered);
    setSel(null);
    return ok ? range : null;
  }

  async function format(key: keyof typeof FORMAT_LABELS, on: boolean): Promise<Range16 | null> {
    const patch: RunFormat = {};
    patch[key] = on;
    return runFormat(FORMAT_LABELS[key], patch);
  }

  async function onParagraph(label: string, make: (b: DocBlock) => OfficePatch[]): Promise<boolean> {
    const i = toolBlock();
    if (i === null) return false;
    const entered = await behindWords();
    const b = blockAt(i);
    if (!b || b.kind !== "paragraph" || lockedAt(i)) return false;
    const ops = make(b);
    return ops.length > 0 && (await props.api.stage(label, ops, entered));
  }

  /**
   * A new paragraph after the one the tools act on (or the last), its caret in it: Insert's paragraph below, a heading
   * (`styleId`), or a list item (`numId`), each one undo step.
   */
  async function insertParagraph(styleId?: string, numId?: number): Promise<void> {
    const entered = await behindWords();
    const list = liveDoc()?.blocks ?? [];
    const i = toolBlock() ?? (list.length ? list[list.length - 1]!.block_index : null);
    const b = i === null ? undefined : blockAt(i);
    const at = i === null ? 0 : i + 1;
    const ops = [...insertParagraphOps(i, "", styleId ?? nextParagraphStyle(b?.style_id), bidiAfter(i)), ...(numId ? listOps(at, numId) : [])];
    const ok = await props.api.stage(numId ? "New list item" : styleId ? "New heading" : "New paragraph", ops, entered);
    if (ok) startEdit(at, 0, true);
  }

  // On opening, the tools act on the first paragraph that can be edited (as Docs' caret starts at the top), so they are
  // ready; no edit box opens, so no keyboard rises on a phone.
  createEffect(
    () => (editable() && !props.compact ? blocks().find((b) => b.kind === "paragraph" && !lockedAt(b.block_index))?.block_index ?? null : null),
    (first) => {
      if (first !== null && untrack(current) === null) setCurrent(first);
    },
  );

  // ------------------------------------------------------------------------------------------------ Docs / Word tools

  /** The file's facts once read (null where they are not to be had). */
  const known = () => facts() ?? null;
  const ids = createMemo(() => styleIds(known()));
  /** The paragraph style the tools' paragraph has, as Docs names it. */
  const styleWord = () => docsStyleLabel(toolParagraph()?.style_id, known());
  /** The list the tools' paragraph is in, as the engine draws it. */
  const toolList = () => {
    const b = toolParagraph();
    return b ? (engineOf().get(b.block_index)?.lst ?? null) : null;
  };
  /** The size and colour the tools show: the words' own, else what the paragraph's style gives them. */
  const toolLook = createMemo(() => {
    const b = toolParagraph();
    const r = toolRange();
    if (!b || !r) return { sizePt: null as number | null, color: null as string | null, mixedSize: false };
    const look = selectionLook(engineOf().get(b.block_index), r.from, r.to);
    return { sizePt: look.mixedSize ? null : (look.sizePt ?? styleSizePt(known(), b.style_id)), color: look.color ?? styleColor(known(), b.style_id), mixedSize: look.mixedSize };
  });
  const sizeWord = () => {
    const l = toolLook();
    return l.sizePt === null ? (l.mixedSize ? "–" : "11") : String(l.sizePt);
  };
  /** The tools act on nothing now: no paragraph, an edit in flight, or editing off (a save, a conflict, held edits), as Sheets' `off()`. */
  const noTools = () => !toolParagraph() || props.api.busy() || !props.api.canEdit();

  async function setSize(pt: number): Promise<Range16 | null> {
    return runFormat(DOCS_WORDS.size, { size_pt: pt });
  }
  async function stepSize(dir: 1 | -1): Promise<Range16 | null> {
    return setSize(stepFontSize(toolLook().sizePt ?? 11, dir));
  }
  async function setColor(hex: string): Promise<Range16 | null> {
    return runFormat(DOCS_WORDS.color, { color: hex });
  }
  /** Takes off the bold, italic and lines the words carry; their size and colour stay the style's (`clearFormat`). */
  async function clearFormatting(): Promise<Range16 | null> {
    return runFormat(DOCS_WORDS.clear, clearFormat);
  }
  async function setStyle(key: DocStyleKey): Promise<boolean> {
    const id = ids()[key];
    if (!id) return false;
    return onParagraph(t("deliverables.write.style"), (b) => paragraphStyleOps(b.block_index, id));
  }
  async function setAlign(a: (typeof ALIGNMENTS)[number]["id"]): Promise<boolean> {
    return onParagraph(t("deliverables.ed.align"), (b) => alignmentOps(b.block_index, a));
  }
  /** The file's lists: undefined while it is read, null where they could not be read. */
  const lists = () => (facts() === undefined ? undefined : (facts()?.lists ?? null));
  /** A list on, or off when the paragraph is already in one of that kind (`num_id` 0: none), at its own level. */
  async function toggleList(kind: "bullet" | "number" | "none"): Promise<boolean> {
    const on = toolList();
    const l = lists();
    const numId = kind === "none" || on === kind ? 0 : ((kind === "bullet" ? l?.bullet : l?.number) ?? null);
    if (numId === null) {
      if (listMissing(kind === "number" ? "number" : "bullet")) props.api.say(kind === "bullet" ? DOCS_WORDS.noBullets : DOCS_WORDS.noNumbers);
      return false;
    }
    if (numId === 0 && !on) return false;
    const level = Math.max(0, Math.min(8, toolParagraph() ? (engineOf().get(toolParagraph()!.block_index)?.ilvl ?? 0) : 0));
    return onParagraph(kind === "none" || numId === 0 ? DOCS_WORDS.noList : kind === "bullet" ? DOCS_WORDS.bulleted : DOCS_WORDS.numbered, (b) => listOps(b.block_index, numId, level));
  }
  /** Said only once the file is read and holds no list of that kind (never while it is still being read). */
  const listMissing = (kind: "bullet" | "number") => {
    const l = lists();
    return !!l && (kind === "bullet" ? l.bullet : l.number) === null;
  };
  /** A list tool can act: the file's list of that kind is known, or the paragraph is in one (to take it off). */
  const listReady = (kind: "bullet" | "number") => toolList() === kind || !!(kind === "bullet" ? lists()?.bullet : lists()?.number);

  // ------------------------------------------------------------------------------------------------ Docs 1E (Iter 2C)

  /**
   * The font, highlight, line spacing and indent the tools show: each read back from the paragraph as the engine draws
   * the bytes (`font`, `hl` on a run; `line`, `indL` on the paragraph), so a tool shows what the file now holds.
   */
  const toolFont = createMemo(() => {
    const b = toolParagraph();
    const r = toolRange();
    return b && r ? (selectionFont(engineOf().get(b.block_index), r.from, r.to) ?? ownRunValue(ownFormat(b), b.text, r.from, r.to, "font_family")) : null;
  });
  const toolHighlight = createMemo(() => {
    const b = toolParagraph();
    const r = toolRange();
    if (!b || !r) return null;
    const drawn = selectionHighlight(engineOf().get(b.block_index), r.from, r.to);
    if (drawn !== null) return drawn;
    // Not drawn yet: the paragraph's own runs, as `crates/office` reads them.
    const own = ownRunValue(ownFormat(b), b.text, r.from, r.to, "highlight_color")?.toLowerCase();
    return own ? (HIGHLIGHTS.find((h) => h.name.toLowerCase() === own)?.name ?? (own === "none" ? "none" : null)) : null;
  });
  const toolSpacing = () => {
    const b = toolParagraph();
    return b ? lineSpacingShown(engineOf().get(b.block_index), ownFormat(b)) : null;
  };
  const toolIndent = () => {
    const b = toolParagraph();
    return b ? indentOf(engineOf().get(b.block_index), ownFormat(b)) : 0;
  };
  const fontWord = () => toolFont() ?? DOCS_WORDS.font;
  const highlightHex = () => HIGHLIGHTS.find((h) => h.name === toolHighlight())?.hex ?? null;

  async function setFont(family: string): Promise<Range16 | null> {
    const f = fontName(family);
    return f ? runFormat(DOCS_WORDS.font, { font_family: f }) : null;
  }
  async function setHighlight(name: string): Promise<Range16 | null> {
    const h = highlightName(name);
    return h ? runFormat(DOCS_WORDS.highlight, { highlight_color: h }) : null;
  }
  async function setSpacing(multiple: number): Promise<boolean> {
    return onParagraph(DOCS_WORDS.lineSpacing, (b) => lineSpacingOps(b.block_index, multiple));
  }
  /** Half an inch in or out (Docs' indent tools), never past the margin: nothing is staged where it would not move. */
  async function indentBy(dir: 1 | -1): Promise<boolean> {
    return onParagraph(dir > 0 ? DOCS_WORDS.indentMore : DOCS_WORDS.indentLess, (b) => {
      const now = indentOf(engineOf().get(b.block_index), ownFormat(b));
      const next = stepIndent(now, dir);
      return next === now ? [] : indentOps(b.block_index, next);
    });
  }

  /** Inserting stays off while an edit is applied, Pages is shown, or the file cannot be edited here. */
  const noInsert = () => !props.api.canEdit() || props.api.busy() || pagesOn();
  /** Where Insert puts a table or a line: after the paragraph or table the tools act on, else after the last block. */
  const insertAfter = (): number | null => {
    const list = liveDoc()?.blocks ?? [];
    return toolBlock() ?? (list.length ? list[list.length - 1]!.block_index : null);
  };
  /** A block inserted as one undo step, once what a box holds is staged. */
  async function insertBlock(label: string, make: (after: number | null) => OfficePatch[]): Promise<boolean> {
    if (cellNow) commitCell();
    const entered = await behindWords();
    const ops = make(insertAfter());
    return ops.length > 0 && (await props.api.stage(label, ops, entered));
  }
  const insertTable = (rows: number, cols: number) => insertBlock(DOCS_WORDS.insertTable, (at) => insertTableOps(at, rows, cols));
  const insertRule = () => insertBlock(DOCS_WORDS.rule, (at) => horizontalRuleOps(at));

  /**
   * Insert › Image (Track 5A): where the engine takes a picture (`docx_insert_image` in the capability map) and an
   * insert may be made at all. The file picker is the platform's own; what it gives is checked here first (a PNG, JPEG
   * or GIF of at most 10 MiB and 16384 px a side, as the engine takes), then sized as the engine would (its pixels at
   * 96 DPI, shrunk to the page's text width and 9 in), and put in a paragraph of its own after the paragraph or table
   * the tools act on (else the last block): one undo step, drawn at once in Edit and in Pages.
   */
  const imageOff = () => noInsert() || !(props.api.view().inspection.capabilities?.operations ?? []).includes("docx_insert_image");
  let imageInput: HTMLInputElement | undefined;
  function pickImage(): void {
    if (untrack(imageOff) || !imageInput) return;
    imageInput.value = "";
    imageInput.click();
  }
  /** Every save, edit, Undo or Redo asked so far run, and its signals written through, so what reads them is current. */
  const settledEdits = async () => {
    await props.api.session.idle();
    flush();
  };

  async function insertImage(file: File): Promise<boolean> {
    if (untrack(imageOff)) return false;
    if (file.size > IMAGE_MOST.bytes) {
      props.api.say(DOCS_WORDS.imageTooBig);
      return false;
    }
    let bytes = new Uint8Array(await file.arrayBuffer());
    let facts = imageFacts(bytes);
    if (!facts) {
      props.api.say(DOCS_WORDS.imageKind);
      return false;
    }
    // A phone's portrait photo (landscape pixels, EXIF Orientation 6) turned upright first (P2): the engine and Word
    // read neither the tag nor anything but the pixels, so the bytes themselves are made upright, never the extent.
    // Where it cannot be, it goes in as it came, and the person is told.
    let sideways = false;
    const orientation = facts.mime === "image/jpeg" ? jpegOrientation(bytes) : 1;
    if (orientation !== 1) {
      const upright = await uprightJpeg(file, IMAGE_MOST.bytes, { width: facts.width, height: facts.height, orientation });
      const uprightFacts = upright ? imageFacts(upright) : null;
      if (upright && uprightFacts) {
        bytes = upright;
        facts = uprightFacts;
      } else sideways = true;
    }
    const width = (await docxTextWidthEmu(untrack(props.api.view).bytes).catch(() => null)) ?? DOC_TEXT_WIDTH_EMU;
    // The reads took time: the file may have turned view only, or a save or an edit be on its way (waited out once).
    if (!(await readyOnceSettled(() => !untrack(imageOff), () => untrack(props.api.mayEdit), settledEdits))) {
      props.api.say(untrack(props.api.mayEdit) ? IMAGE_WORDS.retry : IMAGE_WORDS.viewOnly);
      return false;
    }
    const size = imageFitEmu(facts, { width, height: DOC_IMAGE_MAX_HEIGHT_EMU });
    if (!size) {
      props.api.say(IMAGE_WORDS.retry);
      return false;
    }
    const data = base64Of(bytes);
    let placed = null as number | null;
    const ok = await insertBlock(DOCS_WORDS.insertImage, (at) => {
      placed = at === null ? 0 : at + 1;
      // The engine names it (`Picture N`): the person's own file name is never written into a file others read.
      return insertImageOps(at, data, size);
    });
    // Refused: the engine's reason is already said in the notice line.
    if (ok && sideways) props.api.say(sidewaysWords(props.api.session.state.kept, SESSION_WORDS.notKept));
    if (ok && placed !== null) {
      // The tools act on the picture's paragraph next (a second picture goes after it), and it is brought into view.
      const at = placed;
      setSel(null);
      setCurrent(at);
      requestAnimationFrame(() => article?.querySelector(`[data-block="${at}"]`)?.scrollIntoView({ block: "nearest" }));
    }
    return ok;
  }

  /** A column tool by the side it is named for, as the columns are drawn: a table set right to left has the next column on the left. */
  const asDrawn = (id: TableTool, block: number): TableTool => (!rtlTables().has(block) ? id : id === "col-left" ? "col-right" : id === "col-right" ? "col-left" : id);
  /** What a table tool stages for the cell the caret is in: nothing where the engine would refuse it (a table's only row or column). */
  const tableToolOps = (id: TableTool, at: { block: number; row: number; col: number }, rows: number, cols: number): OfficePatch[] => {
    switch (id) {
      case "row-above":
        return tableRowOps("insert", at.block, at.row, rows);
      case "row-below":
        return tableRowOps("insert", at.block, at.row + 1, rows);
      case "row-delete":
        return tableRowOps("delete", at.block, at.row, rows);
      case "col-left":
        return tableColOps("insert", at.block, at.col, cols);
      case "col-right":
        return tableColOps("insert", at.block, at.col + 1, cols);
      case "col-delete":
        return tableColOps("delete", at.block, at.col, cols);
    }
  };
  const tableToolOff = (id: TableTool) => {
    const at = tableAt();
    const t = at ? tables().get(at.block) : undefined;
    // A cell past the rows (or columns) drawn is never acted on: its tools are off.
    if (!at || !t || noInsert() || lockedAt(at.block) || !tableCellDrawn(t, at)) return true;
    const { rows, cols } = tableShape(t);
    return tableToolOps(asDrawn(id, at.block), at, rows, cols).length === 0;
  };
  /** A row or column in or out of the table the caret is in, one undo step; the caret stays in its cell as it moves. */
  async function tableTool(id: TableTool): Promise<boolean> {
    const at = untrack(tableAt);
    if (!at) return false;
    if (cellNow) commitCell();
    const entered = props.api.asked?.();
    await pendingCommit;
    // The cell's words refused and back in their box: no row moves under them.
    if (cellNow) return false;
    const t = (liveDoc()?.tables ?? []).find((x) => x.block_index === at.block);
    if (!t || lockedAt(at.block)) return false;
    const { rows, cols } = tableShape(t);
    const drawn = untrack(() => asDrawn(id, at.block));
    const ops = tableToolOps(drawn, at, rows, cols);
    if (!ops.length || !(await props.api.stage(TABLE_TOOLS.find((x) => x.id === id)!.label, ops, entered))) return false;
    // The cell moves with what was put in or taken out; moved past the rows (or columns) drawn, the tools go with it.
    const next = cellAfterTableTool(t as DocTableWithCells, drawn, at);
    setTableAt(next ? { block: at.block, ...next } : null);
    return true;
  }

  /**
   * Puts the selection back on the formatted words once they are drawn again, so the next format finds them. Not when
   * the page was pressed since the tool began (`since`, its `presses` then): the selection is that press's.
   */
  function reselect(r: Range16, since: number): void {
    if (presses !== since) return;
    const held = { r, until: performance.now() + RESELECT_MS };
    pendingSel = held;
    let tries = 0;
    const put = () => {
      if (pendingSel !== held) return;
      // The engine streams the paragraph's runs again after an edit: wait for them a few frames.
      if (!applySel(r) && tries++ < 6) requestAnimationFrame(put);
    };
    requestAnimationFrame(put);
  }

  /** Selects the words `r` on the page as they are drawn now; false when they are not drawn (yet). */
  function applySel(r: Range16): boolean {
    const text = article?.querySelector(`[data-block="${r.block}"] [data-text]`);
    const range = text && r.to > r.from ? rangeIn(text, r.from, r.to) : null;
    if (!range) return false;
    const s = window.getSelection();
    s?.removeAllRanges();
    s?.addRange(range);
    setSel(r);
    setCurrent(r.block);
    return true;
  }

  // An edited paragraph is drawn again, by the document's own word and then by the engine's: each time, the words
  // formatted a moment ago are selected again on what is drawn now, so the highlight never falls away under the next tool.
  createEffect(
    () => ({ page: blocks(), drawn: engineBlocks() }),
    () => {
      const held = pendingSel;
      if (!held) return;
      if (performance.now() > held.until) {
        pendingSel = null;
        return;
      }
      requestAnimationFrame(() => {
        if (pendingSel === held) applySel(held.r);
      });
    },
  );

  /** The DOM range of UTF-16 offsets `from..to` in a paragraph's drawn text. */
  function rangeIn(text: Element, from: number, to: number): Range | null {
    const walker = document.createTreeWalker(text, NodeFilter.SHOW_TEXT);
    const range = document.createRange();
    let at = 0;
    let started = false;
    for (let n = walker.nextNode() as Text | null; n; n = walker.nextNode() as Text | null) {
      const len = n.data.length;
      if (!started && from <= at + len) {
        range.setStart(n, from - at);
        started = true;
      }
      if (started && to <= at + len) {
        range.setEnd(n, to - at);
        return range;
      }
      at += len;
    }
    return null;
  }

  /**
   * Runs a tool, a menu item or a shortcut on the words they act on, whichever way it was pressed. The edit box's
   * selection is taken first (or the one taken as a toolbar or menu was pressed): words formatted stay selected and
   * drawn, so the next format finds them; anything else puts the caret back where it was, so typing goes on. Not when
   * the page was pressed meanwhile: that press has the caret, and the box it opened may hold words typed since
   * (in this same paragraph too: it stays open as the tool's edit draws that again, `onBlur`).
   */
  async function keep(run: () => Promise<Range16 | boolean | null>): Promise<void> {
    const box = editNow && editor ? { block: editNow.block, from: editor.selectionStart, to: editor.selectionEnd } : captured;
    if (box) captured = box;
    const since = presses;
    const ran = run();
    toolRun = ran;
    const r = await ran;
    captured = null;
    if (presses !== since) return;
    // A caret in the box: typing goes on where it was, whatever the tool did (the format shows once the box closes).
    if (box && box.from === box.to) {
      if (!editNow) startEdit(box.block, box.from, true);
    } else if (r && typeof r === "object" && r.to > r.from) reselect(r, since);
    else if (box && r) startEdit(box.block, Math.min(box.from, box.to), true, Math.max(box.from, box.to));
  }

  async function act(a: DocsAction): Promise<void> {
    switch (a) {
      case "bold":
      case "italic":
      case "underline":
      case "strike":
        return keep(() => format(a, !toolFormat()?.[a]));
      case "size-up":
        return keep(() => stepSize(1));
      case "size-down":
        return keep(() => stepSize(-1));
      case "clear":
        return keep(() => clearFormatting());
      case "align-left":
      case "align-center":
      case "align-right":
      case "align-justify":
        return keep(() => setAlign(a.slice(6) as (typeof ALIGNMENTS)[number]["id"]));
      case "list-bullet":
        return keep(() => toggleList("bullet"));
      case "list-number":
        return keep(() => toggleList("number"));
      case "style-normal":
      case "style-h1":
      case "style-h2":
      case "style-h3":
        return keep(() => setStyle(a === "style-normal" ? "normal" : (a.slice(6) as DocStyleKey)));
      case "undo":
      case "redo":
        undoRedo(a === "redo");
        return;
      case "word-count":
        setWordCountOpen(true);
        return;
      case "link":
        return openLink();
    }
  }

  /** Whether a key press is this editor's: in it, or on the page while its words are selected. */
  const mine = (e: KeyboardEvent): boolean => {
    const t = e.target;
    if (!(t instanceof Node)) return false;
    // A phone's Find, its Alt text and its strip stand in the surface's own bars, outside the editor: their keys (⌘G,
    // Ctrl+H, and ⌘B on the match Find left selected, the keys back on the strip's Find) are the editor's too.
    if ((wrap && wrap.contains(t)) || inFind(t) || t === altInput || !!toolRowEl()?.contains(t)) return true;
    if (t !== document.body && t !== document.documentElement) return false;
    return wordsPicked();
  };
  /** Words selected on the page now, as the browser has them: never `sel`, which outlives a press beside the text. */
  const wordsPicked = (): boolean => {
    const s = window.getSelection();
    return !!(article && s && s.rangeCount > 0 && !s.isCollapsed && article.contains(s.anchorNode));
  };

  /**
   * Docs' and Word's shortcuts, heard first (the window's capture phase) and kept: a shortcut this editor runs reaches
   * no other listener, so ⌘\ never folds the sidebar and ⌘Z undoes the document before an Undo toast hears it. Word
   * count works on any document; the rest only where it can be edited. A field of its own (a table cell) keeps its
   * keys; the paragraph box keeps its own Undo and Redo. A held key repeats nothing but Undo and Redo.
   */
  const onShortcut = (e: KeyboardEvent) => {
    if (composing(e)) return;
    if (e.defaultPrevented || props.compact || !mine(e)) return;
    // Find (⌘F), Find and replace (⌘⇧H, Ctrl+H) and its steps (⌘G, ⌘⇧G): this editor's own bar, on any document.
    const fk = ownFind() ? docFindKey({ key: e.key, code: e.code, metaKey: e.metaKey, ctrlKey: e.ctrlKey, shiftKey: e.shiftKey, altKey: e.altKey, altGraph: e.getModifierState?.("AltGraph") }) : null;
    if (fk && (fk === "find" || fk === "replace" || findOpen())) {
      e.preventDefault();
      e.stopPropagation();
      if (fk === "find" || fk === "replace") openFindBar(fk === "replace");
      else findStep(fk === "next" ? 1 : -1);
      return;
    }
    if (reviewKey(e)) return;
    // The editor itself has the keys (a press on the paper's margin or the ground beside it, or Find just closed): as on
    // the page's body, only Find's are its own unless words are selected. ⌘K is the app's Search, ⌘\ the sidebar's.
    if (e.target === wrap && !wordsPicked()) return;
    const a = docsShortcut({ key: e.key, code: e.code, metaKey: e.metaKey, ctrlKey: e.ctrlKey, shiftKey: e.shiftKey, altKey: e.altKey, altGraph: e.getModifierState?.("AltGraph") });
    if (!a) return;
    const t = e.target as Element;
    const inBox = !!t.closest?.(".dlv-office-edit");
    if (t.closest?.("input, textarea") && !inBox) return;
    if (inBox && (a === "undo" || a === "redo")) return;
    if (a !== "word-count" && !editable()) return;
    if (pagesOn() && a !== "word-count" && a !== "undo" && a !== "redo") return;
    // ⌘K is Link's only where there is something to link; anywhere else the app's own ⌘K (Search) has it.
    if (a === "link" && !linkKeyWanted(t)) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.repeat && a !== "undo" && a !== "redo") return;
    void act(a);
  };
  if (typeof window !== "undefined") {
    window.addEventListener("keydown", onShortcut, true);
    onCleanup(() => window.removeEventListener("keydown", onShortcut, true));
  }

  // ------------------------------------------------------------------------------------------------ menus' own actions

  const host = useDeliverableHost();
  /** File › Download: the surface's own (the saved revision, through the host), never a second copy of its own. */
  const download = () => void host?.download?.();
  /**
   * Edit › Find in file, the strip's Find and ⌘F: this editor's own Find bar (Iter 3B) wherever it draws its chrome; a
   * card and Compare's side keep the surface's own Find in file, opened as its own key opens it.
   */
  const openFind = () => openFindBar(false);
  /** Edit › Find and replace, ⌘⇧H (Ctrl+H): the bar with its Replace row open. */
  const openReplace = () => openFindBar(true);
  const hostFind = () => {
    void commitEdit();
    if (pagesOn()) showFlow();
    const mac = apple();
    wrap?.dispatchEvent(new KeyboardEvent("keydown", { key: "f", code: "KeyF", metaKey: mac, ctrlKey: !mac, bubbles: true, cancelable: true }));
  };
  const selectAll = () => {
    if (editNow && editor) {
      editor.select();
      trackBox(editor);
      return;
    }
    if (!article) return;
    setSel(null);
    window.getSelection()?.selectAllChildren(article);
  };
  /**
   * Show outline: one state at every width. From 900px of surface it stands beside the page (220px, sticky); under
   * 900px it is the list over the page. The Outline tool and View › Show outline both say it.
   */
  function showOutline(on: boolean): void {
    setOutlineHidden(!on);
    setOutlineOpen(on);
  }
  const toggleOutline = () => showOutline(outlineHidden());
  /** The list lies over the page (under 900px of surface): a heading picked from it puts it away. */
  const outlineOver = () => !!wrap && wrap.clientWidth < OUTLINE_BESIDE_MIN;

  // The header's height, for what sticks under it (the ruler, the outline).
  createEffect(
    () => !props.compact,
    (on) => {
      if (!on || typeof ResizeObserver === "undefined") return;
      const head = wrap?.querySelector<HTMLElement>(".dlv-docs-head");
      if (!head || !wrap) return;
      const w = wrap;
      const ro = new ResizeObserver(() => w.style.setProperty("--dlv-docs-head", `${Math.round(head.getBoundingClientRect().height)}px`));
      ro.observe(head);
      return () => ro.disconnect();
    },
  );

  /**
   * The strip says which of its ends has more past it (`data-more`, `data-scrolled`) for its fades, as a workbook's does
   * (ChromeTools.tsx `watchScrollEnds`, right to left too): watched by this effect, so a strip drawn again (Pages, a
   * phone's foot) is watched again, and the ref only keeps its element (ref-scope).
   */
  createEffect(
    () => toolRowEl(),
    (el) => (el ? watchScrollEnds(el) : undefined),
  );

  async function deleteParagraph(): Promise<void> {
    const i = toolBlock();
    if (i === null) return;
    // The paragraph goes: whatever its box held goes with it.
    edit(null);
    const entered = props.api.asked?.();
    syncDraft();
    await pendingCommit;
    const b = blockAt(i);
    if (!b || b.kind !== "paragraph" || lockedAt(i)) return;
    if (await props.api.stage("Delete paragraph", deleteParagraphOps(b.block_index, b.text), entered)) {
      setCurrent(null);
      setSel(null);
    }
  }

  // ------------------------------------------------------------------------------------------------ Find & Replace (Iter 3B)

  const [findOpen, setFindOpen] = createSignal(false, { ownedWrite: true });
  const [replaceOpen, setReplaceOpen] = createSignal(false, { ownedWrite: true });
  /** How many times this Find was asked for with Replace (`MobileFind`'s `unfoldReplace`); 0 for Find alone. */
  const [replaceAsked, setReplaceAsked] = createSignal(0, { ownedWrite: true });
  const [findQuery, setFindQuery] = createSignal("", { ownedWrite: true });
  const [replaceWith, setReplaceWith] = createSignal("", { ownedWrite: true });
  const [matchCase, setMatchCase] = createSignal(false, { ownedWrite: true });
  const [findAt, setFindAt] = createSignal(0, { ownedWrite: true });
  /** Matches the last Replace all left as they are (kept blocks, cut cells): a quiet count until the search changes. */
  const [findKept, setFindKept] = createSignal(0, { ownedWrite: true });
  /** Matches the last Replace all had no room for before a save (the session's operations): a count, until the search changes. */
  const [findLeft, setFindLeft] = createSignal(0, { ownedWrite: true });
  const clearFindCounts = () => {
    setFindKept(0);
    setFindLeft(0);
  };
  let findInput: HTMLInputElement | undefined;
  let replaceInput: HTMLInputElement | undefined;
  let findBarEl: HTMLDivElement | undefined;
  /** A phone's Replace row (`MobileFind`), drawn in the surface's bottom bar: Find's other part there. */
  let findFootEl: HTMLDivElement | undefined;
  /** Whether a node is in Find, either part of it. */
  const inFind = (n: Node | null | undefined): boolean => !!n && (!!findBarEl?.contains(n) || !!findFootEl?.contains(n));
  const findKey = `docfind-${++findKeys}`;
  /**
   * Where the keys go back to when Find closes: the paragraph box it was opened from (its words), the table cell it was
   * typed in (its box is gone the moment Find opens: opened again), else that element.
   */
  let findReturn: { box: Range16 } | { cell: { block: number; row: number; col: number } } | { el: HTMLElement } | null = null;
  /**
   * The place the next search starts from (the caret, the words picked, just past the words a Replace wrote): the match
   * at or after it is the first.
   */
  let seekFrom: DocPlace | null = null;
  /** The match last brought into view: only a new one moves the page. */
  let revealed = "";

  /** This editor draws its own Find where it draws its chrome; a card and Compare's side keep the surface's. */
  const ownFind = () => !props.compact && props.placement !== "compare";
  /** The drawing as Find reads it (`DrawnOf`): each block's engine block, or `undefined` while nothing is drawn. */
  const shownDrawn = createMemo<DrawnOf>(() => {
    if (!engineBlocks().length || redrawing()) return () => undefined;
    const of = engineOf();
    return (index) => (of.has(index) ? (of.get(index) ?? null) : undefined);
  });
  const matches = createMemo<DocMatch[]>(() => (findOpen() && ownFind() ? findInDocument(blocks(), tables(), findQuery(), { matchCase: matchCase(), locked: lockedAt, drawn: shownDrawn() }) : []));
  const activeMatch = (): DocMatch | null => {
    const list = matches();
    return list.length ? list[Math.min(findAt(), list.length - 1)]! : null;
  };
  /** The matches as the session holds the document now: what Replace writes against (`expect_text`), never a draw behind it. */
  const liveMatches = (): DocMatch[] => {
    const d = liveDoc();
    const live = new Map<number, DocTableWithCells>((d?.tables ?? []).map((t) => [t.block_index, t as DocTableWithCells]));
    const list = (d?.blocks ?? []).slice(0, DOC_BLOCKS_MOST);
    const drawn = untrack(redrawing) ? [] : untrack(engineBlocks);
    const aligned = drawn.length ? alignBlocks(list, drawn) : [];
    const at = new Map(list.map((b, k) => [b.block_index, k]));
    const of: DrawnOf = (index) => (!drawn.length || !at.has(index) ? undefined : (aligned[at.get(index)!] ?? null));
    return findInDocument(list, live, untrack(findQuery), { matchCase: untrack(matchCase), locked: lockedAt, drawn: of });
  };
  const sameMatch = (a: DocMatch, b: DocMatch) => a.block === b.block && a.from === b.from && a.to === b.to && a.cell?.row === b.cell?.row && a.cell?.col === b.cell?.col;

  function openFindBar(replace: boolean): void {
    if (!ownFind()) return hostFind();
    if (untrack(linkTarget)) closeLink(false);
    // A drawer or a sheet would stand over Find's bar and the matches: it gives way.
    if (untrack(reviewShown) && !untrack(reviewBeside)) closeReview(false);
    const withReplace = replace && editable();
    // ⌘F again in the bar itself: its query stays as typed, never the page's older selection.
    const inBar = inFind(document.activeElement);
    // The cell being typed in (its box goes when it commits, below): where the search starts, and where Escape goes back.
    const cellAt = cellNow ? { ...cellNow } : null;
    // The words selected (in the box or on the page) are what Find looks for first, as Docs and Word do.
    const box = editNow && editor ? { block: editNow.block, from: Math.min(editor.selectionStart, editor.selectionEnd), to: Math.max(editor.selectionStart, editor.selectionEnd) } : null;
    const page = inBar ? null : untrack(sel);
    const pickedIn = box ?? (page && page.from !== page.to ? { block: page.block, from: Math.min(page.from, page.to), to: Math.max(page.from, page.to) } : null);
    const pickedText = pickedIn ? (box ? draftNow : (blockAt(pickedIn.block)?.text ?? "")).slice(pickedIn.from, pickedIn.to) : "";
    if (!untrack(findOpen)) {
      const active = document.activeElement;
      // What opened it anywhere in the surface (the strip's Find, Expanded's bar Find), never a menu's item, which goes
      // as its menu closes: the keys go back to it as Find closes. The editor itself (a press on the page) opened nothing.
      const scope = wrap?.closest(".dlv") ?? wrap;
      const opener = active instanceof HTMLElement && active.isConnected && scope?.contains(active) && active !== wrap && !inFind(active) && !active.closest('[role="menu"],[role="menuitem"]') ? active : null;
      // A cell's box goes the moment it commits (below): the cell itself is remembered, to open again.
      findReturn = box ? { box } : cellAt ? { cell: cellAt } : opener ? { el: opener } : null;
    }
    if (cellNow) commitCell();
    void commitEdit();
    if (pagesOn()) showFlow();
    const picked = pickedText && pickedText.length <= 200 && !/[\r\n]/.test(pickedText) ? pickedText : "";
    if (picked) {
      seekFrom = { block: pickedIn!.block, from: pickedIn!.from };
      setFindQuery(picked);
      clearFindCounts();
    } else if (!untrack(findOpen)) seekFrom = cellAt ? { block: cellAt.block, cell: { row: cellAt.row, col: cellAt.col }, from: 0 } : { block: untrack(current) ?? 0, from: box?.from ?? 0 };
    // Opened afresh for Find alone, a short bar's Replace is folded, whatever the last one asked.
    if (replace && chromeEdit()) setReplaceAsked((n) => n + 1);
    else if (!untrack(findOpen)) setReplaceAsked(0);
    setFindOpen(true);
    if (withReplace) setReplaceOpen(true);
    // The words to find already there (picked, or the last search): Replace with takes the keys; else Find does. Each
    // field is the one drawn now (a bar drawn again leaves the last one's behind), waited for a few frames.
    const toReplace = withReplace && !!(picked || untrack(findQuery));
    const focusField = (tries = 0) => {
      const field = toReplace ? replaceInput : findInput;
      if (field?.isConnected) {
        field.focus({ preventScroll: true });
        field.select();
      } else if (tries < 6) requestAnimationFrame(() => focusField(tries + 1));
    };
    queueMicrotask(() => focusField());
  }

  /** Find put away: its marks go, and the keys go back where they were (the box: on the match it was at, selected). */
  function closeFind(): void {
    const m = untrack(activeMatch);
    const inBar = inFind(document.activeElement);
    // A phone's Find: its bars give way to the top bar's slots and the strip once it has gone (drawn in a frame).
    const phone = untrack(mobileFind);
    setFindOpen(false);
    setReplaceOpen(false);
    clearFindCounts();
    revealed = "";
    findPainted.delete(findKey);
    repaintFind();
    const back = findReturn;
    findReturn = null;
    // A box or a cell that does not open again (held, or read only since) leaves the keys nowhere: seen to once drawn.
    if (back && !("el" in back)) keepKeys(findFallback);
    // Opened from a paragraph's box or a cell's: the keys go to the match it was on, whichever kind it is (a paragraph's
    // box or a cell's, its words selected); a match that may not be written, or none, sends them back where they were.
    if (back && ("box" in back || "cell" in back)) {
      if (m?.editable && !m.cell) return startEdit(m.block, m.from, false, m.to);
      // A cell's box is one line: a cell of more than one (two paragraphs, a line break) is never opened in it.
      const oneLine = (text: string | null) => (text !== null && !text.includes("\n") ? text : null);
      if (m?.editable && m.cell) {
        const text = oneLine(editableCellText(liveTable(m.block), m.cell.row, m.cell.col));
        // The match's words are where the caret goes only in a cell that opens (Track 5A Mi-1): set for one that does
        // not, they would wait for the next cell pressed and select there instead of the press's own caret.
        if (text !== null) {
          cellPlace = { from: m.from, to: m.to };
          if (openCell(m.block, m.cell.row, m.cell.col, text)) return;
        }
      }
      if ("box" in back) return startEdit(back.box.block, back.box.from, false, back.box.to);
      cellPlace = "end";
      const text = oneLine(editableCellText(liveTable(back.cell.block), back.cell.row, back.cell.col));
      if (text !== null && openCell(back.cell.block, back.cell.row, back.cell.col, text)) return;
      cellPlace = null;
    }
    if (back && "el" in back) {
      // Once the bars are drawn again (a phone's strip stands in its bottom bar again only once Replace has gone from
      // it): what opened Find, else the bar's Find, else the strip's, never the page's body.
      const el = back.el;
      requestAnimationFrame(() => {
        if (el.isConnected && el.getClientRects().length > 0) el.focus({ preventScroll: true });
        // Gone, or a button switched off since, which takes no focus.
        if (document.activeElement !== el) findFallback()?.focus({ preventScroll: true });
      });
      return;
    }
    // Opened from the strip or a menu: the match it was at is left selected on the page, so a tool or ⌘B acts on it.
    const picked = !!m && !m.cell && applySel({ block: m.block, from: m.from, to: m.to });
    // Nothing to leave selected, and the keys were in Find: they go to the bar's Find, else the strip's (a phone's is in
    // the surface's bottom bar, drawn again once Find has gone from it), once the bars are drawn, never the body.
    // Words left selected: the editor itself takes them (the words stay selected), so ⌘B still acts on the match. On a
    // phone, the words left selected or not: the keys never stay with a Find that has gone.
    if (inBar || (phone && focusOnBody())) keepKeys(picked && !phone ? () => wrap ?? null : findFallback);
  }
  /** Once what is closing is off the page: the keys go to `to`, only if nothing else has them by then. */
  const keepKeys = (to: () => HTMLElement | null) =>
    requestAnimationFrame(() => {
      if (focusOnBody()) to()?.focus({ preventScroll: true });
    });
  /** Where the keys go as Find closes when what opened it is gone: the bar's Find, the strip's, else the editor. */
  const findFallback = (): HTMLElement | null => {
    const dlv = wrap?.closest(".dlv");
    const shown = (e: HTMLElement | null | undefined) => (e && e.getClientRects().length > 0 ? e : null);
    return shown(dlv?.querySelector<HTMLElement>(".dlv-find-btn")) ?? shown(dlv?.querySelector<HTMLElement>(".dlv-strip-find")) ?? wrap ?? null;
  };
  /** A phone held upright: Find takes the surface's top bar, and its Replace row the bottom one (`MobileFind`). */
  const mobileFind = () => ownFind() && !!host?.findBarMount?.();
  // Find in file (the surface's bar Find, More's, Cmd/Ctrl+F) opens this bar wherever it is drawn, never the surface's
  // field beside it; Compare's side and a card leave it to the surface's own (`ownFind`).
  createEffect(ownFind, (on) => (on ? host?.registerFind?.({ open: openFind, close: closeFind, isOpen: findOpen }) : undefined));
  onCleanup(() => {
    if (findPainted.delete(findKey)) repaintFind();
  });

  const findStep = (dir: 1 | -1) => {
    const n = untrack(matches).length;
    if (n) setFindAt(stepMatch(Math.min(untrack(findAt), n - 1), n, dir));
  };
  const onFindInput = (q: string) => {
    seekFrom = { block: untrack(current) ?? 0, from: 0 };
    setFindQuery(q);
    clearFindCounts();
  };

  // A new list of matches: the first at or after where the search starts, else the same place in the list (a Replace
  // takes the one it was on away, so the next one is there), round to the first past the end.
  createEffect(matches, (list) => {
    if (seekFrom) {
      setFindAt(firstMatchFrom(list, seekFrom));
      seekFrom = null;
    } else if (untrack(findAt) >= list.length) setFindAt(0);
  });

  /** A match's words as drawn: a paragraph's drawn text, or a cell's (never one open for typing: its box holds them). */
  function matchRange(m: DocMatch): Range | null {
    const host = m.cell ? article?.querySelector(`[data-table="${m.block}"] td[data-cell="${m.cell.row}:${m.cell.col}"]`) : article?.querySelector(`[data-block="${m.block}"] [data-text]`);
    return host ? rangeIn(host, m.from, m.to) : null;
  }

  /** Paints every match, the current one apart, and brings a newly current one into view under the head and the bar. */
  function paintMatches(list: readonly DocMatch[], at: number): void {
    const all: Range[] = [];
    let on: Range | null = null;
    for (let k = 0; k < list.length; k++) {
      const r = matchRange(list[k]!);
      if (!r) continue;
      if (k === at) on = r;
      else all.push(r);
    }
    findPainted.set(findKey, { all, on });
    repaintFind();
    const m = list[at];
    const key = m ? `${findQuery()}|${m.block}:${m.cell?.row ?? ""}:${m.cell?.col ?? ""}:${m.from}` : "";
    if (!m || !wrap || key === revealed) return;
    revealed = key;
    const head = wrap.querySelector(".dlv-docs-head")?.getBoundingClientRect().height ?? 0;
    // Floating (its holder sticks over the page): the bar covers the page's top, so a match is kept clear of it too.
    const dock = findBarEl?.parentElement;
    const floating = findBarEl && dock && getComputedStyle(dock).position !== "static" ? findBarEl.getBoundingClientRect().height + 8 : 0;
    const foot = wrap.querySelector(".dlv-docs-status")?.getBoundingClientRect().height ?? 0;
    if (on) revealRange(on, wrap, head + floating + 8, foot);
    else (m.cell ? article?.querySelector(`[data-table="${m.block}"]`) : article?.querySelector(`[data-block="${m.block}"]`))?.scrollIntoView({ block: "center" });
  }
  createEffect(
    () => ({ open: findOpen(), list: matches(), at: findAt(), drawn: engineBlocks(), box: editing(), cell: cellEdit() }),
    (s) => {
      if (!s.open) return;
      const at = s.list.length ? Math.min(s.at, s.list.length - 1) : -1;
      const raf = requestAnimationFrame(() => paintMatches(s.list, at));
      return () => cancelAnimationFrame(raf);
    },
  );

  /** What may be replaced now: the document can be edited, nothing is being applied, and there are words to find. */
  const replaceOff = () => !editable() || props.api.busy() || replacing() || !findQuery();
  /**
   * A Replace or Replace all under way, from its press to its stage (the wait for the drawing included): a second press
   * meanwhile (a double click, Enter again) is no second write of the same match. `replaceRunning` is the plain value
   * the presses read at once; the signal draws the buttons off.
   */
  const [replacing, setReplacing] = createSignal(false, { ownedWrite: true });
  let replaceRunning = false;
  async function oneReplace(run: () => Promise<void>): Promise<void> {
    if (replaceRunning) return;
    replaceRunning = true;
    setReplacing(true);
    try {
      await run();
    } finally {
      replaceRunning = false;
      setReplacing(false);
    }
  }

  /**
   * A Replace in its turn: behind what the open box or cell holds and all asked before it, and ahead of all asked after
   * it, the wait for the drawing included. Waited for outside the commits (`pendingCommit`), a picture's edit pressed next
   * ran first. Numbered as it is pressed (`asked`); with nothing to write it is staged empty, which writes and refuses
   * nothing, and tells an Undo waiting for it that there was nothing to undo here: the edit before it is the one.
   */
  function replaceInTurn(run: (entered: number | undefined) => Promise<void>): Promise<void> {
    if (cellNow) commitCell();
    void commitEdit();
    const entered = props.api.asked?.();
    const turn = commits.after(pendingCommit, async () => {
      await drawnNow();
      await run(entered);
    });
    pendingCommit = turn;
    syncDraft();
    return turn;
  }

  /** Replace: the current match, one undo step; Find stays on the next one. A match kept as it is is never written. */
  const replaceCurrent = () => oneReplace(replaceCurrentNow);
  async function replaceCurrentNow(): Promise<void> {
    const m = untrack(activeMatch);
    if (!m || !untrack(editable) || untrack(props.api.busy) || !untrack(findQuery)) return;
    await replaceInTurn(async (entered) => {
      const live = liveMatches().find((x) => sameMatch(x, m));
      const d = liveDoc();
      const replacement = untrack(replaceWith);
      const { ops } = replaceOps(live ? [live] : [], d?.blocks ?? [], new Map((d?.tables ?? []).map((t) => [t.block_index, t as DocTableWithCells])), replacement);
      // Gone, kept as it is, or the replacement already: on to the next.
      if (!live || !ops.length) {
        void props.api.stage(DOCS_WORDS.replaceOne, [], entered);
        return findStep(1);
      }
      // On to the first match past the words written (set before the stage redraws the list): a replacement holding the
      // query (http → https) is never replaced again, and one differing only in case moves on in one press.
      seekFrom = { block: live.block, ...(live.cell ? { cell: live.cell } : {}), from: live.from + replacement.length };
      if (!(await props.api.stage(DOCS_WORDS.replaceOne, ops, entered))) seekFrom = null;
    });
  }

  /**
   * Replace all: every match that may be written, in paragraphs and table cells, staged as ONE undo step; the ones kept as
   * they are (a kept block, a cut or absent cell) are counted, never written, and that count is all that is said.
   */
  const replaceEvery = () => oneReplace(replaceEveryNow);
  async function replaceEveryNow(): Promise<void> {
    if (!untrack(editable) || untrack(props.api.busy) || !untrack(findQuery)) return;
    await replaceInTurn(async (entered) => {
      const d = liveDoc();
      // No more than the session still takes before a save, in document order: the rest is counted as left, never refused whole.
      const room = Math.max(0, SESSION_MOST_OPS - props.api.session.state.ops);
      const { ops, skipped, left } = replaceOps(liveMatches(), d?.blocks ?? [], new Map((d?.tables ?? []).map((t) => [t.block_index, t as DocTableWithCells])), untrack(replaceWith), room);
      if (!(await props.api.stage(DOCS_WORDS.replaceAll, ops, entered)) && ops.length) return;
      setFindKept(skipped);
      setFindLeft(left);
      if (left) props.api.say(SESSION_WORDS.tooMany);
    });
  }

  // ------------------------------------------------------------------------------------------------ links (Track 3B-Link)

  /**
   * The words a link is being made on or edited (UTF-16 in the paragraph's text as the session holds it, `expect` the
   * words themselves, checked before anything is written): an existing link (`edit`, its address as the file holds it)
   * or words to link; `from === to` where there are none (Apply off).
   */
  const [linkTarget, setLinkTarget] = createSignal<{ block: number; from: number; to: number; expect: string; url: string | null; edit: boolean } | null>(null, { ownedWrite: true });
  const [linkDraft, setLinkDraft] = createSignal("", { ownedWrite: true });
  let linkInput: HTMLInputElement | undefined;
  /** The box's words when Link was opened: Escape and Apply put the keys back there. */
  let linkReturn: Range16 | null = null;
  /**
   * Link works on a body paragraph that may be written, in the editor's own chrome: never in a table cell (the engine
   * links body paragraphs only), a kept paragraph, a read-only document, Pages, or while an edit is applied.
   */
  const linkOff = () => !ownFind() || !editable() || props.api.busy() || pagesOn() || !!cellEdit() || !toolParagraph();
  const linkUrl = () => linkFromInput(linkDraft());
  /**
   * Whether ⌘K is Link's: words selected, or the caret on a link (inside it or at either edge), in a body paragraph Link
   * may write, the keys on the page or in its box (never the strip, the menu bar, the outline or a menu). Anything
   * else is left to the app, whose ⌘K is Search.
   */
  const linkKeyWanted = (t: Element): boolean => {
    if (untrack(linkOff)) return false;
    if (t.closest?.(".dlv-office-tools, .dlv-docs-menubar, .dlv-office-outline, [role=menu], .dlv-rl-bar")) return false;
    const r = editNow && editor ? { block: editNow.block, from: editor.selectionStart, to: editor.selectionEnd } : untrack(sel);
    if (!r) return false;
    const b = blockAt(r.block);
    if (!b || b.kind !== "paragraph" || lockedAt(r.block)) return false;
    const lo = Math.min(r.from, r.to);
    if (lo < Math.max(r.from, r.to)) return true;
    // The caret counts against the links as the file holds them: in a box with words typed, the offsets have moved.
    return (!editNow || draftNow === b.text) && !!linkAt(paragraphLinks(b, safeLinkUrl), lo, lo);
  };
  const linkApplyOff = () => {
    const t = linkTarget();
    return !t || t.to <= t.from || !linkUrl() || props.api.busy() || (t.edit && linkUrl() === t.url);
  };
  /**
   * Whether the caret or the words selected sit on a link (Track 5A), so the Link tool shows as on beside B, I and U:
   * in a body paragraph (on the page, or in its box, counted past what is typed there and not yet staged) or in a table
   * cell's box (read from the cell's drawn runs). A caret in words just typed holds none yet.
   */
  const linkHere = createMemo(() => {
    const c = cellEdit();
    if (c) {
      const s = cellSel();
      if (!s) return false;
      const saved = editableCellText(tables().get(c.block), c.row, c.col);
      if (saved === null) return false;
      const from = savedOffset(saved, cellDraft(), s.from);
      const to = savedOffset(saved, cellDraft(), s.to);
      const paras = cellParas(engineOf().get(c.block) ?? undefined, c.row, c.col, saved);
      if (from === null || to === null || !paras) return false;
      let at = 0;
      for (const p of paras) {
        const end = at + p.text.length;
        if (Math.min(from, to) >= at && Math.max(from, to) <= end) return drawnLinkAt(p.drawn, from - at, to - at);
        at = end + 1;
      }
      return false;
    }
    const b = toolParagraph();
    if (!b) return false;
    const e = editing();
    const inBox = !!e && e.block === b.block_index;
    const s = inBox ? boxSel() : sel();
    if (!s || s.block !== b.block_index) return false;
    const from = inBox ? savedOffset(b.text, draft(), s.from) : s.from;
    const to = inBox ? savedOffset(b.text, draft(), s.to) : s.to;
    return from !== null && to !== null && !!linkAt(paragraphLinks(b, safeLinkUrl), from, to);
  });

  /** ⌘K, Insert › Link, the strip's Link: on the words selected, the link the caret is in, or the word it is in. */
  async function openLink(): Promise<void> {
    if (untrack(linkOff)) return;
    const box = editNow && editor ? { block: editNow.block, from: Math.min(editor.selectionStart, editor.selectionEnd), to: Math.max(editor.selectionStart, editor.selectionEnd) } : captured;
    captured = null;
    const page = untrack(sel);
    const block = box?.block ?? page?.block ?? untrack(toolBlock);
    if (block === null || block === undefined) return;
    const origin = box ?? (page ? { block: page.block, from: Math.min(page.from, page.to), to: Math.max(page.from, page.to) } : null);
    await commitEdit();
    await pendingCommit;
    const b = blockAt(block);
    if (!b || b.kind !== "paragraph" || lockedAt(block)) return;
    const from = Math.min(origin?.from ?? 0, b.text.length);
    const to = Math.min(origin?.to ?? 0, b.text.length);
    const links = paragraphLinks(b, safeLinkUrl);
    const word = origin && from === to ? wordAt(b.text, from) : null;
    // The link under the words or the caret; a bare caret in a linked word (at its first letter too) edits that link.
    const hit = (origin ? linkAt(links, from, to) : null) ?? (word ? linkAt(links, word.from, word.to) : null);
    const target = hit ? { from: hit.from, to: hit.to, url: hit.url, edit: true } : word ? { ...word, url: null, edit: false } : { from, to, url: null, edit: false };
    if (untrack(findOpen)) {
      setFindOpen(false);
      setReplaceOpen(false);
      clearFindCounts();
      findPainted.delete(findKey);
      repaintFind();
      findReturn = null;
    }
    linkReturn = origin ? { block, from, to } : null;
    setLinkDraft(target.url ?? "");
    // The words it works on are painted on the page (`dlv-doclink-target`) while the field has the keys.
    setLinkTarget({ block, ...target, expect: b.text.slice(target.from, target.to) });
    const focusField = (tries = 0) => {
      if (linkInput?.isConnected) {
        linkInput.focus({ preventScroll: true });
        linkInput.select();
      } else if (tries < 6) requestAnimationFrame(() => focusField(tries + 1));
    };
    queueMicrotask(() => focusField());
  }

  /** Link put away; `back`: the keys go back to the box (at `at`, else where Link was opened from). */
  function closeLink(back: boolean, at?: Range16): void {
    const t = untrack(linkTarget);
    setLinkTarget(null);
    setLinkDraft("");
    if (linkPainted.delete(findKey)) repaintLinkTarget();
    const r = at ?? linkReturn;
    linkReturn = null;
    if (!back || !t) return;
    if (r) startEdit(r.block, r.from, false, r.to);
    else if (t.to > t.from) applySel({ block: t.block, from: t.from, to: t.to });
  }

  /** Apply: the words linked to the address typed (a safe one only), or a link's address changed, one undo step. */
  async function applyLink(): Promise<void> {
    const t = untrack(linkTarget);
    const url = untrack(linkUrl);
    if (!t || !url || untrack(linkApplyOff)) return;
    const b = blockAt(t.block);
    if (!b || b.kind !== "paragraph" || lockedAt(t.block)) return;
    // The words moved under it (an undo, an edit elsewhere): nothing is written to a place that is not theirs.
    if (b.text.slice(t.from, t.to) !== t.expect) return closeLink(false);
    // Editing a link that an undo took off (the words stay): nothing to edit, so nothing is sent (Track 5A Mi-2).
    if (!linkHeld(b, t, safeLinkUrl)) return closeLink(false);
    const ops = t.edit ? editLinkOps(t.block, b.text, t.from, t.to, url) : setLinkOps(t.block, b.text, t.from, t.to, url);
    if (!ops.length) return;
    const since = presses;
    if (await props.api.stage(t.edit ? DOCS_WORDS.linkEdit : DOCS_WORDS.link, ops)) linkDone(t, since);
  }

  /**
   * A link written or taken off: the panel goes and the words stay selected on the page, drawn as they now are (the
   * link in its blue, or plain), so ⌘K again edits them at once, as a format tool leaves its words (`keep`).
   */
  function linkDone(t: { block: number; from: number; to: number }, since: number): void {
    closeLink(false);
    reselect({ block: t.block, from: t.from, to: t.to }, since);
  }

  /** Remove: the link taken off its words, which keep their text and look; one undo step. */
  async function removeLink(): Promise<void> {
    const t = untrack(linkTarget);
    if (!t?.edit || untrack(props.api.busy)) return;
    const b = blockAt(t.block);
    if (!b || b.kind !== "paragraph" || lockedAt(t.block)) return;
    if (b.text.slice(t.from, t.to) !== t.expect) return closeLink(false);
    if (!linkHeld(b, t, safeLinkUrl)) return closeLink(false);
    const ops = removeLinkOps(t.block, b.text, t.from, t.to);
    const since = presses;
    if (ops.length && (await props.api.stage(DOCS_WORDS.linkRemoved, ops))) linkDone(t, since);
  }

  /** A safe address opened in a tab of its own, with no way back to this page; anything else is never followed. */
  const followLink = (url: string | null | undefined) => {
    const safe = safeLinkUrl(url);
    if (safe) window.open(safe, "_blank", "noopener,noreferrer");
  };

  // The paragraph or the document changes under it (an undo, a save): a link panel on words no longer there goes.
  // Its words painted on the page while it is open, again whenever the paragraph is drawn again.
  createEffect(
    () => ({ t: linkTarget(), page: blocks(), drawn: engineBlocks(), box: editing() }),
    (s) => {
      const t = s.t;
      if (!t || t.to <= t.from) {
        if (linkPainted.delete(findKey)) repaintLinkTarget();
        return;
      }
      const raf = requestAnimationFrame(() => {
        const host = article?.querySelector(`[data-block="${t.block}"] [data-text]`);
        const r = host ? rangeIn(host, t.from, t.to) : null;
        if (r) linkPainted.set(findKey, r);
        else linkPainted.delete(findKey);
        repaintLinkTarget();
      });
      return () => cancelAnimationFrame(raf);
    },
  );
  onCleanup(() => {
    if (linkPainted.delete(findKey)) repaintLinkTarget();
  });
  createEffect(
    () => {
      const t = linkTarget();
      if (!t) return true;
      const b = allBlocks().find((x) => x.block_index === t.block);
      // An edit being applied (its own Apply included) is no reason to go: only a place Link cannot be.
      return !!b && b.kind === "paragraph" && b.text.slice(t.from, t.to) === t.expect && ownFind() && editable() && !pagesOn() && !cellEdit() && !lockedAt(t.block) && linkHeld(b, t, safeLinkUrl);
    },
    (ok) => {
      if (!ok) closeLink(false);
    },
  );

  // ------------------------------------------------------------------------------------------------ going to a note

  createEffect(
    () => {
      const id = props.selectedNoteId;
      const note = id ? props.notes.find((n) => n.id === id) : undefined;
      return note ? noteSelectorFor(note, props.revision?.id) : null;
    },
    (target) => {
      if (!target || target.kind !== "text") return;
      queueMicrotask(() => {
        const hit = [...(article?.querySelectorAll("[data-block]") ?? [])].find((el) => (el.querySelector("[data-text]")?.textContent ?? "").includes(target.exact));
        hit?.scrollIntoView({ block: "center" });
      });
    },
  );

  // Compare's stepper on the main side (R8): the changed block brought into view and marked.
  // Keyed on the change as words: a re-read handing the same one never moves the view back (P2-3); outside Compare the
  // mark is let go of (P2-2). The block is the one whose words hold it, told apart by prefix and suffix (M5).
  createEffect(
    () => {
      const target = compareTarget(props);
      return target?.kind === "text" ? selectorKey(target) : null;
    },
    (key) => {
      queueMicrotask(() => {
        const target = key ? (JSON.parse(key) as { exact: string; prefix?: string; suffix?: string }) : null;
        const blocks = [...(article?.querySelectorAll("[data-block]") ?? [])];
        const hit = target ? blockFor(blocks, (el) => el.querySelector("[data-text]")?.textContent ?? "", target) : null;
        markChange(article, hit ? [hit] : []);
      });
    },
  );

  const goTo = (id: string) => {
    const index = id.replace(/^b/, "");
    article?.querySelector(`[data-block="${index}"]`)?.scrollIntoView({ block: "start", behavior: "smooth" });
    // Beside the page it stays open while its headings are walked; over the page it gives the page back.
    if (outlineOver()) showOutline(false);
  };

  const markerButton = (list: readonly DeliverableSurfaceNote[]) => (
    <For each={list}>
      {(n) => (
        <button
          type="button"
          class={["dlv-marker", { "is-selected": props.selectedNoteId === n.id, "is-draft": n.batch_state === "draft" }]}
          aria-label={t("deliverables.note.numbered", { n: String(n.number) })}
          onClick={(e) => {
            e.stopPropagation();
            props.onNoteSelect(n.id);
          }}
        >
          {n.number}
        </button>
      )}
    </For>
  );

  // ------------------------------------------------------------------------------------------------ the review (tracked changes, margin comments)

  /** Changes and comments are read here at all: the hub offers it, and this is no card. */
  const redlineOn = createMemo(() => props.api.redline?.() === true && !props.compact);
  /** They are reviewed here: Compare draws the changes alone, with nothing to press. */
  const reviewable = () => redlineOn() && ownFind();
  const [reviewOpen, setReviewOpen] = createSignal(false, { ownedWrite: true });
  const [reviewTab, setReviewTab] = createSignal<ReviewTab>("changes", { ownedWrite: true });
  const [markupPicked, setMarkup] = createSignal<MarkupView>("all", { ownedWrite: true });
  /** Compare always shows what changed. */
  const markup = (): MarkupView => (ownFind() ? markupPicked() : "all");
  const [reviewAuthor, setReviewAuthor] = createSignal<string | null>(null, { ownedWrite: true });
  const [activeChange, setActiveChange] = createSignal<string | null>(null, { ownedWrite: true });
  const [activeComment, setActiveComment] = createSignal<string | null>(null, { ownedWrite: true });
  const [showResolved, setShowResolved] = createSignal(false, { ownedWrite: true });
  const [commentOn, setCommentOn] = createSignal<CommentPlace | null>(null, { ownedWrite: true });
  /**
   * What is being written in the review, by the thread it answers ("" for a comment of its own): kept here, past the
   * field it is typed in, until it is sent or cancelled. The list is drawn again at every save, and goes with its tab.
   */
  const drafts = new Map<string, string>();
  const drafted = (key: string) => !!drafts.get(key)?.trim();
  /** The thread being answered. */
  const [replying, setReplying] = createSignal<string | null>(null, { ownedWrite: true });
  /** The field just asked for, which takes the keys once: drawn again for any other reason, it leaves them where they are. */
  const [writing, setWriting] = createSignal<{ key: string } | null>(null, { ownedWrite: true });
  let written: { key: string } | null = null;
  const takesKeys = (key: string): boolean => {
    const asked = untrack(writing);
    if (!asked || asked === written || asked.key !== key) return false;
    written = asked;
    return true;
  };
  function answer(id: string | null): void {
    const was = untrack(replying);
    if (id === null && was !== null) drafts.delete(was);
    setReplying(id);
    if (id !== null) setWriting({ key: id });
  }
  /** Nothing begun for a comment stays once it is deleted: the next one made may be given its id. */
  function forget(id: string): void {
    drafts.delete(id);
    if (untrack(replying) === id) setReplying(null);
  }
  /** The surface's own width: whether the review stands beside the page, or over it. */
  const [surfaceW, setSurfaceW] = createSignal(0, { ownedWrite: true });
  const reviewBeside = () => surfaceW() >= REVIEW_BESIDE_MIN;
  /** The menu bar is drawn, and has the room: Review, Track and Comment stand at its end, and the strip keeps its own. */
  const reviewInBar = () => reviewable() && !phone() && !coarse() && surfaceW() > MENUS_FOLD_MAX;
  const reviewShown = () => reviewOpen() && reviewable() && !pagesOn();

  const tracked = () => (redlineOn() ? (doc()?.tracked_changes ?? null) : null);
  let readCards: ChangeCard[] = [];
  const cards = createMemo<ChangeCard[]>(() => (readCards = keepSame(readCards, changeCards(tracked()))));
  let readThreads: CommentThread[] = [];
  const threads = createMemo<CommentThread[]>(() => (readThreads = keepSame(readThreads, redlineOn() ? commentThreads(doc()?.comments) : [])));
  const openComments = () => threads().filter((t) => !t.root.resolved).length;
  const colours = createMemo(
    () => {
      const said = redlineOn() ? (doc()?.comments ?? []).map((c) => authorName(c.author)) : [];
      return [...authorColours([...cards().map((c) => c.author), ...said])];
    },
    { equals: sameMarks },
  );
  const colourMap = createMemo(() => new Map(colours()));
  const marks = createMemo(() => {
    const of = shownOf();
    return redlineOn() ? redlineMarks(doc(), cards(), ownFind() ? threads() : [], colourMap(), (k) => of.get(k) ?? undefined, activeComment()) : null;
  });
  /** An author whose last change was settled filters nothing any more. */
  const authorShown = createMemo(() => (cards().some((c) => c.author === reviewAuthor()) ? reviewAuthor() : null));
  // The one chosen stays the one chosen when its words are put right: its card is a new one then.
  let chosenCard: ChangeCard | null = null;
  let chosenAmong: readonly ChangeCard[] = [];
  createEffect(
    () => ({ list: cards(), key: activeChange() }),
    ({ list, key }) => {
      const was = chosenCard?.key === key ? chosenCard : null;
      chosenCard = was ? cardAgain(list, was, chosenAmong) : (list.find((c) => c.key === key) ?? null);
      chosenAmong = list;
      if (key !== null && was && chosenCard?.key !== key) setActiveChange(chosenCard?.key ?? null);
    },
  );
  const trackOn = () => tracked()?.track_revisions_enabled === true;
  const liveCards = () => changeCards(liveDoc()?.tracked_changes);

  createEffect(
    () => !props.compact,
    (on) => {
      if (!on || !wrap || typeof ResizeObserver === "undefined") return;
      const w = wrap;
      const read = () => {
        setSurfaceW(w.clientWidth);
        w.style.setProperty("--dlv-docs-h", `${w.clientHeight}px`);
      };
      read();
      const ro = new ResizeObserver(read);
      ro.observe(w);
      // A file with changes or comments to settle opens with its review beside it, once, where there is room for both.
      const raf = requestAnimationFrame(() => {
        read();
        if (untrack(reviewable) && props.placement === "fullpage" && !untrack(coarse) && w.clientWidth >= REVIEW_OPENS_MIN && (untrack(cards).length > 0 || untrack(openComments) > 0)) {
          setReviewTab(untrack(cards).length > 0 ? "changes" : "comments");
          setReviewOpen(true);
        }
      });
      return () => {
        ro.disconnect();
        cancelAnimationFrame(raf);
      };
    },
  );

  // From beside the page to over it (Expanded taken beside a thread, a window drawn in): it would cover the page nobody
  // asked it to, so it is put away, and comes back with the room. Never with a comment being written in it.
  let tucked = false;
  createEffect(createMemo(reviewBeside), (beside, was) => {
    const busy = untrack(reviewTab) === "comments" && (untrack(commentOn) !== null || untrack(threads).some((t) => t.root.id === untrack(replying)));
    if (was && !beside && untrack(reviewOpen) && !busy) {
      tucked = true;
      closeReview();
    } else if (beside && tucked) {
      tucked = false;
      setReviewOpen(true);
    }
  });

  let reviewButton: HTMLButtonElement | undefined;
  /** Opened over Pages, the review goes back to Edit (or Text): it reads the page's own words. */
  function openReview(tab?: ReviewTab): void {
    if (!untrack(reviewable)) return;
    tucked = false;
    if (untrack(pagesOn)) showFlow();
    if (untrack(findOpen) && !untrack(reviewBeside)) closeFind();
    if (tab) setReviewTab(tab);
    else if (!untrack(cards).length && untrack(threads).length) setReviewTab("comments");
    setReviewOpen(true);
  }
  /** `back`: the keys go to what opened it, never the page's body. */
  function closeReview(back = true): void {
    const inside = !!wrap?.querySelector(".dlv-redline")?.contains(document.activeElement);
    setReviewOpen(false);
    // Words begun are there when it opens again; a field with none goes with it.
    if (!drafted("")) setCommentOn(null);
    if (!drafted(untrack(replying) ?? "")) setReplying(null);
    if (back && inside) keepKeys(() => (reviewButton?.isConnected ? reviewButton : (wrap ?? null)));
  }
  const toggleReview = () => (untrack(reviewShown) ? closeReview() : openReview());

  /** The part of the surface the review covers at its foot (a sheet), which a place gone to is kept clear of. */
  const reviewCovers = (): number => {
    const rail = wrap?.querySelector<HTMLElement>(".dlv-redline");
    if (!rail || !wrap) return 0;
    // Its height as laid out, not where it is on its way up: a sheet just opened covers all it will.
    return rail.offsetWidth >= wrap.clientWidth - 40 ? rail.offsetHeight : 0;
  };
  /** Brings what is drawn on the page into sight, clear of the head, the foot and the review. */
  function reveal(el: Element): void {
    if (!wrap) return;
    const r = document.createRange();
    r.selectNode(el);
    const head = wrap.querySelector(".dlv-docs-head")?.getBoundingClientRect().height ?? 0;
    const foot = wrap.querySelector(".dlv-docs-status")?.getBoundingClientRect().height ?? 0;
    revealRange(r, wrap, head + 8, Math.max(foot, reviewCovers()));
  }
  /** Brings a change or a comment on the page into sight and flashes its paragraph or cell once, as soon as it is drawn. */
  function showOnPage(at: { block_index?: number; row?: number; col?: number }, selector: string, colour: number): void {
    if (at.block_index === undefined) return;
    if (untrack(pagesOn)) showFlow();
    let tries = 0;
    const go = () => {
      if (!wrap) return;
      const place = at.row === undefined ? `[data-block="${at.block_index}"]` : `[data-table="${at.block_index}"] ${at.col === undefined ? `tr:nth-child(${at.row + 1})` : `td[data-cell="${at.row}:${at.col}"]`}`;
      const host = article?.querySelector<HTMLElement>(place) ?? article?.querySelector<HTMLElement>(`[data-table="${at.block_index}"]`);
      if (!host?.isConnected) {
        if (tries++ < 30) requestAnimationFrame(go);
        return;
      }
      // A place not drawn in this view (struck whole, and gone in Clean): what stands where it was.
      const drawn = (e: Element | null | undefined) => !!e?.getClientRects().length;
      if (!drawn(host)) {
        let near: Element | null | undefined = host;
        while (near && !drawn(near)) near = near.nextElementSibling;
        if (!near) for (near = host; near && !drawn(near); ) near = near.previousElementSibling;
        near ??= host.closest("[data-table]");
        if (near) reveal(near);
        return;
      }
      const el = host.querySelector<HTMLElement>(selector) ?? host;
      if (at.row !== undefined) el.scrollIntoView({ block: "nearest", inline: "nearest" });
      reveal(el);
      if (lessMotion()) return;
      const tint = `color-mix(in srgb, var(--rl-${colour}) 22%, transparent)`;
      host.animate?.([{ backgroundColor: tint }, { backgroundColor: tint, offset: 0.4 }, { backgroundColor: "transparent" }], { duration: 1100, easing: "ease-out" });
    };
    requestAnimationFrame(go);
  }
  function goToChange(c: ChangeCard): void {
    setActiveChange(c.key);
    setActiveComment(null);
    if (!c.part) showOnPage(c.at, `[data-rev="${CSS.escape(c.key)}"]`, untrack(colourMap).get(c.author) ?? 0);
  }
  function goToComment(t: CommentThread): void {
    setActiveComment(t.root.id);
    setActiveChange(null);
    if (t.root.anchor) showOnPage(t.root.anchor, `[data-comment="${CSS.escape(t.root.id)}"]`, untrack(colourMap).get(authorName(t.root.author)) ?? 0);
  }
  function stepChange(dir: 1 | -1): void {
    const by = untrack(authorShown);
    const list = untrack(cards).filter((c) => by === null || c.author === by);
    const next = stepCard(list, untrack(activeChange), dir);
    if (!next) return;
    setReviewTab("changes");
    goToChange(next);
  }

  /** A mark, or a change bar, is chosen: its card comes up in the review. */
  function choose(what: { change: string } | { comment: string }, open: boolean): void {
    const tab = "change" in what ? "changes" : "comments";
    setActiveChange("change" in what ? what.change : null);
    setActiveComment("comment" in what ? what.comment : null);
    if ("change" in what && untrack(authorShown) !== null && !untrack(cards).some((c) => c.key === what.change && c.author === untrack(authorShown))) setReviewAuthor(null);
    if (open) {
      openReview(tab);
      if (untrack(reviewBeside)) return;
      // A drawer or a sheet comes up over the page: what was pressed is kept in sight, over a sheet's top edge.
      const card = "change" in what ? untrack(cards).find((c) => c.key === what.change) : undefined;
      const thread = "comment" in what ? untrack(threads).find((t) => t.root.id === what.comment) : undefined;
      if (card) goToChange(card);
      else if (thread) goToComment(thread);
    } else if (!untrack(commentOn)) setReviewTab(tab); // Closed, Review opens on it next.
  }
  /**
   * A press on a mark. Its card comes up, and the review opens for it wherever the press does nothing else: beside the
   * page, on words struck (no caret goes there) and where nothing is edited. Over the page, a press on words that can be
   * typed in puts the caret there and leaves the review as it is: a drawer never comes up over someone typing. True
   * where the press is spent.
   */
  function pressMark(target: Element): boolean {
    if (!reviewable()) return false;
    const mark = target.closest<HTMLElement>("[data-rev], [data-comment]");
    if (!mark || !article?.contains(mark)) return false;
    const struck = mark.tagName === "DEL";
    const rev = mark.closest<HTMLElement>("[data-rev]")?.dataset.rev;
    const comment = mark.closest<HTMLElement>("[data-comment]")?.dataset.comment;
    const onComments = untrack(reviewTab) === "comments" && untrack(reviewShown);
    choose(comment !== undefined && (rev === undefined || onComments) ? { comment } : { change: rev! }, struck || !editable() || reviewBeside());
    if (struck) {
      struckPressed = true;
      setTimeout(() => (struckPressed = false));
    }
    return struck || !editable();
  }

  /** The review's own keys: the next and the previous change (Alt+] and Alt+[), and a comment (⌘⌥M). True where taken. */
  function reviewKey(e: KeyboardEvent): boolean {
    if (!reviewable() || e.shiftKey || !e.altKey || e.getModifierState?.("AltGraph")) return false;
    const mac = apple();
    const field = (e.target as Element | null)?.closest?.("input, textarea");
    const command = mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
    const dir = e.metaKey || e.ctrlKey ? 0 : e.code === "BracketRight" ? 1 : e.code === "BracketLeft" ? -1 : 0;
    if (dir) {
      // On a Mac, Option and a bracket type a curly quote: a field being typed in keeps them. A comment's always does.
      if (!untrack(cards).length || (field && (mac || !field.closest(".dlv-office-doc")))) return false;
    } else if (!command || e.code !== "KeyM" || !editable() || (field && !field.closest(".dlv-office-doc"))) return false;
    e.preventDefault();
    e.stopPropagation();
    if (dir) stepChange(dir);
    else if (!e.repeat) {
      capture();
      void startComment();
    }
    return true;
  }

  /** What the open boxes hold staged first, then this edit's own turn (`behindWords`, a cell's box too). */
  async function behindBoxes(): Promise<number | undefined> {
    if (cellNow) commitCell();
    // Taken as this was pressed: no tool pressed later formats by offsets this edit moves.
    captured = null;
    capturedCell = null;
    return behindWords();
  }
  async function toggleTrack(): Promise<void> {
    const on = !trackOn();
    await keep(async () => {
      const entered = await behindBoxes();
      return props.api.stage(REDLINE_WORDS.trackTip, [{ op: "docx_set_track_revisions", enabled: on }], entered);
    });
  }
  /** The keys stay in the review once what held them is gone with its card: on the next card, else the review itself. */
  const keepInReview = (key: string | null) =>
    requestAnimationFrame(() => {
      if (!focusOnBody()) return;
      const rail = wrap?.querySelector<HTMLElement>(".dlv-redline");
      const next = key === null ? undefined : [...(rail?.querySelectorAll<HTMLElement>("[data-card]") ?? [])].find((c) => c.dataset.card === key);
      (next?.querySelector<HTMLElement>(".dlv-rl-go") ?? rail)?.focus({ preventScroll: true });
    });
  async function settleChange(card: ChangeCard, accept: boolean): Promise<void> {
    const by = untrack(authorShown);
    const before = untrack(cards);
    const list = before.filter((c) => by === null || c.author === by);
    const rest = list.slice(list.findIndex((c) => c.key === card.key) + 1);
    const chosen = untrack(activeChange) === card.key;
    const entered = await behindBoxes();
    // Words just staged may have moved it on: read as the document has it now.
    const live = cardAgain(liveCards(), card, before);
    if (!live) {
      props.api.refused?.(entered);
      return props.api.say(REDLINE_WORDS.changeGone);
    }
    if (!(await props.api.stage(accept ? REDLINE_WORDS.accept : REDLINE_WORDS.reject, settleCardOps(live, accept), entered))) return;
    // The next one still there: those linked to it went with it.
    const left = new Set(liveCards().map((c) => c.key));
    const after = rest.find((c) => left.has(c.key)) ?? null;
    if (chosen) setActiveChange(after?.key ?? null);
    keepInReview(after?.key ?? null);
  }
  async function settleAll(accept: boolean): Promise<void> {
    const by = untrack(authorShown);
    const entered = await behindBoxes();
    const ops = settleAllOps(liveCards(), by, accept);
    if (!ops.length) {
      props.api.refused?.(entered);
      return props.api.say(REDLINE_WORDS.settleInWord);
    }
    if (!(await props.api.stage(accept ? REDLINE_WORDS.acceptAll : REDLINE_WORDS.rejectAll, ops, entered))) return;
    setActiveChange(null);
    keepInReview(null);
  }

  const stamp = () => props.api.stamp?.() ?? stampOf(null);
  /** Where a comment would go now: the words selected, or all of the paragraph or cell the caret is in. */
  const commentSpot = (): { block: number; cell: { row: number; col: number } | null; from: number; to: number } | null => {
    if (capturedCell) return { block: capturedCell.block, cell: { row: capturedCell.row, col: capturedCell.col }, from: capturedCell.from, to: capturedCell.to };
    const r = captured ?? untrack(sel);
    if (r) return { block: r.block, cell: null, from: r.from, to: r.to };
    const t = untrack(tableAt);
    if (t) return { block: t.block, cell: { row: t.row, col: t.col }, from: 0, to: 0 };
    const k = untrack(current);
    return untrack(chosen) && k !== null ? { block: k, cell: null, from: 0, to: 0 } : null;
  };
  const commentOff = () => !reviewable() || !editable() || props.api.busy() || pagesOn() || !(editing() || cellEdit() || sel() || tableAt() || chosen());
  /** The text a comment's place counts in, as the session holds it now: a paragraph's, or one paragraph of a cell's. */
  const commentText = (block: number, cell: CommentPlace["cell"]): string | null => {
    if (!cell) return blockAt(block)?.kind === "paragraph" ? blockAt(block)!.text : null;
    const text = editableCellText(liveTable(block), cell.row, cell.col);
    return text === null ? null : (cellParaAt(engineOf().get(block) ?? undefined, cell.row, cell.col, text, cell.para)?.text ?? null);
  };
  async function startComment(): Promise<void> {
    if (untrack(commentOff)) return;
    const at = commentSpot();
    captured = null;
    capturedCell = null;
    if (!at) return;
    // The words are staged first, so what is quoted is what the file holds.
    await behindBoxes();
    if (editNow || cellNow) return;
    let place: CommentPlace | null = null;
    if (!at.cell) {
      const text = commentText(at.block, null);
      place = text === null ? null : commentPlace(at.block, blockAt(at.block)?.para_id ?? null, null, text, at.from, at.to);
    } else {
      // The paragraph of the cell the caret is in, the words kept to it.
      const whole = editableCellText(liveTable(at.block), at.cell.row, at.cell.col);
      for (let para = 0; whole !== null && !place; para++) {
        const p = cellParaAt(engineOf().get(at.block) ?? undefined, at.cell.row, at.cell.col, whole, para);
        if (!p) break;
        if (Math.min(at.from, at.to) <= p.start + p.text.length) place = commentPlace(at.block, null, { ...at.cell, para }, p.text, at.from - p.start, at.to - p.start);
      }
    }
    if (!place) return props.api.say(REDLINE_WORDS.wordsMoved);
    setCommentOn(place);
    openReview("comments");
    setWriting({ key: "" });
  }
  async function addComment(said: string): Promise<boolean> {
    const place = untrack(commentOn);
    if (!place) return false;
    const entered = await behindBoxes();
    // The paragraph found again by its own id (another put in above it moves its place), its words where they were.
    const block = (place.paraId && !place.cell ? liveDoc()?.blocks.find((b) => b.para_id === place.paraId)?.block_index : undefined) ?? place.block;
    const text = commentText(block, place.cell);
    if (text === null || text.slice(place.from, place.to) !== place.quote) {
      props.api.refused?.(entered);
      props.api.say(REDLINE_WORDS.wordsMoved);
      return false;
    }
    const before = new Set((liveDoc()?.comments ?? []).map((c) => c.id));
    if (!(await props.api.stage(REDLINE_WORDS.comment, addCommentOps({ ...place, block }, text, said, stamp()), entered))) return false;
    drafts.delete("");
    setCommentOn(null);
    const made = (liveDoc()?.comments ?? []).find((c) => !before.has(c.id));
    if (made) {
      forget(made.id);
      setActiveComment(made.id);
    }
    setActiveChange(null);
    keepInReview(made?.id ?? null);
    return true;
  }
  /** A reply, resolved, reopened or deleted: one step each, on the comment's own id. */
  async function onThread(label: string, ops: OfficePatch[], then: string | null): Promise<boolean> {
    const ok = await props.api.stage(label, ops, await behindBoxes());
    if (ok) keepInReview(then);
    return ok;
  }
  async function replyTo(t: CommentThread, said: string): Promise<boolean> {
    const id = t.root.id;
    if (!(await onThread(REDLINE_WORDS.reply, replyOps(t.root, said, stamp()), id))) return false;
    forget(id);
    return true;
  }
  const resolveThread = (t: CommentThread, resolved: boolean) => void onThread(resolved ? REDLINE_WORDS.resolve : REDLINE_WORDS.reopen, [{ op: "docx_resolve_comment", comment_id: t.root.id, resolved }], t.root.id);
  async function deleteComment(c: DocComment, cascade: boolean): Promise<void> {
    if (await onThread(REDLINE_WORDS.remove, [{ op: "docx_delete_comment", comment_id: c.id, ...(cascade ? { cascade } : {}) }], c.parent_id ?? null)) forget(c.id);
  }

  // The words a comment is being written on, painted on the page meanwhile, again whenever they are drawn again.
  createEffect(
    () => ({ at: reviewShown() ? commentOn() : null, page: blocks(), cells: tables(), drawn: engineBlocks(), view: markup(), box: editing(), cell: cellEdit() }),
    ({ at }) => {
      const clear = () => {
        if (commentPainted.delete(findKey)) repaintCommentTarget();
      };
      if (!at) return clear();
      const raf = requestAnimationFrame(() => {
        const host = at.cell ? article?.querySelector(`[data-table="${at.block}"] td[data-cell="${at.cell.row}:${at.cell.col}"]`) : article?.querySelector(`[data-block="${at.block}"] [data-text]`);
        const whole = at.cell ? editableCellText(liveTable(at.block), at.cell.row, at.cell.col) : "";
        const base = at.cell && whole !== null ? (cellParaAt(engineOf().get(at.block) ?? undefined, at.cell.row, at.cell.col, whole, at.cell.para)?.start ?? 0) : 0;
        const r = host ? rangeIn(host, base + at.from, base + at.to) : null;
        if (!r) return clear();
        commentPainted.set(findKey, r);
        repaintCommentTarget();
      });
      return () => cancelAnimationFrame(raf);
    },
  );
  onCleanup(() => {
    if (commentPainted.delete(findKey)) repaintCommentTarget();
  });

  /** What a change, or a comment, on the page has of its own: its card, its author's colour, and whether it is the one chosen. */
  const markOn = (m: Mark) => (m.what === "comment" ? activeComment() : activeChange()) === m.key;
  /** The change bar at a place's side: in Simple wherever something changed, in All where nothing marks it in the words. */
  const barOf = (m: PlaceMarks | null) => (m && reviewable() && m.cards.length > 0 && (markup() === "simple" || (markup() === "all" && m.wordless)) ? m.cards[0]! : null);
  const changeBar = (card: () => string) => (
    <button
      type="button"
      class="dlv-rl-changebar"
      aria-label={REDLINE_WORDS.review}
      data-on={activeChange() === card() ? "" : undefined}
      onClick={(e) => {
        e.stopPropagation();
        choose({ change: card() }, true);
      }}
    />
  );
  /** A piece of a paragraph or a cell with what stands on it: `words` draws its own text, as it is drawn with no change. */
  const marked = (r: RedlinePiece, words: () => JSX.Element) => {
    if (r.struck) return <del class={{ "dlv-rl-del": true, "is-move": r.struck.what === "move-from", "is-on": markOn(r.struck) }} data-rev={r.struck.key} data-author={String(r.struck.colour)} style={r.css || undefined} data-words={r.struck.parts ? undefined : r.struck.text}><For each={r.struck.parts}>{(p) => (p.sym ? symbol(p.sym, p.css) : <span style={p.css || undefined} data-words={p.text} />)}</For></del>;
    // Comments that overlap: the one that starts last is on top, and is the one a press takes.
    const on = r.comments[r.comments.length - 1];
    const by = () => threads().find((t) => t.root.id === on)?.root.author;
    const inner = () =>
      on === undefined ? (
        words()
      ) : (
        <span class={{ "dlv-rl-com": true, "is-on": r.comments.includes(activeComment() ?? "") }} data-comment={on} data-author={String(colourMap().get(authorName(by())) ?? 0)}>
          {words()}
        </span>
      );
    if (!r.added) return inner();
    return (
      <ins class={{ "dlv-rl-ins": true, "is-move": r.added.what === "move-to", "is-on": markOn(r.added) }} data-rev={r.added.key} data-author={String(r.added.colour)}>
        {inner()}
      </ins>
    );
  };

  // ------------------------------------------------------------------------------------------------ pictures (Layer 2)

  /**
   * A picture can be picked where the words can be edited: Edit (never Text, Pages, Compare or a card), its paragraph
   * not one the file keeps as it is.
   */
  const pictureEditable = (block: number) => editable() && !pagesOn() && props.placement !== "compare" && !lockedAt(block);
  const isPicked = (block: number, p: DrawnPicture) => {
    const s = picSel();
    return !!s && s.block === block && s.imageIndex === p.imageIndex && s.part === p.part;
  };
  /**
   * The picture picked and the Alt text being typed as plain values, for the logic: Solid batches signal writes, so a
   * signal just set still reads as it was (`editNow`). The signals only draw.
   */
  let picNow: PickedAt | null = null;
  let altNow: { was: string; text: string } | null = null;
  /** Alt text whose save was refused while something else was taken up: what its picture's panel next opens with. */
  let altKept: (KeptPicture & { text: string }) | null = null;
  /** Alt text left and still being saved: a twin drawn before its answer counts, should it be refused. */
  const altLeaving = new Set<KeptPicture>();
  /** Marks words whose picture's twin is in the document as `are` has it: theirs in the very same file alone from here on. */
  const markTwinned = (kept: KeptPicture, are: DocPictures) => {
    if (keptAltTwinned(kept, are)) kept.sameFileOnly = true;
  };
  /** The same for all words kept, or on their way: at every reading of the file, one a newer has passed (never drawn) too. */
  const markAllTwinned = (are: DocPictures) => {
    for (const kept of altLeaving) markTwinned(kept, are);
    if (altKept) markTwinned(altKept, are);
  };
  const pickPicture = (v: PickedAt | null) => {
    picNow = v;
    setPicSel(v);
  };
  /** The picked picture as it is drawn now, or null. */
  const pickedPicture = (): DrawnPicture | null => {
    const s = picNow;
    return (s && untrack(pictures).get(s.block)?.find((p) => p.imageIndex === s.imageIndex && p.part === s.part)) || null;
  };
  /** The document whose pictures are drawn: what a pick made now is known by once the file changes (`pictureFollowed`). */
  let docSeen: DocPictures = { hash: null, pictures: new Map(), blocks: [] };
  /** A picture just resized: its drag size is kept on screen until the file's own new size is drawn. */
  let dragHeld = false;
  /**
   * The same picture's size, held apart from the pick: let go of at once (a press elsewhere, Escape), it is still drawn
   * at its new size, never at its old one again, until the file is drawn with the edit in it (`landed`) or it is refused.
   */
  let resized: HeldSize | null = null;
  const [picResized, setPicResized] = createSignal<HeldSize | null>(null, { ownedWrite: true });
  const holdSize = (v: HeldSize | null) => {
    resized = v;
    setPicResized(v);
  };
  const heldWidth = (block: number, p: DrawnPicture) => {
    const r = picResized();
    return r && r.at.block === block && r.at.imageIndex === p.imageIndex && r.at.part === p.part ? r.width_emu : undefined;
  };
  /** The bytes whose pictures were last read (or could not be): a size held for an edit in them is let go. */
  let picturesOf: Uint8Array | null = null;
  function picturesRead(bytes: Uint8Array): void {
    picturesOf = bytes;
    if (resized?.landed) holdSize(null);
  }
  /** Focus goes back to the picked picture once it is drawn again (an edit to it redraws it). */
  let refocusPicture = false;
  /** Edits to pictures asked for and not yet done: each runs after the last, and no drag starts until all are. */
  let pictureEdits = 0;

  /**
   * Pictures drawn at the page's own scale where its column is narrower than its text (a phone, a narrow panel): the
   * column as it is at 100%, so a zoom makes pictures larger and smaller with the words round them.
   */
  function fitPictures(): void {
    const el = article;
    const room = el?.parentElement?.clientWidth;
    if (!el || !room || props.compact) return;
    const cs = getComputedStyle(el);
    const both = (a: string, b: string) => (parseFloat(a) || 0) + (parseFloat(b) || 0);
    const column = pictureColumn(room, both(cs.marginLeft, cs.marginRight), both(cs.paddingLeft, cs.paddingRight));
    if (column > 0) el.style.setProperty("--dlv-pic-col", `${column}px`);
  }
  createEffect(
    () => !props.compact && !pagesOn(),
    (on) => {
      if (!on || !article || typeof ResizeObserver === "undefined") return;
      const ro = new ResizeObserver(() => {
        fitPictures();
        placeChrome();
      });
      ro.observe(article);
      // Zoomed out, the page is its whole width and what it stands in may narrow with no change to the page itself.
      if (article.parentElement) ro.observe(article.parentElement);
      return () => ro.disconnect();
    },
  );
  // Zoomed with a picture picked: the page is drawn at its new size by a style, and what stands on it placed again.
  createEffect(
    zoom,
    () => {
      const frame = requestAnimationFrame(() => {
        fitPictures();
        placeChrome();
      });
      return () => cancelAnimationFrame(frame);
    },
    { defer: true },
  );

  function pictureFrame(): HTMLElement | null {
    const s = picNow;
    return s ? (article?.querySelector<HTMLElement>(`[data-block="${s.block}"] .dlv-doc-picwrap[data-image-index="${s.imageIndex}"] .dlv-doc-picframe`) ?? null) : null;
  }
  function focusPicture(): void {
    queueMicrotask(() => pictureFrame()?.focus({ preventScroll: true }));
  }

  /** Whether the focus fell to the page's body: what held it was drawn anew or taken away. */
  const focusOnBody = () => typeof document !== "undefined" && (!document.activeElement || document.activeElement === document.body);
  /**
   * The same for a picture, whose focus may have fallen to the editor itself: Safari (the Mac app, an iPad) gives a
   * pressed button's focus to what holds it. ⌘Z does nothing from there (`onShortcut`), so it goes to the paper.
   */
  const focusLost = () => focusOnBody() || (!!wrap && document.activeElement === wrap);
  /**
   * The focus put on the paper when the picture that held it is gone (deleted, undone), so ⌘Z and the editor's other
   * keys still reach it (`mine`). It takes the focus only while it holds it: a click on the page is as it always was.
   */
  function focusPaper(): void {
    const el = article;
    if (!el) return;
    el.tabIndex = -1;
    el.addEventListener("blur", () => el.removeAttribute("tabindex"), { once: true });
    el.focus({ preventScroll: true });
  }

  /** The picture let go, and with it whatever was not finished: a drag, Alt text typed and not saved (`leavePicture` saves it). */
  function clearPicture(): void {
    cancelResize();
    dragHeld = false;
    refocusPicture = false;
    setPicDrag(null);
    dropAlt();
    pickPicture(null);
  }

  /**
   * The picture let go by anything but Escape, Cancel or its own going (a press elsewhere, another picture, Find): alt
   * text typed and not saved is saved first, as a paragraph's words are when its box closes. Refused, the words are
   * back in the panel, never lost, where nothing else has been taken up meanwhile; else they are kept for when that
   * picture's panel is next opened. Picked again under Find or Link it would be let go at once and saved again, refused
   * again, for as long as they were open; nor is it where another picture may stand at its place by then (`altReopens`),
   * or where the file as it is has not been drawn yet, so there is no telling.
   */
  function leavePicture(): void {
    const s = picNow;
    if (!s) return;
    const text = altUnsaved();
    clearPicture();
    if (text === null) return;
    const was: KeptPicture = { at: s, were: s.seen };
    altLeaving.add(was);
    void changePicture(s, DOCS_WORDS.altText, (t) => updateImageOps(t, { alt_text: text }), false).then((ok) => {
      altLeaving.delete(was);
      if (ok) return;
      markTwinned(was, docSeen);
      const stands = () => picturesOf === props.api.session.view.bytes && altReopens(was, docSeen);
      if (picNow || editNow || cellNow || untrack(findOpen) || untrack(linkTarget) || !untrack(() => pictureEditable(s.block)) || !stands()) {
        altKept = { ...was, text };
        return;
      }
      pickPicture({ ...s, seen: docSeen });
      if (pickedPicture()) openAlt(text);
      else pickPicture(null);
    });
  }

  /** A click or a tap on a picture in Edit: it is picked, the focus on it; no box opens and no keyboard comes up. */
  function selectPicture(block: number, p: DrawnPicture, frame: HTMLElement): void {
    if (!pictureEditable(block)) return;
    const next: PickedAt = { block, imageIndex: p.imageIndex, part: p.part, paraId: paraIdAt(docSeen, block), seen: docSeen };
    // The one already picked stays as it is: an edit to it on its way still finds it picked.
    if (!samePicture(picNow, next)) {
      leavePicture();
      if (findOpen()) closeFind();
      if (linkTarget()) closeLink(false);
      if (cellNow) commitCell();
      if (editNow) void commitEdit();
      setTableAt(null);
      setSel(null);
      setCurrent(block);
      setChosen(true);
      pickPicture(next);
    }
    frame.focus({ preventScroll: true });
  }

  /**
   * The pictures drawn anew (the bytes changed: an edit, Undo, Redo, a save). The picked picture is followed wherever it
   * stands now (`pictureFollowed`: its paragraph moved, or others come or gone round it); one no longer there, or with no
   * telling which copy it is, is let go (with its Alt text panel), never left pointing at another one. An edit to it still
   * waiting is told so (`pickBecame`). Words kept, or on their way, for a picture whose twin is back are marked.
   */
  function pictureRedrawn(next: ReadonlyMap<number, readonly DrawnPicture[]>): void {
    markAllTwinned(docSeen);
    const s = picNow;
    if (!s) return;
    const to = pictureFollowed(s.seen, s, docSeen);
    const drawn = to && next.get(to.block)?.find((p) => p.imageIndex === to.imageIndex);
    if (!to || !drawn) {
      pickBecame.set(s, null);
      clearPicture();
      if (focusLost()) focusPaper();
      return;
    }
    const at: PickedAt = { ...s, ...to, seen: docSeen };
    pickBecame.set(s, at);
    if (at.block === s.block && at.imageIndex === s.imageIndex) picNow = at;
    else pickPicture(at);
    if (at.block !== s.block) setCurrent(at.block);
    if (altNow) {
      // Its description changed under the panel (an Undo): untouched words follow it, typed ones stay.
      if (altNow.text === altNow.was) setAltDraft((altNow.text = drawn.descr));
      altNow.was = drawn.descr;
      syncDraft();
    }
    if (dragHeld) {
      dragHeld = false;
      setPicDrag(null);
    }
    if (refocusPicture || (focusLost() && !altNow)) {
      refocusPicture = false;
      focusPicture();
    }
    placeChrome();
  }

  // Read only, Pages, Find or Link opened, a paragraph's box or a cell opened: the picture is let go.
  createEffect(
    () => {
      const s = picSel();
      return !!s && (!pictureEditable(s.block) || findOpen() || !!linkTarget() || !!editing() || !!cellEdit());
    },
    (off) => {
      if (off) leavePicture();
    },
  );

  // A press anywhere but the picked picture (its frame, its tools, its corner) or its Alt text panel lets it go. A
  // finger's counts as it lifts: one that scrolls the page is cancelled first, so looking about lets nothing go.
  const onPressAway = (e: PointerEvent) => {
    if ((e.pointerType === "touch") !== (e.type === "pointerup")) return;
    const t = e.target as Element | null;
    if (t?.closest?.(".dlv-doc-picwrap.is-selected, .dlv-docalt")) return;
    leavePicture();
  };
  createEffect(
    () => !!picSel(),
    (on) => {
      if (!on || typeof document === "undefined") return;
      document.addEventListener("pointerdown", onPressAway, true);
      document.addEventListener("pointerup", onPressAway, true);
      return () => {
        document.removeEventListener("pointerdown", onPressAway, true);
        document.removeEventListener("pointerup", onPressAway, true);
      };
    },
  );

  /**
   * One edit to a picture, one undo step, run after every edit asked for before it (`pendingCommit`), so none is dropped
   * for coming while another was on its way. `held`: it counts only while that picture is still picked in Edit (Escape,
   * another picture or Pages meanwhile, and nothing changes). Alt text left by a press elsewhere is not: those words
   * were finished, as a paragraph's are when its box closes. Nor is a drag let go of. Numbered as it is asked for
   * (`asked`), so Undo knows a tool pressed after it; staged or refused, it is answered under that number. Let go of on
   * purpose it is neither, and leaves its number unused: the edit before it is still what Undo undoes. A picture still
   * picked that has moved, or was lost, with the document is not let go of (`pickMoved`): its edit is refused, and says so.
   */
  function changePicture(s: PickedAt, label: string, ops: (t: PictureTarget) => OfficePatch[], held = true): Promise<boolean> {
    pictureEdits += 1;
    const entered = props.api.asked?.();
    const run = commits
      .after(pendingCommit, () => stagePicture(s, label, ops, held, entered))
      .catch(() => {
        props.api.refused?.(entered);
        return false;
      })
      .finally(() => {
        pictureEdits -= 1;
      });
    pendingCommit = run;
    syncDraft();
    return run;
  }
  /**
   * The picture as the file has it now: `here`, that very one still at its place (`pictureFollowed`); `changed`, gone,
   * moved, or no telling it from another copy; `unread`, where the file could not be read just now (or its text is past
   * `PICTURES_MOST.document`), which says nothing about the picture. Every edit asked for meanwhile has run
   * first (`quiet`), and the file is read again where one landed.
   */
  async function pictureNow(s: PickedAt): Promise<"here" | "changed" | "unread"> {
    for (;;) {
      const { bytes, inspection } = props.api.session.view;
      const refs = await docxPictureRefs(bytes).catch(() => null);
      const are: DocPictures | null = refs && { hash: inspection.base_hash, pictures: refs, blocks: inspection.document?.blocks ?? [] };
      if (are) markAllTwinned(are);
      await props.api.session.quiet();
      if (props.api.session.view.bytes !== bytes) continue;
      if (!are) return "unread";
      const to = pictureFollowed(s.seen, s, are);
      return to?.block === s.block && to.imageIndex === s.imageIndex ? "here" : "changed";
    }
  }
  /**
   * Checked first against the file as it is now; the engine checks it again (`expect_part`, the paragraph's id as it was
   * when the picture was picked). An edit not made always says why, and is never tried again by itself; the picture is
   * let go only where it changed, and only while it is still the one picked.
   */
  async function stagePicture(s: PickedAt, label: string, ops: (t: PictureTarget) => OfficePatch[], held: boolean, entered: number | undefined): Promise<boolean> {
    const shown = () => !untrack(pagesOn) && props.placement !== "compare";
    const wanted = () => !held || (samePicture(picNow, s) && shown());
    const not = (why: string) => {
      props.api.say(why);
      props.api.refused?.(entered);
      return false;
    };
    const changed = () => {
      if (picNow && samePicture(picNow, s)) {
        // Lost with the document, never let go of: another edit waiting on this pick is refused too, and says so.
        pickBecame.set(s, null).set(picNow, null);
        clearPicture();
        if (focusLost()) focusPaper();
      }
      return not(DOCS_WORDS.pictureChanged);
    };
    /** Not wanted any more: let go of on purpose, nothing is said or refused; moved or lost with the document, it is. */
    const unwanted = () => shown() && pickMoved(s, picNow) && changed();
    if (!wanted()) return unwanted();
    // An edit already on its way is waited out once (as Insert image does), never this one dropped without a word.
    const ready = await readyOnceSettled(() => untrack(editable) && !untrack(props.api.busy), () => untrack(props.api.mayEdit), settledEdits);
    if (!wanted()) return unwanted();
    if (!ready) return not(untrack(props.api.mayEdit) ? DOCS_WORDS.pictureRetry : DOCS_WORDS.pictureViewOnly);
    const at = await pictureNow(s);
    if (!wanted()) return unwanted();
    if (at === "changed") return changed();
    if (at === "unread" || !untrack(editable)) return not(DOCS_WORDS.pictureRetry);
    const list = ops({ block: s.block, imageIndex: s.imageIndex, part: s.part, paraId: s.paraId });
    if (!list.length) return not(DOCS_WORDS.pictureRetry);
    // A box opened meanwhile keeps its block as drawn, so the edit landing never takes the caret out of it.
    if (await holdWhile(props.api.stage(label, list, entered))) return true;
    // Refused: the engine's reason is said already. Where the file changed under the edit, that is said in its place.
    return (await pictureNow(s)) === "changed" ? changed() : false;
  }

  async function deletePicture(): Promise<void> {
    const s = picNow;
    if (!s) return;
    const count = () => liveDoc()?.blocks.length ?? 0;
    let had = 0;
    let drawnAs = docSeen;
    const gone = await changePicture(s, DOCS_WORDS.deleteImage, (t) => {
      had = count();
      drawnAs = docSeen;
      return deleteImageOps(t);
    });
    if (!gone) return;
    const now = picNow;
    if (now && !samePicture(now, s)) {
      // Another picture picked meanwhile keeps its pick: a paragraph gone from before it moves it up by one.
      // Unless the file has been drawn since (`pictureRedrawn` followed it there).
      if (count() < had && now.block > s.block && docSeen === drawnAs) {
        const up: PickedAt = { ...now, block: now.block - 1, seen: withoutBlock(now.seen, s.block) };
        pickBecame.set(now, up);
        pickPicture(up);
        setCurrent(up.block);
      }
      return;
    }
    clearPicture();
    if (focusLost() || document.activeElement?.closest?.(".dlv-doc-picwrap")) focusPaper();
  }

  let altInput: HTMLTextAreaElement | undefined;
  /** Alt text typed and not saved, as it would be written; null where there is none (untouched words are never rewritten). */
  function altUnsaved(): string | null {
    if (!altNow || altNow.text === altNow.was) return null;
    const text = altTextOf(altNow.text);
    return text === altNow.was ? null : text;
  }
  /** The panel put away with what it holds. */
  function dropAlt(): void {
    if (!altNow) return;
    altNow = null;
    setAltOpen(false);
    syncDraft();
  }
  function openAlt(text?: string): void {
    const p = pickedPicture();
    if (!p) return;
    const fit = altKept && picNow ? keptAltFit(altKept, picNow, picNow.seen) : "other";
    const kept = altKept && fit === "same" ? altKept.text : null;
    if (fit !== "other") altKept = null;
    altNow = { was: p.descr, text: text ?? kept ?? p.descr };
    setAltDraft(altNow.text);
    placeAlt();
    setAltOpen(true);
    syncDraft();
  }
  /** The panel drawn: the keys in it, the caret after the words. */
  function mountAlt(ta: HTMLTextAreaElement): void {
    altInput = ta;
    queueMicrotask(() => {
      if (altInput !== ta || !altNow) return;
      grow(ta);
      ta.focus({ preventScroll: true });
      ta.setSelectionRange(ta.value.length, ta.value.length);
      if (!altFoot()) ta.closest(".dlv-docalt")?.scrollIntoView({ block: "nearest" });
    });
  }
  /** A phone held upright: the panel is docked in the surface's bottom bar, over the keys, in place of the strip. */
  const altFoot = () => (props.placement === "mobile" ? (host?.findFootMount?.() ?? null) : null);
  /** Places the panel by the picture as both are drawn now; its height is what it opens at, before anything is typed. */
  function placeAlt(): void {
    const frame = pictureFrame();
    const w = wrap;
    if (!altNow || !frame || !w || !article || untrack(altFoot)) return;
    const box = w.getBoundingClientRect();
    const sheet = (article.parentElement ?? w).getBoundingClientRect();
    // What sticks over the page's top as it scrolls: the head, and the ruler under it.
    const over = [".dlv-docs-head", ".dlv-docs-ruler"].reduce((h, q) => h + (w.querySelector(q)?.getBoundingClientRect().height ?? 0), 0);
    const shown = { left: Math.max(box.left, sheet.left) + 16, top: box.top + over + 8, right: Math.min(box.left + w.clientWidth, sheet.right) - 16, bottom: box.bottom };
    const at = altPanelPlace(frame.getBoundingClientRect(), untrack(coarse) ? 140 : 120, article.getBoundingClientRect(), shown, getComputedStyle(frame).direction === "rtl");
    setAltAt({ ...at, left: Math.round(at.left - box.left + w.scrollLeft), top: Math.round(at.top - box.top + w.scrollTop), width: Math.round(at.width) });
  }
  // A phone turned on its side while it is open: from the bar at the foot to the picture's side.
  createEffect(
    () => altOpen() && !altFoot(),
    (on) => {
      if (on) placeAlt();
    },
  );
  // Docked over the keys: the picture is kept in sight above it, as the keys come up and the page grows shorter.
  createEffect(
    () => altOpen() && !!altFoot(),
    (on) => {
      if (!on || !wrap || typeof ResizeObserver === "undefined") return;
      const ro = new ResizeObserver(() => pictureFrame()?.scrollIntoView({ block: "nearest" }));
      ro.observe(wrap);
      return () => ro.disconnect();
    },
  );
  const typeAlt = (ta: HTMLTextAreaElement) => {
    if (!altNow) return;
    setAltDraft((altNow.text = ta.value));
    grow(ta);
    syncDraft();
  };
  function closeAlt(): void {
    dropAlt();
    focusPicture();
  }
  /** Save: the words as the engine keeps them; nothing at all clears the description, never the file's name in its place. */
  let altSaving: object | null = null;
  async function saveAlt(): Promise<void> {
    const s = picNow;
    const at = altNow;
    // Pressed again while the first is on its way: one edit, one undo step.
    if (!s || !at || altSaving === at) return;
    const text = altUnsaved();
    if (text === null) return closeAlt();
    const typed = at.text;
    altSaving = at;
    refocusPicture = true;
    const ok = await changePicture(s, DOCS_WORDS.altText, (t) => updateImageOps(t, { alt_text: text }));
    altSaving = null;
    if (altNow !== at) return;
    if (!ok) refocusPicture = false;
    else if (at.text === typed) closeAlt();
    else at.was = text;
  }
  // Leaving the page, ⌘S and Send updates save alt text being typed too, the panel left open (as a box's words are).
  const stageAlt = async () => {
    const s = picNow;
    const at = altNow;
    const text = altUnsaved();
    if (s && at && text !== null && (await changePicture(s, DOCS_WORDS.altText, (t) => updateImageOps(t, { alt_text: text })))) at.was = text;
    syncDraft();
  };
  onCleanup(props.api.onFlush(stageAlt));

  /** The corner being dragged: where it started, the picture's width then as drawn, and its size in the file. */
  let resizing: { id: number; el: Element; wrap: Element; x: number; w0: number; scale: number; by: number; cx: number; cy: number; most: number; col: number | undefined } | null = null;
  let resizeFrame = 0;
  let resizeTo: number | null = null;
  /** The corner a picture is dragged by, from its paragraph as drawn (`dir="auto"` says none a stylesheet can read). */
  const cornerOf = (own: Element) => {
    const cs = getComputedStyle(own);
    return dragCorner(cs.textAlign, cs.direction === "rtl");
  };
  const resizeSize = (r: NonNullable<typeof resizing>, to: number) => pictureSizeEmu(r.cx, r.cy, r.w0, to, r.most, r.col);
  function startResize(e: PointerEvent, block: number, p: DrawnPicture): void {
    // One finger, one corner: a second press never takes a drag over, and none starts on a size still being written.
    if (resizing) return;
    if (e.button !== 0 || !pictureEditable(block) || pictureEdits > 0 || resized) return;
    const el = e.currentTarget as HTMLElement;
    const wrapEl = el.closest(".dlv-doc-picwrap");
    const img = wrapEl?.querySelector<HTMLImageElement>(".dlv-doc-pic");
    if (!wrapEl || !img || img.offsetWidth <= 0) return;
    e.preventDefault();
    e.stopPropagation();
    el.setPointerCapture?.(e.pointerId);
    resizing = {
      id: e.pointerId,
      el,
      wrap: wrapEl,
      x: e.clientX,
      w0: img.offsetWidth,
      scale: img.getBoundingClientRect().width / img.offsetWidth || 1,
      by: cornerOf(wrapEl).by,
      cx: p.cx,
      cy: p.cy,
      most: p.textWidthEmu ?? DOC_TEXT_WIDTH_EMU,
      // The column it is drawn against (`fitPictures`), so the corner stays under the pointer.
      col: parseFloat(article?.style.getPropertyValue("--dlv-pic-col") ?? "") || undefined,
    };
    setPicDrag({ width_emu: p.cx, height_emu: p.cy });
  }
  function moveResize(e: PointerEvent): void {
    const r = resizing;
    if (!r || e.pointerId !== r.id) return;
    e.preventDefault();
    resizeTo = Math.max(1, Math.round(r.w0 + ((e.clientX - r.x) / r.scale) * r.by));
    // One redraw a frame, however fast the pointer reports.
    if (!resizeFrame) {
      resizeFrame = requestAnimationFrame(() => {
        resizeFrame = 0;
        const size = resizing && resizeTo !== null ? resizeSize(resizing, resizeTo) : null;
        if (!size) return;
        setPicDrag(size);
        flush();
        placeChrome();
      });
    }
  }
  /** The drag taken down: its frame, its capture (whose loss is then no news). */
  function dropResize(r: NonNullable<typeof resizing>): void {
    resizing = null;
    resizeTo = null;
    if (resizeFrame) cancelAnimationFrame(resizeFrame);
    resizeFrame = 0;
    if (r.el.hasPointerCapture?.(r.id)) r.el.releasePointerCapture(r.id);
  }
  function endResize(e: PointerEvent, commit: boolean): void {
    const r = resizing;
    if (!r || e.pointerId !== r.id) return;
    const to = resizeTo ?? r.w0;
    dropResize(r);
    const s = picNow;
    const size = commit && s && Math.abs(to - r.w0) >= 2 ? resizeSize(r, to) : null;
    if (!s || !size || size.width_emu === r.cx) {
      setPicDrag(null);
      return;
    }
    // Kept on screen at its new size until the file's own is drawn; one step, as a person dragged it. The drag is done
    // as the finger lifts: a press elsewhere or Undo right after it never drops it (`held` false).
    setPicDrag(size);
    dragHeld = true;
    refocusPicture = true;
    const mine: HeldSize = { at: s, width_emu: size.width_emu, landed: false };
    holdSize(mine);
    void changePicture(s, DOCS_WORDS.resizeImage, (t) => updateImageOps(t, size), false).then((ok) => {
      if (resized === mine) {
        mine.landed = ok;
        // Refused, or drawn already: nothing more is coming that would let it go.
        if (!ok || picturesOf === props.api.session.view.bytes) holdSize(null);
      }
      if (ok || !samePicture(picNow, s)) return;
      dragHeld = false;
      refocusPicture = false;
      setPicDrag(null);
    });
  }
  /** A drag let go of with nothing staged (Escape, a cancelled pointer or its capture lost, the picture let go or redrawn). */
  function cancelResize(): void {
    if (!resizing) return;
    dropResize(resizing);
    setPicDrag(null);
  }
  onCleanup(cancelResize);

  /** The picked picture's keys: Delete and Backspace delete it (one step; no box opens), Escape lets it go. */
  const onPictureKey = (e: KeyboardEvent, block: number, p: DrawnPicture) => {
    if (composing(e)) return;
    if (!isPicked(block, p)) {
      if (e.key !== "Enter" && e.key !== " ") return;
      const frame = (e.currentTarget as HTMLElement).querySelector<HTMLElement>(".dlv-doc-picframe");
      if (!frame) return;
      e.preventDefault();
      selectPicture(block, p, frame);
      return;
    }
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      if (resizing) cancelResize();
      else clearPicture();
    } else if ((e.key === "Delete" || e.key === "Backspace") && !e.metaKey && !e.ctrlKey && !e.altKey) {
      e.preventDefault();
      e.stopPropagation();
      if (!e.repeat && !resizing) void deletePicture();
    }
  };

  /**
   * The picked picture's tools (its bar; while its corner is dragged, its size) on the picture, never on the words round
   * it: `pictureToolsPlace` says where, the stylesheet puts them there. Drawn at the screen's size whatever the page's
   * zoom, so what is measured here is what a finger meets.
   */
  const placeTools = (el: HTMLElement) => {
    requestAnimationFrame(() => setTools(el));
  };
  function setTools(el: HTMLElement): void {
    const own = el.closest<HTMLElement>(".dlv-doc-picwrap");
    const frame = own?.querySelector(".dlv-doc-picframe");
    if (!el.isConnected || !own || !frame || !article) return;
    const rtl = getComputedStyle(own).direction === "rtl";
    const corner = cornerOf(own).side;
    own.dataset.corner = corner;
    const page = article.getBoundingClientRect();
    const room = { left: Math.max(0, page.left) + 8, right: Math.min(window.innerWidth, page.right) - 8 };
    const finger = untrack(coarse);
    const at = pictureToolsPlace(frame.getBoundingClientRect(), el.getBoundingClientRect(), room, { rtl, corner, reach: finger ? 24 : 16, gap: finger ? 24 : 16 });
    own.dataset.tools = at;
    el.style.removeProperty("--dlv-pictools-shift");
    if (at !== "over") return;
    const r = el.getBoundingClientRect();
    const shift = shiftInside(r, room);
    // Measured on the screen, moved in its own pixels: any zoom it is drawn at is taken out first.
    if (shift) el.style.setProperty("--dlv-pictools-shift", `${Math.round(shift / (r.width / el.offsetWidth || 1))}px`);
  }
  /** The tools and the Alt text panel placed again: the page drawn anew, zoomed or resized, the picture dragged. */
  const placeChrome = () => {
    const el = picNow && article?.querySelector<HTMLElement>(".dlv-doc-pictools>*");
    if (el) setTools(el);
    placeAlt();
  };

  /** A size as the drag says it: the file's own pixels, which a page narrower than its paper draws smaller. */
  const pictureSizeWords = (d: { width_emu: number; height_emu: number }) => `${Math.round(d.width_emu / EMU_PER_PX)} × ${Math.max(1, Math.round(d.height_emu / EMU_PER_PX))} px`;

  /** A paragraph's pictures: each a frame to pick in Edit; the picked one with its ring, its tools and its resize corner. */
  const pictureRow = (b: DocBlock, list: () => readonly DrawnPicture[]) => (
    // `list` is read where it is drawn: an edit draws the paragraph anew before the file's pictures are read again.
    <span class="dlv-doc-pics" data-pictures={String(list().length)}>
      <For each={list()}>
        {(p) => {
          const on = () => isPicked(b.block_index, p);
          const live = () => (on() ? picDrag() : null);
          const pickable = () => pictureEditable(b.block_index);
          let own: HTMLElement | undefined;
          // Drawn anew under a drag (another edit landed): its corner is gone, and the drag with it.
          onCleanup(() => {
            if (own && resizing?.wrap === own) cancelResize();
          });
          return (
            <span ref={(el) => (own = el)} class={["dlv-doc-picwrap", { "is-selected": on(), "is-resizing": !!live() }]} data-image-index={String(p.imageIndex)} onKeyDown={(e) => pickable() && onPictureKey(e, b.block_index, p)}>
              <span
                class="dlv-doc-picframe"
                role={pickable() ? "button" : undefined}
                tabindex={pickable() ? "0" : undefined}
                aria-label={pickable() ? (p.alt ? t("deliverables.list.is", { name: DOCS_WORDS.picture, value: p.alt }) : DOCS_WORDS.picture) : undefined}
                aria-pressed={pickable() ? (on() ? "true" : "false") : undefined}
                onClick={(e) => {
                  if (!pickable()) return;
                  e.preventDefault();
                  e.stopPropagation();
                  selectPicture(b.block_index, p, e.currentTarget);
                }}
              >
                <img class="dlv-doc-pic" src={p.url} alt={p.alt} draggable="false" style={{ width: pictureCssWidth(live()?.width_emu ?? heldWidth(b.block_index, p) ?? p.cx, p.textWidthEmu), "aspect-ratio": `${p.cx} / ${p.cy}` }} />
              </span>
              {/* One thing at a time: while it is described, its corner and its tools step aside for the panel. */}
              <Show when={on() && !altOpen()}>
                <span
                  class="dlv-doc-pichandle"
                  aria-hidden="true"
                  // Dragged towards the screen's far side near its edge: never the phone's swipe back.
                  data-no-swipe-back=""
                  onPointerDown={(e) => startResize(e, b.block_index, p)}
                  onPointerMove={moveResize}
                  onPointerUp={(e) => endResize(e, true)}
                  onPointerCancel={(e) => endResize(e, false)}
                  onLostPointerCapture={(e) => endResize(e, false)}
                />
                <span class="dlv-doc-pictools">
                  <Show
                    when={live()}
                    fallback={
                      <span ref={placeTools} class="dlv-doc-picbar" role="toolbar" aria-label={DOCS_WORDS.pictureTools}>
                        <button type="button" class="dlv-tool dlv-doc-picalt" onClick={() => openAlt()}>
                          {DOCS_WORDS.altText}
                        </button>
                        <button type="button" class="dlv-tool is-icon dlv-doc-picdel" aria-label={DOCS_WORDS.deleteImage} title={DOCS_WORDS.deleteImage} onClick={() => void deletePicture()}>
                          <Ic i="i-trash" />
                        </button>
                      </span>
                    }
                  >
                    {(d) => (
                      <span ref={placeTools} class="dlv-doc-picdims dlv-docs-num">
                        {pictureSizeWords(d())}
                      </span>
                    )}
                  </Show>
                </span>
              </Show>
            </span>
          );
        }}
      </For>
    </span>
  );

  // ------------------------------------------------------------------------------------------------ drawing

  /**
   * A symbol among the words (Word's Insert Symbol). It holds no text of its own (the stylesheet draws `data-sym`), so
   * the words' offsets, copies and Find never meet it; a screen reader says its character.
   */
  const symbol = (s: DrawnSymbol, css: string, link?: LinkedPiece["link"]) => (
    <span
      class={{ "dlv-doc-sym": true, "is-unknown": s.char === null, "dlv-doc-link": !!link }}
      style={css || undefined}
      data-sym={s.char ?? ""}
      data-link={link?.safe ?? undefined}
      role="img"
      aria-label={s.char === null ? t("deliverables.doc.symbolUnknown") : s.char.trim() || t("deliverables.doc.symbol")}
      title={s.char === null ? t("deliverables.doc.symbolUnknown") : link?.safe ?? undefined}
    />
  );

  const paragraph = (b: DocBlock) => {
    // One memo each: a drawing that says the same of this paragraph draws nothing of it again.
    const engine = createMemo(() => shownOf().get(b.block_index) ?? null);
    const level = headingLevel(b.style_id ?? undefined);
    const kept = createMemo(() => lockedAt(b.block_index));
    const isEditing = () => editing()?.block === b.block_index;
    const here = () => blockNotes(props.notes, b.text, props.revision?.id);
    const runs = createMemo(() => linkedPieces(shownRuns(engine()), b.text, paragraphLinks(b, safeLinkUrl)));
    const pics = () => pictures().get(b.block_index);
    const look = createMemo(() => directionOf(b), { equals: (was, now) => was.dir === now.dir && was.isolate === now.isolate });
    const marker = createMemo(() => listMarker(engine()));
    /** Its tracked changes and comments: drawn again only for its own that changed. */
    const redline = createMemo(() => marks()?.paragraphs.get(b.block_index) ?? null, { equals: sameMarks });
    const inline = () => (markup() === "all" && redline()?.marks.length ? redline() : null);
    /** Struck with its mark, no words left: gone once accepted. Clean draws it so; Simple keeps its change bar's place. */
    const struckWhole = () => goesWithMark(b.text, engine(), redline()) && !isEditing();
    /** The document's body text, for a paragraph with no words left but struck ones; a heading keeps its style's own. */
    const bodyFace = () => (level ? "" : [bodyFont() && `font-family:${bodyFont()}`, bodySize() && `font-size:${bodySize()}pt`].filter(Boolean).join(";"));
    const drawnRun = (r: LinkedPiece) => r.sym ? symbol(r.sym, r.css, r.link) : (
            <span
              style={r.css}
              class={r.link ? "dlv-doc-link" : undefined}
              data-link={r.link?.safe ?? undefined}
              title={r.link?.safe ?? undefined}
              role={followTap() && r.link?.safe ? "link" : undefined}
              tabindex={followTap() && r.link?.safe ? "0" : undefined}
              onKeyDown={(e) => {
                if (!followTap() || !r.link?.safe || (e.key !== "Enter" && e.key !== " ")) return;
                e.preventDefault();
                followLink(r.link.safe);
              }}
            >
              {r.text}
            </span>
    );
    /** Set against its end or the middle: its bar stands there with its words, and a list's marker joins their line. */
    const aside = () => setAside(engine(), look().dir === "rtl");
    return (
      <div
        class={["dlv-para", { [`is-h${level}`]: level > 0, "is-kept": kept(), "is-current": current() === b.block_index && editable() && picSel()?.block !== b.block_index, "is-editing": isEditing(), "is-list": !!engine()?.lst, "has-long-marker": !!marker()?.long, "is-set-end": aside() === "end", "is-set-center": aside() === "center", "is-rule": isRule(b, engine()) && !inline(), "is-rl-gone": struckWhole() && markup() === "clean", "is-rl-folded": struckWhole() && markup() === "simple", "is-rl-mark": markup() === "all" && !b.text && !redline()?.marks.length && !!(redline()?.added || redline()?.struck) }]}
        data-block={String(b.block_index)}
        dir={look().dir}
        role={level ? "heading" : undefined}
        aria-level={level || undefined}
        title={kept() && editable() ? keptWords() : undefined}
        style={paragraphCss(engine(), ownFormat(b))}
      >
        {/* Its pictures (Track 5A), at their size on the page, never wider than it; outside the words, so offsets hold. */}
        <Show when={pics()}>{(list) => pictureRow(b, list)}</Show>
        <Show when={barOf(redline())}>{(card) => changeBar(card)}</Show>
        {/* Its marker holds no text of its own (the stylesheet draws `data-marker`): the words' offsets, copies and Find
            never meet it. */}
        <Show when={marker()}>
          {(m) => (
            <span class="dlv-list-marker" aria-hidden="true" data-find-skip>
              <span data-marker={m().text} style={m().css} />
            </span>
          )}
        </Show>
        {/* The words and their notes' numbers, one box: a list item sets it beside its marker. */}
        <span class="dlv-para-words">
        <Show
          when={isEditing()}
          fallback={
            <span data-text dir={look().isolate ? "ltr" : undefined}>
              <Show when={inline()} fallback={<Show when={runs().length > 0} fallback={b.text}><For each={runs()}>{drawnRun}</For></Show>}>
                {(m) => <For each={redlinePieces(runs(), b.text, m().marks, bodyFace())}>{(r) => marked(r, () => drawnRun(r))}</For>}
              </Show>
            </span>
          }
        >
          <textarea
            ref={mountEditor}
            class="dlv-office-edit"
            dir={look().isolate ? "ltr" : look().dir}
            rows={1}
            aria-label={level ? t("deliverables.write.heading") : t("deliverables.write.paragraph")}
            style={editStyle(b)}
            placeholder={keptSymbols(runs())}
            value={draft()}
            onInput={(e) => {
              draftNow = e.currentTarget.value;
              setDraft(draftNow);
              grow(e.currentTarget);
              trackBox(e.currentTarget);
              syncDraft();
              boxStage.poke();
            }}
            onCompositionStart={() => boxStage.composing(true)}
            onCompositionEnd={() => boxStage.composing(false)}
            onSelect={(e) => trackBox(e.currentTarget)}
            onKeyUp={(e) => trackBox(e.currentTarget)}
            onMouseUp={(e) => trackBox(e.currentTarget)}
            onKeyDown={onEditKey}
            onBlur={(e) => {
              // Only the box left commits: one taken away as its paragraph moved on is drawn again where that stands.
              if (!editNow || whereNow(editNow)?.block !== b.block_index) return;
              if (shownBlocks.includes(b)) return void commitEdit();
              // So is one whose paragraph is drawn anew in its place (a tool still being written as the box opened there
              // has landed): it goes on in the new drawing, its words and its caret as they were (`mountEditor`).
              editNow = { ...editNow, caret: e.currentTarget.selectionStart, end: e.currentTarget.selectionEnd };
              boxStage.composing(false);
            }}
          />
        </Show>
        <Show when={here().length > 0 && !isEditing()}>{markerButton(here())}</Show>
        </span>
      </div>
    );
  };

  const table = (b: DocBlock) => {
    // Its cells as the engine gives them (in full once it sends `cells`), each row as long as it is; a cell it cut or
    // left out is drawn and kept as it is (`cellReadOnly`), never written back.
    // Its rows and cells stay as they are drawn, by their place, and only their words follow an edit: made anew, they
    // would take away an open box as it saves itself, its caret and an input method's word with it, and the cell under a
    // press that closes one before the press is a click.
    const shown = createMemo(() => tables().get(b.block_index));
    const grid = createMemo(() => tableView(shown()));
    const overflow = () => tableOverflow(tables().get(b.block_index));
    const kept = createMemo(() => lockedAt(b.block_index));
    // Its cells set in the font the drawing engine draws them in, else the document's body font (Iter 3B): never the
    // page's fallback serif beside paragraphs drawn in the file's own.
    const engine = createMemo(() => shownOf().get(b.block_index));
    const font = () => {
      const f = tableFontCss(engine()) || bodyFont();
      return f ? `font-family:${f}` : undefined;
    };
    const rtl = () => rtlTables().has(b.block_index);
    const texts = createMemo(() => grid().map((row) => row.map((c) => c.text)));
    const bidiAt = (r: number, c: number) => cellBidi(engine(), r, c, texts()[r]?.length ?? 0);
    /**
     * The side a number alone stands at: its column's (under its header), else the table's own (set right to left, else
     * by its words), else the document's.
     */
    const columns = createMemo(() => columnsRtl(texts(), bidiAt));
    const numbersRtl = createMemo(() => rtl() || (leansRtl(texts().flat()) ?? docRtl()));
    /** Its changes' marks, held with its words while an open cell's box saves itself (`tables`): those unseen under the box keep its width. */
    let shownRedline: TableMarks | null = null;
    const redline = createMemo(() => {
      const now = marks()?.tables.get(b.block_index) ?? null;
      return (shownRedline = heldBlock() === b.block_index ? shownRedline : now);
    });
    /** A row put in or struck whole; one struck is gone in Simple and Clean, as it will be once accepted. */
    const rowMark = (r: number) => {
      const what = redline()?.rows.get(r);
      return what && (markup() === "all" ? `is-rl-${what}` : what === "struck" ? "is-rl-gone" : undefined);
    };
    return (
      // The scroller runs as its table does, so a wide one opens at its first column; the count under it, as the app does.
      <div class={["dlv-office-tablewrap", { "is-kept": kept(), "is-at": tableAt()?.block === b.block_index, "has-more": !!tableOverflowWords(overflow()) }]} dir={rtl() ? "rtl" : "ltr"} data-table={String(b.block_index)} title={kept() && editable() ? keptWords() : undefined}>
        <table class="dlv-doc-table" style={font()} dir={rtl() ? "rtl" : "ltr"}>
          <tbody>
            <For each={grid()} keyed={false}>
              {(row, r) => (
                <tr class={rowMark(r)}>
                  <For each={row()} keyed={false}>
                    {(cell, c) => {
                      const on = () => {
                        const e = cellEdit();
                        return !!e && e.block === b.block_index && e.row === r && e.col === c;
                      };
                      const at = () => {
                        const t = tableAt();
                        return !!t && t.block === b.block_index && t.row === r && t.col === c;
                      };
                      const look = createMemo(() => textDirection(bidiAt(r, c), on() ? cellDraft() : cell().text, columns()[c] ?? numbersRtl()));
                      const redlined = createMemo(() => redline()?.cells.get(`${r}:${c}`) ?? null, { equals: sameMarks });
                      const inline = () => (markup() === "all" && redlined()?.marks.length ? redlined() : null);
                      /** Its words and symbols, where it holds a symbol. */
                      const symbols = createMemo(() => cellSymbols(engine(), r, c, row().length, cell().text), { equals: sameMarks });
                      const drawn = (p: DrawnRun) => (p.sym ? symbol(p.sym, p.css) : p.text);
                      /** Its text, with what was put in, struck or commented on in it marked. */
                      const said = () => (
                        <Show when={inline()} fallback={<Show when={symbols().length} fallback={cell().text}><For each={symbols()}>{drawn}</For></Show>}>
                          {(m) => <For each={redlinePieces(symbols(), cell().text, m().marks)}>{(p) => marked(p, () => drawn(p))}</For>}
                        </Show>
                      );
                      // The cell's words as the page draws them: at rest, and unseen under its open box.
                      const words = () => (
                        <Show when={look().isolate} fallback={said()}>
                          <bdi dir="ltr">{said()}</bdi>
                        </Show>
                      );
                      return (
                        <td
                          dir={look().dir}
                          data-cell={`${r}:${c}`}
                          class={{ "is-editable": editable() && !kept() && !cell().readOnly, "is-cut": editable() && !kept() && cell().readOnly, "is-at": at() && !on(), "is-editing": on() }}
                          aria-readonly={editable() && cell().readOnly ? "true" : undefined}
                          title={editable() && !kept() && cell().readOnly ? keptWords() : undefined}
                          onMouseDown={(e) => {
                            // A press on the cell round its box keeps the caret in it, never commits it.
                            if (on() && !(e.target as Element).closest(".dlv-office-cell-edit")) e.preventDefault();
                          }}
                          onClick={() => void pressCell(b.block_index, r, c)}
                        >
                          <Show when={on()} fallback={words()}>
                            {/* Under it, unseen, the cell's words as they are drawn hold its column's width and its row's height. */}
                            <input
                              ref={mountCell}
                              class="dlv-office-cell-edit"
                              dir={look().isolate ? "ltr" : look().dir}
                              size={1}
                              aria-label={t("deliverables.write.cellAt", { r: String(r + 1), c: String(c + 1) })}
                              placeholder={keptSymbols(symbols())}
                              value={cellDraft()}
                              onInput={(e) => {
                                cellDraftNow = e.currentTarget.value;
                                setCellDraft(cellDraftNow);
                                trackCell(e.currentTarget);
                                syncDraft();
                                cellStage.poke();
                              }}
                              onCompositionStart={() => cellStage.composing(true)}
                              onCompositionEnd={() => cellStage.composing(false)}
                              onSelect={(e) => trackCell(e.currentTarget)}
                              onKeyUp={(e) => trackCell(e.currentTarget)}
                              onMouseUp={(e) => trackCell(e.currentTarget)}
                              onKeyDown={(e) => {
                                // An input method confirming a word (Safari says keyCode 229) is never a commit.
                                if (e.isComposing || e.keyCode === 229) return;
                                const plain = !e.altKey && !e.ctrlKey && !e.metaKey;
                                if (e.key === "Enter" || e.key === "Escape") {
                                  // Enter and Escape both keep what was typed and leave the cell (Iter 3B), as Docs does.
                                  e.preventDefault();
                                  // Refused words left as they are: Escape lets them go (`refusedDraft`).
                                  leaving = e.key === "Escape" ? refusedDraft : null;
                                  commitCell();
                                } else if (e.key === "Tab" && plain) {
                                  // Tab to the next cell that may be written (Shift+Tab back), past cut ones; from the
                                  // table's last cell, a new row. At an end with nowhere to go, the caret stays.
                                  e.preventDefault();
                                  const to = e.repeat ? null : cellTarget(e.shiftKey ? "prev" : "next");
                                  if (to) void moveCell(to);
                                } else if ((e.key === "ArrowUp" || e.key === "ArrowDown") && plain && !e.shiftKey) {
                                  // A cell's box is one line, so its caret is always on its first and last: up and down go
                                  // to the cell above or below, its words selected by a Tab or not (as Word does); Shift
                                  // still extends a selection, and where there is no cell the caret moves as it always did.
                                  // Held down, it never runs on over words just refused.
                                  const to = e.repeat && wordsBack() ? null : cellTarget(e.key === "ArrowUp" ? "up" : "down");
                                  if (to) {
                                    e.preventDefault();
                                    void moveCell(to, "end");
                                  }
                                }
                              }}
                              onBlur={() => {
                                // Only the cell still being typed in commits on leaving: a move has committed it already.
                                const now = cellNow && whereNow(cellNow);
                                if (now && now.block === b.block_index && now.row === r && now.col === c) commitCell();
                              }}
                            />
                            <span class="dlv-office-cell-hold" aria-hidden="true">
                              {words()}
                            </span>
                          </Show>
                          <Show when={!on() && barOf(redlined())}>{(card) => changeBar(card)}</Show>
                        </td>
                      );
                    }}
                  </For>
                </tr>
              )}
            </For>
          </tbody>
        </table>
        {/* Past the engine's bound (500 rows, 50 columns) the rest is counted, never drawn as empty kept rows: Pages
            draws the whole table. */}
        <Show when={tableOverflowWords(overflow())}>
          {(words) => (
            <div class="dlv-doc-table-more" role="note" dir={isRtl() ? "rtl" : "ltr"}>
              <span class="dlv-doc-table-more-n"><bdi dir="ltr">{words()}</bdi></span>
              <Show when={!props.compact}>
                <button type="button" class="dlv-doc-table-more-pages" title={DOCS_WORDS.printPreview} onClick={() => void showPages()}>
                  {VIEW_WORDS.pages}
                </button>
              </Show>
            </div>
          )}
        </Show>
      </div>
    );
  };

  const viewSwitch = () => (
    <div class="dlv-office-viewswitch" role="group" aria-label={VIEW_WORDS.group}>
      <button ref={(el) => (flowButton = el)} type="button" class="dlv-tool" aria-pressed={pagesOn() ? "false" : "true"} onClick={() => showFlow()}>
        {flowWord()}
      </button>
      <button type="button" class="dlv-tool" title={DOCS_WORDS.printPreview} aria-pressed={pagesOn() ? "true" : "false"} onClick={() => void showPages()}>
        {VIEW_WORDS.pages}
      </button>
    </div>
  );

  // ------------------------------------------------------------------------------------------------ the menu bar

  /** A tick or a dot that keeps its place, so the words of checked and unchecked items line up. */
  const check = () => (
    <MenuItemIndicator class="dlv-docs-check" keepMounted>
      <Ic i="i-check" class="ic s" />
    </MenuItemIndicator>
  );

  const zoomItems = () => (
    <MenuRadioGroup value={String(zoom())} onValueChange={(v: string) => setZoom(Number(v) || 1)}>
      <For each={ZOOMS}>
        {(z) => (
          <MenuRadioItem class="mi" value={String(z)} label={zoomWord(z)} closeOnSelect>
            {check()}
            <span class="dlv-docs-num">{zoomWord(z)}</span>
          </MenuRadioItem>
        )}
      </For>
    </MenuRadioGroup>
  );

  const styleItems = (withKeys: boolean) => (
    <For each={DOC_STYLES}>
      {(st) => (
        <MenuItem
          class={`mi dlv-docs-style-item is-${st.key}`}
          value={st.key}
          disabled={!ids()[st.key] || noTools()}
          title={ids()[st.key] ? undefined : DOCS_WORDS.noStyle}
          shortcut={withKeys ? ({ normal: "mod+alt+0", h1: "mod+alt+1", h2: "mod+alt+2", h3: "mod+alt+3" } as Record<string, string>)[st.key] : undefined}
          onSelect={() => void keep(() => setStyle(st.key))}
        >
          {st.label}
        </MenuItem>
      )}
    </For>
  );

  /** Each menu's items, drawn by the menu bar and, on a narrow surface, by Menus one column at a time. */
  const fileItems = () => (
    <>
            {/* Every edit saves itself: File has no Save or Discard (a conflict's own notice keeps Discard edits). */}
            <Show when={host?.download}>
              <MenuItem class="mi" onSelect={download}>
                {DOCS_WORDS.download}
              </MenuItem>
            </Show>
    </>
  );
  const editItems = () => (
    <>
          <Show when={editable()}>
            <MenuItem class="mi" shortcut="mod+z" disabled={history().undo === 0 || props.api.busy()} onSelect={() => undoRedo(false)}>
              {DOCS_WORDS.undo}
            </MenuItem>
            <MenuItem class="mi" shortcut="mod+shift+z" disabled={history().redo === 0 || props.api.busy()} onSelect={() => undoRedo(true)}>
              {DOCS_WORDS.redo}
            </MenuItem>
            <MenuSeparator class="sep" />
          </Show>
          <MenuItem class="mi" shortcut="mod+a" disabled={pagesOn()} onSelect={selectAll}>
            {DOCS_WORDS.selectAll}
          </MenuItem>
          <MenuItem class="mi" shortcut="mod+f" onSelect={openFind}>
            {DOCS_WORDS.find}
          </MenuItem>
          <Show when={editable()}>
            <MenuItem class="mi" shortcut={apple() ? "mod+shift+h" : "mod+h"} onSelect={openReplace}>
              {DOCS_WORDS.findReplace}
            </MenuItem>
          </Show>
          <Show when={editable()}>
            <MenuSeparator class="sep" />
            <MenuItem class="mi" destructive disabled={!chosen() || !toolParagraph() || props.api.busy() || pagesOn()} onSelect={() => void deleteParagraph()}>
              {DOCS_WORDS.deleteParagraph}
            </MenuItem>
          </Show>
    </>
  );
  const viewItems = () => (
    <>
          <MenuRadioGroup value={pagesOn() ? "pages" : "flow"} onValueChange={(v: string) => (v === "pages" ? void showPages() : showFlow())}>
            <MenuRadioItem class="mi" value="flow" label={flowWord()} closeOnSelect>
              {check()}
              {flowWord()}
            </MenuRadioItem>
            <MenuRadioItem class="mi" value="pages" label={DOCS_WORDS.printPreview} closeOnSelect>
              {check()}
              {DOCS_WORDS.printPreview}
            </MenuRadioItem>
          </MenuRadioGroup>
          <MenuSeparator class="sep" />
          <Show when={outline().length > 0}>
            <MenuCheckboxItem class="mi" value="outline" checked={!outlineHidden() && !pagesOn()} disabled={pagesOn()} onCheckedChange={(on: boolean) => showOutline(on)}>
              {check()}
              {DOCS_WORDS.outline}
            </MenuCheckboxItem>
          </Show>
          <MenuCheckboxItem class="mi dlv-docs-ruler-item" value="ruler" checked={rulerOn()} disabled={pagesOn()} onCheckedChange={(on: boolean) => setRulerOn(on)}>
            {check()}
            {DOCS_WORDS.ruler}
          </MenuCheckboxItem>
          <MenuSeparator class="sep" />
          <MenuSub>
            <MenuSubTrigger class="mi dlv-docs-sub">
              <span class="dlv-docs-check" aria-hidden="true" />
              {DOCS_WORDS.zoom}
              <span class="dlv-docs-hint dlv-docs-num">{zoomWord(zoom())}</span>
              <Ic i="i-chev" class="ic s dlv-docs-go" />
            </MenuSubTrigger>
            <MenuSubContent class="pop upop dlv-menu dlv-docs-pop" sideOffset={2} collisionPadding={8}>
              {zoomItems()}
            </MenuSubContent>
          </MenuSub>
    </>
  );
  /**
   * The picker's arrows move as a grid's do (`tablePickStep`): up and down a row, left and right a column, where the menu
   * alone would step through the sizes one by one. Held before the menu hears it; a key it leaves (an edge the menu
   * answers, Home, End, a letter) goes on to the menu.
   */
  const tablePickKeys = (e: KeyboardEvent) => {
    if (e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
    const grid = e.currentTarget as HTMLElement;
    const cells = [...grid.querySelectorAll<HTMLElement>(".dlv-docs-tcell")];
    const at = cells.indexOf(e.target as HTMLElement);
    if (at < 0) return;
    const to = tablePickStep(at, e.key, getComputedStyle(grid).direction === "rtl");
    if (to === null || !cells[to]) return;
    e.preventDefault();
    cells[to].focus({ preventScroll: true });
  };
  /**
   * Insert › Table's picker: a grid of sizes, every size up to the one under the pointer (or the keys) shaded, its rows ×
   * columns said under it. A press inserts that table after the paragraph or table the tools act on.
   */
  const tablePicker = () => (
    <>
      <div class="dlv-docs-tablegrid" role="group" aria-label={DOCS_WORDS.insertTable} style={{ "--dlv-docs-pick-cols": String(TABLE_PICK.cols) }} onKeyDown={tablePickKeys}>
        <For each={Array.from({ length: TABLE_PICK.rows * TABLE_PICK.cols }, (_, k) => k)}>
          {(k) => {
            const rows = Math.floor(k / TABLE_PICK.cols) + 1;
            const cols = (k % TABLE_PICK.cols) + 1;
            const size = `${rows} × ${cols}`;
            return (
              <MenuItem
                class="dlv-docs-tcell"
                value={`table:${rows}x${cols}`}
                label={size}
                aria-label={`${DOCS_WORDS.table} ${size}`}
                data-on={pick().rows >= rows && pick().cols >= cols ? "true" : undefined}
                onPointerEnter={() => setPick({ rows, cols })}
                onFocus={() => setPick({ rows, cols })}
                onSelect={() => void keep(() => insertTable(rows, cols))}
              />
            );
          }}
        </For>
      </div>
      <span class="dlv-docs-tablesize dlv-docs-num" aria-hidden="true"><bdi dir="ltr">{`${pick().rows} × ${pick().cols}`}</bdi></span>
    </>
  );
  /** The line spacings, the paragraph's own one checked. */
  const spacingItems = () => (
    <MenuRadioGroup value={toolSpacing() === null ? "" : String(toolSpacing())} onValueChange={(v: string) => void keep(() => setSpacing(Number(v)))}>
      <For each={LINE_SPACINGS}>
        {(sp) => (
          <MenuRadioItem class="mi" value={String(sp.value)} label={sp.label} closeOnSelect>
            {check()}
            <span class="dlv-docs-num">{sp.label}</span>
          </MenuRadioItem>
        )}
      </For>
    </MenuRadioGroup>
  );
  /** A table's row and column tools as menu items (Format › Table): the same path as the strip's. */
  const tableItems = () => (
    <For each={TABLE_TOOLS}>
      {(t) => (
        <MenuItem class="mi" destructive={t.id.endsWith("delete")} disabled={tableToolOff(t.id)} onSelect={() => void tableTool(t.id)}>
          <Ic i={t.icon} />
          {t.label}
        </MenuItem>
      )}
    </For>
  );

  const insertItems = () => (
    <>
            <MenuItem class="mi" disabled={!props.api.canEdit() || props.api.busy() || pagesOn()} onSelect={() => void insertParagraph()}>
              {DOCS_WORDS.paragraphBelow}
            </MenuItem>
            <MenuSeparator class="sep" />
            <For each={DOC_STYLES.filter((st) => st.key.startsWith("h"))}>
              {(st) => (
                <MenuItem class="mi" disabled={!ids()[st.key] || !props.api.canEdit() || props.api.busy() || pagesOn()} title={ids()[st.key] ? undefined : DOCS_WORDS.noStyle} onSelect={() => void insertParagraph(ids()[st.key]!)}>
                  {st.label}
                </MenuItem>
              )}
            </For>
            <MenuSeparator class="sep" />
            <MenuItem class="mi" disabled={!lists()?.bullet || !props.api.canEdit() || props.api.busy() || pagesOn()} title={listMissing("bullet") ? DOCS_WORDS.noBullets : undefined} onSelect={() => void insertParagraph(undefined, lists()?.bullet ?? undefined)}>
              {DOCS_WORDS.bulletItem}
            </MenuItem>
            <MenuItem class="mi" disabled={!lists()?.number || !props.api.canEdit() || props.api.busy() || pagesOn()} title={listMissing("number") ? DOCS_WORDS.noNumbers : undefined} onSelect={() => void insertParagraph(undefined, lists()?.number ?? undefined)}>
              {DOCS_WORDS.numberItem}
            </MenuItem>
            <MenuSeparator class="sep" />
            <MenuSub>
              <MenuSubTrigger class="mi dlv-docs-sub dlv-docs-table-item" disabled={noInsert()}>
                {DOCS_WORDS.table}
                <Ic i="i-chev" class="ic s dlv-docs-go" />
              </MenuSubTrigger>
              <MenuSubContent class="pop upop dlv-menu dlv-docs-pop dlv-docs-tablepick" sideOffset={2} collisionPadding={8} aria-label={DOCS_WORDS.insertTable}>
                {tablePicker()}
              </MenuSubContent>
            </MenuSub>
            <MenuItem class="mi dlv-docs-rule-item" disabled={noInsert()} onSelect={() => void keep(() => insertRule())}>
              {DOCS_WORDS.rule}
            </MenuItem>
            <MenuItem class="mi dlv-docs-image-item" disabled={imageOff()} onSelect={pickImage}>
              {DOCS_WORDS.image}
            </MenuItem>
            <MenuItem class="mi dlv-docs-link-item" shortcut="mod+k" disabled={linkOff()} onSelect={() => void openLink()}>
              {DOCS_WORDS.link}
            </MenuItem>
    </>
  );
  const formatItems = () => (
    <>
            <MenuSub>
              <MenuSubTrigger class="mi dlv-docs-sub" disabled={noTools() || pagesOn()}>
                {DOCS_WORDS.text}
                <Ic i="i-chev" class="ic s dlv-docs-go" />
              </MenuSubTrigger>
              <MenuSubContent class="pop upop dlv-menu dlv-docs-pop" sideOffset={2} collisionPadding={8}>
                <MenuItem class="mi" shortcut="mod+b" onSelect={() => void act("bold")}>
                  {FORMAT_LABELS.bold}
                </MenuItem>
                <MenuItem class="mi" shortcut="mod+i" onSelect={() => void act("italic")}>
                  {FORMAT_LABELS.italic}
                </MenuItem>
                <MenuItem class="mi" shortcut="mod+u" onSelect={() => void act("underline")}>
                  {FORMAT_LABELS.underline}
                </MenuItem>
                <MenuItem class="mi" shortcut="mod+shift+x" onSelect={() => void act("strike")}>
                  {FORMAT_LABELS.strike}
                </MenuItem>
                <MenuSeparator class="sep" />
                <MenuItem class="mi" shortcut="mod+shift+." onSelect={() => void act("size-up")}>
                  {DOCS_WORDS.sizeUp}
                </MenuItem>
                <MenuItem class="mi" shortcut="mod+shift+," onSelect={() => void act("size-down")}>
                  {DOCS_WORDS.sizeDown}
                </MenuItem>
              </MenuSubContent>
            </MenuSub>
            <MenuSub>
              <MenuSubTrigger class="mi dlv-docs-sub" disabled={noTools() || pagesOn()}>
                {DOCS_WORDS.styles}
                <Ic i="i-chev" class="ic s dlv-docs-go" />
              </MenuSubTrigger>
              <MenuSubContent class="pop upop dlv-menu dlv-docs-pop" sideOffset={2} collisionPadding={8}>
                {styleItems(true)}
              </MenuSubContent>
            </MenuSub>
            <MenuSub>
              <MenuSubTrigger class="mi dlv-docs-sub" disabled={noTools() || pagesOn()}>
                {DOCS_WORDS.align}
                <Ic i="i-chev" class="ic s dlv-docs-go" />
              </MenuSubTrigger>
              <MenuSubContent class="pop upop dlv-menu dlv-docs-pop" sideOffset={2} collisionPadding={8}>
                <For each={ALIGNMENTS}>
                  {(a) => (
                    <MenuItem class="mi" shortcut={`mod+shift+${{ left: "l", center: "e", right: "r", justify: "j" }[a.id]}`} onSelect={() => void act(`align-${a.id}`)}>
                      <Ic i={a.icon} class="ic s" />
                      {a.label}
                    </MenuItem>
                  )}
                </For>
              </MenuSubContent>
            </MenuSub>
            <MenuSub>
              <MenuSubTrigger class="mi dlv-docs-sub" disabled={noTools() || pagesOn()}>
                {DOCS_WORDS.lists}
                <Ic i="i-chev" class="ic s dlv-docs-go" />
              </MenuSubTrigger>
              <MenuSubContent class="pop upop dlv-menu dlv-docs-pop" sideOffset={2} collisionPadding={8}>
                <MenuItem class="mi" shortcut="mod+shift+8" disabled={!listReady("bullet")} title={listMissing("bullet") ? DOCS_WORDS.noBullets : undefined} onSelect={() => void act("list-bullet")}>
                  {DOCS_WORDS.bulleted}
                </MenuItem>
                <MenuItem class="mi" shortcut="mod+shift+7" disabled={!listReady("number")} title={listMissing("number") ? DOCS_WORDS.noNumbers : undefined} onSelect={() => void act("list-number")}>
                  {DOCS_WORDS.numbered}
                </MenuItem>
                <MenuSeparator class="sep" />
                <MenuItem class="mi" disabled={!toolList()} onSelect={() => void keep(() => toggleList("none"))}>
                  {DOCS_WORDS.noList}
                </MenuItem>
              </MenuSubContent>
            </MenuSub>
            <MenuSub>
              <MenuSubTrigger class="mi dlv-docs-sub" disabled={noTools() || pagesOn()}>
                {DOCS_WORDS.lineSpacing}
                <Ic i="i-chev" class="ic s dlv-docs-go" />
              </MenuSubTrigger>
              <MenuSubContent class="pop upop dlv-menu dlv-docs-pop" sideOffset={2} collisionPadding={8}>
                {spacingItems()}
              </MenuSubContent>
            </MenuSub>
            <MenuItem class="mi" disabled={noTools() || pagesOn()} onSelect={() => void keep(() => indentBy(1))}>
              {DOCS_WORDS.indentMore}
            </MenuItem>
            <MenuItem class="mi" disabled={noTools() || pagesOn() || toolIndent() <= 0} onSelect={() => void keep(() => indentBy(-1))}>
              {DOCS_WORDS.indentLess}
            </MenuItem>
            <MenuSub>
              <MenuSubTrigger class="mi dlv-docs-sub" disabled={!tableAt() || noInsert()}>
                {DOCS_WORDS.table}
                <Ic i="i-chev" class="ic s dlv-docs-go" />
              </MenuSubTrigger>
              <MenuSubContent class="pop upop dlv-menu dlv-docs-pop" sideOffset={2} collisionPadding={8}>
                {tableItems()}
              </MenuSubContent>
            </MenuSub>
            <MenuSeparator class="sep" />
            <MenuItem class="mi" shortcut="mod+\" disabled={noTools() || pagesOn()} onSelect={() => void act("clear")}>
              {DOCS_WORDS.clear}
            </MenuItem>
    </>
  );
  const toolsItems = () => (
    <>
          <Show when={reviewable()}>
            <Show when={chromeEdit()}>
              <MenuCheckboxItem class="mi" value="track" checked={trackOn()} disabled={!editable() || props.api.busy()} onCheckedChange={() => void toggleTrack()}>
                {check()}
                {REDLINE_WORDS.trackTip}
              </MenuCheckboxItem>
            </Show>
            <MenuCheckboxItem class="mi" value="review" checked={reviewShown()} onCheckedChange={toggleReview}>
              {check()}
              {REDLINE_WORDS.review}
            </MenuCheckboxItem>
            <Show when={chromeEdit()}>
              <MenuItem class="mi" shortcut="mod+alt+m" disabled={commentOff()} onSelect={() => void startComment()}>
                <span class="dlv-docs-check" aria-hidden="true" />
                {REDLINE_WORDS.comment}
              </MenuItem>
            </Show>
            <MenuSeparator class="sep" />
          </Show>
          <MenuItem class="mi" shortcut="mod+shift+c" onSelect={() => setWordCountOpen(true)}>
            <Show when={reviewable()}>
              <span class="dlv-docs-check" aria-hidden="true" />
            </Show>
            {DOCS_WORDS.wordCount}
          </MenuItem>
    </>
  );

  const menubar = () => (
    <Menubar class="dlv-docs-menubar" aria-label={DOCS_WORDS.menubar} data-scroll-x onPointerDown={capture}>
      {/* File holds the surface's Download (every edit saves itself: no Save or Discard): never an empty menu. */}
      <Show when={host?.download}>
        <Menu>
          <MenuTrigger class="dlv-docs-menu">{DOCS_WORDS.file}</MenuTrigger>
          <MenuContent class="pop upop dlv-menu dlv-docs-pop" side="bottom" align="start" sideOffset={4} collisionPadding={8}>
            {fileItems()}
          </MenuContent>
        </Menu>
      </Show>
      <Menu>
        <MenuTrigger class="dlv-docs-menu">{DOCS_WORDS.edit}</MenuTrigger>
        <MenuContent class="pop upop dlv-menu dlv-docs-pop" side="bottom" align="start" sideOffset={4} collisionPadding={8}>
          {editItems()}
        </MenuContent>
      </Menu>
      <Menu>
        <MenuTrigger class="dlv-docs-menu">{DOCS_WORDS.view}</MenuTrigger>
        <MenuContent class="pop upop dlv-menu dlv-docs-pop" side="bottom" align="start" sideOffset={4} collisionPadding={8}>
          {viewItems()}
        </MenuContent>
      </Menu>
      <Show when={chromeEdit()}>
        <Menu>
          <MenuTrigger class="dlv-docs-menu">{DOCS_WORDS.insert}</MenuTrigger>
          <MenuContent class="pop upop dlv-menu dlv-docs-pop" side="bottom" align="start" sideOffset={4} collisionPadding={8}>
            {insertItems()}
          </MenuContent>
        </Menu>
        <Menu>
          <MenuTrigger class="dlv-docs-menu">{DOCS_WORDS.format}</MenuTrigger>
          <MenuContent class="pop upop dlv-menu dlv-docs-pop" side="bottom" align="start" sideOffset={4} collisionPadding={8}>
            {formatItems()}
          </MenuContent>
        </Menu>
      </Show>
      <Menu>
        <MenuTrigger class="dlv-docs-menu">{DOCS_WORDS.tools}</MenuTrigger>
        <MenuContent class="pop upop dlv-menu dlv-docs-pop" side="bottom" align="start" sideOffset={4} collisionPadding={8}>
          {toolsItems()}
        </MenuContent>
      </Menu>
    </Menubar>
  );

  // ------------------------------------------------------------------------------------------------ the toolbar

  const zoomMenu = () => (
    <Menu>
      <MenuTrigger class="dlv-tool dlv-docs-zoom" aria-label={t("deliverables.list.is", { name: DOCS_WORDS.zoom, value: zoomWord(zoom()) })} title={DOCS_WORDS.zoom}>
        <span class="dlv-docs-num">{zoomWord(zoom())}</span>
        <Ic i="i-down" />
      </MenuTrigger>
      <MenuContent class="pop upop dlv-menu dlv-docs-pop" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={DOCS_WORDS.zoom}>
        {zoomItems()}
      </MenuContent>
    </Menu>
  );

  /** A phone: the strip is the formatting bar at the foot, over the keys; the menu bar is not drawn. */
  const phone = () => props.placement === "mobile";
  const tools = () => (
    <StripHome foot={phone()}>
    <div class="dlv-office-tools" role="toolbar" aria-label={t("deliverables.write.tools")} data-scroll-x ref={(el) => setToolRowEl(el)} onPointerDown={capture} data-strip=""
      onMouseDown={(e) => {
        // A tool pressed while words are being typed keeps the box's focus (and its selection) until the tool has read it.
        if (editNow && (e.target as Element).closest("button")) e.preventDefault();
        // Comment, Track and Review keep a cell's too: left, it would be staged first, and the press find its button off.
        if (cellNow && (e.target as Element).closest(".dlv-rl-tools button")) e.preventDefault();
      }}
    >
      {/* The tools' own block, between the strip (what scrolls) and them: the switch is pinned inside it. Pinned as the
          scroller's own child, WebKit misplaces it right to left (document.css). */}
      <div class="dlv-strip-run">
      {/* Under 720px of surface (beside a thread, a phone) the menu bar folds into this one Menus button. */}
      <Show when={props.placement !== "compare"}>{menusButton()}</Show>
      {/* Undo, Redo and Save (OfficeView's): this strip's lead, never a row of their own over it. */}
      {props.strip?.lead()}
      <Show when={!reviewInBar()}>{reviewTools(false)}</Show>
      {zoomMenu()}
      <Show
        when={pagesOn()}
        fallback={
          <>
            <Show when={outline().length > 0}>
              <ToolSep class="dlv-office-outline-sep" />
              <IconTool icon="i-outline" label={t("deliverables.write.outline")} class="dlv-office-outline-toggle" expanded={!outlineHidden()} onClick={toggleOutline} />
            </Show>
            {/* Drawn while the file may be edited here, a save on its way included (its tools are off then, never gone). */}
            <Show when={chromeEdit()}>{editTools()}</Show>
          </>
        }
      >
        <Show when={position()}>
          <span class="dlv-office-pagechip" data-pages={`${position()?.current} / ${position()?.total}`}>
            <span>
              <span class="u-sr">{t("deliverables.page.one")} </span>
              {position()?.current}
              <span aria-hidden="true"> / </span>
              <span class="u-sr"> of </span>
              {position()?.total}
            </span>
          </span>
        </Show>
      </Show>
      {/* Find where the bar holds none of its own (beside a thread, a tablet upright, a phone): the surface's one Find. */}
      <IconTool icon="i-search" label={DOCS_WORDS.find} class="dlv-strip-find" onClick={openFind} />
      {/* A proposal, an older revision or a file this person may only read: said once, as a quiet token, never a sentence. */}
      <Show when={!chromeEdit() && props.placement !== "compare" && !props.strip?.viewOnlyWhy?.()}>
        <span class="dlv-view-only">{DOCS_WORDS.viewOnly}</span>
      </Show>
      {/* What the file keeps as it is, or why it is view only (OfficeView's eye), comes before the switch: the switch
          ends the strip in every state, and under a mouse it is pinned there (document.css). */}
      <Show when={!reviewInBar()}>{props.strip?.trail()}</Show>
      {viewSwitch()}
      </div>
    </div>
    </StripHome>
  );

  /** On a narrow surface the menu bar is one button (`FoldedMenus`): its menus drill in place, one column at a time. */
  const docMenus = (): readonly { id: DocMenuId; label: string; items: () => JSX.Element }[] => [
    ...(host?.download ? [{ id: "file" as const, label: DOCS_WORDS.file, items: fileItems }] : []),
    { id: "edit", label: DOCS_WORDS.edit, items: editItems },
    { id: "view", label: DOCS_WORDS.view, items: viewItems },
    ...(chromeEdit()
      ? [
          { id: "insert" as const, label: DOCS_WORDS.insert, items: insertItems },
          { id: "format" as const, label: DOCS_WORDS.format, items: formatItems },
        ]
      : []),
    { id: "tools", label: DOCS_WORDS.tools, items: toolsItems },
  ];
  const menusButton = () => (
    <FoldedMenus
      menus={docMenus()}
      label={DOCS_WORDS.menus}
      triggerClass="dlv-tool is-icon dlv-docs-menus"
      glyph={<Ic i="i-menu" />}
      contentClass="pop upop dlv-menu dlv-docs-pop dlv-docs-drill"
      side={phone() ? "top" : "bottom"}
      rowClass="mi dlv-docs-sub"
      row={(m) => (
        <>
          {m.label}
          <Ic i="i-chev" class="ic s dlv-docs-go" />
        </>
      )}
      backClass="mi dlv-docs-back"
      back={(m) => (
        <>
          <Ic i="i-back" class="ic s" />
          {m.label}
        </>
      )}
      body={(m) => (
        <>
          <MenuSeparator class="sep" />
          {m.items()}
        </>
      )}
    />
  );

  /**
   * The strip's Link: on (`aria-pressed`, drawn as B, I and U are when on) while its panel is open or the caret or the
   * words selected sit on a link, in a paragraph or a cell's box.
   */
  const linkTool = () => (
    <button type="button" class="dlv-tool is-icon dlv-docs-linktool" aria-label={DOCS_WORDS.link} title={keyTip(DOCS_WORDS.link, "mod+k")} aria-pressed={linkTarget() || linkHere() ? "true" : "false"} disabled={linkOff()} onClick={() => void openLink()}>
      <Ic i="i-link" />
    </button>
  );

  /**
   * Track, Comment and Review. Review says how much there is to settle; with nothing to settle it says its own word, and
   * only where something could be. At the menu bar's end where that is drawn, in full words, Review last: over the rail
   * it opens. Else first in the strip, so none of the three is ever scrolled out of sight.
   */
  const reviewCount = () => cards().length + openComments();
  const reviewTools = (bar: boolean) => {
    const review = () => (
      <button
        ref={(el) => (reviewButton = el)}
        type="button"
        class="dlv-tool dlv-rl-open"
        aria-expanded={reviewShown() ? "true" : "false"}
        aria-label={reviewCount() ? t("deliverables.list.pair", { a: REDLINE_WORDS.review, b: countWord(reviewCount()) }) : REDLINE_WORDS.review}
        title={REDLINE_WORDS.review}
        onClick={toggleReview}
      >
        <Ic i="i-diff" />
        <Show when={bar || !reviewCount()}>{REDLINE_WORDS.review}</Show>
        <Show when={reviewCount() > 0}>
          <span class="dlv-docs-num">{countWord(reviewCount())}</span>
        </Show>
      </button>
    );
    const track = () => (
      <button type="button" class="dlv-tool dlv-rl-track" aria-pressed={trackOn() ? "true" : "false"} title={REDLINE_WORDS.trackTip} disabled={!editable() || props.api.busy()} onClick={() => void toggleTrack()}>
        {bar ? REDLINE_WORDS.trackTip : REDLINE_WORDS.track}
      </button>
    );
    const comment = () => (
      <button type="button" class={["dlv-tool", "dlv-rl-comment", { "is-icon": !bar }]} aria-label={REDLINE_WORDS.comment} title={keyTip(REDLINE_WORDS.comment, "mod+alt+m")} disabled={commentOff()} onClick={() => void startComment()}>
        <Ic i="i-bubble" />
        {bar ? REDLINE_WORDS.comment : null}
      </button>
    );
    return (
      <Show when={reviewable() && (chromeEdit() || reviewCount() > 0 || threads().length > 0)}>
        <ToolGroup label={REDLINE_WORDS.review} class="dlv-rl-tools">
          {bar ? null : review()}
          <Show when={chromeEdit()}>
            {bar ? comment() : track()}
            {bar ? track() : comment()}
          </Show>
          {bar ? review() : null}
        </ToolGroup>
        {bar ? null : <ToolSep />}
      </Show>
    );
  };
  const reviewBar = () => (
    <div
      class="dlv-rl-bar"
      onPointerDown={capture}
      onMouseDown={(e) => {
        // As in the strip: a press keeps the open box's keys, and its selection, until the tool has read them.
        if ((editNow || cellNow) && (e.target as Element).closest("button")) e.preventDefault();
      }}
    >
      {/* What the file keeps as it is stands with them: at a laptop's width the strip has no room for it. */}
      {props.strip?.trail()}
      {reviewTools(true)}
    </div>
  );

  const editTools = () => (
    <>
      {/* Under a finger B, I, U, Link and Insert image come first, in sight before the strip is scrolled (a phone's
          390px holds them); under a mouse the order is Docs': style, font, size, then format. */}
      <Show when={coarse()} fallback={<>{styleTools()}{formatTools()}</>}>{formatTools()}{styleTools()}</Show>
      {paragraphTools()}
    </>
  );

  /** A paragraph's style, the font and the size. */
  const styleTools = () => (
    <>
      <ToolSep />
      {/* A paragraph's style is said in its own words (Normal text, Heading 1): no glyph says which one it is. */}
      <Menu>
        <MenuTrigger class="dlv-tool dlv-office-style" disabled={noTools()} aria-label={t("deliverables.write.styleIs", { style: styleWord() })} title={t("deliverables.write.style")}>
          <span class="dlv-office-style-word">{styleWord()}</span>
          <Ic i="i-down" />
        </MenuTrigger>
        <MenuContent class="pop upop dlv-menu dlv-docs-pop" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={t("deliverables.write.style")}>
          {styleItems(false)}
        </MenuContent>
      </Menu>
      {/* The font the words are set in, said in its own name and drawn in it; its menu the families the pack draws true. */}
      <Menu>
        <MenuTrigger class="dlv-tool dlv-docs-font" disabled={noTools()} aria-label={t("deliverables.list.is", { name: DOCS_WORDS.font, value: fontWord() })} title={DOCS_WORDS.font} data-unset={toolFont() ? undefined : "true"}>
          <span class="dlv-docs-font-word">{fontWord()}</span>
          <Ic i="i-down" />
        </MenuTrigger>
        <MenuContent class="pop upop dlv-menu dlv-docs-pop dlv-docs-fonts" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={DOCS_WORDS.font}>
          <For each={OFFICE_FONT_CHOICES}>
            {(f) => (
              <MenuItem class="mi dlv-docs-font-item" value={f} label={f} aria-current={toolFont() === f ? "true" : undefined} style={{ "font-family": fontCss(f) }} onSelect={() => void keep(() => setFont(f))}>
                {f}
              </MenuItem>
            )}
          </For>
        </MenuContent>
      </Menu>
      <ToolSep />
      {/* Docs' size box: one point down, the size (its menu the usual sizes), one point up. */}
      <ToolGroup label={DOCS_WORDS.size} class="dlv-docs-size">
        <IconTool icon="i-minus" label={DOCS_WORDS.sizeDown} disabled={noTools()} onClick={() => void act("size-down")} />
        <Menu>
          <MenuTrigger class="dlv-tool dlv-docs-sizebox" disabled={noTools()} aria-label={t("deliverables.list.is", { name: DOCS_WORDS.size, value: sizeWord() })} title={DOCS_WORDS.size}>
            <span class="dlv-docs-num">{sizeWord()}</span>
          </MenuTrigger>
          <MenuContent class="pop upop dlv-menu dlv-docs-pop dlv-docs-sizes" side="bottom" align="center" sideOffset={4} collisionPadding={8} aria-label={DOCS_WORDS.size}>
            <For each={FONT_SIZES}>
              {(pt) => (
                <MenuItem class="mi dlv-docs-num" value={String(pt)} aria-current={toolLook().sizePt === pt ? "true" : undefined} onSelect={() => void keep(() => setSize(pt))}>
                  {pt}
                </MenuItem>
              )}
            </For>
          </MenuContent>
        </Menu>
        <IconTool icon="i-plus" label={DOCS_WORDS.sizeUp} disabled={noTools()} onClick={() => void act("size-up")} />
      </ToolGroup>
    </>
  );

  /** The words' own look: B, I, U, S, colour and highlight; under a finger Link and Insert image among them. */
  const formatTools = () => (
    <>
      <ToolSep />
      <ToolGroup label={t("deliverables.ed.format")}>
        <Toggle class="dlv-tool is-icon dlv-office-fmt" aria-label={t("deliverables.ed.bold")} title={keyTip(t("deliverables.ed.bold"), "mod+b")} disabled={noTools()} pressed={!!toolFormat()?.bold} onPressedChange={() => void act("bold")}>
          <Ic i="i-bold" />
        </Toggle>
        <Toggle class="dlv-tool is-icon dlv-office-fmt" aria-label={t("deliverables.ed.italic")} title={keyTip(t("deliverables.ed.italic"), "mod+i")} disabled={noTools()} pressed={!!toolFormat()?.italic} onPressedChange={() => void act("italic")}>
          <Ic i="i-italic" />
        </Toggle>
        <Toggle class="dlv-tool is-icon dlv-office-fmt" aria-label={t("deliverables.ed.underline")} title={keyTip(t("deliverables.ed.underline"), "mod+u")} disabled={noTools()} pressed={!!toolFormat()?.underline} onPressedChange={() => void act("underline")}>
          <Ic i="i-underline" />
        </Toggle>
        {/* Under a finger Link sits here, beside B, I and U, never a long scroll away at the strip's end (Track 5A); and
            Insert image beside it (no menu bar there): under a mouse Insert › Image… is in the menu bar over the strip,
            and the strip fits its surface unscrolled (Undo through Edit | Pages at 1440 wide). */}
        <Show when={coarse()}>{linkTool()}</Show>
        <Show when={coarse()}>
          <button type="button" class="dlv-tool is-icon dlv-docs-imagetool" aria-label={DOCS_WORDS.insertImage} title={DOCS_WORDS.insertImage} disabled={imageOff()} onClick={pickImage}>
            <Ic i="i-image" />
          </button>
        </Show>
        <Toggle class="dlv-tool is-icon dlv-office-fmt" aria-label={t("deliverables.ed.strikethrough")} title={keyTip(t("deliverables.ed.strikethrough"), "mod+shift+x")} disabled={noTools()} pressed={!!toolFormat()?.strike} onPressedChange={() => void act("strike")}>
          <Ic i="i-strike" />
        </Toggle>
        {/* Text colour: the letter over a bar of the colour in force; the palette is Docs' own. */}
        <Menu>
          <MenuTrigger class="dlv-tool is-icon dlv-docs-color" disabled={noTools()} aria-label={DOCS_WORDS.color} title={DOCS_WORDS.color}>
            <Ic i="i-ink" />
            <span class="dlv-docs-colorbar" aria-hidden="true" style={{ background: `#${toolLook().color ?? "000000"}` }} />
          </MenuTrigger>
          <MenuContent class="pop upop dlv-menu dlv-docs-pop dlv-docs-palette" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={DOCS_WORDS.color}>
            <For each={TEXT_COLORS}>
              {(c) => (
                <MenuItem class="dlv-docs-swatch" value={c.hex} label={c.name} aria-label={c.name} title={c.name} aria-current={toolLook().color === c.hex ? "true" : undefined} style={{ "--dlv-docs-sw": `#${c.hex}` }} onSelect={() => void keep(() => setColor(c.hex))} />
              )}
            </For>
          </MenuContent>
        </Menu>
        {/* Highlight: a marker over a bar of the highlight in force (none: an empty bar); Word's five and None. */}
        <Menu>
          <MenuTrigger class="dlv-tool is-icon dlv-docs-color dlv-docs-highlight" disabled={noTools()} aria-label={DOCS_WORDS.highlight} title={DOCS_WORDS.highlight} data-unset={highlightHex() ? undefined : "true"}>
            <Ic i="i-highlight" />
            <span class="dlv-docs-colorbar" aria-hidden="true" style={{ background: highlightHex() ? `#${highlightHex()}` : "transparent" }} />
          </MenuTrigger>
          <MenuContent class="pop upop dlv-menu dlv-docs-pop dlv-docs-palette dlv-docs-hlpalette" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={DOCS_WORDS.highlight}>
            <For each={HIGHLIGHTS}>
              {(h) => (
                <MenuItem class="dlv-docs-swatch" value={h.name} label={h.label} aria-label={h.label} title={h.label} aria-current={toolHighlight() === h.name ? "true" : undefined} style={{ "--dlv-docs-sw": `#${h.hex}` }} onSelect={() => void keep(() => setHighlight(h.name))} />
              )}
            </For>
            <MenuItem class="dlv-docs-swatch is-none" value="none" label={DOCS_WORDS.noHighlight} aria-label={DOCS_WORDS.noHighlight} title={DOCS_WORDS.noHighlight} aria-current={toolHighlight() === "none" ? "true" : undefined} onSelect={() => void keep(() => setHighlight("none"))} />
          </MenuContent>
        </Menu>
      </ToolGroup>
    </>
  );

  /** The paragraph's tools and what is inserted: alignment, spacing, lists, Insert, and a table's own. */
  const paragraphTools = () => (
    <>
      <ToolSep />
      {/* Each alignment a press away, drawn as the lines it makes, the paragraph's own one on: no menu between the two. */}
      <ToolGroup label={t("deliverables.ed.align")} class="dlv-docs-align">
        <For each={ALIGNMENTS}>
          {(a) => (
            <IconTool icon={a.icon} label={a.label} pressed={toolAlign() === a.id} disabled={noTools()} onClick={() => void act(`align-${a.id}`)} />
          )}
        </For>
      </ToolGroup>
      <ToolSep />
      {/* The paragraph's line spacing (its own one checked) and its indent, half an inch a press, never past the margin. */}
      <ToolGroup label={DOCS_WORDS.paragraph} class="dlv-docs-para">
        <Menu>
          <MenuTrigger class="dlv-tool is-icon dlv-docs-spacing" disabled={noTools()} aria-label={DOCS_WORDS.lineSpacing} title={DOCS_WORDS.lineSpacing}>
            <Ic i="i-spacing" />
          </MenuTrigger>
          <MenuContent class="pop upop dlv-menu dlv-docs-pop dlv-docs-spacings" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={DOCS_WORDS.lineSpacing}>
            {spacingItems()}
          </MenuContent>
        </Menu>
        <button type="button" class="dlv-tool is-icon" aria-label={DOCS_WORDS.indentLess} title={DOCS_WORDS.indentLess} disabled={noTools() || toolIndent() <= 0} onClick={() => void keep(() => indentBy(-1))}>
          <Ic i="i-indent-less" />
        </button>
        <button type="button" class="dlv-tool is-icon" aria-label={DOCS_WORDS.indentMore} title={DOCS_WORDS.indentMore} disabled={noTools()} onClick={() => void keep(() => indentBy(1))}>
          <Ic i="i-indent-more" />
        </button>
      </ToolGroup>
      <ToolSep />
      <ToolGroup label={t("deliverables.write.listGroup")}>
        <button
          type="button"
          class="dlv-tool is-icon"
          aria-label={DOCS_WORDS.bulleted}
          title={listMissing("bullet") ? DOCS_WORDS.noBullets : keyTip(DOCS_WORDS.bulleted, "mod+shift+8")}
          aria-pressed={toolList() === "bullet" ? "true" : "false"}
          disabled={noTools() || !listReady("bullet")}
          onClick={() => void act("list-bullet")}
        >
          <Ic i="i-bullets" />
        </button>
        <IconTool
          icon="i-list"
          label={DOCS_WORDS.numbered}
          pressed={toolList() === "number"}
          disabled={noTools() || !listReady("number")}
          onClick={() => void act("list-number")}
        />
        <button type="button" class="dlv-tool is-icon" aria-label={DOCS_WORDS.clear} title={keyTip(DOCS_WORDS.clear, "mod+\\")} disabled={noTools()} onClick={() => void act("clear")}>
          <Ic i="i-clear-fmt" />
        </button>
      </ToolGroup>
      <ToolSep />
      {/* Insert: a table from the picker, a horizontal line; each after the paragraph or table the tools act on. */}
      <ToolGroup label={DOCS_WORDS.insertGroup} class="dlv-docs-insert">
        <Menu onOpenChange={(open: boolean) => open && setPick({ rows: 1, cols: 1 })}>
          <MenuTrigger class="dlv-tool is-icon dlv-docs-tabletool" disabled={noInsert()} aria-label={DOCS_WORDS.insertTable} title={DOCS_WORDS.insertTable}>
            <Ic i="i-tbl" />
          </MenuTrigger>
          <MenuContent class="pop upop dlv-menu dlv-docs-pop dlv-docs-tablepick" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={DOCS_WORDS.insertTable}>
            {tablePicker()}
          </MenuContent>
        </Menu>
        <button type="button" class="dlv-tool is-icon dlv-docs-ruletool" aria-label={DOCS_WORDS.rule} title={DOCS_WORDS.rule} disabled={noInsert()} onClick={() => void keep(() => insertRule())}>
          <Ic i="i-rule" />
        </button>
        <Show when={!coarse()}>{linkTool()}</Show>
      </ToolGroup>
      {/* With the caret in a table: its rows and columns, in and out, a press each (a table's only row or column stays). */}
      <Show when={tableAt()}>
        <ToolSep />
        <ToolGroup label={DOCS_WORDS.table} class="dlv-docs-tabletools">
          <For each={TABLE_TOOLS}>
            {(t) => (
              <button type="button" class="dlv-tool is-icon" data-table-tool={t.id} aria-label={t.label} title={t.label} disabled={tableToolOff(t.id)} onClick={() => void tableTool(t.id)}>
                <Ic i={t.icon} />
              </button>
            )}
          </For>
        </ToolGroup>
      </Show>
    </>
  );

  /**
   * Find and replace (Iter 3B): the words to find, the count (`3 / 12`), Match case, Previous and Next, and Close; under
   * them, where the file can be edited, Replace with, Replace and Replace all. It floats over the page's top corner on a
   * wide surface (a tablet, a phone on its side), and is a row of its own over the page under 600px (`css/document.css`).
   */
  /**
   * The Link panel (Track 3B-Link): where Find docks (floating over the page's corner; a row of its own under 600px of
   * surface), the address field, Apply, and on a link Open and Remove. One of the two is open at a time.
   */
  const linkBar = () => (
    <div class="dlv-docfind-dock" data-find-skip>
      <div
        class="dlv-docfind dlv-doclink"
        role="group"
        aria-label={linkTarget()?.edit ? DOCS_WORDS.linkEdit : DOCS_WORDS.link}
        onKeyDown={(e) => {
          // Escape on any of its buttons puts it away too, the keys back in the paragraph.
          if (e.key !== "Escape" || e.defaultPrevented || composing(e)) return;
          e.preventDefault();
          e.stopPropagation();
          closeLink(true);
        }}
      >
        <div class="dlv-docfind-row">
          <input
            ref={(el) => (linkInput = el)}
            class="dlv-input dlv-docfind-input dlv-doclink-input"
            type="url"
            inputmode="url"
            dir="ltr"
            autocomplete="off"
            autocorrect="off"
            autocapitalize="off"
            spellcheck="false"
            enterkeyhint="done"
            placeholder={DOCS_WORDS.link}
            aria-label={DOCS_WORDS.linkField}
            aria-invalid={linkDraft().trim() && !linkUrl() ? "true" : undefined}
            value={linkDraft()}
            onInput={(e) => setLinkDraft(e.currentTarget.value)}
            onKeyDown={(e) => {
              // An input method's Enter confirms its word, its Escape cancels it: neither applies nor closes.
              if (e.isComposing || e.keyCode === 229) return;
              if (e.key === "Enter") {
                e.preventDefault();
                if (!e.repeat) void applyLink();
              } else if (e.key === "Escape") {
                e.preventDefault();
                e.stopPropagation();
                closeLink(true);
              }
            }}
          />
          <IconTool icon="i-x" label={DOCS_WORDS.closeFind} onClick={() => closeLink(true)} />
        </div>
        <div class="dlv-docfind-row dlv-doclink-actions">
          <Show when={linkTarget()?.edit}>
            <IconTool icon="i-open" label={DOCS_WORDS.linkOpen} disabled={!safeLinkUrl(linkTarget()?.url)} onClick={() => followLink(linkTarget()?.url)} />
            <button type="button" class="dlv-tool dlv-docfind-act dlv-doclink-remove" disabled={props.api.busy()} onClick={() => void removeLink()}>
              {DOCS_WORDS.linkRemove}
            </button>
          </Show>
          <button type="button" class="dlv-tool dlv-docfind-act dlv-doclink-apply" disabled={linkApplyOff()} onClick={() => void applyLink()}>
            {DOCS_WORDS.linkApply}
          </button>
        </div>
      </div>
    </div>
  );

  /**
   * Alt text (Layer 2): the picked picture's description (never its title, never a file's name) in one borderless box
   * by the picture, its label over the words, Cancel and Save inside it. A phone's (`foot`) is docked in the surface's
   * bottom bar. Enter saves, Shift+Enter is a line, Escape cancels; saved empty, the description is cleared.
   */
  const altPanel = (foot: boolean) => (
    <div
      class={["dlv-docalt", { "is-foot": foot }]}
      role="group"
      aria-label={DOCS_WORDS.altText}
      data-find-skip
      data-place={foot ? undefined : altAt()?.place}
      style={foot ? undefined : { left: `${altAt()?.left ?? 0}px`, top: `${altAt()?.top ?? 0}px`, width: `${altAt()?.width ?? 0}px` }}
      onKeyDown={(e) => {
        if (e.key !== "Escape" || e.defaultPrevented || composing(e)) return;
        e.preventDefault();
        e.stopPropagation();
        closeAlt();
      }}
    >
      <label class="dlv-docalt-field">
        <span class="dlv-docalt-label">{DOCS_WORDS.altText}</span>
        <textarea
          ref={mountAlt}
          class="dlv-docalt-input"
          dir="auto"
          rows={1}
          enterkeyhint="done"
          maxlength={ALT_TEXT_MOST}
          placeholder={DOCS_WORDS.altPlaceholder}
          value={altDraft()}
          onInput={(e) => typeAlt(e.currentTarget)}
          onKeyDown={(e) => {
            if (e.isComposing || e.keyCode === 229) return;
            // Shift+Enter is a line of its own: Word's descriptions have them.
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              if (!e.repeat) void saveAlt();
            } else if (e.key === "Escape") {
              e.preventDefault();
              e.stopPropagation();
              closeAlt();
            }
          }}
        />
      </label>
      <div class="dlv-docalt-actions">
        <button type="button" class="dlv-tool dlv-docalt-cancel" onClick={closeAlt}>
          {DOCS_WORDS.altCancel}
        </button>
        <button type="button" class="dlv-tool is-primary dlv-docalt-save" onClick={() => void saveAlt()}>
          {DOCS_WORDS.altSave}
        </button>
      </div>
    </div>
  );

  const findBar = () => (
    <div class="dlv-docfind-dock" data-find-skip>
      <div
        ref={(el) => (findBarEl = el)}
        class="dlv-docfind"
        role="group"
        aria-label={DOCS_WORDS.findReplace}
        data-replace={replaceOpen() ? "true" : undefined}
        onKeyDown={(e) => {
          // Escape on any of its buttons (Replace all just pressed, Match case) puts Find away too, never the surface.
          if (e.key !== "Escape" || e.defaultPrevented || composing(e)) return;
          e.preventDefault();
          e.stopPropagation();
          closeFind();
        }}
      >
        <div class="dlv-docfind-row">
          <Show when={editable()}>
            <button type="button" class="dlv-tool is-icon dlv-docfind-more" aria-label={DOCS_WORDS.showReplace} title={DOCS_WORDS.showReplace} aria-expanded={replaceOpen() ? "true" : "false"} onClick={() => setReplaceOpen(!replaceOpen())}>
              <Ic i="i-down" />
            </button>
          </Show>
          <input
            ref={(el) => (findInput = el)}
            class="dlv-input dlv-docfind-input"
            type="text"
            dir="auto"
            autocomplete="off"
            autocorrect="off"
            autocapitalize="off"
            spellcheck="false"
            enterkeyhint="search"
            placeholder={DOCS_WORDS.findField}
            aria-label={DOCS_WORDS.findField}
            value={findQuery()}
            onInput={(e) => onFindInput(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (composing(e)) return;
              if (e.key === "Enter") {
                e.preventDefault();
                findStep(e.shiftKey ? -1 : 1);
              } else if (e.key === "Escape") {
                e.preventDefault();
                e.stopPropagation();
                closeFind();
              }
            }}
          />
          <span class="dlv-readout dlv-docfind-count" aria-live="polite">
            {/* Nothing in it before anything is typed: the stylesheet hides it `:empty`. */}
            <Show when={findCountWord(Math.min(findAt(), Math.max(0, matches().length - 1)), matches().length, findQuery())}>{(n) => <bdi dir="ltr">{n()}</bdi>}</Show>
          </span>
          <button type="button" class="dlv-tool is-icon dlv-docfind-case" aria-label={DOCS_WORDS.matchCase} title={DOCS_WORDS.matchCase} aria-pressed={matchCase() ? "true" : "false"} onClick={() => setMatchCase(!matchCase())}>
            <span aria-hidden="true">Aa</span>
          </button>
          <IconTool icon="i-upc" label={DOCS_WORDS.prevMatch} disabled={matches().length === 0} onClick={() => findStep(-1)} />
          <IconTool icon="i-down" label={DOCS_WORDS.nextMatch} disabled={matches().length === 0} onClick={() => findStep(1)} />
          <IconTool icon="i-x" label={DOCS_WORDS.closeFind} onClick={closeFind} />
        </div>
        <Show when={replaceOpen() && editable()}>
          <div class="dlv-docfind-row">
            <input
              ref={(el) => (replaceInput = el)}
              class="dlv-input dlv-docfind-input"
              type="text"
              dir="auto"
              autocomplete="off"
              autocorrect="off"
              autocapitalize="off"
              spellcheck="false"
              placeholder={DOCS_WORDS.replaceField}
              aria-label={DOCS_WORDS.replaceField}
              value={replaceWith()}
              onInput={(e) => setReplaceWith(e.currentTarget.value)}
              onKeyDown={(e) => {
                if (composing(e)) return;
                if (e.key === "Enter") {
                  e.preventDefault();
                  // Enter held down is one Replace, never one per repeat.
                  if (!e.repeat) void replaceCurrent();
                } else if (e.key === "Escape") {
                  e.preventDefault();
                  e.stopPropagation();
                  closeFind();
                }
              }}
            />
            <Show when={findKept() > 0}>
              <span class="dlv-docfind-kept" title={keptWords()}><bdi dir="ltr">{`${countWord(findKept())} ${DOCS_WORDS.kept}`}</bdi></span>
            </Show>
            <Show when={findLeft() > 0}>
              <span class="dlv-docfind-kept" title={SESSION_WORDS.tooMany}><bdi dir="ltr">{`${countWord(findLeft())} ${DOCS_WORDS.left}`}</bdi></span>
            </Show>
            <button type="button" class="dlv-tool dlv-docfind-act" disabled={replaceOff() || !activeMatch()?.editable} aria-busy={replacing() ? "true" : undefined} title={activeMatch() && !activeMatch()!.editable ? keptWords() : undefined} onClick={() => void replaceCurrent()}>
              {DOCS_WORDS.replaceOne}
            </button>
            <button type="button" class="dlv-tool dlv-docfind-act" disabled={replaceOff() || matches().length === 0} aria-busy={replacing() ? "true" : undefined} onClick={() => void replaceEvery()}>
              {DOCS_WORDS.replaceAll}
            </button>
          </div>
        </Show>
      </div>
    </div>
  );

  /** Find and replace on a phone held upright: the top bar is the Find, the bottom bar the Replace row (MobileFind.tsx). */
  const phoneFind = (mount: HTMLElement) => (
    <MobileFind
      barMount={mount}
      footMount={host?.findFootMount?.() ?? null}
      findClass="dlv-docfind"
      inputClass="dlv-docfind-input"
      countClass="dlv-docfind-count"
      label={DOCS_WORDS.findReplace}
      barRef={(el) => (findBarEl = el)}
      footRef={(el) => (findFootEl = el)}
      inputRef={(el) => (findInput = el)}
      query={findQuery()}
      onQuery={onFindInput}
      onFindKey={(e) => {
        if (composing(e) || e.key !== "Enter") return;
        e.preventDefault();
        findStep(e.shiftKey ? -1 : 1);
      }}
      onKey={(e) => {
        // Escape in either part puts Find away, and the top bar and the strip come back.
        if (e.key !== "Escape" || e.defaultPrevented || composing(e)) return;
        e.preventDefault();
        e.stopPropagation();
        closeFind();
      }}
      count={findCountWord(Math.min(findAt(), Math.max(0, matches().length - 1)), matches().length, findQuery())}
      canStep={matches().length > 0}
      unfoldReplace={replaceAsked()}
      onPrev={() => findStep(-1)}
      onNext={() => findStep(1)}
      onClose={closeFind}
      checks={[{ id: "case", label: DOCS_WORDS.matchCase, checked: matchCase(), set: (on) => setMatchCase(on) }]}
      optionsSet={matchCase()}
      replace={
        // While the file may be edited (a save under way holds the buttons, never takes the row away from under the keys).
        chromeEdit()
          ? {
              value: replaceWith(),
              onInput: (v) => setReplaceWith(v),
              onEnter: (e) => {
                e.preventDefault();
                // Enter held down is one Replace, never one per repeat.
                if (!e.repeat) void replaceCurrent();
              },
              onOne: () => void replaceCurrent(),
              onAll: () => void replaceEvery(),
              oneOff: replaceOff() || !activeMatch()?.editable,
              allOff: replaceOff() || matches().length === 0,
              busy: replacing(),
              oneTitle: activeMatch() && !activeMatch()!.editable ? keptWords() : undefined,
              ref: (el) => (replaceInput = el),
              inputClass: "dlv-docfind-input",
              note: (
                <>
                  <Show when={findKept() > 0}>
                    <span class="dlv-docfind-kept" title={keptWords()}><bdi dir="ltr">{`${countWord(findKept())} ${DOCS_WORDS.kept}`}</bdi></span>
                  </Show>
                  <Show when={findLeft() > 0}>
                    <span class="dlv-docfind-kept" title={SESSION_WORDS.tooMany}><bdi dir="ltr">{`${countWord(findLeft())} ${DOCS_WORDS.left}`}</bdi></span>
                  </Show>
                </>
              ),
            }
          : undefined
      }
    />
  );

  /** The ruler over the paper: inches at the page's width from the side the document reads from, its one-inch margins shaded. Drawn, never read. */
  const ruler = () => (
    <div class="dlv-docs-ruler" aria-hidden="true">
      <div class="dlv-docs-ruler-track" dir={docRtl() ? "rtl" : "ltr"}>
        <span class="dlv-docs-ruler-margin is-start" />
        <span class="dlv-docs-ruler-margin is-end" />
        <svg class="dlv-docs-ruler-ticks" width="816" height="16" viewBox="0 0 816 16">
          <path d={RULER_TICKS} />
        </svg>
        <For each={[1, 2, 3, 4, 5, 6, 7]}>{(n) => <span class="dlv-docs-ruler-n" style={{ "inset-inline-start": `${n * 96}px` }}>{n}</span>}</For>
      </div>
    </div>
  );

  /** The status bar: the counts in the words Docs uses, the zoom at its end; pressed, Tools › Word count in full. */
  const statusBar = () => (
    <footer class="dlv-docs-status">
      <Popover open={wordCountOpen()} onOpenChange={(open: boolean) => setWordCountOpen(open)}>
        <PopoverTrigger class="dlv-docs-status-counts" aria-label={t("deliverables.list.is", { name: DOCS_WORDS.wordCount, value: plural(stats().words, "word") })}>
          {/* The counts are clipped on a line of their own, so the button's press may reach past it under a finger. */}
          <span class="dlv-docs-status-text">
          <span class="dlv-docs-num"><bdi dir="ltr">{selectedWords() === null ? plural(stats().words, "word") : t("deliverables.write.wordsOf", { n: countWord(selectedWords()!), words: plural(stats().words, "word") })}</bdi></span>
          <span class="dlv-docs-dot" aria-hidden="true">·</span>
          <span class="dlv-docs-num"><bdi dir="ltr">{plural(stats().characters, "character")}</bdi></span>
          <Show when={stats().headings > 0}>
            <span class="dlv-docs-dot" aria-hidden="true">·</span>
            <span class="dlv-docs-num"><bdi dir="ltr">{plural(stats().headings, "heading")}</bdi></span>
          </Show>
          <Show when={stats().tables > 0}>
            <span class="dlv-docs-dot" aria-hidden="true">·</span>
            <span class="dlv-docs-num"><bdi dir="ltr">{plural(stats().tables, "table")}</bdi></span>
          </Show>
          {/* Not on a narrow foot, which has no room for them: Review in the strip says them there. */}
          <Show when={reviewCount() > 0}>
          <span class="dlv-rl-stats">
            <Show when={cards().length > 0}>
              <span class="dlv-docs-dot" aria-hidden="true">·</span>
              <span class="dlv-docs-num"><bdi dir="ltr">{plural(cards().length, "change")}</bdi></span>
            </Show>
            <Show when={openComments() > 0}>
              <span class="dlv-docs-dot" aria-hidden="true">·</span>
              <span class="dlv-docs-num"><bdi dir="ltr">{plural(openComments(), "comment")}</bdi></span>
            </Show>
          </span>
          </Show>
          </span>
        </PopoverTrigger>
        <PopoverContent class="upop u-on-float dlv-cap-pop dlv-docs-wc" side="top" align="start" sideOffset={6} collisionPadding={8} aria-label={DOCS_WORDS.wordCount}>
          <p class="dlv-docs-wc-title">{DOCS_WORDS.wordCount}</p>
          <dl class="dlv-docs-wc-rows">
            <Show when={position()}>
              <dt>{t("deliverables.pdf.pages")}</dt>
              <dd class="dlv-docs-num"><bdi dir="ltr">{countWord(position()!.total)}</bdi></dd>
            </Show>
            <dt>{t("deliverables.write.words")}</dt>
            <dd class="dlv-docs-num"><bdi dir="ltr">{selectedWords() === null ? countWord(stats().words) : t("deliverables.write.countOf", { n: countWord(selectedWords()!), all: countWord(stats().words) })}</bdi></dd>
            <dt>{t("deliverables.write.characters")}</dt>
            <dd class="dlv-docs-num"><bdi dir="ltr">{countWord(stats().characters)}</bdi></dd>
            <dt>{t("deliverables.write.charactersNoSpaces")}</dt>
            <dd class="dlv-docs-num"><bdi dir="ltr">{countWord(stats().charactersNoSpaces)}</bdi></dd>
            <dt>{t("deliverables.write.paragraphs")}</dt>
            <dd class="dlv-docs-num"><bdi dir="ltr">{countWord(stats().paragraphs)}</bdi></dd>
            <dt>{t("deliverables.write.headings")}</dt>
            <dd class="dlv-docs-num"><bdi dir="ltr">{countWord(stats().headings)}</bdi></dd>
            <dt>{t("deliverables.feature.tables")}</dt>
            <dd class="dlv-docs-num"><bdi dir="ltr">{countWord(stats().tables)}</bdi></dd>
          </dl>
        </PopoverContent>
      </Popover>
      <span class="dlv-docs-status-zoom dlv-docs-num"><bdi dir="ltr">{zoomWord(zoom())}</bdi></span>
    </footer>
  );

  const page = () => (
    <article ref={(el) => (article = el)} class="dlv-paper dlv-doc dlv-office-doc" lang={wordsLang()} data-paper={props.dimPaper ? "dim" : "white"} data-editable={editable() ? "true" : undefined} data-follow={followTap() ? "true" : undefined} onMouseDown={onDocMouseDown} onMouseUp={onDocMouseUp}>
      <For each={blocks()}>{(b) => (b.kind === "table" ? table(b) : paragraph(b))}</For>
      <Show when={allBlocks().length > DOC_BLOCKS_MOST}>
        <p class="dlv-state" role="note">
          <bdi dir="ltr">{t("deliverables.write.firstBlocks", { n: DOC_BLOCKS_MOST.toLocaleString("en-US") })}</bdi>
        </p>
      </Show>
    </article>
  );

  return (
    <div
      ref={(el) => (wrap = el)}
      // Where the keys land when Find closes and nothing else can take them (`findFallback`): never the page's body. A
      // card has no Find of its own: a press on it moves no focus, as before.
      tabindex={props.compact ? undefined : -1}
      class="dlv-office-docwrap"
      data-compact={props.compact ? "true" : undefined}
      data-view={pagesOn() ? "pages" : undefined}
      data-docs={props.compact ? undefined : "paper"}
      data-outline={outlineHidden() ? "off" : undefined}
      data-ruler={rulerOn() && !pagesOn() ? "on" : undefined}
      data-review={reviewShown() ? "on" : undefined}
      style={props.compact ? undefined : { "--dlv-docs-zoom": String(zoom()) }}
    >
      <div class="dlv-docs-head" data-readonly-chrome={!props.compact && props.placement !== "compare" && !chromeEdit() ? "true" : undefined}>
        {/* In Compare each side is a page to read beside the other: the menus and the counts stay the main view's. */}
        <Show when={!props.compact && props.placement !== "compare" && !phone()}>{menubar()}</Show>
        <Show when={reviewInBar()}>{reviewBar()}</Show>
        <Show when={!props.compact}>{tools()}</Show>
      </div>
      <Show when={findOpen() && ownFind() && !mobileFind()}>{findBar()}</Show>
      <Show when={findOpen() && mobileFind() && host?.findBarMount?.()}>{(mount) => phoneFind(mount())}</Show>
      <Show when={linkTarget() && ownFind()}>{linkBar()}</Show>
      <Show when={altOpen() && !altFoot()}>{altPanel(false)}</Show>
      <Show when={altOpen() && altFoot()}>{(mount) => <Portal mount={mount()}>{altPanel(true)}</Portal>}</Show>
      <Show when={reviewShown()}>
        <div class="dlv-redline-dock" data-find-skip onPointerDown={capture}>
          <RedlineRail
            tab={reviewTab()}
            onTab={setReviewTab}
            onClose={() => closeReview()}
            canEdit={chromeEdit()}
            busy={props.api.busy() || !editable()}
            over={!reviewBeside()}
            sheet={surfaceW() <= REVIEW_SHEET_MAX}
            cards={cards()}
            summary={summaryTokens(cards(), tracked())}
            colours={colourMap()}
            markup={markupPicked()}
            onMarkup={setMarkup}
            author={authorShown()}
            onAuthor={setReviewAuthor}
            activeChange={activeChange()}
            onChange={goToChange}
            onStep={stepChange}
            onSettle={(card, accept) => void settleChange(card, accept)}
            onSettleAll={(accept) => void settleAll(accept)}
            threads={threads()}
            showResolved={showResolved()}
            onShowResolved={setShowResolved}
            activeComment={activeComment()}
            onComment={goToComment}
            composing={commentOn()?.quote ?? null}
            canCompose={!commentOff()}
            onCompose={() => void startComment()}
            draft={(key) => drafts.get(key) ?? ""}
            onDraft={(key, text) => void drafts.set(key, text)}
            asked={writing()}
            takesKeys={takesKeys}
            replying={replying()}
            onReplying={answer}
            onCancelCompose={() => {
              drafts.delete("");
              setCommentOn(null);
              keepInReview(null);
            }}
            onAdd={addComment}
            onReply={replyTo}
            onResolve={resolveThread}
            onDelete={(comment, cascade) => void deleteComment(comment, cascade)}
          />
        </div>
      </Show>
      <div class="dlv-office-docbody">
        <Show
          when={!pagesOn()}
          fallback={<PaginatedDocView bytes={() => props.api.view().bytes} leaveLabel={flowWord() === VIEW_WORDS.edit ? VIEW_WORDS.toEdit : VIEW_WORDS.toText} onLeave={() => showFlow(true)} onPosition={setPosition} dimPaper={props.dimPaper} zoom={zoom} />}
        >
          <Show when={!props.compact && outline().length > 0}>
            <nav class="dlv-office-outline" aria-label={t("deliverables.write.outline")} data-open={outlineOpen() ? "true" : "false"}>
              <ol>
                <For each={outline()}>
                  {(o) => (
                    <li style={`padding-inline-start:${o.depth * 12}px`}>
                      <button type="button" class="dlv-office-outline-item" dir="auto" onClick={() => goTo(o.id)}>
                        {o.title}
                      </button>
                    </li>
                  )}
                </For>
              </ol>
            </nav>
          </Show>
          {/* A card keeps the plain page it always had: no sheet, no ruler, no letter margins. */}
          <Show when={!props.compact} fallback={page()}>
            <div class="dlv-docs-sheet">
              <Show when={rulerOn()}>{ruler()}</Show>
              {page()}
            </div>
          </Show>
        </Show>
      </div>
      <Show when={!props.compact && props.placement !== "compare"}>{statusBar()}</Show>
      {/* Insert › Image's file picker: the platform's own, opened by Image… and the strip's Insert image. */}
      <Show when={chromeEdit()}>
        <input
          ref={(el: HTMLInputElement) => (imageInput = el)}
          class="dlv-docs-imagefile"
          type="file"
          accept="image/png,image/jpeg,image/gif"
          hidden
          tabindex="-1"
          aria-hidden="true"
          onChange={(e) => {
            const file = e.currentTarget.files?.[0];
            e.currentTarget.value = "";
            // A file moved or gone unreadable since it was picked: said, never an unhandled rejection.
            if (file) insertImage(file).catch(() => props.api.say(IMAGE_WORDS.unreadable));
          }}
        />
      </Show>
    </div>
  );
}
