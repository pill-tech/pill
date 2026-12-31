// Which files the Office adapter takes, and what kind of document each is.

import type { DeliverableCapabilities } from "../adapterContract";
import type { SelectorKind } from "../types";
import { TAR_GZ } from "../adapters/routing";
import { EDITABLE_EXTENSIONS, ooxmlKindOf } from "./officeTypes";

export type OfficeDocKind = "spreadsheet" | "document" | "presentation";

/** What each OOXML kind is to the app. */
const KIND: Readonly<Record<"xlsx" | "docx" | "pptx", OfficeDocKind>> = { xlsx: "spreadsheet", docx: "document", pptx: "presentation" };

/** Lower-case extension of a file name, without the dot (`tar.gz` is one of its own); "" when there is none. */
export function extensionOf(name: string): string {
  const base = name.slice(name.lastIndexOf("/") + 1);
  if (TAR_GZ.test(base)) return "tar.gz";
  const dot = base.lastIndexOf(".");
  return dot > 0 ? base.slice(dot + 1).toLowerCase() : "";
}

/** The MIME type without its parameters, lower case. */
export function bareMime(mime: string): string {
  return (mime.split(";")[0] ?? "").trim().toLowerCase();
}

/**
 * The extension a file of a known type is saved with, by its bare MIME type: a deliverable titled for people
 * (`Q1 Operating Plan (XLSX)`) still says what it is by its type.
 */
const EXT_BY_MIME: Readonly<Record<string, string>> = {
  "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet": "xlsx",
  "application/vnd.ms-excel.sheet.macroenabled.12": "xlsm",
  "application/vnd.openxmlformats-officedocument.spreadsheetml.template": "xltx",
  "application/vnd.ms-excel.template.macroenabled.12": "xltm",
  "application/vnd.openxmlformats-officedocument.wordprocessingml.document": "docx",
  "application/vnd.ms-word.document.macroenabled.12": "docm",
  "application/vnd.openxmlformats-officedocument.wordprocessingml.template": "dotx",
  "application/vnd.ms-word.template.macroenabled.12": "dotm",
  "application/vnd.openxmlformats-officedocument.presentationml.presentation": "pptx",
  "application/vnd.ms-powerpoint.presentation.macroenabled.12": "pptm",
  "application/vnd.openxmlformats-officedocument.presentationml.template": "potx",
  "application/vnd.ms-powerpoint.template.macroenabled.12": "potm",
  "application/vnd.openxmlformats-officedocument.presentationml.slideshow": "ppsx",
  "application/vnd.ms-powerpoint.slideshow.macroenabled.12": "ppsm",
  "application/vnd.ms-excel": "xls",
  "application/msword": "doc",
  "application/vnd.ms-powerpoint": "ppt",
  "application/vnd.oasis.opendocument.spreadsheet": "ods",
  "application/vnd.oasis.opendocument.text": "odt",
  "application/vnd.oasis.opendocument.presentation": "odp",
  "application/rtf": "rtf",
  "text/rtf": "rtf",
  "application/pdf": "pdf",
  "text/markdown": "md",
  "text/x-markdown": "md",
  "text/html": "html",
  "text/plain": "txt",
  "text/csv": "csv",
  "text/tab-separated-values": "tsv",
  "application/json": "json",
  "application/sarif+json": "sarif",
  "application/x-ndjson": "ndjson",
  "image/png": "png",
  "image/jpeg": "jpg",
  "image/gif": "gif",
  "image/webp": "webp",
  "image/avif": "avif",
  "image/svg+xml": "svg",
  "audio/mpeg": "mp3",
  "audio/mp4": "m4a",
  "audio/wav": "wav",
  "audio/x-wav": "wav",
  "audio/flac": "flac",
  "audio/ogg": "ogg",
  "video/mp4": "mp4",
  "video/webm": "webm",
  "video/quicktime": "mov",
  "model/gltf-binary": "glb",
  "model/gltf+json": "gltf",
  "model/stl": "stl",
  "model/obj": "obj",
  "model/ply": "ply",
  "application/sla": "stl",
  "model/step": "step",
  "model/step+xml": "step",
  "application/step": "step",
  "model/iges": "iges",
  "application/iges": "iges",
  "image/vnd.dxf": "dxf",
  "image/x-dxf": "dxf",
  "image/dxf": "dxf",
  "application/dxf": "dxf",
  "image/vnd.dwg": "dwg",
  "image/x-dwg": "dwg",
  "image/dwg": "dwg",
  "text/x-diff": "diff",
  "text/x-patch": "patch",
};

