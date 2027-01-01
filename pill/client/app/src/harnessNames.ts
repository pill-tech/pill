// What each harness is called on screen: one table, read by every screen that names one. Found however it is written
// (`claude-code`, `Claude Code`, `Codex`, `Muse Code`): a row, an older hub or a machine may still say it as it was
// called before. Never sent to the hub, whose ids stay as they are (`harnessId`).

const NAMES: Readonly<Record<string, string>> = {
  claudecode: "Claude",
  claude: "Claude",
  codex: "ChatGPT",
  codexcli: "ChatGPT",
  chatgpt: "ChatGPT",
  codexsecurity: "Codex Security",
  opencode: "OpenCode",
  antigravity: "Antigravity",
  pi: "Pi",
  muse: "Muse",
  musecode: "Muse",
  // Retired: kept so past threads and usage still show its name.
  acpgemini: "Gemini CLI",
  geminicli: "Gemini CLI",
};

/** A harness's name as a person reads it, or undefined for one this client does not know: each screen says its own. */
export function knownHarnessName(name: string): string | undefined {
  const k = name.toLowerCase().replace(/[^a-z0-9]/g, "");
  return Object.hasOwn(NAMES, k) ? NAMES[k] : undefined;
}

/** A harness's name as a person reads it; one this client does not know, as it is named. */
export const harnessName = (h: string) => knownHarnessName(h) ?? h;
