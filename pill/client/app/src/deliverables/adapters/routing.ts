// Which adapter draws which file, by MIME type and extension, and what each can do with it. Pure, no page: the
// adapters' `canHandle` and `capabilities` are these, so the tests check routing exactly as the surface sees it.

import type { DeliverableAdapterKind, DeliverableCapabilities, SelectorKind } from "./types";

/** The ten non-Office adapter kinds this layer ships (an archive's is its own: `archive/formats.ts`). */
export type MediaKind = Exclude<DeliverableAdapterKind, "office" | "archive">;

/** A gzipped tar's two endings are one: the last alone says a file is gzipped, never that it is an archive. */
export const TAR_GZ = /\.tar\.gz$/i;

/** A file's extension, lowercase without the dot (`Report.PDF` is `pdf`, `site.tar.gz` is `tar.gz`); none when it has none. */
export function extOf(name: string): string {
  const base = name.slice(Math.max(name.lastIndexOf("/"), name.lastIndexOf("\\")) + 1).split(/[?#]/)[0] ?? "";
  if (TAR_GZ.test(base)) return "tar.gz";
  const dot = base.lastIndexOf(".");
  return dot > 0 ? base.slice(dot + 1).toLowerCase() : "";
}

/** A MIME type as compared: lowercase, parameters (`; charset=…`) dropped. */
export const mimeOf = (mime: string): string => (mime.split(";")[0] ?? "").trim().toLowerCase();

const set = (...v: string[]) => new Set(v);

export const PDF_EXT = set("pdf");
export const RASTER_EXT = set("png", "jpg", "jpeg", "webp", "gif", "avif", "bmp", "ico");
export const SVG_EXT = set("svg", "svgz");
export const IMAGE_EXT = new Set([...RASTER_EXT, ...SVG_EXT]);
export const AUDIO_EXT = set("mp3", "wav", "flac", "m4a", "aac", "ogg", "oga", "opus", "weba");
export const VIDEO_EXT = set("mp4", "m4v", "mov", "webm", "mkv", "ogv");
/** Drawn directly by three.js. */
export const MESH_EXT = set("glb", "gltf", "stl", "obj", "ply");
/** CAD: nothing here draws it and nothing converts it, so it is the fallback card's (its kind, size and Download). */
export const CAD_EXT = set("step", "stp", "iges", "igs", "dxf", "dwg");
export const TABULAR_EXT = set("csv", "tsv");
export const JSON_EXT = set("json", "jsonl", "ndjson", "sarif");
/** Binary data this layer does not parse: shown as a notice, with a derived view asked for. */
export const BINARY_DATA_EXT = set("parquet", "sqlite", "sqlite3", "db", "arrow", "feather");
export const DATA_EXT = new Set([...TABULAR_EXT, ...JSON_EXT, ...BINARY_DATA_EXT]);
export const MARKDOWN_EXT = set("md", "markdown", "mdx", "mmd", "mermaid");
export const DIFF_EXT = set("diff", "patch");
export const HTML_EXT = set("html", "htm", "xhtml");
export const CODE_EXT = set(
  "ts", "tsx", "js", "jsx", "mjs", "cjs", "rs", "go", "py", "rb", "java", "kt", "kts", "swift", "c", "h", "cc", "cpp", "hpp", "cs",
  "php", "scala", "sh", "bash", "zsh", "fish", "ps1", "lua", "sql", "toml", "yaml", "yml", "xml", "css", "scss", "less", "vue",
  "svelte", "astro", "dart", "zig", "nim", "ex", "exs", "erl", "hs", "ml", "clj", "r", "jl", "pl", "proto", "graphql", "gql",
  "tf", "hcl", "ini", "cfg", "conf", "env", "txt", "log", "dockerfile", "makefile", "gradle", "cmake", "nix", "lock",
);

const MIME: Record<string, MediaKind> = {
  "application/pdf": "pdf",
  "image/svg+xml": "image",
  "text/csv": "data",
  "text/tab-separated-values": "data",
  "application/json": "data",
  "application/x-ndjson": "data",
  "application/jsonl": "data",
  "application/sarif+json": "data",
  "application/vnd.apache.parquet": "data",
  "application/x-parquet": "data",
  "application/vnd.sqlite3": "data",
  "application/x-sqlite3": "data",
  "text/markdown": "markdown",
  "text/x-markdown": "markdown",
  "text/x-diff": "diff",
  "text/x-patch": "diff",
  "application/x-patch": "diff",
  "text/html": "html",
  "application/xhtml+xml": "html",
  "model/gltf-binary": "model3d",
  "model/gltf+json": "model3d",
  "model/stl": "model3d",
  "model/obj": "model3d",
  "model/ply": "model3d",
  "application/sla": "model3d",
};

/** A DXF or DWG typed as the picture it is by type alone (`image/vnd.dxf`, `image/vnd.dwg` and their kin): no browser draws one. */
export const isCadImage = (mime: string): boolean => /^image\/(vnd\.|x-)?(dxf|dwg)$/.test(mimeOf(mime));

/** Whether a type is a picture's, for a chip's mark or preview: any `image/` type but a CAD drawing's (`isCadImage`). */
export const isPictureType = (mime: string): boolean => mimeOf(mime).startsWith("image/") && !isCadImage(mime);

/**
 * The adapter kind for a file, by extension first (a hub may name a file `application/octet-stream`), then MIME type.
 * Office files (and anything else) are none here: DL-2B1's Office adapter and the surface's own fallback take them.
 * RTF is one of them: typed `text/rtf` it would read as code, a page of control words. So are CAD files, and any
 * `model/` type three.js has no loader for here: never the 3D view, which could only say it can't draw them.
 */
export function kindFor(mime: string, ext: string): MediaKind | null {
  const e = ext.toLowerCase().replace(/^\./, "");
  if (PDF_EXT.has(e)) return "pdf";
  if (IMAGE_EXT.has(e)) return "image";
  if (AUDIO_EXT.has(e)) return "audio";
  if (VIDEO_EXT.has(e)) return "video";
  if (MESH_EXT.has(e)) return "model3d";
  if (CAD_EXT.has(e)) return null;
  if (DATA_EXT.has(e)) return "data";
  if (MARKDOWN_EXT.has(e)) return "markdown";
  if (DIFF_EXT.has(e)) return "diff";
  if (HTML_EXT.has(e)) return "html";
  if (CODE_EXT.has(e)) return "code";
  const m = mimeOf(mime);
  if (!m || e === "rtf" || m === "text/rtf" || isCadImage(m)) return null;
  const known = Object.hasOwn(MIME, m) ? MIME[m] : undefined;
  if (known) return known;
  if (m.startsWith("image/")) return "image";
  if (m.startsWith("audio/")) return "audio";
  if (m.startsWith("video/")) return "video";
  if (m.startsWith("text/")) return "code";
  if (/^application\/(x-)?(javascript|typescript|ecmascript|toml|yaml|xml|x-sh|sql)$/.test(m)) return "code";
  return null;
}

/** Whether `kind`'s adapter draws this file. */
export const handles = (kind: MediaKind) => (mime: string, ext: string): boolean => kindFor(mime, ext) === kind;

const caps = (selectors: SelectorKind[], extra: Partial<DeliverableCapabilities> = {}): DeliverableCapabilities => ({
  view: true,
  annotate: true,
  edit: false,
  search: false,
  outline: false,
  compare: false,
  selectors,
  ...extra,
});

/** What `kind`'s adapter can do with this file. */
export function capabilitiesFor(kind: MediaKind, mime: string, ext: string): DeliverableCapabilities {
  const e = ext.toLowerCase();
  switch (kind) {
    case "pdf":
      return caps(["page", "whole"], { search: true, outline: true });
    case "image":
      return caps(["geometry", "whole"]);
    case "audio":
    case "video":
      return caps(["time", "whole"]);
    case "model3d":
      return caps(["model", "whole"]);
    case "data":
      if (BINARY_DATA_EXT.has(e) || /parquet|sqlite/.test(mimeOf(mime))) return caps(["whole"], { annotate: false, tierUpgrade: true });
      // JSON and JSON Lines are read; a CSV/TSV is edited where it may be written (read whole, in UTF-8).
      if (JSON_EXT.has(e) || mimeOf(mime).includes("json")) return caps(["record", "whole"], { search: true, outline: true });
      return caps(["cells", "whole"], { search: true, outline: true, edit: true });
    case "code":
      return caps(["code", "whole"], { compare: true, edit: true });
    case "markdown":
      return caps(["text", "whole"], { outline: true, search: true, edit: true });
    case "diff":
      return caps(["code", "whole"]);
    case "html":
      // Notes on the page as a whole, or on lines of its source (Source view).
      return caps(["code", "whole"]);
  }
}
