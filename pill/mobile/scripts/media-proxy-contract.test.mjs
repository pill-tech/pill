// The iOS media proxy's listener (`LoopbackMediaProxy.swift`), read from the file: `swift test` runs its sockets on macOS
// alone, where what breaks it on iOS works.
//
//   node --test scripts/media-proxy-contract.test.mjs      (in pill/mobile)

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { swiftCode } from "./swift-source.mjs";

const FILE = resolve(import.meta.dirname, "../ios/PillCore/Sources/PillCore/LoopbackMediaProxy.swift");

test("the media proxy listens on 127.0.0.1 alone, checks each peer, and leaves acceptLocalOnly out", () => {
  const code = swiftCode(readFileSync(FILE, "utf8"));
  assert.equal(code.match(/\bNWListener\(/g)?.length, 1, "one listener");
  assert.equal(code.match(/requiredLocalEndpoint\s*=/g)?.length, 1);
  assert.match(code, /parameters\.requiredLocalEndpoint = \.hostPort\(host: \.ipv4\(\.loopback\), port: \.any\)/);
  assert.match(code, /func adopt\(_ connection: NWConnection\) \{\s*guard Self\.isLoopback\(connection\.endpoint\) else \{\s*connection\.cancel\(\)\s*return\s*\}/, "each peer checked first");
  // With it beside the 127.0.0.1 bind, iOS drops every loopback connection unheard; macOS lets them through.
  assert.doesNotMatch(code, /acceptLocalOnly/);
});
