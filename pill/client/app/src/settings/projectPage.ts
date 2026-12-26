// A project's settings page (UNIFIED_SPEC 7.12, Projects; Settings 13), its words with no page: the choices and what a
// saved value not listed adds to them, the state in one word, the two "Disable when inactive" switches (R16) and "Can
// notify you" as the record keeps them (on unless turned off), the memory interests in a few words, the confirms that
// list what stops. `ProjectParts.tsx` draws them.

/** "Stuck if silent for", in minutes. */
export const QUIET = [10, 30, 60, 120] as const;
/** Hive check-in, in minutes apart; 0 is off. */
export const CHECK_INS = [0, 5, 10, 30, 60] as const;

export const mins = (n: number) => (n % 60 ? `${n} min` : `${n / 60} h`);
export const checkInName = (n: number) => (n === 0 ? "Off" : mins(n));

/** A choice's options, with a saved value the list does not have put in its place. */
export const withSaved = (list: readonly number[], n: number): number[] => (list.includes(n) ? [...list] : [...list, n].sort((a, b) => a - b));

/** The row "State": "Running", "Paused" or "Stopped". */
export const stateWord = (state: unknown) => (state === "paused" ? "Paused" : state === "stopped" ? "Stopped" : "Running");

/** A switch the record keeps only when it is off: none kept reads as on ("Disable when inactive", "Can notify you"). */
export const onUnlessOff = (v: unknown) => v !== false;

/**
 * Whether a project may notify the member at all (`settings.notifications.can_notify`); an older record's `notices`
 * switch read the same way, and none kept reads as on.
 */
export function projectCanNotify(project: { settings?: unknown } | null | undefined): boolean {
  const s = (project?.settings ?? {}) as { notifications?: { can_notify?: unknown } | null; notices?: unknown };
  const can = s.notifications?.can_notify;
  return typeof can === "boolean" ? can : onUnlessOff(s.notices);
}

/** The help marks and lines of the page, in the spec's words. */
export const WORDS = {
  canNotify: "Off silences notifications from this project. Questions still appear in your Inbox.",
  agentPings: "Its agents may ask for your attention.",
  checkIn: "Hive looks over open work, failed routines and outcomes ready to close.",
  checkInSkip:
    "Skips a check-in while the project is inactive: no open or queued tasks, and since the last check-in no routine ran or tried to, no discussion ran and no outcome became ready to close.",
  events: "Also checks in when several tasks close, room frees up, sandbox jobs fail or an ask for Hive arrives.",
  review: "Hive reads the wiki and fixes what is out of date.",
  reviewSkip: "Skips a scheduled review while the project is inactive: no open or queued tasks, no page flagged or changed, and since the last review no routine ran or tried to and no discussion ran.",
  stuck: "A task whose agent says nothing for this long is marked stuck, and Hive looks at it.",
  memory: "Off: its sessions aren't remembered or found, and its threads don't use memory.",
  filterOut: "Other projects and the Assistant skip its memory unless they ask for it.",
  interests: "Where its threads look when they recall.",
  onePlace: "One place stays on.",
} as const;

export const INTEREST_MODES: ReadonlyArray<readonly [string, string]> = [
  ["all", "All projects"],
  ["only", "Only selected"],
  ["except", "All except selected"],
];

/**
 * "Interested in" or "Not interested in": some of a list, said in a few words ("None" with none). "Personal & Home"
 * is not a project: it is named beside the count, never counted.
 */
export function pickedWords(projects: string[], home = false): string {
  const named = [...projects, ...(home ? ["Personal & Home"] : [])];
  if (!named.length) return "None";
  if (named.length === 1) return named[0]!;
  if (named.length === 2) return `${named[0]} and ${named[1]}`;
  return home ? `${projects.length} projects and Personal & Home` : `${projects.length} projects`;
}

/** Memory switched off or on, asked in the section's last row. */
export function memoryAsk(name: string, turningOff: boolean, threads?: number): { title: string; lead: string; yes: string; no: string } {
  return turningOff
    ? {
        title: `Memory off for ${name}?`,
        lead: threads
          ? `What is remembered of its ${threads === 1 ? "thread" : `${threads} threads`} is forgotten, and nothing more is kept across ${threads === 1 ? "it" : "them"}.`
          : "Nothing more is kept across its threads.",
        yes: "Forget",
        no: "Keep on",
      }
    : { title: `Memory on for ${name}?`, lead: "What its threads do from now on is remembered.", yes: "Turn on", no: "Keep off" };
}

