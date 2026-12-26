// The composer's `/` commands (waves/active #45451): what the `/` list offers, and how a feature adds its own. A command
// is either an action (run, the `/query` taken out of the words) or words put in at the caret (a scaffold, a snippet);
// a feature registers one command (`registerSlashCommand`) or a provider that makes several from the context
// (`registerSlashCommandProvider`), as Search's palette takes its commands (`search/commands.ts`). The list is drawn
// by the composer (`Composer.tsx`), which hands each command what it may do (`SlashEffects`).

import type { Chip } from "../composerModel";

/** Where the `/` was typed: the composer's thread (none on a new discussion) and place, read as the list opens. */
export interface SlashContext {
  /** The thread the composer writes to; null on a new discussion or a new thread. */
  thread: string | null;
  /** The thread's project, or the new discussion's; null for Home. */
  project: string | null;
  /** In a project: its threads talk to its roles, so no model is picked here (`modelless`). */
  inProject: boolean;
  /** The thread is pinned. */
  pinned: boolean;
  /** The thread is settled (archived). */
  settled: boolean;
  /** The composer's words as they stand, the `/query` taken out. */
  draft: string;
  /** Whether the words take chips now: false while a queued message is edited (its edit carries words only). */
  chips?: boolean;
}

/** What a command may do to the composer and the app: handed to `run` by the composer that drew the list. */
export interface SlashEffects {
  /** Puts words in at the caret, spaced as typed words are; a `{{cursor}}` in them is where the caret is left. */
  insert(words: string): void;
  /** Puts a chip in at the caret (an entity, an upload, a file), spaced as a chip dropped is; none while chips are refused (a queued message edited). */
  insertChip(chip: Chip): void;
  /** Puts a reference chip in at the caret: an entity of the hub by its kind and id (`thread`, `ask`, `secret`...), drawn with `title`. */
  insertRef(kind: string, id: string, title?: string): void;
  /** Opens the composer's model picker, or where its work runs on a project's composer; false if neither is drawn. */
  openModelPicker(): boolean;
  pin(thread: string, on: boolean): void;
  settle(thread: string): void;
  restore(thread: string): void;
  settleIdle(project: string | null): void;
  /** Opens the snippets of this place; `saveDraft`: with the words in the composer ready to save as a new one. */
  openSnippets(opts?: { saveDraft?: boolean }): void;
  /** Opens the vault's picker over the composer: the entry picked goes in as a chip where the caret stands. */
  openVaultPicker(): void;
  toast(text: string): void;
  /** Gives the words the focus back. */
  focus(): void;
}

export interface SlashCommand {
  /** Unique: a registered command, or a provider's, of a built-in's id stands in for it. */
  id: string;
  /** What is typed after `/` to reach it: lowercase letters, digits and dashes. */
  slug: string;
  title: string;
  /** More words it is found by. */
  keywords?: readonly string[];
  icon?: string;
  /** A short token drawn at the row's end (`Pinned`, `6 lines`): never a sentence. */
  meta?: string;
  /** The context's own words for it (Pin or Unpin): its title, its token. */
  describe?: (ctx: SlashContext) => Partial<Pick<SlashCommand, "title" | "meta" | "keywords" | "icon">>;
  /** Offered only where this holds. */
  when?: (ctx: SlashContext) => boolean;
  run: (ctx: SlashContext, fx: SlashEffects) => void;
}

export type SlashCommandProvider = (ctx: SlashContext) => readonly SlashCommand[];

const registered = new Map<string, SlashCommand>();
const providers = new Map<string, SlashCommandProvider>();
const listeners = new Set<() => void>();
const changed = () => {
  for (const f of [...listeners]) {
    try {
      f();
    } catch {
      /* a listener's own fault is its own */
    }
  }
};

/** Adds a command (one of a built-in's id stands in for it); the returned call takes it out again. */
export function registerSlashCommand(cmd: SlashCommand): () => void {
  registered.set(cmd.id, cmd);
  changed();
  return () => {
    if (registered.get(cmd.id) !== cmd) return;
    registered.delete(cmd.id);
    changed();
  };
}

/**
 * Adds a provider (a View's own commands, say); the returned call takes it out again. The composer keeps the list in a
 * memo of the context it is drawn for (its thread, project, pin and settle state): a provider is asked again whenever
 * that context changes or any command or provider comes or goes (`onSlashRegistryChange`), not on each keystroke, so
 * what it makes must not depend on the words typed. `ctx.draft` is empty when the list is made; a command's `run` is
 * handed the context again with `draft` holding the composer's words as they stand, the `/query` taken out.
 */
export function registerSlashCommandProvider(id: string, provider: SlashCommandProvider): () => void {
  providers.set(id, provider);
  changed();
  return () => {
    if (providers.get(id) !== provider) return;
    providers.delete(id);
    changed();
  };
}

/** Told whenever a command or a provider comes or goes; the returned call stops it. */
export function onSlashRegistryChange(f: () => void): () => void {
  listeners.add(f);
  return () => void listeners.delete(f);
}

/** The slugs the app's own commands and the snippets' manager take: never a snippet's. */
export const RESERVED_SLUGS: readonly string[] = ["model", "handoff", "brief", "vault", "pin", "settle", "snippet"];

/** What `/handoff` puts in: the parts of a handoff, each to fill in. */
export const HANDOFF_SCAFFOLD = ["Handoff", "Decisions & state: {{cursor}}", "Changed files & receipts: ", "Blockers & next step: "].join("\n");
/** What `/brief` puts in: the parts of a brief, each to fill in. */
export const BRIEF_SCAFFOLD = ["Brief", "Goal: {{cursor}}", "Scope & constraints: ", "Done when: "].join("\n");

