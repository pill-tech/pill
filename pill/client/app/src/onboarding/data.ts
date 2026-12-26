// What the setup guide shows: its steps, the five ideas of the tour and the sample workspace they play out in, the
// harnesses and connection ways Pill ships, and the prompt a person hands to an agent they already run. Pure, so the
// tests read it with no page. The tour's workspace is a sample and says so on screen; nothing in it is sent anywhere.

/** The setup guide's screens, as the address names them (`#/onboarding/<step>`). Welcome is `#/onboarding`. */
export type OnboardingStep = "welcome" | "how" | "join" | "assistant" | "harnesses" | "permissions" | "devices" | "agent" | "ready";
export const ONBOARDING_STEPS: readonly OnboardingStep[] = ["welcome", "how", "join", "assistant", "harnesses", "permissions", "devices", "agent", "ready"];

/** The steps the top bar lists, in order. The tour's welcome and its ideas are one step; the agent mode has none. */
export type NavStep = "how" | "assistant" | "harnesses" | "devices" | "ready";
export const STEPS: ReadonlyArray<{ id: NavStep; label: string }> = [
  { id: "how", label: "How it works" },
  { id: "assistant", label: "Assistant" },
  { id: "harnesses", label: "Harnesses" },
  { id: "devices", label: "Devices" },
  { id: "ready", label: "Ready" },
];

/** The five ideas of the tour. */
export const BEATS: ReadonlyArray<{ h: string; lede: string }> = [
  { h: "One hive mind", lede: "Every agent works from the same memory. Tell one, and the rest know." },
  { h: "Two calm places", lede: "Steer the work in Discussions. Anything that waits on you lands in Inbox." },
  { h: "Home and projects", lede: "Home is for quick threads with any model. A project gives Hive an outcome to reach." },
  { h: "Roles for strengths, not job titles", lede: "Each role runs on the model that does that job best. Start with two: Hive plans, Workhorse builds." },
  { h: "Plug in anything", lede: "Nothing comes pre-installed. Ask for what you need and an agent connects it." },
];
export const BEAT_COUNT = BEATS.length;

export const FACTS: readonly string[] = ["We ship on Fridays", "Prices are shown with tax", "Dana signs off on copy"];

/** The app's own dial (Settings, Approvals), in its own words. */
export const DIAL: ReadonlyArray<readonly [id: string, words: string]> = [
  ["nothing", "Accept everything"],
  ["escalated", "Ask when escalated"],
  ["commands", "Ask before commands"],
  ["everything", "Ask before everything"],
];

/** The sample asks: `lv` 0 always asks (the gates every project has); higher levels join as the dial turns up. */
export const ASKS: ReadonlyArray<{ id: string; t: string; by: string; why: string; lv: number }> = [
  { id: "ship", t: "Ship version 1.4 to the store", by: "Workhorse", why: "Can't be undone", lv: 0 },
  { id: "mail", t: "Send Dana the invoice reply", by: "Pill-E", why: "Acting outside Pill", lv: 0 },
  { id: "buy", t: "Buy the domain for $12 a year", by: "Hive", why: "Spending money", lv: 0 },
  { id: "pkg", t: "Install a package from the network", by: "Workhorse", why: "Escalated", lv: 1 },
  { id: "db", t: "Run the database migration", by: "Workhorse", why: "A command", lv: 2 },
  { id: "edit", t: "Edit the booking form", by: "Workhorse", why: "An edit", lv: 3 },
];

export interface Disc {
  t: string;
  say: ReadonlyArray<readonly [who: string, text: string]>;
  steer: string;
  back: readonly [who: string, text: string];
}
export const DISCS: Readonly<Record<string, Disc>> = {
  booking: {
    t: "Booking page",
    say: [
      ["Hive", "The plan: the form first, then the calendar, then payment."],
      ["Workhorse", "The form is in. Starting on payment."],
    ],
    steer: "Do the calendar first",
    back: ["Workhorse", "Switching to the calendar now. The form stays as it is."],
  },
  signup: {
    t: "Sign-up flow",
    say: [
      ["Hive", "Sign-up takes two steps today. One is enough."],
      ["Workhorse", "Drafting the one-step version."],
    ],
    steer: "Keep the email check",
    back: ["Workhorse", "Keeping it. The check moves to after sign-up."],
  },
};