/** The three confirms of the page; each lists what stops under its sentence. */
export type Life = "pause" | "stop" | "archive";
export const LIFE_PAGE: Record<Life, { title: (name: string) => string; lead: string; ok: string; danger: boolean }> = {
  pause: { title: (n) => `Pause ${n}?`, lead: "Running turns finish cleanly, nothing new starts, and you can resume anytime.", ok: "Pause", danger: false },
  stop: { title: (n) => `Stop ${n}?`, lead: "Interrupts active threads immediately, parks running work, and releases active leases and claims.", ok: "Stop", danger: true },
  archive: { title: (n) => `Archive ${n}?`, lead: "Archives this project, hides it from your active sidebar, and stops new work.", ok: "Archive", danger: true },
};
export const archivedToast = (name: string) => `${name} archived`;

/** A project's name, as its text refuses an empty one. */
export const nameFault = (v: string) => (v.trim() ? "" : "Enter a name.");

/** The most a project's description holds, in characters, as the hub counts them (`PROJECT_DESCRIPTION_MAX`). */
export const DESCRIPTION_MAX = 300;
/** A project's description's words: what its field asks for, and why it matters. */
export const DESCRIPTION = {
  placeholder: "What this project covers",
  hint: "Other projects read this to know when to work with this one.",
} as const;
/** A description as typed: one line, a line break or tab pasted or typed in it a space (the hub keeps one line). */
export const oneLine = (v: string) => v.replace(/[\r\n\t\u2028\u2029]+/g, " ");
/** The description to send: trimmed, one line; empty, none (`project.set_description` without it clears it). */
export const descriptionSent = (v: string) => oneLine(v).trim();
/** Its length as the hub counts it, as sent: in characters, never in UTF-16 halves (an emoji is one). */
export const descriptionLength = (v: string) => [...descriptionSent(v)].length;
/** What is wrong with a description as typed: empty is fine (none), over the most is not. */
export const descriptionFault = (v: string) => {
  const n = descriptionLength(v);
  return n > DESCRIPTION_MAX ? `At most ${DESCRIPTION_MAX} characters (${n}).` : "";
};

/**
 * Whether the hub's command takes a field, as the hub's record of settings says (each setting with its commands and
 * their arguments' schema; UNIFIED_SPEC 8.3): a row that sends a field only some hubs know is drawn only where the
 * hub's command takes it, and never sent to see. On main, `project.set_hive_heartbeat` drops an unknown
 * `skip_when_inactive` and keeps its missing `minutes` as every 10 minutes; `wiki.review_schedule_set` refuses it.
 */
export function takes(settings: ReadonlyArray<Record<string, unknown>>, command: string, field: string): boolean {
  const spec = settings.flatMap((s) => (Array.isArray(s.commands) ? (s.commands as Array<Record<string, unknown>>) : [])).find((c) => c.name === command);
  return hasProperty(spec?.args, field, 0);
}

function hasProperty(schema: unknown, field: string, depth: number): boolean {
  if (!schema || typeof schema !== "object" || depth > 12) return false;
  const o = schema as Record<string, unknown>;
  const props = o.properties;
  if (props && typeof props === "object" && Object.prototype.hasOwnProperty.call(props, field)) return true;
  for (const v of Object.values(o)) {
    if (Array.isArray(v) ? v.some((x) => hasProperty(x, field, depth + 1)) : hasProperty(v, field, depth + 1)) return true;
  }
  return false;
}

// ------------------------------------------------------------ folders sent with the work (RF-2)

/**
 * One folder a project sends with its work (`settings.sent.folders`): its path and the machine
 * it is bound to, or none for any machine. On the wire a bare path when unbound, `{ path, node }` when bound.
 */
export type SentFolder = { path: string; node: string | null };
/** A folder entry as the wire holds it. */
export type SentFolderWire = string | { path: string; node: string };

/** The words of the Folders section and its sheet. */
export const FOLDER_WORDS = {
  anyMachine: "Any machine",
  unavailable: "Unavailable machine",
  unsupported: "Unsupported",
  placeholder: "~/work/app",
} as const;

/** A folder entry as the wire holds it, read: a bare path, or `{ path, node }` (`node` absent or null: any machine). */
export function folderOf(raw: unknown): SentFolder | null {
  if (typeof raw === "string") return raw.trim() ? { path: raw, node: null } : null;
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const o = raw as { path?: unknown; node?: unknown };
  if (typeof o.path !== "string" || !o.path.trim()) return null;
  return { path: o.path, node: typeof o.node === "string" && o.node ? o.node : null };
}

/** A list of folder entries read, any unreadable one left out. */
export const foldersOf = (raw: unknown): SentFolder[] => (Array.isArray(raw) ? raw.map(folderOf).filter((f): f is SentFolder => !!f) : []);

/** A project's folders sent with its work. */
export const projectFolders = (project: { settings?: unknown } | null | undefined): SentFolder[] =>
  foldersOf((((project?.settings ?? {}) as { sent?: { folders?: unknown } | null }).sent ?? {}).folders);

