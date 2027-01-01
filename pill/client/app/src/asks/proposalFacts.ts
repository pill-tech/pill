// What the card of a proposed rule or role says (`ProposalCard.tsx`): its reason, once; the fields the member edits, with
// what each was; and every other thing the change sets, a label and a value each. Read from the blocks the record drew
// (rows named as the asker may see them) and weighed against the command itself, which is what a yes runs:
//
//   - a field the card draws already (a name, when to use it, a model, how many at once) is never said again. A harness,
//     an effort and a speed are the model's chip's to say only where the command names them with a model: one the role
//     keeps, or has with no model, is a row of its own;
//   - a field left as every rule or role has it is not said, however the hub that asked put it: an older hub wrote a row
//     for each ("Compact: auto", "Fallbacks: none"), and the app can be newer than its hub (the phone carries its own
//     screens);
//   - a grant or a limit the command sets is always said. One no row speaks for is read from the command, never dropped:
//     nothing is confirmed unseen;
//   - why it was proposed is said once: by the ask, where it already does (`whySaid`), else by the card;
//   - whose rule or role is changed is said where it is not the ask's own project's (`whose`).
//
// Pure, so the units read it without a page.

import type { Row } from "@pill/sync";
import { proposalOf, roleModelOf } from "./askEdits";
import type { ModelPick } from "./askEdits";
import { contextOf } from "./lead";
import { TRUNCATED, commandOf } from "./native";
import { effortWord, pickedSpeed, speedWord } from "../kit/modelPick";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";
import { joinFacts } from "../i18n/join";
import { factValue } from "./factWords";

const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));
const isObj = (v: unknown): v is Row => !!v && typeof v === "object" && !Array.isArray(v);
const rowsOf = (v: unknown): Row[] => (Array.isArray(v) ? v.filter(isObj) : []);

/** One thing the change sets: its label, what it would be, and what it was where that was said. */
export type Fact = { key: string; label: string; value: string; was: string };

export interface CardFacts {
  /** Which change it is, as a bundle's part says it ("Change the role Movers in The office move: model"); empty for none. */
  what: string;
  /** Why it was proposed, as a bundle's part says it; empty for none. */
  why: string;
  /** What the card's fields do not say. */
  facts: Fact[];
  /** The rows of the fields the card draws itself, by label: what each would be, and what it was. */
  now: Record<string, string>;
  was: Record<string, string>;
  /** Its words changed from others, too long for a line: the change, line by line. */
  diff: Row | null;
  /** Any other block, drawn as every ask draws it. */
  rest: Row[];
}

/** The rows of a rule or a role, as the hub labels them (an older hub's labels too), by the field each speaks for. */
const KEY_OF: Readonly<Record<string, string>> = {
  Name: "name",
  "When to use": "text",
  Text: "text",
  Model: "model",
  Harness: "harness",
  Effort: "effort",
  Speed: "speed",
  "At once": "at_once",
  "Threads at once": "at_once",
  Source: "source",
  Fallbacks: "fallbacks",
  "Where it runs": "target",
  Target: "target",
  "Read only": "reads_only",
  "Auto start tasks": "auto_dispatch",
  "Approval level": "asks_first",
  "Can approve": "may_decide",
  "May use": "may_use",
  Integrations: "may_use",
  Places: "may_use",
  "Picks up": "picks_up",
  "Drafts outward messages": "drafts_outward",
  "Quiet timeout": "stuck_if_silent",
  "Context compaction": "compact",
  Compact: "compact",
  "Context window": "context_window",
  "Compact when idle over": "auto_compact_cold_over",
  "Fresh session when idle over": "auto_rotate_over",
  "Prompt cache lifetime": "prompt_cache_ttl",
  Scope: "scope",
  Role: "role",
  Origin: "origin",
  Kind: "kind",
  Private: "private",
  Answers: "answers",
  Replaces: "replaces",
};

/** The editor's field a command's key is drawn as (`RoleField`, a rule's words). */
const FIELD_OF: Readonly<Record<string, string>> = { name: "name", text: "text", when_to_use: "text", model: "model", harness: "model", effort: "model", speed: "model", at_once: "at_once" };

/** What a role may use is said in halves, a row each: the half a row speaks for (`may_use.connections`). */
const HALF_OF: Readonly<Record<string, string>> = { Integrations: "connections", Places: "places" };