export const HOME_THREADS: ReadonlyArray<readonly [title: string, model: string]> = [
  ["Plan the Lisbon trip", "Claude"],
  ["Summarize the lease", "GPT"],
  ["Why is the build slow", "Gemini"],
];
export const MODELS: ReadonlyArray<readonly [model: string, harness: string]> = [
  ["Claude", "Claude Code"],
  ["GPT", "Codex"],
  ["Gemini", "Antigravity"],
];
export const OUTCOMES: ReadonlyArray<readonly [lane: string, items: readonly string[]]> = [
  ["In progress", ["Ship the booking page", "Cut sign-up to one step"]],
  ["Queued", ["Weekly usage email"]],
  ["Waiting", ["Move images to the CDN"]],
  ["Closed", ["Fix the calendar sync"]],
];

/** What Hive and Workhorse may run on in the tour. */
export const RUNS_ON: ReadonlyArray<readonly [harness: string, label: string]> = [
  ["claude-code", "Claude Code"],
  ["codex", "Codex"],
  ["antigravity", "Antigravity"],
];

export interface SampleRole {
  id: string;
  name: string;
  does: string;
  /** Hive and Workhorse: there from the start, their harness chosen in the tour. */
  core?: boolean;
  hue?: number;
  /** The harness a role added later runs on, by its canonical id. */
  on?: string;
}
/**
 * The tour's roles, each on the harness that does its job best. The owner's ruling (13 Dec 2026): Computer use runs on
 * Codex, and Reviewer on Claude Code.
 */
export const ROLES: readonly SampleRole[] = [
  { id: "hive", name: "Hive", does: "Plans the work and keeps everyone in step", core: true },
  { id: "workhorse", name: "Workhorse", does: "Builds what the plan says", core: true },
  { id: "reviewer", name: "Reviewer", does: "Checks work before it reaches you", hue: 4, on: "claude-code" },
  { id: "computer-use", name: "Computer use", does: "Clicks through apps and sites", hue: 7, on: "codex" },
  { id: "creative", name: "Creative", does: "Designs screens and pictures", hue: 9, on: "antigravity" },
];

export interface Plug {
  label: string;
  icon: string;
  draft: string;
  back: string;
  row: string;
}
export const PLUGS: Readonly<Record<string, Plug>> = {
  imessage: {
    label: "iMessage",
    icon: "i-bubble",
    draft: "Connect iMessage so Pill-E can reach me there. Ask me before it sends anything.",
    back: "Connecting iMessage. Pill-E will ask before it sends anything.",
    row: "Pill-E can reach you there",
  },
  github: {
    label: "GitHub",
    icon: "i-code",
    draft: "Connect GitHub for the Harbor project. Read access first; ask me before opening pull requests.",
    back: "Connecting GitHub with read access. I will ask before opening a pull request.",
    row: "Read access, for Harbor",
  },
  sandbox: {
    label: "A sandbox",
    icon: "i-box",
    draft: "Set up a sandbox for heavy builds and tests, so they stay off this machine.",
    back: "Setting up a sandbox. Heavy builds and tests will run there.",
    row: "For heavy builds and tests",
  },
};

/**
 * The harnesses Pill ships, by their canonical ids (`harness.add`'s names). `account`: the subscription its sign-in
 * signs in with, once at the hub; none for one that runs on an API provider alone (Pi).
 */
export interface ShippedHarness {
  id: string;
  label: string;
  model: string;
  account?: string;
}
export const HARNESSES: readonly ShippedHarness[] = [
  { id: "claude-code", label: "Claude Code", model: "Claude", account: "Claude" },
  { id: "codex", label: "Codex", model: "GPT", account: "ChatGPT" },
  { id: "antigravity", label: "Antigravity", model: "Gemini", account: "Google" },
  { id: "opencode", label: "OpenCode", model: "OpenCode", account: "OpenCode" },
  { id: "pi", label: "Pi", model: "Pi" },
  { id: "muse", label: "Muse Code", model: "Muse", account: "Meta" },
];
export const HARNESS_IDS: readonly string[] = HARNESSES.map((h) => h.id);
const squash = (s: string) => s.toLowerCase().replace(/[^a-z0-9]/g, "");
/** The shipped harness a name is, however it is written (`Claude Code`, `claude-code`, `claudecode`). */
export function shippedHarness(name: string): ShippedHarness | undefined {
  const k = squash(name);
  return HARNESSES.find((h) => squash(h.id) === k || squash(h.label) === k) ?? (k === "musecode" ? HARNESSES.find((h) => h.id === "muse") : undefined);
}