/** A folder as sent: its path trimmed, a bare path when unbound. */
export const folderWire = (f: SentFolder): SentFolderWire => (f.node ? { path: f.path.trim(), node: f.node } : f.path.trim());

/** Whether a node is one of the owner's machines a folder may be bound to: not revoked, no sandbox, not Agent-Managed. */
export const isMachine = (n: { revoked?: unknown; sandbox?: unknown; agent_managed?: unknown }) => n.revoked !== true && !n.sandbox && !n.agent_managed;

/** The machines a folder may be bound to, by name. */
export function machineChoices(nodes: ReadonlyArray<Record<string, unknown>>): Array<{ value: string; name: string }> {
  return nodes
    .filter(isMachine)
    .map((n) => ({ value: String(n.id ?? ""), name: String(n.name ?? "") || "Machine" }))
    .filter((c) => c.value)
    .sort((a, b) => a.name.localeCompare(b.name));
}

/** A folder's row value: "Unsupported" for one no work reads now, else its machine: "Any machine", its name, or "Unavailable machine" (a fault). */
export function folderWord(f: SentFolder, nodes: ReadonlyArray<Record<string, unknown>>): { word: string; fault: boolean } {
  return folderUnsupported(f.path) ? { word: FOLDER_WORDS.unsupported, fault: true } : machineWord(f.node, nodes);
}

/** A folder's machine alone, whatever its path. */
export function machineWord(node: string | null, nodes: ReadonlyArray<Record<string, unknown>>): { word: string; fault: boolean } {
  if (!node) return { word: FOLDER_WORDS.anyMachine, fault: false };
  const n = nodes.find((x) => x.id === node);
  return n && isMachine(n) ? { word: String(n.name ?? "") || "Machine", fault: false } : { word: FOLDER_WORDS.unavailable, fault: true };
}

/** The machine a new folder starts on: the one machine when there is only one, else any machine (""). */
export const firstMachine = (choices: ReadonlyArray<{ value: string }>) => (choices.length === 1 ? choices[0]!.value : "");

/** A path as compared, as `normal_path` in `crates/proto/src/node_files.rs` puts it: trimmed, `\` as `/`, `//`, `/./` and a trailing `/` gone (but `/` itself). */
const pathKey = (p: string) => {
  const t = p.trim().replace(/\\/g, "/");
  const lead = t.startsWith("/") ? "/" : t.startsWith("~/") ? "~/" : "";
  const rest = t
    .slice(lead.length)
    .split("/")
    .filter((part) => part && part !== ".")
    .join("/");
  return rest || lead !== "~/" ? lead + rest : "~";
};

/**
 * What is wrong with a folder as typed, before it is sent (the hub says the rest): empty, not absolute nor under `~`,
 * climbing out with `..`, or the same path on the same machine as another entry (`at`: the one being edited).
 */
export function folderFault(path: string, node: string | null, list: ReadonlyArray<SentFolder>, at: number | null): string {
  const p = path.trim();
  if (!p) return "Enter a folder.";
  if (!(p.startsWith("/") || p === "~" || p.startsWith("~/"))) return "Start with / or ~/.";
  if (p.split("/").includes("..")) return "No .. in the path.";
  if (list.some((f, i) => i !== at && pathKey(f.path) === pathKey(p) && (f.node ?? null) === (node ?? null))) return "Already in the list.";
  return "";
}

/** The list with one entry added (`at` null), replaced, or taken out (`next` null). */
export function foldersAfter(list: ReadonlyArray<SentFolder>, at: number | null, next: SentFolder | null): SentFolder[] {
  if (at === null) return next ? [...list, next] : [...list];
  return next ? list.map((f, i) => (i === at ? next : f)) : list.filter((_, i) => i !== at);
}

/** The Folders sheet's ground, taken as it opens: the list and the project's row then, and the entry it edits (null: a new one). */
export type FolderSnap = { folders: SentFolder[]; row: Record<string, unknown>; at: number | null };

/** The ground the Folders sheet opens on for entry `i` (-1: a new folder), copied so a later sync never moves it. */
export function folderSnap(row: Record<string, unknown>, folders: ReadonlyArray<SentFolder>, i: number): FolderSnap {
  return { folders: folders.map((f) => ({ ...f })), row, at: i >= 0 && i < folders.length ? i : null };
}

/**
 * The sheet's ground taken again, once the hub refused a save because the list changed elsewhere: the list and the row as
 * they are now, and where the folder it edits (`was`, by its path and machine) stands in it. Null: that folder was
 * removed there meanwhile, so there is nothing left to edit. A new folder (`was` null) is still new.
 */