/** What a model is run with: said by its chip, or in rows of its own. */
export const RUNS_ON: ReadonlySet<string> = new Set(["harness", "effort", "speed"]);
/** A row's words for what a model or a harness does by itself. */
const BY_ITSELF = /^(default|standard|its model's default|the one its model runs in)$/i;
/** A row's words for nothing, a new hub's or an older one's ("None: it waits"): never a name that starts so. */
const NOTHING = /^none(:.*)?$/i;

/** A speed as a proposal says it: any but Standard, the one no picker offers (`flex`) too. */
export function speedSaid(s: string | null | undefined): string {
  const p = pickedSpeed(s);
  return p ? speedWord(p) || p.charAt(0).toUpperCase() + p.slice(1) : "";
}

/** What a model's chip says of a harness (its mark), an effort or a speed; empty where the pick names none. */
const chipSays = (pick: ModelPick | null, key: string): string => (!pick ? "" : key === "harness" ? str(pick.harness) : key === "effort" ? effortWord(pick.effort) : speedSaid(pick.speed));

/** What a command carries besides what it sets: the row it is about, its own id, what tells the hub what was read. */
const NOT_SET = new Set(["id", "expect", "clear"]);
const ABOUT: Readonly<Record<string, string>> = { "role.update": "role", "rule.edit": "rule" };

/** Nothing said: none, an empty list, or a group of nothing but those. */
const empty = (v: unknown): boolean => v === null || v === undefined || v === "" || (Array.isArray(v) ? v.length === 0 : isObj(v) && Object.values(v).every(empty));

/** Whether a new rule or role has a field so whether it is set or not. */
function usual(key: string, v: unknown): boolean {
  if (empty(v)) return true;
  switch (key) {
    case "auto_dispatch":
      return v === true;
    case "reads_only":
    case "drafts_outward":
    case "private":
      return v === false;
    case "compact":
      return v === "auto";
    case "context_window":
      return v === "default";
    case "speed":
      return v === "standard";
    case "kind":
      return isObj(v) && v.kind === "way";
    default:
      return false;
  }
}

const ID = /\b[a-z]{2,8}_[0-9A-HJKMNP-TV-Z]{26}\b/;

/** A value of the command's in words, for one no row speaks for: never an id. */
function sayValue(v: unknown): string {
  if (typeof v === "boolean") return v ? "On" : "Off";
  if (typeof v === "string") return ID.test(v) ? "" : v.trim();
  if (typeof v === "number") return String(v);
  const items = Array.isArray(v) ? v : isObj(v) ? Object.values(v) : [];
  return items.map(sayValue).filter(Boolean).join(", ");
}

/** A field's label where no row gave one: the hub's own for it, else its name in words. */
function sayKey(key: string): string {
  const known = Object.entries(KEY_OF).find(([, k]) => k === key)?.[0];
  if (known) return known;
  const words = key.replace(/_/g, " ").trim();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** A bundled part's header (`setting.rs` `with_header`): what it is, and why. */
export function bundleLead(block: Row): { what: string; why: string } | null {
  if (str(block.kind) !== "meta" || str(block.title) !== "This change") return null;
  const items = rowsOf(block.items);
  if (str(items[0]?.label) !== "What" || items.some((i) => !["What", "Why"].includes(str(i.label)))) return null;
  return { what: str(items[0]!.value), why: str(items.find((i) => str(i.label) === "Why")?.value) };
}

/**
 * Whether a card says whose rule or role it is: where that is not the ask's own project's (`foreign`, any ask's); always,
 * its own project's and the workspace's too (an ask whose changes are in several places, `bundleScope.ts`); or not at
 * all, under the name of the place it is in (`headed`).
 */
export type Placing = "foreign" | "always" | "headed";

/** What a proposed rule or role says beside its fields. `project`: the ask's own, which goes without saying. */
export function cardFacts(part: Row, project: string | null | undefined, placing: Placing = "foreign"): CardFacts {
  const c = commandOf(part);
  const args = c?.args ?? {};
  const making = c?.name === "role.create" || c?.name === "rule.add";
  const p = proposalOf(part);
  const fields: readonly string[] = p?.kind === "role" ? p.fields : p?.kind === "rule" ? ["text"] : [];
  const model = fields.includes("model");
  const pick = p?.kind === "role" && model ? p.model : null;
  const drawn = (key: string) => (RUNS_ON.has(key) ? !!chipSays(pick, key) : fields.includes(FIELD_OF[key] ?? ""));
  const here = (key: string) => key === "scope" && (placing === "headed" || (placing === "foreign" && isObj(args.scope) && !!project && str(args.scope.project) === project));
  const cleared = rowsCleared(args);
  const out: CardFacts = { what: "", why: "", facts: [], now: {}, was: {}, diff: null, rest: [] };
  /** The fields said, and the halves of what it may use, each by itself. */
  const said = new Set<string>();
  const say = (label: string) => {
    const key = KEY_OF[label];
    if (key) said.add(HALF_OF[label] ? `${key}.${HALF_OF[label]}` : key);
  };

  for (const block of rowsOf(part.blocks)) {
    const lead = bundleLead(block);
    if (lead) {
      out.what = lead.what;
      out.why = lead.why;
      continue;
    }
    // A field too long for a line (a list of grants) is a block of its own: said there, never "Set" beside it.
    const long = str(block.kind) === "quote" || str(block.kind) === "diff";
    if (long) say(str(block.title));
    // Long words left as they are: the card draws them itself, once.
    if (str(block.kind) === "quote" && drawn(KEY_OF[str(block.title)] ?? "")) {
      out.now[str(block.title)] = str(block.text);
      continue;
    }
    // A long list of fallbacks that stays: a row among what the role runs on, never a quote louder than what changes.
    if (str(block.kind) === "quote" && KEY_OF[str(block.title)] === "fallbacks") {
      out.facts.push({ key: "fallbacks", label: str(block.title), value: str(block.text), was: "" });
      continue;
    }
    if (str(block.kind) === "diff" && drawn(KEY_OF[str(block.title)] ?? "")) {
      out.diff = block;
      out.now[str(block.title)] = str(block.after);
      out.was[str(block.title)] = str(block.before);
      continue;
    }
    if (str(block.kind) !== "meta") {
      out.rest.push(block);
      continue;
    }
    for (const item of rowsOf(block.items)) {
      const label = str(item.label);
      const key = KEY_OF[label] ?? "";
      const value = str(item.value).trim();
      const was = str(item.note).replace(/^Was: /, "").trim();
      say(label);
      // Drawn by its own field; or what its model does by itself, whose line says what it was.
      if (key && (drawn(key) || (model && RUNS_ON.has(key) && BY_ITSELF.test(value)))) {
        out.now[label] = value;
        out.was[label] = was;
        continue;
      }
      if (here(key)) continue;
      const half = HALF_OF[label];
      const given = half && isObj(args[key]) ? args[key][half] : args[key];
      // As every rule or role has it: said by the command, never by the words an older hub put it in. A change's row for
      // what it leaves alone (what the role runs on, said whole) goes only where there is none of it; one the change
      // empties, by `clear` or by setting it to nothing, stays.
      const left = (args[key] === undefined || args[key] === null) && !cleared.has(key);
      if (key && !was && (making ? usual(key, given) : left && (NOTHING.test(value) || (RUNS_ON.has(key) && BY_ITSELF.test(value))))) continue;
      out.facts.push({ key: key || label, label, value: key === "scope" ? value.replace(/^project \(project ([\s\S]+)\)$/, "$1").replace(/^workspace$/, "Workspace") : value, was });
    }
  }

  const halfSaid = () => Object.values(HALF_OF).some((half) => said.has(`may_use.${half}`));
  // Nothing confirmed unseen: what the command sets that no row spoke for, read from the command.
  const about = ABOUT[c?.name ?? ""];
  for (const [key, v] of Object.entries(args)) {
    if (NOT_SET.has(key) || key === about || said.has(key) || drawn(key) || here(key)) continue;
    if (making ? usual(key, v) : v === null || v === undefined) continue;
    const words = (x: unknown) => sayValue(x) || (empty(x) ? "None" : "Set");
    if (key === "may_use" && isObj(v) && Object.keys(v).length) {
      // Its halves, each by itself: one said never stands for the other. A half with nothing in it goes without saying
      // on a new role, and beside a half the hub said (it says each that is emptied).
      const some = halfSaid();
      for (const [half, x] of Object.entries(v)) {
        if (said.has(`${key}.${half}`) || (empty(x) && (making || some))) continue;
        out.facts.push({ key, label: Object.keys(HALF_OF).find((l) => HALF_OF[l] === half) ?? sayKey(half), value: words(x), was: "" });
      }
      continue;
    }
    if (RUNS_ON.has(key) && (empty(v) || BY_ITSELF.test(str(v).trim()))) {
      // Set back to what its model does by itself: its model's line covers it, where it has one.
      if (!model) out.facts.push({ key, label: sayKey(key), value: key === "speed" ? "Standard" : "Default", was: "" });
      continue;
    }
    out.facts.push({ key, label: sayKey(key), value: words(v), was: "" });
  }
  for (const key of cleared) {
    if (said.has(key) || drawn(key) || (model && RUNS_ON.has(key)) || (key === "may_use" && halfSaid())) continue;
    out.facts.push({ key, label: sayKey(key), value: "None", was: "" });
  }
  return out;
}

/** The fields a change empties (`clear`). */
const rowsCleared = (args: Row): Set<string> => new Set((Array.isArray(args.clear) ? args.clear : []).map(str).filter(Boolean));

/** Words weighed as said: whatever their case, spacing and closing stop. */
const plain = (s: string): string => s.toLowerCase().replace(/\s+/g, " ").trim().replace(/[.!]+$/, "");

/**
 * Whether the ask itself says why a part was proposed, right over its card on every surface: its context holds the
 * reason's own words, whole ("It." is not said by "a unit."). Its card then does not say it again. Any other reason is
 * the card's to say, an ask's only change's too: a context that says something else never hides it.
 */
export function whySaid(ask: Row | null | undefined, why: string): boolean {
  const words = plain(why);
  if (!words) return false;
  // Between ends of words, not parts of them; no look-behind, which an older Safari cannot read.
  const own = words.replace(/[.*+?^${}()|[\]\\/]/g, "\\$&");
  return new RegExp(`(?:^|[^\\p{L}\\p{M}\\p{N}_])${own}(?![\\p{L}\\p{M}\\p{N}_]|['\u2019]\\p{L})`, "u").test(plain(contextOf(ask)));
}

/** The fields whose values are a setting's own words ("Off", "No limit"), never a name. */
const SETTINGS = new Set(["at_once", "effort", "speed", "reads_only", "auto_dispatch", "asks_first", "drafts_outward", "stuck_if_silent", "compact", "context_window", "auto_compact_cold_over", "auto_rotate_over", "prompt_cache_ttl"]);
/** Words for nothing chosen, in any field. */
const UNSET = /^(none|no model|default( model)?|(workspace|project) default|any task|nothing said)$/i;

/**
 * What a field was, as it reads on after "was": a setting's own words in lower case, a name as it is written, and a
 * rule's or a role's words quoted, so they never run on into the line.
 */
export const wasWords = (was: string, key: string): string => (SETTINGS.has(key) || UNSET.test(was) ? was.charAt(0).toLowerCase() + was.slice(1) : key === "text" ? `\u201c${was}\u201d` : was);

/** A fallback as the hub words it (`plain.rs` `fallback_words`): "Haiku 5.5 in opencode, Low effort, fast speed". */
function fallbackWords(f: Row): string {
  const effort = str(f.effort).trim();
  const speed = str(f.speed).trim();
  const at = f.harness === null || f.harness === undefined ? str(f.model) : `${str(f.model)} in ${str(f.harness)}`;
  return [at, effort && `${effort} effort`, /^(standard|default)?$/i.test(speed) ? "" : `${speed} speed`].filter(Boolean).join(", ");
}

/**
 * The fallbacks a change leaves as they are, off the role's own row: only where they are, word for word, what the hub
 * said (`said`). A role changed since the ask was raised gives none, and the hub's words are drawn instead.
 */
export function keptFallbacks(said: string, role: Row | null | undefined): Row[] {
  const list = rowsOf(role?.fallbacks);
  return list.length && list.map(fallbackWords).join(", ").trim() === said.trim() ? list : [];
}

export type CardKind = "rule" | "role";

/**
 * The card a part is drawn as: one of the record's own asks that adds or changes a rule or a role. None for a standing
 * approval (its gate and limits are read as the record drew them), for an ask from before blocks, and where the record
 * cut what the card would say to fit: then its words are drawn whole, as any ask's are.
 */
export function cardKind(ask: Row | null | undefined, part: Row | null | undefined): CardKind | null {
  if (!ask?.record_raised || !part || !Array.isArray(part.blocks) || !part.blocks.length) return null;
  const name = commandOf(part)?.name;
  const kind = name === "role.create" || name === "role.update" ? "role" : (name === "rule.add" || name === "rule.edit") && proposalOf(part)?.kind === "rule" ? "rule" : null;
  if (!kind) return null;
  return JSON.stringify(cardFacts(part, null)).includes(TRUNCATED) ? null : kind;
}

/** A model row's words for none, a new hub's or an older one's. */
const NO_MODEL = /^(default model|the workspace's default)$/i;

/** A speed as the hub's blocks write it (`plain.rs`: `Ultra Fast`, with a space no name of a speed has), as the picker says it. */
export const speedSays = (words: string): string => speedWord(words.replace(/\s+/g, "")) || factValue(words);

/**
 * What a changed role's model was, on one line as its chip reads ("Claude Opus 5.5, Claude Code, High"): its name, and
 * of its harness, effort and speed those that change. One that stays is never said here, as if it were going. Empty when
 * none of it changes. `nameOf`, `harnessOf`: a model's name and a harness's, from their ids.
 */
export function modelWas(f: CardFacts, nameOf: (model: string) => string, harnessOf: (harness: string) => string = (h) => h): string {
  if (!["Model", "Harness", "Effort", "Speed"].some((l) => f.was[l])) return "";
  const then = (l: string) => (f.was[l] && f.was[l] !== f.now[l] && !BY_ITSELF.test(f.was[l]) ? f.was[l] : "");
  // The same model as now, where its row says so; with no row, only what changes is said.
  const model = f.was.Model || f.now.Model || "";
  const name = !model ? "" : NO_MODEL.test(model) ? t("asks.fact.defaultModel") : NOTHING.test(model) ? t("asks.fact.noModel") : nameOf(model);
  const harness = then("Harness");
  return joinFacts([name, harness && harnessOf(harness), effortWord(then("Effort")), speedSays(then("Speed"))].filter(Boolean));
}

/**
 * The rows a role's open model field leaves standing, as `ask.edit` would leave the command: untouched, each of them.
 * Another pick, or none, says the harness, the effort and the speed itself: one picked without an effort or a speed
 * leaves none of the role's own (`ask.rs` `setting_edited`).
 *
 * `keeps`: a hub from before that (`ROLE_PICK_WHOLE_FEATURE`) keeps a changed role's effort until another is picked. Confirming
 * sends the edit and the yes at once, so what it keeps is said while its fields are open: its row's, or `had`, what the
 * proposal's own effort, said by the chip, would have taken the place of.
 */
export function factsEdited(facts: readonly Fact[], proposed: ModelPick | null, picked: ModelPick | null, keeps: { had: string } | null = null): readonly Fact[] {
  if (JSON.stringify(roleModelOf(proposed)) === JSON.stringify(roleModelOf(picked))) return facts;
  const rest = facts.filter((f) => !RUNS_ON.has(f.key));
  if (!keeps || !picked || picked.effort) return rest;
  const row = facts.find((f) => f.key === "effort");
  const effort = row ? row.was || row.value : keeps.had;
  return !effort || BY_ITSELF.test(effort) ? rest : [{ key: "effort", label: "Effort", value: effort, was: "" }, ...rest];
}

/** The welcome's word for a hub whose role edit takes a pick whole (`@pill/sync` `ROLE_PICK_WHOLE`). */
export const ROLE_PICK_WHOLE_FEATURE = "role_pick_whole";

/**
 * Whose rule or role a change is about, where it is not the ask's own project's: `rule.edit` and `role.update` name no
 * scope. By its row (`about`), as a new one says where it belongs (`scope`); while that is not read, or its project has
 * no name here, in the hub's own line, which names both (`what`).
 */
export function whose(f: CardFacts, about: Row | null | undefined, project: string | null | undefined, nameOf: (project: string) => string, placing: Placing = "foreign"): { scope: string; what: string } {
  const at = isObj(about?.scope) ? about.scope : {};
  const own = str(at.project);
  if (placing === "headed" ? !!about : placing === "foreign" && own && own === project) return { scope: "", what: "" };
  const scope = own ? nameOf(own) : str(at.kind) === "workspace" ? "Workspace" : "";
  return scope ? { scope, what: "" } : { scope: "", what: f.what };
}

/** How many a changed role ran at once, as its stepper reads; empty when that does not change. */
export const atOnceWas = (f: CardFacts): string => f.was["Threads at once"] || f.was["At once"] || "";
