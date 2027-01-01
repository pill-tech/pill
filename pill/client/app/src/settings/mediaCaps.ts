// Read on the first screen (`accountsRead.ts`), so apart from `authModel.ts`, which only Settings and setup need.

/**
 * Whether the hub keeps a member's word on PDFs, audio and video: its record of settings lists `account.set_model`
 * with them in its args. An older one passes the fields over, so they are not offered there (never found out by
 * sending them).
 */
export function mediaCapsTaken(settings: readonly { commands?: unknown }[] | null | undefined): boolean {
  const commands = (settings ?? []).flatMap((s) => (Array.isArray(s.commands) ? (s.commands as { name?: unknown; args?: unknown }[]) : []));
  const args = JSON.stringify(commands.find((c) => c.name === "account.set_model")?.args ?? null);
  return ["supports_pdf", "supports_audio", "supports_video"].every((k) => args.includes(`"${k}":`));
}