export function folderResnap(row: Record<string, unknown>, folders: ReadonlyArray<SentFolder>, was: SentFolder | null): FolderSnap | null {
  if (!was) return folderSnap(row, folders, -1);
  const at = folders.findIndex((f) => pathKey(f.path) === pathKey(was.path) && (f.node ?? null) === (was.node ?? null));
  return at < 0 ? null : folderSnap(row, folders, at);
}

/** Whole folders no task may name, and the parts of a path that hold secrets: as `crates/proto/src/node_files.rs` has them. */
const BROAD = new Set(["/", "~", "~/library", "/users", "/home", "/root", "/etc", "/var", "/private", "/private/etc", "/private/var", "/system", "/library", "/usr", "/bin", "/sbin", "/opt", "/volumes", "/system/volumes", "/mnt", "/srv", "/applications"]);
const SECRET = [".ssh", ".gnupg", ".aws", ".kube", ".docker", ".config/gcloud", ".config/gh", ".config/glab-cli", ".local/share/pill", ".local/share/opencode/auth.json", ".codex/auth.json", ".claude/.credentials.json", ".gemini/oauth_creds.json", ".netrc", ".git-credentials", ".npmrc", "library/keychains", "library/application support/pill", "library/launchagents", "library/launchdaemons", ".git/hooks", ".config/systemd/user"];

/**
 * Whether a folder an older record holds is one no work reads now (a whole home or system folder, one that holds keys):
 * the hub leaves it out everywhere (`sent_folders_kept`) and lets it go with the next save, so its row says so.
 */
export function folderUnsupported(path: string): boolean {
  const p = pathKey(path).toLowerCase();
  if (!(p.startsWith("/") || p === "~" || p.startsWith("~/")) || p.split("/").includes("..")) return true;
  let parts = p.split("/").filter(Boolean);
  // A Mac's data volume by its other names (`/System/Volumes/Data/Users`, `/Volumes/<disk>/Users`).
  while (p.startsWith("/") && ((parts[0] === "system" && parts[1] === "volumes" && parts[2] === "data" && parts.length > 3) || (parts[0] === "volumes" && parts.length > 2))) parts = parts.slice(parts[0] === "system" ? 3 : 2);
  const on = p.startsWith("/") ? `/${parts.join("/")}` : p;
  if (BROAD.has(p) || BROAD.has(on)) return true;
  if (/^\/(users|home)\/[^/]+(\/library)?$/.test(on) || /^(\/private)?(\/var)?\/root\/library$/.test(on)) return true;
  if (/^(\/private)?\/etc\/(shadow|sudoers|master\.passwd)/.test(on)) return true;
  if (/^(~|\/(users|home)\/[^/]+|\/root)\/\.pill(\/|$)/.test(on)) return true;
  return SECRET.some((secret) => `/${parts.join("/")}/`.includes(`/${secret}/`));
}

/** What `project.set_sent` is sent: `next`, with the credentials and connections the row held, as held. */
export function sentWire(row: Record<string, unknown>, next: ReadonlyArray<SentFolder>): { folders: SentFolderWire[]; credentials: unknown[]; connections: unknown[] } {
  const sent = (((row.settings ?? {}) as { sent?: unknown }).sent ?? {}) as { credentials?: unknown; connections?: unknown };
  return {
    folders: next.map(folderWire),
    credentials: Array.isArray(sent.credentials) ? sent.credentials : [],
    connections: Array.isArray(sent.connections) ? sent.connections : [],
  };
}

/** A refusal of `project.set_sent`, in the folder's words where the record's are about a task's path. */
export function folderRefusal(reason: string): string {
  const r = reason.toLowerCase();
  if (r.includes("too broad")) return "Too broad. Pick a project folder.";
  if (r.includes("keys, logins") || r.includes("pill's own state")) return "Holds keys, logins or Pill's own state.";
  if (r.includes("climbs out")) return "No .. in the path.";
  if (r.includes("absolute")) return "Start with / or ~/.";
  if (r.includes("control characters")) return "No control characters.";
  if (/at most \d+ (paths|folders)/.test(r)) return "At most 32 folders.";
  if (/at most \d+ characters/.test(r)) return "At most 1024 characters.";
  if (r.includes("machine") || r.includes("node")) return "Machine not available.";
  return "";
}

/**
 * Whether a project's folder is offered on a machine's Files root: a bound folder only on its own machine; an unbound
 * one wherever the project runs (its target's machine), or on any machine when it names none.
 */
export function folderShownOn(f: SentFolder, target: string, node: string): boolean {
  if (f.node) return f.node === node;
  const on = /^(node|vm):(.+)$/.exec(target);
  return !on || on[2] === node;
}