/** The canonical extension of a bare MIME type, or "" when the type is unknown here. */
export function extensionOfMime(mime: string | null | undefined): string {
  const m = bareMime(mime ?? "");
  return Object.hasOwn(EXT_BY_MIME, m) ? EXT_BY_MIME[m]! : "";
}

/** What `deliverableExt` reads: a deliverable record, or the part of one an adapter is given. */
export interface ExtSubject {
  name: string;
  media_type: string;
  source?: { kind: string; path?: string } | null;
}

/**
 * A deliverable's extension, without the dot: its name's (`Q3 model.xlsx`), else its file's on a machine
 * (`…/q1_operating_plan.xlsx`), else the one its type is saved with (`application/vnd…sheet` → `xlsx`). A title written
 * for people (`Q1 Operating Plan (XLSX)`) has none of its own, and must not make the file read-only.
 */
export function deliverableExt(d: ExtSubject): string {
  const typed = extensionOfMime(d.media_type);
  const named = trustedExt(extensionOf(d.name), typed);
  if (named) return named;
  const path = d.source?.kind === "node" && typeof d.source.path === "string" ? trustedExt(extensionOf(d.source.path), typed) : "";
  if (path) return path;
  return typed;
}

/** Extensions known here: an Office file's, or one a type is saved with. */
const KNOWN_EXT: ReadonlySet<string> = new Set([...Object.keys(EDITABLE_EXTENSIONS), ...Object.values(EXT_BY_MIME), "jpeg", "htm", "markdown", "tif", "tiff", "stp", "igs"]);

/** Types whose files go by many extensions (code is plain text): any extension a file carries is its own. */
const TEXTUAL_EXT: ReadonlySet<string> = new Set(["txt", "md", "html", "json", "csv", "tsv", "ndjson", "sarif", "diff", "patch"]);

/**
 * An extension as files carry one (`xlsx`, `mp3`), or "": a title's `v1.2` or `Plan.(Draft)` names no type, nor does
 * `Board deck.final` or `Acme Inc.Q1` when its type names one (a deck, a workbook): an unknown suffix gives way to the
 * type unless the type is text, whose files carry any extension (`main.rs`).
 */
function trustedExt(ext: string, typed: string): string {
  if (!/^(?:[a-z0-9]{1,10}|tar\.gz)$/.test(ext) || !/[a-z]/.test(ext)) return "";
  if (KNOWN_EXT.has(ext) || !typed || TEXTUAL_EXT.has(typed)) return ext;
  return "";
}

/** The kind of an OOXML file, else null: legacy Office, OpenDocument and RTF are the fallback card's, CSV the data grid's. */
export function officeKindOf(mime: string, ext: string): OfficeDocKind | null {
  const kind = ooxmlKindOf(ext, mime);
  return kind && KIND[kind];
}

const ANCHORS: Readonly<Record<OfficeDocKind, readonly SelectorKind[]>> = {
  spreadsheet: ["cells", "whole"],
  document: ["text", "page", "whole"],
  presentation: ["slide", "whole"],
};

export function officeCapabilities(mime: string, ext: string): DeliverableCapabilities {
  const kind = officeKindOf(mime, ext) ?? "document";
  return { view: true, annotate: true, edit: true, search: false, outline: true, compare: true, selectors: ANCHORS[kind], tierUpgrade: false };
}
