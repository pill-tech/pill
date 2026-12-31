// A file nothing here draws, as itself: what kind of file it is, by its first bytes and then its name's ending, and its
// print, a pattern made of its own bytes, so two builds of one thing are told apart as two faces are. Pure.

import type { Specimen } from "./specimen";
import "../../i18n/catalogs/en/deliverables";
import { t } from "../../i18n/t";

/** What a file's first bytes say it is. */
const MAGIC: readonly [string, string][] = [
  ["SQLite format 3", "SQLite database"],
  ["PAR1", "Parquet table"],
  ["ARROW1", "Arrow table"],
  ["\x7fELF", "Linux program"],
  ["\xcf\xfa\xed\xfe", "Mac program"],
  ["\xca\xfe\xba\xbe", "Mac program"],
  ["MZ", "Windows program"],
  ["Rar!", "RAR archive"],
  ["7z\xbc\xaf\x27\x1c", "7-Zip archive"],
  ["\x1f\x8b", "Gzip archive"],
  ["\x28\xb5\x2f\xfd", "Zstandard archive"],
  ["BZh", "Bzip2 archive"],
  ["\xfd7zXZ", "XZ archive"],
  ["%!PS", "PostScript"],
  ["ISO-10303-21", "STEP model"],
  ["AC10", "AutoCAD drawing"],
  ["8BPS", "Photoshop document"],
  ["\x89PNG", "PNG image"],
  ["\xff\xd8\xff", "JPEG image"],
  ["GIF8", "GIF image"],
  ["wOF2", "Web font"],
  ["wOFF", "Web font"],
  ["OTTO", "OpenType font"],
  ["\x00\x01\x00\x00\x00", "TrueType font"],
  ["\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1", "Office 97 document"],
  ["\x00asm", "WebAssembly module"],
  ["GGUF", "Model weights"],
];

const ENDINGS: Record<string, string> = {
  step: "STEP model", stp: "STEP model", iges: "IGES model", igs: "IGES model", dxf: "CAD drawing", dwg: "AutoCAD drawing",
  doc: "Word 97 document", xls: "Excel 97 workbook", ppt: "PowerPoint 97 deck", odt: "OpenDocument text", ods: "OpenDocument sheet", odp: "OpenDocument deck",
  psd: "Photoshop document", ai: "Illustrator artwork", sketch: "Sketch document", fig: "Figma document", blend: "Blender scene", fbx: "FBX model", usdz: "USDZ model",
  ttf: "TrueType font", otf: "OpenType font", woff: "Web font", woff2: "Web font", heic: "HEIC photo", heif: "HEIF photo", tif: "TIFF image", tiff: "TIFF image",
  dmg: "Mac disk image", iso: "Disk image", pkg: "Mac installer", exe: "Windows program", msi: "Windows installer", deb: "Debian package", rpm: "RPM package",
  rar: "RAR archive", "7z": "7-Zip archive", gz: "Gzip archive", parquet: "Parquet table", sqlite: "SQLite database", sqlite3: "SQLite database", db: "Database", feather: "Feather table", arrow: "Arrow table",
  pt: "Model weights", safetensors: "Model weights", onnx: "ONNX model", gguf: "Model weights", pem: "Certificate", ics: "Calendar", vcf: "Contact card", eml: "Email",
};

const latin = (b: Uint8Array): string => String.fromCharCode(...b);

/** What kind of file it is, in words; "" when neither its bytes nor its ending were enough to say. */
export const formatOf = (ext: string, head: Uint8Array = new Uint8Array()): string => {
  const said = latin(head.subarray(0, 32));
  // Bytes first, unless its name says it better (an old Word file and an old Excel one begin alike).
  const by = MAGIC.find(([m]) => said.startsWith(m))?.[1];
  const named = Object.hasOwn(ENDINGS, ext) ? ENDINGS[ext] : undefined;
  if (!head.length) return named ?? "";
  return by && !(by === "Office 97 document" && named) ? by : (named ?? (head.subarray(0, 512).every((c) => c === 9 || c === 10 || c === 13 || (c >= 32 && c < 127)) ? "Text file" : "Binary file"));
};

/** The formats with a word of their own, and the kinds a name stands before (`SQLite database`, `RAR archive`). */
const OWN = {
  "Web font": "deliverables.format.webFont",
  "Model weights": "deliverables.format.weights",
  "Text file": "deliverables.format.textFile",
  "Binary file": "deliverables.format.binaryFile",
  "Disk image": "deliverables.format.disk",
  "Mac disk image": "deliverables.format.macDisk",
  Database: "deliverables.format.anyDatabase",
  Certificate: "deliverables.format.certificate",
  Calendar: "deliverables.format.calendar",
  "Contact card": "deliverables.format.contact",
  Email: "deliverables.format.email",
  Config: "deliverables.format.config",
  Log: "deliverables.format.log",
  Lockfile: "deliverables.format.lockfile",
  Text: "deliverables.format.anyText",
} as const;
const KINDS = {
  database: "deliverables.format.database",
  table: "deliverables.format.table",
  program: "deliverables.format.program",
  archive: "deliverables.format.archive",
  model: "deliverables.format.model",
  drawing: "deliverables.format.drawing",
  document: "deliverables.format.document",
  image: "deliverables.format.image",
  font: "deliverables.format.font",
  module: "deliverables.format.module",
  workbook: "deliverables.format.workbook",
  deck: "deliverables.format.deck",
  text: "deliverables.format.text",
  sheet: "deliverables.format.sheet",
  artwork: "deliverables.format.artwork",
  scene: "deliverables.format.scene",
  photo: "deliverables.format.photo",
  installer: "deliverables.format.installer",
  package: "deliverables.format.package",
} as const;

/**
 * A format (or a language of code) as a tile says it, in the app's language. A specimen holds it in English, as it was
 * read and is kept; a product's name, or a language's, is said as it is.
 */
export function formatSaid(format: string): string {
  if (Object.hasOwn(OWN, format)) return t(OWN[format as keyof typeof OWN]);
  const at = format.lastIndexOf(" ");
  const kind = format.slice(at + 1);
  return at > 0 && Object.hasOwn(KINDS, kind) ? t(KINDS[kind as keyof typeof KINDS], { name: format.slice(0, at) }) : format;
}

/** A print's cells: sixteen across, six down. */
export const PRINT_CELLS = 96;

/**
 * A file's print: one cell for each stretch of what was read of it, as strong as its bytes fold to. Each stretch's bytes
 * are folded together, so a header every file of a kind shares does not make them all look alike.
 */
export function printOf(bytes: Uint8Array, cells = PRINT_CELLS): number[] {
  if (!bytes.length) return [];
  const per = Math.max(1, bytes.length / cells);
  return Array.from({ length: cells }, (_, i) => {
    const from = Math.floor(i * per) % bytes.length;
    let fold = 0;
    for (let k = from; k < Math.min(bytes.length, from + Math.ceil(per)); k++) fold = ((fold << 5) - fold + bytes[k]!) & 0xffff;
    return Math.round(((fold % 251) / 250) * 100) / 100;
  });
}

export function readPlain(name: string, ext: string, size: number, head: Uint8Array = new Uint8Array()): Extract<Specimen, { k: "plain" }> {
  const own = /\.([^./\\\s]{1,12})$/.exec(name)?.[1]?.toLowerCase() ?? "";
  return { k: "plain", ext: ext || own, format: formatOf(ext || own, head), size, print: printOf(head) };
}