export const BUILT_IN_SLASH: readonly SlashCommand[] = [
  {
    id: "model",
    slug: "model",
    title: "Switch model & effort",
    keywords: ["model", "effort", "harness", "switch", "where", "runs"],
    icon: "i-swap",
    describe: (c) => (c.inProject ? { title: "Where it runs", meta: "Role-managed" } : {}),
    run: (c, fx) => {
      if (fx.openModelPicker()) return;
      fx.toast(c.inProject ? "Role-managed model, tag @role" : "Model picker unavailable");
    },
  },
  {
    id: "handoff",
    slug: "handoff",
    title: "Insert handoff brief",
    keywords: ["handoff", "hand", "over", "decisions", "receipts", "next"],
    icon: "i-go",
    run: (_c, fx) => fx.insert(HANDOFF_SCAFFOLD),
  },
  {
    id: "brief",
    slug: "brief",
    title: "Insert structured brief",
    keywords: ["brief", "goal", "scope", "done", "spec"],
    icon: "i-doc",
    run: (_c, fx) => fx.insert(BRIEF_SCAFFOLD),
  },
  {
    id: "vault",
    slug: "vault",
    title: "Attach from vault",
    keywords: ["vault", "secret", "password", "card", "api", "key", "totp", "credential"],
    icon: "i-lock",
    when: (c) => c.chips !== false,
    run: (_c, fx) => fx.openVaultPicker(),
  },
  {
    id: "pin",
    slug: "pin",
    title: "Pin thread",
    keywords: ["pin", "unpin", "keep", "top"],
    icon: "i-pin",
    when: (c) => !!c.thread,
    describe: (c) => (c.pinned ? { title: "Unpin thread", meta: "Pinned" } : {}),
    run: (c, fx) => c.thread && fx.pin(c.thread, !c.pinned),
  },
  {
    id: "settle",
    slug: "settle",
    title: "Settle thread",
    keywords: ["settle", "archive", "done", "restore", "idle"],
    icon: "i-check",
    describe: (c) => (!c.thread ? { title: "Settle idle threads" } : c.settled ? { title: "Restore thread", meta: "Settled" } : {}),
    run: (c, fx) => {
      if (!c.thread) return fx.settleIdle(c.project);
      if (c.settled) fx.restore(c.thread);
      else fx.settle(c.thread);
    },
  },
];

/**
 * Every command offered in `ctx`, each once (a registered command over a built-in of its id, a provider's over both),
 * those whose `when` refuses it left out, each drawn for the context (`describe`). A command with no slug of its own
 * (none, or not of `/[a-z0-9-]+/`) is never offered: there is nothing to type to reach it.
 */
export function slashCommands(ctx: SlashContext, builtIn: readonly SlashCommand[] = BUILT_IN_SLASH): SlashCommand[] {
  const byId = new Map<string, SlashCommand>();
  for (const c of builtIn) byId.set(c.id, c);
  for (const c of registered.values()) byId.set(c.id, c);
  for (const p of providers.values()) {
    let made: readonly SlashCommand[] = [];
    try {
      made = p(ctx) ?? [];
    } catch {
      made = [];
    }
    for (const c of made) if (c && typeof c.id === "string" && typeof c.title === "string" && typeof c.run === "function") byId.set(c.id, c);
  }
  const out: SlashCommand[] = [];
  for (const c of byId.values()) {
    if (typeof c.slug !== "string" || !/^[a-z0-9][a-z0-9-]*$/.test(c.slug)) continue;
    let offered = true;
    try {
      offered = !c.when || c.when(ctx);
    } catch {
      offered = false;
    }
    if (!offered) continue;
    let more: Partial<SlashCommand> = {};
    try {
      more = c.describe?.(ctx) ?? {};
    } catch {
      more = {};
    }
    out.push({ ...c, ...more });
  }
  return out;
}

const wordsOf = (s: string): string[] => s.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean);

/**
 * How well `query` (what follows the `/`) finds a command: 0 for not at all. Its slug starting with the query counts
 * most, then a word of its title or a keyword starting with it, then the slug or the title holding it. An empty query
 * finds every command alike.
 */
export function scoreSlash(cmd: Pick<SlashCommand, "slug" | "title" | "keywords">, query: string): number {
  const q = query.trim().toLowerCase();
  if (!q) return 1;
  const slug = cmd.slug.toLowerCase();
  if (slug === q) return 10;
  if (slug.startsWith(q)) return 8;
  if (wordsOf(cmd.title).some((w) => w.startsWith(q))) return 5;
  if ((cmd.keywords ?? []).some((k) => wordsOf(k).some((w) => w.startsWith(q)))) return 4;
  if (slug.includes(q)) return 3;
  if (cmd.title.toLowerCase().includes(q)) return 2;
  return 0;
}

/** The commands `query` finds, best first, their order breaking a tie. */
export function matchSlashCommands<C extends Pick<SlashCommand, "slug" | "title" | "keywords">>(query: string, cmds: readonly C[]): C[] {
  return cmds
    .map((c, i) => ({ c, i, s: scoreSlash(c, query) }))
    .filter((x) => x.s > 0)
    .sort((a, b) => b.s - a.s || a.i - b.i)
    .map((x) => x.c);
}

/** Where `{{cursor}}` stands in words put in, and the words without it (every one taken out; the first is the place). */
export function placeCursor(words: string): { text: string; cursor: number | null } {
  const at = words.indexOf("{{cursor}}");
  return { text: words.split("{{cursor}}").join(""), cursor: at < 0 ? null : at };
}

/** Resets the registry (a test's fresh start). */
export function resetSlashRegistry(): void {
  registered.clear();
  providers.clear();
  changed();
}
