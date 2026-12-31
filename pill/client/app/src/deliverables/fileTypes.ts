// A file's type by its name (the adapters decide by name and type together), and the type bytes held on this device are
// given (`localBytes.ts`): never one a browser would draw as a page of the app's own origin.

import { deliverableExt, extensionOf, type ExtSubject } from "./office/officeFormats";
import "../i18n/catalogs/en/files";
import { t } from "../i18n/t";

const MIME: Record<string, string> = {
  pdf: "application/pdf",
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  gif: "image/gif",
  webp: "image/webp",
  svg: "image/svg+xml",
  mp3: "audio/mpeg",
  m4a: "audio/mp4",
  wav: "audio/wav",
  mp4: "video/mp4",
  webm: "video/webm",
  mov: "video/quicktime",
  md: "text/markdown",
  markdown: "text/markdown",
  html: "text/html",
  htm: "text/html",
  csv: "text/csv",
  json: "application/json",
  sarif: "application/sarif+json",
  txt: "text/plain",
  xlsx: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
  docx: "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
  pptx: "application/vnd.openxmlformats-officedocument.presentationml.presentation",
};

/** A file's type by its name, for a file that is no deliverable yet: the adapters decide by name and type together. */
export function mimeOfName(name: string): string {
  const ext = extensionOf(name);
  return Object.hasOwn(MIME, ext) ? MIME[ext]! : "application/octet-stream";
}

/**
 * The types a held `blob:` address may carry: pictures (never SVG), recordings, a PDF, plain text and data, Office
 * files, a release deliverable's JSON (`application/vnd.pill.release+json`), a pull request's
 * (`application/vnd.pill.pull-request+json`), and bytes. Opened in a tab, none of them runs
 * as a page of the app's origin.
 */
const HELD_SAFE =
  /^(?:image\/(?:png|jpeg|gif|webp|avif|bmp|x-icon|vnd\.microsoft\.icon|heic|heif)|audio\/[a-z0-9.+-]+|video\/[a-z0-9.+-]+|application\/(?:pdf|json|sarif\+json|vnd\.pill\.release\+json|vnd\.pill\.pull-request\+json|x-ndjson|zip|octet-stream|vnd\.openxmlformats-officedocument\.[a-z0-9.-]+)|text\/(?:plain|csv|markdown|tab-separated-values))$/;

/**
 * The type held bytes are given (`#14990` P2-N5): what the Blob says, else what the host said, else its name's (plain
 * bytes say nothing). Any type a browser could draw as a page (HTML, XHTML, any XML, SVG) or one not known here is
 * bytes, `application/octet-stream`, never left for the browser to sniff.
 */
export function heldType(blobType: string | null | undefined, hint: { name?: string | null; type?: string | null } = {}): string {
  const bare = (t: string | null | undefined) => (t ?? "").split(";")[0]!.trim().toLowerCase();
  const said = [bare(blobType), bare(hint.type), hint.name ? bare(mimeOfName(hint.name)) : ""].find((t) => t && t !== "application/octet-stream") ?? "";
  if (!said || /html|xml|svg/.test(said)) return "application/octet-stream";
  return HELD_SAFE.test(said) ? said : "application/octet-stream";
}

/** Extensions that name the same kind of file (`#19158` m5): a `.jpeg` revises a `.jpg`. */
const SAME_KIND: readonly (readonly string[])[] = [
  ["jpg", "jpeg", "jpe"],
  ["tif", "tiff"],
  ["htm", "html"],
  ["yml", "yaml"],
  ["md", "markdown"],
  ["mpg", "mpeg"],
  ["tgz", "tar.gz"],
];
const kindOf = (ext: string) => SAME_KIND.find((k) => k.includes(ext))?.[0] ?? ext;

/**
 * Why a file can't be a deliverable's revised file ("Upload revised file", `#19158` 2.2): it is not the same kind of
 * file (its extension or one that names the same kind, else its type). "" when it can.
 */
export function revisedFileError(deliverable: ExtSubject, file: { name: string; type: string }): string {
  const ext = (n: string) => {
    const m = /\.(tar\.gz|[^./\\]+)$/i.exec(n);
    return m ? m[1]!.toLowerCase() : "";
  };
  const want = deliverableExt(deliverable);
  const got = ext(file.name);
  if (want && got) return kindOf(want) === kindOf(got) ? "" : t("files.revise.chooseExt", { ext: want });
  const wantType = deliverable.media_type.split(";")[0]!.trim().toLowerCase();
  const gotType = file.type.split(";")[0]!.trim().toLowerCase();
  if (wantType && gotType && wantType === gotType) return "";
  return want ? t("files.revise.chooseExt", { ext: want }) : t("files.revise.chooseAFileOfTheSame");
}

/** The largest revised file uploaded (`#19158` P2-6): past it, said at once rather than after minutes of upload. */
export const REVISED_FILE_MOST = 4 * 1024 * 1024 * 1024;

/** Why a revised file is too large to upload, in words; "" when it is not. */
export function revisedFileTooLarge(size: number): string {
  if (size <= REVISED_FILE_MOST) return "";
  const gb = (n: number) => `${(n / 1024 ** 3).toFixed(n >= 10 * 1024 ** 3 ? 0 : 1)} GB`;
  return t("files.revise.tooLarge", { size: gb(size), most: gb(REVISED_FILE_MOST) });
}