/** The shipped ways a device reaches Pill, pill.link first (the owner's ruling: the default everywhere). */
export type Way = "relay" | "tailscale" | "custom" | "local";
export const WAYS: ReadonlyArray<readonly [id: Way, label: string, sub: string]> = [
  ["relay", "pill.link", "End-to-end encrypted, from anywhere"],
  ["tailscale", "Tailscale", "Devices on your tailnet"],
  ["custom", "Address", "Your own address"],
  ["local", "Local", "This network only"],
];
export const wayLabel = (id: string): string => (WAYS.find((w) => w[0] === id) ?? WAYS[0]!)[1];

/** What the agent does, in the order it does it, each with the step a person does it at by hand. */
export const CHECKS: ReadonlyArray<{ id: "name" | "harness" | "relay" | "pair"; t: string; step: OnboardingStep }> = [
  { id: "name", t: "Name the assistant", step: "assistant" },
  { id: "harness", t: "Connect a harness", step: "harnesses" },
  { id: "relay", t: "Turn on pill.link", step: "devices" },
  { id: "pair", t: "Pair your phone", step: "devices" },
];

/** A name as it may stand inside the prompt's single-quoted JSON: no quote, backslash, backtick or line break. */
export function promptName(name: string): string {
  const n = name.replace(/['"`\\\r\n\t]/g, "").trim().slice(0, 40);
  return n || "Pill-E";
}

/** A word as a POSIX shell reads it back unchanged: bare when it is plain, else single-quoted (`'` as `'\''`). */
export function shQuote(word: string): string {
  return /^[A-Za-z0-9._\/:=@%+,-]+$/.test(word) ? word : `'${word.replace(/'/g, "'\\''")}'`;
}

/** How a shell on the hub's machine reaches it: the CLI it runs as and its folder (`hub.status`'s `cli`), when known. */
export interface HubCli {
  bin?: string | null;
  data?: string | null;
}

/** The command line every step runs: `<pill-hub> --data <folder>`, quoted for a shell; bare `pill-hub` until known. */
export function hubCommand(cli: HubCli | null | undefined): string {
  const bin = cli?.bin ? shQuote(cli.bin) : "pill-hub";
  return cli?.data ? `${bin} --data ${shQuote(cli.data)}` : bin;
}

/**
 * The prompt a person pastes into an agent they already run (Claude Code, Codex, Cursor) on the hub's machine. Every
 * command in it is one `pill-hub` ships today (`read <read>`, `cmd <command> '<json>'`), with the hub's own folder
 * (`--data`), so it runs as written in a shell that was never told where the hub keeps its data.
 */
export function agentPrompt(name: string, cli?: HubCli | null): string {
  const hub = hubCommand(cli);
  const args = (o: Record<string, unknown>) => `'${JSON.stringify(o)}'`;
  // What the hub could not say is left to the agent to find: its own `pill-hub` (when it is not on the PATH), its folder.
  const hint = cli?.bin
    ? cli?.data
      ? []
      : ["Find the Pill hub's data folder, and add `--data <folder>` to each command."]
    : cli?.data
      ? ["If `pill-hub` is not on the PATH, find the Pill hub's own `pill-hub` and run it in its place."]
      : ["If `pill-hub` is not on the PATH, find the Pill hub's own `pill-hub` and its data folder, and add `--data <folder>` to each command."];
  return [
    "Set up Pill on this machine for me. Pill is running here; every command below talks to it.",
    ...hint,
    "",
    `1. See what is set up already: \`${hub} read hub.status\``,
    `2. Name my assistant: \`${hub} cmd workspace.name_assistant ${args({ name: promptName(name) })}\``,
    `3. Find the harnesses on this machine: \`${hub} read memory.detect\``,
    `   Add each one listed with "installed": true, skipping any marked "usage_only": \`${hub} cmd harness.add ${args({ name: "<harness>", version: "latest" })}\``,
    "   Ask me how each one should run: on pill-router, on an account I am signed in to, or on an API provider. Do not create API keys.",
    `   For pill-router, connect it once (it listens on http://127.0.0.1:8317 when it runs here): \`${hub} cmd pill_router.connect ${args({ url: "<url>" })}\``,
    `   Then put each harness on it: \`${hub} cmd harness.set_auth ${args({ harness: "<harness>", mode: "pill_router" })}\``,
    "   If one needs me to sign in or give a key, tell me and wait.",
    "4. Ask me before anything that costs money or changes settings outside Pill.",
    "",
    "When you are done, tell me what you set up and what you skipped.",
  ].join("\n");
}
