// The install scripts' supply-chain checks (spec 19, 5.2), shared by Lane 8
// and test/install.test.mjs: a fake release signed with the test keys by the
// real `pill-release`, served as a file:// mirror, installed by the real
// `pill/scripts/install.sh` (and `install.ps1` under pwsh) into a sandbox,
// and every way a release can be bad shown refused with nothing written.

import { spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { createHash } from "node:crypto";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
export const PILL_ROOT = resolve(here, "../.."); // pill/
export const INSTALL_SH = join(PILL_ROOT, "scripts/install.sh");
export const INSTALL_PS1 = join(PILL_ROOT, "scripts/install.ps1");
export const CHECK_KEYS = join(PILL_ROOT, "scripts/check-install-keys.sh");
export const BINARIES = ["pill", "pill-hub", "pill-node", "pill-gateway", "pill-watchdog", "pill-dictation-worker", "pill-shim", "pill-sendblue", "pill-linq", "pill-zoho-cliq", "pill-dropbox-sign", "pill-quickbooks", "pill-printenv", "pill-photon", "pill-whatsapp", "pill-telegram", "pill-sandbox-boat", "pill-sandbox-instabox", "pill-sandbox-daytona", "pill-sandbox-e2b", "pill-sandbox-boxd", "pill-sandbox-sprites", "pill-sandbox-modal", "pill-sandbox-blaxel", "pill-sandbox-morph"];
/** Cua Driver: a release's cua/ folder, installed to share/pill/cua/, never beside the binaries. */
export const CUA = ["cua-driver"];

/** The pill-release under test: PILL_RELEASE_BIN, beside the binaries, or pill/target/release. */
export function locateReleaseBin(env = process.env, binDir = null) {
  const candidates = [env.PILL_RELEASE_BIN, binDir && join(binDir, "pill-release"), join(PILL_ROOT, "target/release/pill-release")].filter(Boolean);
  return candidates.find((p) => existsSync(p)) ?? null;
}

/**
 * A real `pill` (crates/plugin's bin) for the case that installs it:
 * PILL_E2E_PILL_BIN, beside the binaries, or pill/target/{release,debug}.
 * With `build`, builds pill/target/debug/pill first when cargo is there
 * (`cargo build -p pill-plugin --bin pill`). Answers { bin } or { why }.
 */
export function locatePillBin(env = process.env, binDir = null, { build = false } = {}) {
  if (env.PILL_E2E_PILL_BIN) return existsSync(env.PILL_E2E_PILL_BIN) ? { bin: env.PILL_E2E_PILL_BIN } : { why: `PILL_E2E_PILL_BIN=${env.PILL_E2E_PILL_BIN} does not exist` };
  if (build) {
    const cargo = sh("cargo", ["--version"]);
    if (cargo.code !== 0) return { why: "cargo is not installed: set PILL_E2E_PILL_BIN to a built pill (cargo build -p pill-plugin --bin pill)" };
    const r = sh("cargo", ["build", "-q", "-p", "pill-plugin", "--bin", "pill"], { cwd: PILL_ROOT, timeout: 1_800_000 });
    if (r.code !== 0) throw new Error(`cargo build -p pill-plugin --bin pill: ${r.stderr.slice(-1200)}`);
    return { bin: join(PILL_ROOT, "target/debug/pill") };
  }
  const candidates = [binDir && join(binDir, "pill"), join(PILL_ROOT, "target/release/pill"), join(PILL_ROOT, "target/debug/pill")].filter(Boolean);
  const bin = candidates.find((p) => existsSync(p));
  return bin ? { bin } : { why: "no built pill: cargo build -p pill-plugin --bin pill (or set PILL_E2E_PILL_BIN)" };
}

/** The first pwsh on PATH, or null. */
export function findPwsh(env = process.env) {
  const r = spawnSync("pwsh", ["-NoProfile", "-NonInteractive", "-Command", "$PSVersionTable.PSVersion.ToString()"], { encoding: "utf8", env, timeout: 60_000 });
  return r.status === 0 ? r.stdout.trim() : null;
}

/** This machine as release artifacts name it. */
export function hostTarget() {
  const os = { linux: "linux", darwin: "macos", win32: "windows" }[process.platform] ?? process.platform;
  const arch = { x64: "x86_64", arm64: "aarch64" }[process.arch] ?? process.arch;
  return { os, arch };
}

const sha256 = (p) => createHash("sha256").update(readFileSync(p)).digest("hex");

function sh(cmd, args, opts = {}) {
  const r = spawnSync(cmd, args, { encoding: "utf8", timeout: 120_000, ...opts });
  return { code: r.status ?? (r.error ? 127 : 1), stdout: r.stdout ?? "", stderr: (r.stderr ?? "") + (r.error ? String(r.error) : "") };
}

/**
 * A mirror folder laid out as releases.pill.dev: `v<ver>/<tarball>`,
 * `v<ver>/manifest.json(.sig)`, `channels/stable.json(.sig)`.
 */
export class FakeMirror {
  constructor(root, releaseBin) {
    this.root = root;
    this.releaseBin = releaseBin;
    this.base = pathToFileURL(root).href.replace(/\/$/, "");
    mkdirSync(join(root, "channels"), { recursive: true });
    // Signed under the test keys' root, whatever root pill-release pins:
    // the cases hold on the day the YubiKeys are enrolled.
    this.testRoot = testRootFile(releaseBin, dirname(root));
  }

  /** The install script a target runs against this mirror ({@link installerFor}). */
  installer(kind) {
    this.scripts ??= {};
    this.scripts[kind] ??= installerFor(kind, this.releaseBin, dirname(this.root));
    return this.scripts[kind];
  }

  /** {@link runInstaller} with this mirror's install script. */
  install(kind, env, opts = {}) {
    return runInstaller(kind, env, { ...opts, script: this.installer(kind) });
  }

  /** Builds, sums and signs one release; `channel: true` also points the channel at it. */
  release(version, { seq, key = "primary", now, expiresDays, says = version, channel = true, bins = BINARIES, pillBin = null, cua = true, desktop = false } = {}) {
    const { os, arch } = hostTarget();
    const top = `pill-v${version}-${os}-${arch}`;
    const dist = join(this.root, `v${version}`);
    rmSync(dist, { recursive: true, force: true });
    mkdirSync(dist, { recursive: true });
    const stage = mkdtempSync(join(dirname(this.root), "stage-"));
    try {
      mkdirSync(join(stage, top, "app"), { recursive: true });
      for (const b of bins) {
        const p = join(stage, top, b);
        if (b === "pill" && pillBin) copyFileSync(pillBin, p);
        else writeFileSync(p, b === "pill" ? `#!/bin/sh\nif [ "$1" = "--version" ]; then echo "pill ${says}"; fi\n` : `#!/bin/sh\necho "${b} ${version}"\n`);
        chmodSync(p, 0o755);
      }
      writeFileSync(join(stage, top, "app", "index.html"), `<!doctype html><title>Pill ${version}</title>\n`);
      if (cua) {
        mkdirSync(join(stage, top, "cua"), { recursive: true });
        for (const b of CUA) {
          writeFileSync(join(stage, top, "cua", b), `#!/bin/sh\necho "${b} pill's ${version}"\n`);
          chmodSync(join(stage, top, "cua", b), 0o755);
        }
        writeFileSync(join(stage, top, "cua", "LICENSE-cua-driver"), "MIT License\n");
      }
      writeFileSync(join(stage, top, "LICENSE"), "MIT\n");
      const t = sh("tar", ["-czf", join(dist, `${top}.tar.gz`), "-C", stage, top]);
      if (t.code !== 0) throw new Error(`tar: ${t.stderr}`);
    } finally {
      rmSync(stage, { recursive: true, force: true });
    }
    if (desktop) {
      for (const [file, body] of Object.entries(desktopInstallers(version))) {
        writeFileSync(join(dist, file), body);
        chmodSync(join(dist, file), 0o755);
      }
    }
    const sums = sh(this.releaseBin, ["sums", "--dist", dist]);
    if (sums.code !== 0) throw new Error(`pill-release sums: ${sums.stderr}`);
    const args = ["sign", `v${version}`, "--dist", dist, "--seq", String(seq), "--test-key", key, "--no-attestation", "--base-url", this.base, "--root", this.testRoot];
    if (now !== undefined) args.push("--now", String(now));
    if (expiresDays !== undefined) args.push("--expires-days", String(expiresDays));
    const signed = sh(this.releaseBin, args);
    // A key the root does not name: pill-release writes the manifest and its
    // signature, then refuses it itself, as every verifier will.
    if (signed.code !== 0 && key === "primary") throw new Error(`pill-release sign: ${signed.stderr}`);
    if (!existsSync(join(dist, "manifest.json.sig"))) throw new Error(`pill-release sign wrote no signature: ${signed.stderr}`);
    if (channel) this.point(version);
    return { dist, tarball: join(dist, `${top}.tar.gz`), manifest: join(dist, "manifest.json"), sha256: sha256(join(dist, `${top}.tar.gz`)) };
  }

  /** Points channels/stable.json at a release. */
  point(version) {
    copyFileSync(join(this.root, `v${version}`, "manifest.json"), join(this.root, "channels", "stable.json"));
    copyFileSync(join(this.root, `v${version}`, "manifest.json.sig"), join(this.root, "channels", "stable.json.sig"));
  }

  get channelManifest() {
    return join(this.root, "channels", "stable.json");
  }
}

/**
 * Stand-ins for a release's desktop installers, named as release.yml names
 * them: the .dmg, and each Linux arch's .deb, .rpm and .AppImage (a program,
 * as one is, that has no icon to give).
 */
export function desktopInstallers(version) {
  const files = { [`Pill-v${version}-macos-universal.dmg`]: `disk image ${version}\n` };
  for (const arch of ["x86_64", "aarch64"]) {
    for (const ext of ["deb", "rpm"]) files[`Pill-v${version}-linux-${arch}.${ext}`] = `${ext} ${arch} ${version}\n`;
    files[`Pill-v${version}-linux-${arch}.AppImage`] = `#!/bin/sh\n# ${arch} ${version}\nexit 1\n`;
  }
  return files;
}

/** One machine to install on: its own HOME, PILL_HOME and install dir. */
export class Target {
  constructor(root) {
    this.root = root;
    this.home = join(root, "home");
    this.pillHome = join(root, "pill-home");
    this.installDir = join(root, "home", ".local", "bin");
    mkdirSync(this.home, { recursive: true });
  }
  env(base, extra = {}) {
    const env = {};
    for (const [k, v] of Object.entries(process.env)) if (!k.startsWith("PILL_")) env[k] = v;
    // Never asked what to install, whatever terminal the tests run on.
    return { ...env, PILL_NONINTERACTIVE: "1", HOME: this.home, XDG_DATA_HOME: join(this.home, ".local", "share"), PILL_HOME: this.pillHome, PILL_INSTALL_DIR: this.installDir, PILL_BASE_URL: base, ...extra };
  }
  installed() {
    return existsSync(this.installDir) ? readdirSync(this.installDir).filter((f) => !f.startsWith(".")) : [];
  }
  version() {
    const p = join(this.installDir, "pill");
    if (!existsSync(p)) return null;
    return sh(p, ["--version"]).stdout.trim();
  }
  seq() {
    const p = join(this.pillHome, "manifest_seq");
    return existsSync(p) ? readFileSync(p, "utf8").trim() : null;
  }
}

/** `pill-release root test`, written once beside a mirror. */
export function testRootFile(releaseBin, dir) {
  const file = join(dir, "test-root.json");
  if (!existsSync(file)) {
    const r = sh(releaseBin, ["root", "test"]);
    if (r.code !== 0) throw new Error(`pill-release root test: ${r.stderr}`);
    writeFileSync(file, r.stdout);
  }
  return file;
}

/** Does the pill-release under test pin the test keys' root? */
export function pinsTestRoot(releaseBin, dir) {
  const pinned = sh(releaseBin, ["allowed-signers"]);
  const test = sh(releaseBin, ["allowed-signers", "--root", testRootFile(releaseBin, dir)]);
  if (pinned.code !== 0 || test.code !== 0) throw new Error(`pill-release allowed-signers: ${pinned.stderr}${test.stderr}`);
  return pinned.stdout === test.stdout;
}

/**
 * The install script to run: the real one, unchanged, while the pinned root
 * is the test keys'. Once the YubiKeys are enrolled, a copy in `dir` whose
 * keys block is the test root's instead, so the cases still prove every
 * check; the shipped script keeps no way to swap its keys.
 */
export function installerFor(kind, releaseBin, dir) {
  const real = kind === "ps1" ? INSTALL_PS1 : INSTALL_SH;
  if (!releaseBin || pinsTestRoot(releaseBin, dir)) return real;
  const keys = sh(releaseBin, ["allowed-signers", "--root", testRootFile(releaseBin, dir)]).stdout;
  const text = readFileSync(real, "utf8");
  const block = /(# BEGIN PILL RELEASE KEYS\r?\n)[\s\S]*?(# END PILL RELEASE KEYS)/;
  if (!block.test(text)) throw new Error(`${real}: no BEGIN/END PILL RELEASE KEYS block`);
  const swapped = text.replace(block, (_, begin, end) => `${begin}${keys}${end}`);
  const copy = join(dir, kind === "ps1" ? "install-test-keys.ps1" : "install-test-keys.sh");
  writeFileSync(copy, swapped);
  return copy;
}

/** Runs one installer: `sh` (install.sh under bash) or `ps1` (install.ps1 under pwsh). */
export function runInstaller(kind, env, { allowDowngrade = false, script = null, args = [] } = {}) {
  if (kind === "ps1") return sh("pwsh", ["-NoProfile", "-NonInteractive", "-File", script ?? INSTALL_PS1, ...(allowDowngrade ? ["-AllowDowngrade"] : [])], { env });
  return sh("bash", [script ?? INSTALL_SH, ...(allowDowngrade ? ["--allow-downgrade"] : []), ...args], { env });
}

/**
 * Every case, by name: each is a function of (kind, work dir, releaseBin)
 * that throws on a wrong outcome and answers a one-line detail.
 */
export const CASES = {
  "happy-path": (kind, work, rel) => {
    const m = new FakeMirror(join(work, "mirror"), rel);
    const r1 = m.release("0.2.0", { seq: 1 });
    const t = new Target(join(work, "t"));
    // A person's own cua-driver on PATH, where upstream's installer puts it:
    // a Pill install never touches it.
    mkdirSync(t.installDir, { recursive: true });
    const theirs = join(t.installDir, "cua-driver");
    writeFileSync(theirs, "#!/bin/sh\necho their own cua-driver\n");
    chmodSync(theirs, 0o755);
    const r = m.install(kind, t.env(m.base));
    expectOk(r, "a signed release");
    if (t.version() !== "pill 0.2.0") throw new Error(`installed pill says ${t.version()}`);
    const missing = BINARIES.filter((b) => !t.installed().includes(b));
    if (missing.length) throw new Error(`not installed: ${missing.join(", ")}`);
    if (!existsSync(join(t.home, ".local", "share", "pill", "app", "index.html"))) throw new Error("the app was not installed beside the binaries");
    for (const b of CUA) {
      const p = join(t.home, ".local", "share", "pill", "cua", b);
      if (!existsSync(p)) throw new Error(`cua/${b} was not installed in share/pill/cua`);
      if ((statSync(p).mode & 0o111) === 0) throw new Error(`share/pill/cua/${b} is not executable`);
    }
    if (!existsSync(join(t.home, ".local", "share", "pill", "cua", "LICENSE-cua-driver"))) throw new Error("cua/LICENSE-cua-driver was not installed");
    if (readFileSync(theirs, "utf8") !== "#!/bin/sh\necho their own cua-driver\n") throw new Error("the person's own cua-driver on PATH was overwritten");
    const seq = t.seq();
    if (seq !== `1 ${sha256(m.channelManifest)}`) throw new Error(`manifest_seq records ${seq}`);
    const again = m.install(kind, t.env(m.base));
    expectOk(again, "the same manifest again");
    return `0.2.0 installed (${BINARIES.length} programs, app, seq 1); the same manifest again is taken; tarball ${r1.sha256.slice(0, 12)}`;
  },
  "tampered-tarball": (kind, work, rel) => {
    const m = new FakeMirror(join(work, "mirror"), rel);
    const { tarball } = m.release("0.2.0", { seq: 1 });
    const bytes = readFileSync(tarball);
    bytes[bytes.length - 9] ^= 0xff;
    writeFileSync(tarball, bytes);
    const t = new Target(join(work, "t"));
    expectRefused(m.install(kind, t.env(m.base)), /SHA-256/, t);
    writeFileSync(tarball, Buffer.concat([bytes, Buffer.from("x")]));
    expectRefused(m.install(kind, t.env(m.base)), /size/, t);
    return "a flipped byte (SHA-256) and an appended byte (size) are refused; nothing written";
  },
  "wrong-key": (kind, work, rel) => {
    const m = new FakeMirror(join(work, "mirror"), rel);
    m.release("0.2.0", { seq: 1, key: "stranger" });
    const t = new Target(join(work, "t"));
    expectRefused(m.install(kind, t.env(m.base)), /signature/, t);
    return "a manifest signed by a key the root does not name is refused";
  },
  "edited-after-signing": (kind, work, rel) => {
    const m = new FakeMirror(join(work, "mirror"), rel);
    m.release("0.2.0", { seq: 1 });
    const text = readFileSync(m.channelManifest, "utf8");
    const edited = text.replace('"manifest_seq": 1,', '"manifest_seq": 9,');
    if (edited === text) throw new Error("the fixture's manifest has no seq line to edit");
    writeFileSync(m.channelManifest, edited);
    const t = new Target(join(work, "t"));
    expectRefused(m.install(kind, t.env(m.base)), /signature/, t);
    return "one field edited after signing: the signature no longer verifies";
  },
  "missing-signature": (kind, work, rel) => {
    const m = new FakeMirror(join(work, "mirror"), rel);
    m.release("0.2.0", { seq: 1 });
    rmSync(`${m.channelManifest}.sig`);
    const t = new Target(join(work, "t"));
    expectRefused(m.install(kind, t.env(m.base)), /\.sig/, t);
    return "no signature: refused";
  },
  "downgrade": (kind, work, rel) => {
    const m = new FakeMirror(join(work, "mirror"), rel);
    m.release("0.3.0", { seq: 1 });
    const t = new Target(join(work, "t"));
    expectOk(m.install(kind, t.env(m.base)), "0.3.0");
    m.release("0.3.0-rc.1", { seq: 2 });
    expectRefused(m.install(kind, t.env(m.base)), /older/, t, { keep: "pill 0.3.0" });
    m.release("0.2.0", { seq: 3 });
    expectRefused(m.install(kind, t.env(m.base)), /older/, t, { keep: "pill 0.3.0" });
    expectOk(m.install(kind, t.env(m.base), { allowDowngrade: true }), "0.2.0 with the downgrade flag");
    if (t.version() !== "pill 0.2.0") throw new Error(`after --allow-downgrade pill says ${t.version()}`);
    m.release("0.1.0", { seq: 4 });
    expectOk(m.install(kind, t.env(m.base, { PILL_ALLOW_DOWNGRADE: "1" })), "0.1.0 with PILL_ALLOW_DOWNGRADE=1");
    if (t.version() !== "pill 0.1.0") throw new Error(`after PILL_ALLOW_DOWNGRADE=1 pill says ${t.version()}`);
    return "0.3.0 → 0.3.0-rc.1 and 0.2.0 refused; taken with --allow-downgrade, then PILL_ALLOW_DOWNGRADE=1";
  },
  "expired": (kind, work, rel) => {
    const m = new FakeMirror(join(work, "mirror"), rel);
    m.release("0.2.0", { seq: 1, now: Math.floor(Date.now() / 1000) - 10 * 86_400, expiresDays: 1 });
    const t = new Target(join(work, "t"));
    expectRefused(m.install(kind, t.env(m.base)), /expired/, t);
    return "a manifest that expired nine days ago is refused";
  },
  "stale-seq": (kind, work, rel) => {
    const m = new FakeMirror(join(work, "mirror"), rel);
    m.release("0.2.0", { seq: 5 });
    const t = new Target(join(work, "t"));
    expectOk(m.install(kind, t.env(m.base)), "seq 5");
    m.release("0.2.1", { seq: 4 });
    expectRefused(m.install(kind, t.env(m.base)), /sequence/, t, { keep: "pill 0.2.0" });
    m.release("0.2.2", { seq: 5 });
    expectRefused(m.install(kind, t.env(m.base)), /sequence/, t, { keep: "pill 0.2.0" });
    m.release("0.2.3", { seq: 6 });
    expectOk(m.install(kind, t.env(m.base)), "seq 6");
    return "seq 4 after 5 refused; another manifest under seq 5 refused; seq 6 taken";
  },
  "pinned-sha256": (kind, work, rel) => {
    const m = new FakeMirror(join(work, "mirror"), rel);
    const r = m.release("0.2.0", { seq: 1 });
    const t = new Target(join(work, "t"));
    expectRefused(m.install(kind, t.env(m.base, { PILL_SHA256: "0".repeat(64) })), /PILL_SHA256/, t);
    expectOk(m.install(kind, t.env(m.base, { PILL_SHA256: r.sha256.toUpperCase() })), "the right PILL_SHA256");
    return "PILL_SHA256 mismatch refused; the right one taken";
  },
  "pinned-version": (kind, work, rel) => {
    const m = new FakeMirror(join(work, "mirror"), rel);
    m.release("0.2.0", { seq: 1, channel: false });
    m.release("0.3.0", { seq: 2 });
    const t = new Target(join(work, "t"));
    expectOk(m.install(kind, t.env(m.base, { PILL_VERSION: "0.2.0" })), "PILL_VERSION=0.2.0");
    if (t.version() !== "pill 0.2.0") throw new Error(`PILL_VERSION=0.2.0 installed ${t.version()}`);
    // v0.2.0's manifest swapped for v0.3.0's (signed, but not what was asked for).
    m.point("0.3.0");
    copyFileSync(m.channelManifest, join(m.root, "v0.2.0", "manifest.json"));
    copyFileSync(`${m.channelManifest}.sig`, join(m.root, "v0.2.0", "manifest.json.sig"));
    expectRefused(m.install(kind, t.env(m.base, { PILL_VERSION: "0.2.0" })), /asked for/, t, { keep: "pill 0.2.0" });
    return "PILL_VERSION installs that release; another release's manifest in its place is refused";
  },
  "lying-binary": (kind, work, rel) => {
    const m = new FakeMirror(join(work, "mirror"), rel);
    m.release("0.2.0", { seq: 1, says: "9.9.9" });
    const t = new Target(join(work, "t"));
    expectRefused(m.install(kind, t.env(m.base)), /does not say/, t);
    return "a pill whose --version is not the manifest's is never moved into place";
  },
  "insecure-mirror": (kind, work, rel) => {
    const t = new Target(join(work, "t"));
    expectRefused(runInstaller(kind, t.env("http://releases.pill.dev")), /https/, t);
    return "an http:// mirror is refused";
  },
};

/**
 * install.sh alone (install.ps1 installs the programs and nothing else):
 * what its one line installs, against manifests the real pill-release signs.
 * tests/installers.sh has every package manager, macOS, the menu and the
 * services; this holds install.sh to the manifest pill-release writes.
 */
export const SH_CASES = {
  "cli-only": (work, rel) => {
    const m = new FakeMirror(join(work, "mirror"), rel);
    m.release("0.2.0", { seq: 1, desktop: true });
    for (const args of [["--cli-only"], ["--non-interactive"], []]) {
      const t = new Target(join(work, `t${args.join("")}`));
      expectOk(m.install("sh", t.env(m.base), { args }), args.join(" ") || "PILL_NONINTERACTIVE=1");
      if (t.version() !== "pill 0.2.0") throw new Error(`${args}: installed pill says ${t.version()}`);
      if (existsSync(join(t.home, ".config")) || existsSync(join(t.installDir, "Pill.AppImage"))) throw new Error(`${args}: more than the programs was installed`);
    }
    return "--cli-only, --non-interactive and PILL_NONINTERACTIVE=1 install the programs alone";
  },
  "desktop": (work, rel) => {
    const { os, arch } = hostTarget();
    if (os !== "linux") return `skipped on ${os}: tests/installers.sh has its case`;
    const m = new FakeMirror(join(work, "mirror"), rel);
    const { dist } = m.release("0.2.0", { seq: 1, desktop: true });
    const t = new Target(join(work, "t"));
    // A PATH with no package manager in it: the AppImage is the one that fits.
    const env = t.env(m.base, { PATH: pathWithout(join(work, "bin"), ["dpkg", "rpm"]) });
    const file = join(dist, `Pill-v0.2.0-linux-${arch}.AppImage`);
    const good = readFileSync(file);
    const flipped = Buffer.from(good);
    flipped[flipped.length - 2] ^= 0x01;
    writeFileSync(file, flipped);
    expectRefused(m.install("sh", env, { args: ["--desktop"] }), /SHA-256/, t);
    writeFileSync(file, Buffer.concat([good, Buffer.from("x")]));
    expectRefused(m.install("sh", env, { args: ["--desktop"] }), /size/, t);
    writeFileSync(file, good);
    expectOk(m.install("sh", env, { args: ["--desktop"] }), "--desktop");
    if (!readFileSync(join(t.installDir, "Pill.AppImage")).equals(good)) throw new Error("the AppImage installed is not the release's");
    if (t.installed().join() !== "Pill.AppImage") throw new Error(`--desktop also installed ${t.installed().join(", ")}`);
    if (t.seq() !== `1 ${sha256(m.channelManifest)}`) throw new Error(`manifest_seq records ${t.seq()}`);
    m.release("0.1.0", { seq: 2, desktop: true });
    const older = m.install("sh", env, { args: ["--desktop"] });
    if (older.code === 0 || !/older/.test(older.stderr)) throw new Error(`an older desktop app was taken: ${older.stderr}`);
    return "the AppImage, held to the signed manifest's size and SHA-256; an older one refused";
  },
  "no-desktop": (work, rel) => {
    const m = new FakeMirror(join(work, "mirror"), rel);
    m.release("0.2.0", { seq: 1 });
    const t = new Target(join(work, "t"));
    expectRefused(m.install("sh", t.env(m.base), { args: ["--desktop"] }), /has no desktop app/, t);
    return "a release with no desktop app says so, and nothing is written";
  },
};

/** A folder of links to every program on PATH but those named, as a PATH. */
function pathWithout(dir, names) {
  mkdirSync(dir, { recursive: true });
  for (const from of (process.env.PATH ?? "").split(":").filter((p) => p && existsSync(p))) {
    for (const f of readdirSync(from)) {
      if (names.includes(f)) continue;
      try {
        symlinkSync(join(from, f), join(dir, f));
      } catch (err) {
        if (err.code !== "EEXIST") throw err; // a link there already that leads nowhere
      }
    }
  }
  return dir;
}

/**
 * The real `pill` (crates/plugin's bin, `pillBin`) shipped in a release and
 * installed: install.sh's self-check against `pill --version` passes on the
 * program a release ships, not only on a stand-in. Then the same program
 * under another release's version is refused, the first kept.
 */
export function realPillCase(kind, work, rel, pillBin) {
  const said = sh(pillBin, ["--version"]);
  const m = /^pill (\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)\n$/.exec(said.stdout);
  if (said.code !== 0 || !m) throw new Error(`${pillBin} --version said ${JSON.stringify(said.stdout)} (exit ${said.code}), not one line \`pill <version>\``);
  const version = m[1];
  const short = sh(pillBin, ["-V"]);
  if (short.code !== 0 || short.stdout !== said.stdout) throw new Error(`pill -V said ${JSON.stringify(short.stdout)}`);
  const mirror = new FakeMirror(join(work, "mirror"), rel);
  mirror.release(version, { seq: 1, pillBin });
  const t = new Target(join(work, "t"));
  expectOk(mirror.install(kind, t.env(mirror.base)), `the real pill ${version}`);
  if (t.version() !== `pill ${version}`) throw new Error(`installed pill says ${t.version()}`);
  const [major] = version.split(".");
  const other = `${Number(major) + 1}.0.0`;
  mirror.release(other, { seq: 2, pillBin });
  expectRefused(mirror.install(kind, t.env(mirror.base)), /does not say/, t, { keep: `pill ${version}` });
  return `the real pill ${version} installed and self-checked; the same program shipped as ${other} refused`;
}

/**
 * install.sh cut short at each line (a `curl | bash` whose download stops):
 * nothing runs, nothing is written. `bash -s` reads it from a pipe, as
 * `curl | bash` does.
 */
export function truncatedInstallRunsNothing(work) {
  const text = readFileSync(INSTALL_SH, "utf8");
  const lines = text.split("\n");
  const last = lines.findIndex((l) => l === 'main "$@"');
  if (last < 0) throw new Error("install.sh does not end by calling main");
  let tried = 0;
  const cuts = [];
  for (let n = 1; n < last; n += 7) cuts.push(n);
  cuts.push(last); // all but the call to main
  for (const n of cuts) {
    const t = new Target(join(work, `cut-${n}`));
    const cut = lines.slice(0, n).join("\n") + "\n";
    const r = spawnSync("bash", ["-s"], { input: cut, encoding: "utf8", env: t.env("file:///nonexistent"), timeout: 60_000 });
    if ((r.stdout ?? "").trim()) throw new Error(`cut after line ${n}: it printed ${JSON.stringify(r.stdout.trim().slice(0, 200))}`);
    if (/pill install:/.test(r.stderr ?? "")) throw new Error(`cut after line ${n}: it ran (${r.stderr.trim().slice(0, 200)})`);
    if (existsSync(t.installDir) || existsSync(t.pillHome)) throw new Error(`cut after line ${n}: it wrote files`);
    tried++;
  }
  return `${tried} cut-short copies: none ran`;
}

function expectOk(r, what) {
  if (r.code !== 0) throw new Error(`${what}: exit ${r.code}: ${r.stderr.trim().slice(-600)}`);
}

function expectRefused(r, pattern, t, { keep = null } = {}) {
  if (r.code === 0) throw new Error(`taken, but should be refused (${pattern}): ${r.stdout.trim()}`);
  const err = r.stderr.trim();
  if (!pattern.test(err)) throw new Error(`refused for another reason (want ${pattern}): ${err.slice(-600)}`);
  const lines = err.split("\n").filter(Boolean);
  if (lines.length !== 1) throw new Error(`a refusal is one line, got ${lines.length}: ${err.slice(-600)}`);
  if (keep === null && t.installed().length) throw new Error(`refused, but wrote ${t.installed().join(", ")}`);
  if (keep !== null && t.version() !== keep) throw new Error(`refused, but the installed pill now says ${t.version()}`);
  const stray = existsSync(t.installDir) ? readdirSync(t.installDir).filter((f) => f.startsWith(".")) : [];
  if (stray.length) throw new Error(`left temporary files: ${stray.join(", ")}`);
}

/** The keys baked into each install script, against `pill-release allowed-signers`. */
export function checkBakedKeys(releaseBin) {
  const want = sh(releaseBin, ["allowed-signers"]);
  if (want.code !== 0) throw new Error(`pill-release allowed-signers: ${want.stderr}`);
  const out = {};
  for (const file of [INSTALL_SH, INSTALL_PS1]) {
    const text = readFileSync(file, "utf8");
    const m = /# BEGIN PILL RELEASE KEYS\r?\n([\s\S]*?)# END PILL RELEASE KEYS/.exec(text);
    if (!m) throw new Error(`${file}: no BEGIN/END PILL RELEASE KEYS block`);
    if (m[1].replace(/\r/g, "") !== want.stdout) throw new Error(`${file}: the baked keys are not pill-release allowed-signers' output`);
    out[file] = m[1].trim().split("\n").length;
  }
  return out;
}

export function runCheckKeysScript(releaseBin, files = []) {
  return sh("bash", [CHECK_KEYS, ...files], { env: { ...process.env, PILL_RELEASE_BIN: releaseBin } });
}
