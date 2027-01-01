// The review hub's package checked without Docker or Cloudflare: its settings, the Worker's pure parts
// (src/proxy.ts, run here under Node's own type stripping), and what the Dockerfile and wrangler.toml must say
// for it to be a review hub of made-up data and nothing more.
//
//   node --test test/*.test.mjs

import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { HUB_CLIENTS, hubEnv, REVIEW_SETTINGS, reviewUrl, tokenOk, withoutPill } from "../hub/settings.mjs";
import { clientOf, closeCode, containerEnv, DEFAULT_SLEEP_MINUTES, HUB_PORT, hubUrl, isWebSocketUpgrade, Knocks, LINES_PER_MINUTE, MOST_SLEEP_MINUTES, openFeed, sleepAfterMs, UPGRADE_RETRIES, upstreamUrl } from "../src/proxy.ts";

const here = dirname(fileURLToPath(import.meta.url));
const read = (name) => readFileSync(join(here, "..", name), "utf8");
const TOKEN = "pd_0123456789abcdef0123456789abcdef0123";

test("a reviewer link's token is the hub's own shape", () => {
  assert.ok(tokenOk(TOKEN));
  for (const bad of ["", "pd_short", "pj_0123456789abcdef0123456789abcdef", `pd_${"a".repeat(129)}`, "pd_0123456789abcdef0123456789abcde!", " " + TOKEN]) assert.ok(!tokenOk(bad), bad);
  assert.deepEqual(REVIEW_SETTINGS, ["PILL_HUB_REVIEW_TOKEN", "PILL_HUB_REVIEW_MEMBER", "PILL_HUB_REVIEW_DAYS", "PILL_HUB_REVIEW_MAX_USES"], "as crates/hub/src/config.rs names them");
  const config = readFileSync(join(here, "../../../crates/hub/src/config.rs"), "utf8");
  for (const name of REVIEW_SETTINGS) assert.ok(config.includes(`"${name}"`), `${name} is the hub's`);
});

test("the hub's settings: review mode only when asked, the token never among them", () => {
  const seed = hubEnv({ PILL_HUB_REVIEW_TOKEN: TOKEN, PILL_HUB_REVIEW_DAYS: "90" }, { review: false });
  assert.equal(seed.PILL_HUB_REVIEW_MODE, undefined, "the seed is no review hub");
  assert.equal(seed.PILL_HUB_REVIEW_DAYS, undefined);
  assert.deepEqual([seed.PILL_HUB_TAILSCALE_URL, seed.PILL_HUB_LAN_URL, seed.PILL_HUB_RELEASE_CHECK_MS, seed.PILL_KEYCHAIN], ["off", "off", "0", "0"]);
  const review = hubEnv({ PILL_HUB_REVIEW_TOKEN: TOKEN, PILL_HUB_REVIEW_DAYS: " 90 ", PILL_HUB_REVIEW_MAX_USES: "500", PILL_HUB_REVIEW_MEMBER: "App Review" }, { review: true });
  assert.equal(review.PILL_HUB_REVIEW_MODE, "1");
  assert.deepEqual([review.PILL_HUB_REVIEW_DAYS, review.PILL_HUB_REVIEW_MAX_USES, review.PILL_HUB_REVIEW_MEMBER], ["90", "500", "App Review"]);
  assert.ok(!JSON.stringify(review).includes(TOKEN), "the token goes by file alone");
  for (const k of Object.keys(review)) assert.ok(k.startsWith("PILL_HUB_") || k === "PILL_KEYCHAIN", k);
  for (const [name, bad] of [["PILL_HUB_REVIEW_DAYS", "0"], ["PILL_HUB_REVIEW_DAYS", "91"], ["PILL_HUB_REVIEW_MAX_USES", "501"], ["PILL_HUB_REVIEW_MAX_USES", "ten"], ["PILL_HUB_REVIEW_MEMBER", "x".repeat(81)]]) {
    assert.throws(() => hubEnv({ [name]: bad }, { review: true }), new RegExp(name), `${name}=${bad}`);
  }
  assert.equal(HUB_CLIENTS, `0.0.0.0:${HUB_PORT}`, "the Worker's port is the hub's");
  assert.deepEqual(withoutPill({ PATH: "/bin", PILL_HUB_REVIEW_TOKEN: TOKEN, PILL_X: "1" }), { PATH: "/bin" });
});

