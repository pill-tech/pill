// A review build's desktop shell (`VITE_PILL_REVIEW=on`; no other build has one): `?shell=local|connected|choosing`,
// with `:unused` for a Pill never used here and `:locked` for a key store that does not open, stands one in for a page
// in a browser, so every state a shell would open the window in can be looked at. What it is asked to do it does as the
// real one: answers, then opens the page again in the mode that comes of it. Read before anything asks which platform
// this is, so it imports nothing.

type Mode = "local" | "connected" | "choosing";

if ((import.meta.env as Record<string, unknown> | undefined)?.VITE_PILL_REVIEW === "on" && typeof location !== "undefined") {
  const asked = new URLSearchParams(location.search).get("shell");
  const g = globalThis as { __PILL_DESKTOP__?: unknown };
  if (asked && !g.__PILL_DESKTOP__) {
    const [mode, ...more] = asked.split(":") as [Mode, ...string[]];
    const local = more.includes("unused") ? "unused" : "used";
    const to = (next: string, ms: number) =>
      new Promise<{ ok: true }>((done) =>
        setTimeout(() => {
          done({ ok: true });
          const at = new URL(location.href);
          at.searchParams.set("shell", next);
          at.hash = "";
          location.href = at.href;
        }, ms),
      );
    const no = (why: string) => new Promise((done) => setTimeout(() => done({ ok: false, why }), 700));
    const workspace = Object.freeze({
      version: 1,
      mode,
      computer: "Maya's MacBook",
      local,
      name: mode === "connected" ? "Studio Mac" : null,
      entry: mode === "connected" ? Object.freeze({ url: "https://pill.link/pair/sample" }) : null,
      fault: more.includes("locked") ? "key_store" : null,
      connect: () => (more.includes("unsaved") ? no("key_store") : to("connected", 300)),
      disconnect: () => to(`choosing${local === "unused" ? ":unused" : ""}`, 300),
      useThisComputer: () => (more.includes("fails") ? no("start") : to("local", more.includes("slow") ? 60_000 : 1800)),
      retry: () => no("key_store"),
      rename: () => Promise.resolve(),
    });
    g.__PILL_DESKTOP__ = Object.freeze({ version: 2, workspace });
  }
}
export {};
