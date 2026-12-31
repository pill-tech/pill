// What Status's Fix opens (`HealthPanel.tsx`): a brief for an agent, from the hub's own diagnostic or, where it
// gives none, from the row. All of it that is sent is in English whatever the app speaks, as the hub's own prompt is: the
// member never wrote it, and an agent answers in the language it is written to. The chip and the field are in the app's.

import "../i18n/catalogs/en/shell";
import { inEnglish } from "../i18n/current";
import { t } from "../i18n/t";
import type { Brief } from "../route";

type Row = Record<string, unknown>;
const str = (v: unknown): string => (typeof v === "string" ? v : "");

/** What a Fix opens with: the hub's own diagnostic when it gives one, else one made from the row. */
export interface Diagnosis {
  title: string;
  summary: string;
  facts: Array<[string, string]>;
  prompt: string;
  /** Its title in the app's language, for the chip; left out where that is `title`. */
  shown?: string;
}

export function diagnosisOf(raw: unknown, fallback: { title: string; facts: Array<[string, string]>; look: string }): Diagnosis {
  const d = (raw ?? {}) as Row;
  const facts = ((d.facts as Row[] | undefined) ?? []).map((f) => [str(f.label), str(f.value)] as [string, string]).filter(([k, v]) => k && v);
  const title = str(d.title) || fallback.title;
  const summary = str(d.summary);
  const prompt =
    str(d.prompt) ||
    [
      t("shell.fix.investigate", { title }),
      "",
      t("shell.fix.sees"),
      ...fallback.facts.filter(([, v]) => v).map(([k, v]) => `- ${t("shell.fix.fact", { name: k, value: v })}`),
      t("shell.fix.look"),
      `- ${fallback.look}`,
      "",
      t("shell.fix.ends"),
    ].join("\n");
  return { title, summary, facts: facts.length ? facts : fallback.facts.filter(([, v]) => v), prompt };
}

/** A diagnosis as it is sent, all of it in English, with its title as the member reads it. */
export function forAgent(diagnosis: () => Diagnosis): Diagnosis {
  return { ...inEnglish(diagnosis), shown: diagnosis().title };
}

/** The brief it opens: its title on the chip, the full prompt folded under it. */
export function fixBrief(d: Diagnosis): Brief {
  const kind = inEnglish(() => t("shell.fix.fix"));
  return { project: null, kind, subject: d.title, title: d.title, facts: d.facts, instruction: d.prompt, prompt: t("shell.fix.add"), chip: { kind: t("shell.fix.fix"), subject: d.shown ?? d.title } };
}