test("the hub's address is https and nothing after its host", () => {
  assert.equal(reviewUrl({}), null);
  assert.equal(reviewUrl({ REVIEW_HUB_URL: "https://review-hub.example/" }), "https://review-hub.example");
  for (const bad of ["http://review-hub.example", "https://review-hub.example/x", "https://u:p@review-hub.example", "https://review-hub.example/?a=1", "not a url"]) {
    assert.throws(() => reviewUrl({ REVIEW_HUB_URL: bad }), /REVIEW_HUB_URL/, bad);
  }
});

test("the Worker passes the container what is set, and starts nothing until the hub's address is named", () => {
  assert.deepEqual(containerEnv({ REVIEW_HUB_URL: "https://review-hub.example/", PILL_HUB_REVIEW_TOKEN: ` ${TOKEN} `, PILL_HUB_REVIEW_DAYS: "", SLEEP_AFTER_MINUTES: "30" }), {
    PILL_HUB_REVIEW_TOKEN: TOKEN,
    REVIEW_HUB_URL: "https://review-hub.example",
  });
  // Fail closed: no address, or one that is no bare https origin, and nothing is started (never the request's own).
  for (const bad of [undefined, "", "http://review-hub.example", "https://review-hub.example/x", "https://u:p@review-hub.example", "not a url"]) {
    assert.equal(containerEnv({ REVIEW_HUB_URL: bad, PILL_HUB_REVIEW_TOKEN: TOKEN }), null, String(bad));
    assert.equal(hubUrl({ REVIEW_HUB_URL: bad }), null, String(bad));
  }
  assert.equal(clientOf(new Headers({ "CF-Connecting-IP": " 203.0.113.7 " })), "203.0.113.7");
  assert.equal(clientOf(new Headers({})), "unknown");
  assert.equal(upstreamUrl("https://review-hub.example/assets/a.js?v=1#x"), "http://review-hub/assets/a.js?v=1");
  assert.ok(isWebSocketUpgrade(new Headers({ Upgrade: "WebSocket" })));
  assert.ok(!isWebSocketUpgrade(new Headers({})));
  assert.equal(sleepAfterMs(undefined), DEFAULT_SLEEP_MINUTES * 60_000);
  assert.equal(sleepAfterMs("120"), 120 * 60_000);
  assert.equal(MOST_SLEEP_MINUTES, 360, "Cloudflare's six hours");
  assert.equal(sleepAfterMs("360"), 360 * 60_000);
  for (const bad of ["4", "361", "10080", "1.5", "x", ""]) assert.equal(sleepAfterMs(bad), DEFAULT_SLEEP_MINUTES * 60_000, bad);
  assert.deepEqual([1000, 1005, 1006, 1011, 3000, 4999, 5000, undefined].map(closeCode), [1000, 1000, 1000, 1000, 3000, 4999, 1000, 1000]);
});

test("each address may open its own few feed lines a minute, never everyone's", () => {
  const knocks = new Knocks(3, 60_000, 4);
  for (let i = 0; i < 3; i++) assert.ok(knocks.allow("203.0.113.7", 1_000 + i));
  assert.ok(!knocks.allow("203.0.113.7", 2_000), "past its bound");
  assert.ok(knocks.allow("198.51.100.9", 2_000), "another address is not held by the first");
  assert.ok(knocks.allow("203.0.113.7", 61_001), "a new window");
  // Bounded: many addresses at once never grow it past `most`, and every new one is still let in.
  for (let i = 0; i < 20; i++) assert.ok(knocks.allow(`192.0.2.${i}`, 70_000));
  assert.equal(LINES_PER_MINUTE, 20);
});

