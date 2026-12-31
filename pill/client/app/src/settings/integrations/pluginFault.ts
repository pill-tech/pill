// What is wrong inside a plugin's file, as its author reads it (Settings → Integrations → Add custom plugin).
//
// `plainWords` drops a reason that names a field or quotes a value, as most refusals' readers cannot use one. Whoever
// checks a `pill-plugin.json` is writing it: the field, the value and what may stand there are the whole of the answer.
// So a refusal the machine or the hub says of the file's own text is read here, and nothing else is. The machine reads
// the file first (`plugin_check`, crates/node/src/integrations.rs), then the hub (`custom_entry_as`,
// crates/hub/src/custom_plugins.rs).

import { RAW_ID } from "../../shell/refusals";
import "../../i18n/catalogs/en/settings";
import { joinList } from "../../i18n/join";
import { t } from "../../i18n/t";
import { asSentence } from "./sentence";

/** The file read, and a field of it is wrong (serde's words, after its path where the hub says one). */
const FIELD = /^the plugin's file does not read: (?:integration manifest: )?/;
/** The file read whole, and what it says breaks rules: each in the hub's own sentence, on a line of its own. */
const RULES = /^the plugin does not pass its checks: /;
/** The file is not JSON: where, by line and column. */
const NOT_JSON = /^(?:the plugin's file|pill-plugin\.json) is not JSON: /;
/** What else the machine and the hub say of the file itself. Never of its path ("leads to a file not named …"). */
const OF_FILE = [
  /^pill-plugin\.json (?:is|names) /,
  /^the plugin's file is /,
  /^(?:the plugin's )?icon\b/,
  /^a plugin of your own /,
  /^(?:install|runtime)\.[\w.]+ /,
  /^`.*` is no integration id: /,
  /^".*" is not an id of its own: /,
  / says it is built in, and only a package pill ships may$/i,
  / are pill's own: give your plugin an id of your own$/i,
  / is a built-in integration's id: give your plugin an id of its own$/,
  /: give your plugin's program a name of its own \(binary_name\)$/,
];

/** The most of a value or a field's path that is said back, of a sentence said as the hub words it, and of the rules listed. */
const VALUE_MOST = 60;
const SAID_MOST = 320;
const RULES_MOST = 5;

const cut = (text: string, most: number): string => {
  const letters = [...text];
  return letters.length > most ? `${letters.slice(0, most - 1).join("").trimEnd()}…` : text;
};
/** A path cut from its start: the field it ends on is the one to find. */
const cutPath = (path: string): string => {
  const letters = [...path];
  return letters.length > VALUE_MOST ? `…${letters.slice(1 - VALUE_MOST).join("")}` : path;
};

/** A field by its whole path: `runtime` and `command` are `runtime.command`; one its path ends on already is said once. */
const inside = (path: string, field: string): string => (!path || path === field || path.endsWith(`.${field}`) ? path || field : `${path}.${field}`);

/** The hub's or the machine's own sentence: closed, a field's name it starts with left as it is written. */
const asSaid = (text: string): string => asSentence(cut(text.replaceAll("`", "").replace(/(^|, )\$\./g, "$1").replace(/^(?:a|the)(?= )/, (w) => w[0]!.toUpperCase() + w.slice(1)), SAID_MOST));

/** Whether a refusal is of what the plugin's file says, so never of its path, its machine or the hub. */
export const isFileFault = (reason: string): boolean => [FIELD, RULES, NOT_JSON, ...OF_FILE].some((re) => re.test(reason.trim()));

/** Where the file stops being JSON, and what should stand there (`serde_json`'s words). */
function notJson(said: string): string {
  const at = /^(.*) at line (\d+) column (\d+)$/.exec(said);
  if (!at) return "";
  const [, why, line, column] = at as unknown as [string, string, string, string];
  if (/^EOF /.test(why) && line === "1" && column === "0") return t("settings.addPlugin.fileEmpty");
  const reason = why
    .replace(/^EOF .*$/, "unexpected end of file")
    .replace(/^expected ident$/, "expected `true`, `false` or `null`")
    .replaceAll('`"`', "a double quote")
    .replace(/`([^`]+)`/g, '"$1"');
  return asSentence(t("settings.addPlugin.notJson", { line, column, reason }));
}

/** What a field takes, in place of the type serde names; "" where that says nothing to a file's author. */
function typeOf(expected: string): string {
  if (/^(?:struct |a map$|map$)/.test(expected)) return t("settings.addPlugin.typeObject");
  // `string or map`: one of a list of words, given as something else.
  if (/^(?:a |a borrowed )?string$|^string or map$|^a character$/.test(expected)) return t("settings.addPlugin.typeText");
  if (/^(?:a nonzero )?[iuf](?:8|16|32|64|128|size)$/.test(expected)) return t("settings.addPlugin.typeNumber");
  if (expected === "a boolean") return t("settings.addPlugin.typeTrueFalse");
  return /^(?:a sequence|a tuple\b|an array\b)/.test(expected) ? t("settings.addPlugin.typeList") : "";
}

/** A value of the wrong type, or one no field of its kind takes: never by a type's name in Pill's own code. */
function wrongValue(path: string, why: string): string {
  if (!path) return "";
  const wrong = /^invalid (type|length|value):? (.*), expected (.*)$/.exec(why);
  const field = cutPath(path);
  const type = wrong ? typeOf(wrong[3]!) : "";
  // A number that does not fit (`1.5`, `-1`) is a number all the same, and a list too short is a list, but for an
  // object given as one.
  const said = wrong?.[1] === "type" ? !/^(?:integer|floating point) /.test(wrong[2]!) || !/^(?:a nonzero )?[iuf]\d|^[iu]size$/.test(wrong[3]!) : wrong?.[1] === "length" && wrong[3]!.startsWith("struct ");
  return type && said ? t("settings.addPlugin.fieldMustBe", { field, type }) : t("settings.addPlugin.fieldNotRead", { field });
}

/** A sentence of the machine's or the hub's own: its id's and kind's as this screen says a field's, any other as it is. */
function sentence(said: string): string {
  if (/^pill-plugin\.json names no id$/.test(said)) return t("settings.addPlugin.fieldMissing", { field: "id" });
  if (/^pill-plugin\.json is not an integration's manifest\b/.test(said)) return t("settings.addPlugin.fieldMustBeValue", { field: "kind", value: "integration" });
  const id = /^`(.*)` is no integration id: .*?(?: at most (\d+))?$/.exec(said);
  if (id) {
    const value = id[1]!;
    if (!value) return t("settings.addPlugin.fieldMissing", { field: "id" });
    if (id[2] && /^[a-z0-9][a-z0-9._-]*$/.test(value) && value.length > Number(id[2])) return t("settings.addPlugin.idTooLong", { n: id[2] });
    return t("settings.addPlugin.idCannotBe", { value: cut(value, VALUE_MOST) });
  }
  if (/^dev\.pill and ids starting dev\.pill\. are pill's own: /i.test(said)) return t("settings.addPlugin.idReserved");
  const builtIn = /^(\S+) is a built-in integration's id: /.exec(said);
  if (builtIn) return t("settings.addPlugin.idBuiltIn", { id: builtIn[1]! });
  return asSaid(said);
}

/** Each rule broken on a line of its own, the first few, then how many more. A hub from before says them in one line. */
function rules(said: string): string {
  const all = said.split("\n").map((line) => line.replace(/\s+/g, " ").trim()).filter(Boolean);
  const lines = all.slice(0, RULES_MOST).map(sentence);
  if (all.length > RULES_MOST) lines.push(t("settings.addPlugin.moreRules", { n: all.length - RULES_MOST }));
  return lines.join("\n");
}

/** What is wrong in the file, naming the field; "" for a refusal of anything else, or one that carries a record's id. */
export function fileFault(reason: string): string {
  const whole = reason.trim();
  if (!isFileFault(whole) || RAW_ID.test(whole)) return "";
  if (RULES.test(whole)) return rules(whole.replace(RULES, ""));
  const raw = whole.replace(/\s+/g, " ");
  if (NOT_JSON.test(raw)) return notJson(raw.replace(NOT_JSON, ""));
  if (!FIELD.test(raw)) return sentence(raw);

  const said = raw.replace(FIELD, "");
  // `auth.providers[0].kind: ` before serde's words, where the hub says it: each name as the file has it, so a map's own
  // key too (`adapters.work.items@1`).
  const at = /^([^\s:]+): /.exec(said);
  const path = at?.[1] ?? "";
  const why = at ? said.slice(at[0].length) : said;

  // The value is the file's own text, backticks and all: read up to the last "`, expected".
  const value = /^unknown variant `(.*)`, expected (.*)$/.exec(why);
  if (value) {
    const options = joinList([...value[2]!.matchAll(/`([^`]+)`/g)].map((m) => m[1]!));
    const given = cut(value[1]!, VALUE_MOST);
    if (options) return path ? t("settings.addPlugin.fieldCannotBe", { field: cutPath(path), value: given, options }) : t("settings.addPlugin.valueNotAllowed", { value: given, options });
  }
  const unknown = /^unknown field `(.*?)`(?:, |$)/.exec(why);
  if (unknown) return t("settings.addPlugin.fieldNotKnown", { field: cutPath(inside(path, unknown[1]!)) });
  const left = /^missing field `(.*?)`/.exec(why);
  if (left) return t("settings.addPlugin.fieldMissing", { field: cutPath(inside(path, left[1]!)) });
  // Serde's own words for a value it cannot take, and never those of a check that words its own (a webhook).
  if (/^(?:invalid (?:type|length|value)\b|data did not match any variant\b|unknown variant )/.test(why)) return wrongValue(path, why);
  return asSaid(said);
}
