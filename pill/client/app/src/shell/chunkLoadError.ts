// Whether what an `import()` failed with is a file that did not come, rather than code that came and threw. Vite sends
// `vite:preloadError` for both, and only the first is a page older than its host (main.tsx): a chunk that throws as it
// is evaluated throws the same after a reload, so it is no update.
//
// No engine gives the two apart but in words (both are a `TypeError`), so what counts is named here, each engine's own
// message whole, and anything else is the code's. `test/chunk-load-error.test.mjs` holds both lists.

const NOT_LOADED: readonly RegExp[] = [
  // Vite's preload of a chunk's stylesheet.
  /^Unable to preload CSS for /,
  // Chromium: gone, refused, offline, or answered with a page (a static host's fallback).
  /^Failed to fetch dynamically imported module\b/,
  /^Failed to load module script\b/,
  // WebKit: the same, but a page answered instead is said by its type (`'text/html' is not a valid JavaScript MIME type
  // for module script '…'.`).
  /^Importing a module script failed\b/,
  /^'[^']*' is not a valid JavaScript MIME type\b/,
  /^Load failed$/,
  // Firefox: all of them.
  /^error loading dynamically imported module\b/,
  // A bundler's own loader.
  /^Loading (?:CSS )?chunk .+ failed\b/,
];

/**
 * A page sent as JavaScript by a host that types every file by its name: its first `<` is where parsing stops. The whole
 * message, so `JSON.parse` of a page (`Unexpected token '<', "<!doctype "... is not valid JSON`) is not read as one. Any
 * other `SyntaxError` is the chunk's own.
 */
const PAGE_AS_SCRIPT = /^(?:Unexpected token '<'|expected expression, got '<')$/;

/** Whether `payload` (a `vite:preloadError`'s) says a chunk or its stylesheet did not load. */
export function isChunkLoadError(payload: unknown): boolean {
  if (!(payload instanceof Error)) return false;
  const said = payload.message;
  if (payload.name === "SyntaxError") return PAGE_AS_SCRIPT.test(said);
  return (payload.name === "TypeError" || payload.name === "Error") && NOT_LOADED.some((m) => m.test(said));
}
