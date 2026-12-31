// What an action is drawn as (Native Action UI, architecture/native-action-ui): a parser reads what a call was given and
// returned into an `ActionPresentation`, plain data, and `kit/ActionView.tsx` draws it. No parser touches the page and no
// component parses, so every surface that opens an action (a thread's line, a subagent's step, a script's call) draws the
// same thing from the same words.

/** What a mark's colour says: open or added, closed or removed, merged, or nothing. A word or a glyph always says it too. */
export type Hue = "go" | "stop" | "done" | "rest";

/** The collapsed line's one chip: what it was about (gives way first) and how much came back (never cut). */
export interface RowChip {
  target?: string;
  count?: string;
  /** A change's lines, in place of a count. */
  delta?: { added: number; removed: number };
}

/** One thing a call was given or a record says: its name (left out where the value says it alone) and its value. */
export interface Fact {
  k?: string;
  v: string;
  /** Code, a path, an address: the mono face, always left to right. */
  mono?: boolean;
  /** Left out where the line's own words already say its value (the channel in `Posted to releases`). */
  once?: boolean;
  /** Where its value is itself an address: `https:`, checked by the parser that says it (`httpsHref`). */
  href?: string;
}

/** How an action stands, where its answer or its return says so: said in the app's words (`statusSaid`). */
export type Status = "sent" | "delivered" | "started" | "exit 0";

/** What the action was about, first in its drawer. */
export interface Subject {
  text: string;
  mono?: boolean;
  /** Said as a search was typed. */
  query?: boolean;
  /** The command's own words, quieter than what it was about: the line over it already says them in words. */
  command?: boolean;
  /** An `https:` address, checked by the parser that says it (`httpsHref`). */
  href?: string;
}

export interface RecordRow {
  glyph: string;
  hue: Hue;
  id: string;
  title: string;
  state: string;
  code?: string;
  at?: number;
  href?: string;
}

export interface ResultRow {
  title: string;
  host: string;
  href: string;
  at?: number;
  snippet?: string;
}

export interface MatchFile {
  path: string;
  lines: Array<{ n: number | null; text: string }>;
  /** Where it is opened from, when its path is said from the folder searched. */
  open?: string;
  /** The machine it is on, where the call named one: it is opened there. */
  node?: string;
}

/** A file a listing found, a row each. */
export interface FileRow {
  path: string;
  open?: string;
  node?: string;
  /** A folder is said and never pressed: what opens here is a file. */
  folder?: boolean;
}

/** One file of a change that has several: said over its lines. */
export interface FileHead {
  added: number;
  removed: number;
  /** New, deleted, or where it was moved from. */
  note?: string;
  /** Deleted: its name is said and never pressed, as nothing is there to open. */
  gone?: boolean;
}

export interface TableCol {
  key: string;
  label: string;
  num?: boolean;
  mono?: boolean;
  flag?: boolean;
  time?: boolean;
  /** Kept on one line where the table has columns: a short one, its words never broken for a long one's. */
  fit?: boolean;
}

export type Section =
  | { kind: "records"; rows: RecordRow[] }
  /** `head`: its file said over it, for one of several. `lines` 0: its file alone (moved, or a change not drawn).
   * `read`: lines of a file as they were read, no change at all. */
  | { kind: "diff"; path: string; patch: string; numbered: boolean; lines: number; head?: FileHead; read?: boolean }
  | { kind: "files"; rows: FileRow[] }
  /** One thing and how it stands, a glyph and a word: a task, an outcome. With no `title`, or one the line over it says
   * whole, how it stands is what is read first. `id`: which it was, where nothing here has its name. */
  | { kind: "card"; glyph: string; hue: Hue; title: string; state: string; id?: string }
  | { kind: "mail"; subject: string; body: string }
  | { kind: "bubble"; body: string; said?: Status }
  | { kind: "results"; rows: ResultRow[] }
  | { kind: "matches"; query: string; files: MatchFile[]; total: number }
  /** `web`: words of a page on the web, by its address, "" where they are of several: none of their links is a file's. */
  | { kind: "words"; body: string; web?: string }
  | { kind: "console"; command: string; output: string }
  /** `hrefs`: each row's own page, "" for one with none. A `flag` column's cells are `yes`, `no` or "". */
  | { kind: "table"; cols: TableCol[]; rows: string[][]; hrefs?: string[] }
  | { kind: "facts"; rows: Fact[] }
  | { kind: "text"; text: string };

export interface ActionPresentation {
  chip: RowChip | null;
  subject: Subject | null;
  /** Someone it went to, drawn as a person in place of a subject. */
  person?: { name: string; address: string };
  /** The one file it read, where it is: a bar over the view opens it, whatever the action's own line calls it. */
  file?: { path: string; node?: string; place?: string };
  /** What it was given, each a chip. What came back is never one: that is the tally's. */
  facts: Fact[];
  /** What came back, counted, over its rows: `2 open`, `1 draft`. */
  tally?: string[];
  /** How it stands, where the action's own line does not say it (Sent, Delivered, Started, Exit 0): the
   * drawer leaves it out where the line does. */
  status?: Status;
  /** Its answer. A call that failed has none, but for a command's: what it ran and printed is what it is opened for. */
  sections: Section[];
  /** The call as it was made: a command to paste, or its input as JSON, and each argument of several lines (a patch, a
   * post) as it was written, never as one escaped line. */
  raw: {
    command: string | null;
    input: string;
    written: Array<{ k: string; v: string }>;
    /** What an integration's program printed, out of the answer it came in, and the rest of that answer as JSON. */
    printed?: { output: string; errors: string; rest: string };
  };
}

/** What a parser is told of an action besides its detail. */
export interface ActionFactsIn {
  toolId?: string;
  integration?: string;
  state?: string;
  /** A change's lines as its entry's hint says them: the node counted them before it cut what a script's step was given. */
  delta?: { added: number; removed: number };
}