test("the feed is dialled anew while the hub refuses a reused connection with 426, and no more", async () => {
  // Stand-in responses: Node's own Response will not hold a 101, nor a WebSocket.
  const answer = (status, webSocket) => {
    const r = { status, webSocket, cancelled: 0 };
    r.body = { cancel: async () => void (r.cancelled += 1) };
    return r;
  };
  const dialler = (statuses) => {
    const made = [];
    const dial = async () => {
      const status = statuses[Math.min(made.length, statuses.length - 1)];
      const r = answer(status, status === 101 ? { accept() {} } : null);
      made.push(r);
      return r;
    };
    return { dial, made };
  };
  assert.equal(UPGRADE_RETRIES, 10);

  // Refused twice, then upgraded: three dials, the refusals' bodies let go, the upgrade's left as it is.
  let { dial, made } = dialler([426, 426, 101]);
  let got = await openFeed(dial);
  assert.equal(made.length, 3);
  assert.equal(got, made[2]);
  assert.ok(got.webSocket);
  assert.deepEqual(made.map((r) => r.cancelled), [1, 1, 0]);

  // An upgrade, or any other answer, at the first dial: passed back at once, nothing cancelled.
  for (const status of [101, 200, 404, 429, 503]) {
    ({ dial, made } = dialler([status]));
    got = await openFeed(dial);
    assert.equal(made.length, 1, String(status));
    assert.equal(got, made[0]);
    assert.equal(got.cancelled, 0, String(status));
  }

  // Refused every time: the first dial and UPGRADE_RETRIES more, then the last 426 as it is (its body kept).
  ({ dial, made } = dialler([426]));
  got = await openFeed(dial);
  assert.equal(made.length, 1 + UPGRADE_RETRIES);
  assert.equal(got.status, 426);
  assert.equal(got, made.at(-1));
  assert.deepEqual(made.map((r) => r.cancelled), [...Array(UPGRADE_RETRIES).fill(1), 0]);

  // A bound of its own, and none at all.
  ({ dial, made } = dialler([426]));
  assert.equal((await openFeed(dial, 2)).status, 426);
  assert.equal(made.length, 3);
  ({ dial, made } = dialler([426]));
  assert.equal((await openFeed(dial, 0)).status, 426);
  assert.equal(made.length, 1);

  // A 426 that carries a WebSocket is an upgrade, never retried; a body with nothing to cancel, or whose cancel
  // fails, does not stop the next dial.
  ({ dial, made } = dialler([426]));
  const odd = answer(426, { accept() {} });
  assert.equal(await openFeed(async () => (made.push(odd), odd)), odd);
  assert.equal(made.length, 1);
  const bare = [{ status: 426, webSocket: null, body: null }, { status: 426, webSocket: null, body: { cancel: async () => { throw new Error("gone"); } } }, answer(101, { accept() {} })];
  let n = 0;
  assert.equal(await openFeed(async () => bare[n++]), bare[2]);
  assert.equal(n, 3);
});

test("the Dockerfile builds a review hub of made-up data for linux/amd64, with no token in it", () => {
  const dockerfile = read("Dockerfile");
  const froms = dockerfile.split("\n").filter((l) => /^FROM /.test(l));
  assert.ok(froms.length >= 5, froms.join("\n"));
  for (const from of froms.filter((l) => !/^FROM base /.test(l))) assert.match(from, /--platform=linux\/amd64/, from);
  assert.match(dockerfile, /node \/opt\/review-hub\/seed\.mjs/, "seeded at build");
  assert.match(dockerfile, /ENV PILL_HUB_REVIEW_MODE=1/);
  assert.match(dockerfile, /^USER node$/m, "not root");
  assert.match(dockerfile, /^RUN chmod -R a\+rX \/opt\/pill \/opt\/review-hub$/m, "what node runs is readable by it");
  assert.ok(dockerfile.indexOf("RUN chmod -R a+rX") < dockerfile.indexOf("FROM base AS seed"), "set in the base both stages share");
  assert.match(dockerfile, /^EXPOSE 8080$/m);
  assert.doesNotMatch(dockerfile, /(ARG|ENV)\s+PILL_HUB_REVIEW_TOKEN/, "the token is never built in");
  assert.match(dockerfile, /cargo build --profile "\$CARGO_PROFILE" --locked -p pill-hub --bin pill-hub -p pill-sync --example stand_in_node/);
  assert.match(dockerfile, /^ARG CARGO_PROFILE=release$/m, "the image deployed is a release build");
  const ignore = read("Dockerfile.dockerignore");
  for (const line of ["**/target", "**/node_modules", ".git"]) assert.ok(ignore.split("\n").includes(line), line);
  // What .gitignore keeps out of the repository for the review hub stays out of the image's build context too.
  const gitignore = readFileSync(join(here, "../../../.gitignore"), "utf8").split("\n").filter((l) => l.startsWith("deploy/review-hub/"));
  for (const line of ["deploy/review-hub/.dev.vars", "deploy/review-hub/review-link.png"]) assert.ok(gitignore.includes(line), `.gitignore names ${line}`);
  for (const line of gitignore.map((l) => l.replace(/\/$/, ""))) assert.ok(ignore.split("\n").includes(line), `Dockerfile.dockerignore names ${line}`);
  // The reviewer link's QR is written beside pair-link.mjs, where both name it, never where it is run from.
  assert.match(read("pair-link.mjs"), /new URL\("review-link\.png", import\.meta\.url\)/);
});

