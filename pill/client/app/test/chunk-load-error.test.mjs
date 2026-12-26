// What a failed `import()` says when a chunk did not come (a deploy replaced it: the page reloads, or offers to), told
// from a chunk that came and threw (`src/shell/chunkLoadError.ts`). Each engine's own words, as Chromium, WebKit
// (Safari, the iOS, iPadOS and Mac apps' WKWebView, Linux's WebKitGTK) and Firefox give them for a real import.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const { isChunkLoadError } = await load("shell/chunkLoadError");
const URL_ = "https://app.pill.link/assets/Files-Bq3xkZ1a.js";

const GONE = [
  ["Vite: a chunk's stylesheet", new Error("Unable to preload CSS for /assets/Files-DkP2mQ.css")],
  ["Chromium: gone, refused, offline or a page instead", new TypeError(`Failed to fetch dynamically imported module: ${URL_}`)],
  ["Chromium: a module script", new TypeError("Failed to load module script: Expected a JavaScript-or-Wasm module script but the server responded with a MIME type of \"text/html\".")],
  ["WebKit: gone, refused or offline", new TypeError("Importing a module script failed.")],
  ["WebKit: a page instead", new TypeError(`'text/html' is not a valid JavaScript MIME type for module script '${URL_}'.`)],
  ["an older WebKit: a page instead", new TypeError("'text/html' is not a valid JavaScript MIME type.")],
  ["WebKit: the network", new TypeError("Load failed")],
  ["Firefox", new TypeError(`error loading dynamically imported module: ${URL_}`)],
  ["a bundler's chunk", new Error("Loading chunk 12 failed.")],
  ["a bundler's stylesheet", new Error("Loading CSS chunk 12 failed.")],
  ["Chromium and WebKit: a page sent as JavaScript", new SyntaxError("Unexpected token '<'")],
  ["Firefox: a page sent as JavaScript", new SyntaxError("expected expression, got '<'")],
];

const THREW = [
  ["WebKit: the frozen prototype", new TypeError("Attempted to assign to readonly property.")],
  ["Chromium: the frozen prototype", new TypeError("Cannot assign to read only property 'constructor' of object '#<Object>'")],
  ["Firefox: the frozen prototype", new TypeError('"constructor" is read-only')],
  ["Chromium: a property of undefined", new TypeError("Cannot read properties of undefined (reading 'x')")],
  ["WebKit: a property of undefined", new TypeError("undefined is not an object (evaluating 'a.x')")],
  ["WebKit: a property of null", new TypeError("null is not an object (evaluating 'a.x')")],
  ["Firefox: a property of undefined", new TypeError("can't access property \"x\" of undefined")],
  ["not a function", new TypeError("o.x is not a function")],
  ["ReferenceError", new ReferenceError("nope is not defined")],
  ["RangeError", new RangeError("Maximum call stack size exceeded")],
  ["URIError", new URIError("URI malformed")],
  ["EvalError", new EvalError("Refused to evaluate a string as JavaScript")],
  ["a chunk's own syntax", new SyntaxError("Unexpected token ';'")],
  ["an export that is not there", new SyntaxError("The requested module './ok.js' does not provide an export named 'zz'")],
  ["JSON.parse of a page, Chromium", new SyntaxError("Unexpected token '<', \"<!doctype \"... is not valid JSON")],
  ["JSON.parse of a page, WebKit", new SyntaxError("JSON Parse error: Unrecognized token '<'")],
  ["an export that is not there, WebKit", new SyntaxError("Importing binding name 'zz' is not found.")],
  ["fetch in the module, Firefox", new TypeError("NetworkError when attempting to fetch resource.")],
  ["fetch in the module, Chromium", new TypeError("Failed to fetch")],
  ["an error that quotes one", new Error(`Boot: Failed to fetch dynamically imported module: ${URL_}`)],
  ["no words", new Error("")],
];

test("a chunk or stylesheet that did not come", () => {
  for (const [what, e] of GONE) assert.equal(isChunkLoadError(e), true, what);
});

test("a chunk that came and threw", () => {
  for (const [what, e] of THREW) assert.equal(isChunkLoadError(e), false, what);
});

test("the words decide, never the stack: a module's own error whose stack names chunks is still its own", () => {
  const e = new TypeError("Attempted to assign to readonly property.");
  e.stack = `zed@${URL_}:2:8113\nmodule code@${URL_}:2:9120\nFailed to fetch dynamically imported module: ${URL_}`;
  assert.equal(isChunkLoadError(e), false);
  const gone = new TypeError("Importing a module script failed.");
  gone.stack = "";
  assert.equal(isChunkLoadError(gone), true);
});

test("what is no Error says nothing", () => {
  for (const v of [null, undefined, "", "Failed to fetch dynamically imported module", 0, true, {}, [], { name: "TypeError", message: "Importing a module script failed." }]) assert.equal(isChunkLoadError(v), false, String(v));
});