test("the demo's script and every module it loads, from wherever, are in the image", () => {
  const pill = join(here, "../../..");
  const dockerfile = read("Dockerfile");
  const script = /PILL_REVIEW_RUN=\/opt\/pill\/(\S+)/.exec(dockerfile)[1];
  /** Each module the script loads, itself among them, by its path from pill/: what it imports, at once or later on. */
  const loaded = new Set();
  const follow = (path) => {
    if (loaded.has(path)) return;
    loaded.add(path);
    const text = readFileSync(join(pill, path), "utf8");
    for (const at of [/^(?:import|export)\b[^;'"]*?\bfrom\s*["'](\.[^"']+)["']/gm, /^import\s*["'](\.[^"']+)["']/gm, /\bimport\(\s*["'](\.[^"']+)["']/g]) {
      for (const [, to] of text.matchAll(at)) follow(join(dirname(path), to));
    }
  };
  follow(script);
  for (const path of ["client/app/demo/seed.mjs", "client/app/demo/rich.mjs", "client/app/demo/hubEvents.mjs"]) assert.ok(loaded.has(path), `${path} is followed`);
  /** Those `text`, a Dockerfile, does not copy from the context to where the script finds them (/opt/pill is pill/). */
  const missing = (text) => {
    const copied = [...text.matchAll(/^COPY (?!--)(\S+) (\S+)$/gm)].filter(([, from, to]) => from === to).map(([, from]) => from);
    return [...loaded].filter((path) => !copied.some((c) => path === c || path.startsWith(`${c}/`)));
  };
  assert.deepEqual(missing(dockerfile), []);
  assert.ok(missing(dockerfile.replace("COPY client/app/demo client/app/demo\n", "")).includes(script), "a folder left out is noticed");
  for (const path of loaded) assert.ok(existsSync(join(pill, path)), path);
});

test("wrangler.toml runs one container behind one Durable Object, with no secret in it", () => {
  const toml = read("wrangler.toml");
  assert.match(toml, /^main = "src\/index\.ts"$/m);
  assert.match(toml, /\[\[containers\]\]\nclass_name = "ReviewHub"/);
  assert.match(toml, /^image = "\.\/Dockerfile"$/m);
  assert.match(toml, /^image_build_context = "\.\.\/\.\."$/m);
  assert.match(toml, /^max_instances = 1$/m);
  assert.match(toml, /\[\[durable_objects\.bindings\]\]\nname = "REVIEW_HUB"\nclass_name = "ReviewHub"/);
  assert.match(toml, /new_sqlite_classes = \["ReviewHub"\]/);
  assert.doesNotMatch(toml, /^PILL_HUB_REVIEW_TOKEN\s*=/m, "the token is a secret");
  assert.doesNotMatch(toml, /^\s*routes\s*=/m, "no route until the owner deploys it");
  const index = read("src/index.ts");
  assert.match(index, /enableInternet: false/, "the container reaches nothing outside");
  assert.match(index, /idFromName\("review-hub"\)/);
  for (const call of ["container.start(", ".monitor()", ".getTcpPort(HUB_PORT)", ".destroy()", "setInactivityTimeout(sleepAfterMs", "blockConcurrencyWhile", "this.knocks.allow(clientOf(request.headers)"]) assert.ok(index.includes(call), call);
  // The feed is dialled through openFeed, each dial a request of its own; plain HTTP is passed as it is.
  assert.match(index, /await openFeed\(\(\) => container\.getTcpPort\(HUB_PORT\)\.fetch\(url, new Request\(url, \{ method: request\.method, headers: request\.headers \}\)\)\)/);
  assert.equal(index.split("setInactivityTimeout(").length - 1, 2, "told at start, and again around a running container");
  assert.match(toml, /SLEEP_AFTER_MINUTES = "30"/);
  const pkg = JSON.parse(read("package.json"));
  for (const [name, version] of Object.entries(pkg.devDependencies)) assert.match(version, /^\d+\.\d+\.\d+$/, `${name} is pinned exactly`);
});

test("the container moves the token out of every program's environment before the hub starts", () => {
  const serve = read("hub/serve.mjs");
  assert.match(serve, /PILL_DEMO_CONTAINER: "1"/, "run.mjs in its container mode: no owner device, no page of its own");
  const run = readFileSync(join(here, "../../../client/app/demo/run.mjs"), "utf8");
  assert.match(run, /if \(!CONTAINER && !existsSync\(devFile\)\)/, "no device.json in a container");
  assert.match(run, /if \(CONTAINER\) console\.log\("container: ready"\);\nelse server\.listen/, "no page server in a container");
  assert.match(run, /PILL_HUB_DEMO_SEATS: CONTAINER \? "0" : "1"/, "no demo seats in a container");
  const moved = serve.indexOf("delete process.env.PILL_HUB_REVIEW_TOKEN");
  assert.ok(moved > 0 && moved < serve.indexOf("spawn(process.execPath"), "deleted before the demo starts");
  assert.match(serve, /mode: 0o600/);
  assert.match(serve, /withoutPill\(process\.env\)/);
  const seed = read("hub/seed.mjs");
  assert.match(seed, /review: false/, "the seed is never a review hub");
  assert.match(seed, /device\.revoke/, "no owner's device token kept in the image");
});

test("pair-link hands qrencode the link on stdin, never in argv, and writes review-link.png 0600", (t) => {
  // A copy of pair-link.mjs (and the settings it reads) in a folder of its own, so the PNG it writes beside itself
  // lands there; a stand-in qrencode on PATH that logs its arguments and stdin; and fetch answering /pill.json.
  const dir = mkdtempSync(join(tmpdir(), "pair-link-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  mkdirSync(join(dir, "hub"));
  mkdirSync(join(dir, "bin"));
  copyFileSync(join(here, "..", "pair-link.mjs"), join(dir, "pair-link.mjs"));
  copyFileSync(join(here, "..", "hub/settings.mjs"), join(dir, "hub/settings.mjs"));
  const qrencode = join(dir, "bin", "qrencode");
  writeFileSync(
    qrencode,
    `#!/bin/sh\nprintf '%s\\n' "$*" >> "${dir}/argv.log"\ncat >> "${dir}/stdin.log"\nprintf '\\n' >> "${dir}/stdin.log"\ncase "$*" in *"-o -"*) printf 'PNGDATA' ;; *) printf 'QR\\n' ;; esac\n`,
  );
  chmodSync(qrencode, 0o755);
  const stub = join(dir, "fetch-stub.mjs");
  writeFileSync(stub, `globalThis.fetch = async () => new Response(JSON.stringify({ hub_key: "hpk_stub" }), { headers: { "content-type": "application/json" } });\n`);
  // A PNG an earlier run left readable by others is made anew, its owner's alone.
  const png = join(dir, "review-link.png");
  writeFileSync(png, "OLD");
  chmodSync(png, 0o644);

  const run = spawnSync(process.execPath, ["--import", stub, join(dir, "pair-link.mjs"), "https://review.example"], {
    env: { ...process.env, PATH: `${join(dir, "bin")}:${process.env.PATH}`, PILL_HUB_REVIEW_TOKEN: TOKEN },
    encoding: "utf8",
  });
  assert.equal(run.status, 0, run.stderr);
  const link = `https://review.example/#k=hpk_stub&t=${TOKEN}`;
  assert.equal(run.stdout.split("\n")[0], link);
  const argv = readFileSync(join(dir, "argv.log"), "utf8").trim().split("\n");
  assert.deepEqual(argv, ["-t ANSIUTF8", "-o - -s 10"], "qrencode ran twice, the link in neither's arguments");
  assert.ok(!argv.join("\n").includes(TOKEN), "the token is never in qrencode's argv");
  assert.deepEqual(readFileSync(join(dir, "stdin.log"), "utf8").trim().split("\n"), [link, link], "the link went on stdin");
  assert.equal(readFileSync(png, "utf8"), "PNGDATA");
  assert.equal(statSync(png).mode & 0o777, 0o600, "review-link.png is its owner's alone");
});
