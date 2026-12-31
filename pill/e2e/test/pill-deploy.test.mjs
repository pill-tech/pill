// pill/scripts/pill-deploy with no sandbox, no host and no network. A fake
// pill/scripts/home-rust (PILL_HOME_RUST) runs each VM script for real in a
// folder standing for the Home Sandbox VM (PILL_DEPLOY_BOX_HOME), keeps warm
// bases as copies of it, puts the source in place as home-rust does for
// `new`, and copies files for `get`; fake `ssh` and `scp`
// run the host's half on a folder tree standing for the host. The host's
// service is modelled as the live layout runs it: `pill-watchdog -- pill-hub
// run` as the unit's main process, with pill-gateway, pill-hub and
// pill-sendblue beside it in its cgroup (PILL_DEPLOY_CGROUP_ROOT,
// PILL_DEPLOY_PROC_ROOT). A HUP to pill-hub has the watchdog start a new one;
// so does a HUP to the main process, which pill-watchdog (from 96d91c532 on)
// passes to pill-hub, and which wakes a watchdog holding with no pill-hub
// after a reload into a build that did not come up; an older watchdog
// (FAKE_OLD_WATCHDOG) dies of it and the whole unit stops. Fake `curl`
// answers /healthz with the version of the pill-hub installed, or, with no
// pill-hub, the watchdog's holding page (503) when it holds; fake
// `cargo` builds small programs that answer as the real ones do when run
// once; fake `npm`, `systemctl`, `kill`, `sudo`, `codesign` and `launchctl`
// record each call. A temporary git repository (PILL_DEPLOY_REPO) is the
// source. So each case checks what really happened: what was built, what
// reached the host, which processes were signalled, what was kept.

import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { spawn, spawnSync } from "node:child_process";
import { chmodSync, existsSync, linkSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir, userInfo } from "node:os";
import { join } from "node:path";
import { after, test } from "node:test";
import { PILL_ROOT } from "../lib/install.mjs";

const PILL_DEPLOY = join(PILL_ROOT, "scripts/pill-deploy");
const dir = mkdtempSync(join(tmpdir(), "pill-deploy-test-"));
after(() => rmSync(dir, { recursive: true, force: true }));

const which = (name) => spawnSync("sh", ["-c", `command -v ${name}`], { encoding: "utf8" }).stdout.trim();
// pill-deploy reads JSON with jq; the VM's and host's halves
// also need Linux's tools (sha256sum, GNU tar, mv -T, flock, setsid, tail
// --pid). Plans, arguments and the node cases run anywhere with the first.
const lacking = (tools) => tools.filter((t) => !which(t));
const noTools = lacking(["jq", "git", "rsync"]).length > 0 && `not on this machine: ${lacking(["jq", "git", "rsync"]).join(", ")}`;
const linuxTools = ["sha256sum", "perl", "flock", "setsid", "timeout"];
const linuxOnly =
  (process.platform !== "linux" && "the sandbox and host halves are Linux's") || noTools || (lacking(linuxTools).length > 0 && `not on this machine: ${lacking(linuxTools).join(", ")}`);
const asRoot = process.getuid() === 0;
// A gate (CI, the Merge Train) sets PILL_DEPLOY_TEST_STRICT=1: there a
// missing tool is a red check, never a quiet skip of the cases it guards.
test("a strict run (PILL_DEPLOY_TEST_STRICT=1) has every tool the Linux cases need", { skip: process.env.PILL_DEPLOY_TEST_STRICT !== "1" && "not a strict run" }, () => {
  assert.equal(linuxOnly, false);
});
const UNAME = which("uname");
const TAIL = which("tail");
const INSTALL = which("install");
const STAT = which("stat");

const sha256 = (path) => createHash("sha256").update(readFileSync(path)).digest("hex");
const read = (path) => readFileSync(path, "utf8");
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

// --- Fakes. Bash's own `\${` is written escaped and put back here. ---

const shims = join(dir, "shims");
mkdirSync(shims);
const shim = (name, body) => {
  writeFileSync(join(shims, name), `#!/usr/bin/env bash\n${body.replaceAll("\\${", "${")}\n`);
  chmodSync(join(shims, name), 0o755);
};

// ldd: the stand-in programs are scripts, which it says and fails on; the one
// named by FAKE_LDD_MISSING misses a library, first of thousands of lines.
shim(
  "ldd",
  String.raw`case "$1" in */"\${FAKE_LDD_MISSING:-none}") ;; *) echo "	not a dynamic executable" >&2; exit 1 ;; esac
echo "	libgone.so.1 => not found"
exec awk 'BEGIN { for (i = 0; i < 20000; i++) print "\tlibother" i ".so.1 => /lib/libother" i ".so.1 (0x0)" }'`,
);

// The host's unit: its state, main process, cgroup and /proc.
writeFileSync(
  join(shims, "unit.sh"),
  String.raw`U="$FAKE_ROOT/unit"; CG="$FAKE_ROOT/cg/system.slice/pill-hub.service"; P="$FAKE_ROOT/proc"
spawn() { local n; n="$(cat "$U/next")"; echo $((n + 1)) > "$U/next"; mkdir -p "$P/$n"; echo "$1" > "$P/$n/comm"; echo "$n" >> "$CG/cgroup.procs"; echo "$n"; }
start_unit() { : > "$CG/cgroup.procs"; spawn pill-watchdog > "$U/main"; spawn pill-gateway >/dev/null; spawn pill-hub >/dev/null; spawn pill-sendblue >/dev/null; echo active > "$U/state"; }
stop_unit() { : > "$CG/cgroup.procs"; echo 0 > "$U/main"; echo inactive > "$U/state"; }
drop() { grep -vx "$1" "$CG/cgroup.procs" > "$CG/procs.tmp" || true; mv "$CG/procs.tmp" "$CG/cgroup.procs"; rm -rf "\${P:?}/$1"; }
comm_of() { cat "$P/$1/comm" 2>/dev/null; }
hubs() { local p; while read -r p; do [ "$(comm_of "$p")" != pill-hub ] || echo "$p"; done < "$CG/cgroup.procs"; }
# pill-watchdog: with the unit up and no pill-hub, it starts one from the
# installed file, unless that build crashes at start (its file says "crash")
# or it holds until a reload ($U/holding says the phase its /healthz says).
watchdog_tick() {
  [ "\${FAKE_NO_WATCHDOG:-0}" != 1 ] || return 0
  [ "$(cat "$U/state")" = active ] && [ -z "$(hubs)" ] || return 0
  [ "$(cat "$U/holding" 2>/dev/null)" != rolled_back ] || return 0
  if grep -q crash "$FAKE_HUB_BIN" 2>/dev/null; then
    # Reloaded into it, a watchdog that holds puts the databases back and
    # waits for the next reload (FAKE_WATCHDOG_HOLDS).
    [ "\${FAKE_WATCHDOG_HOLDS:-0}" != 1 ] || echo rolled_back > "$U/holding"
    return 0
  fi
  rm -f "$U/holding"
  spawn pill-hub >/dev/null
}
# A reload's HUP to the main process: pill-watchdog passes it to pill-hub,
# which drains and is started again from the installed file, the gateway
# untouched; one that holds is woken. An older pill-watchdog dies of it, and
# the unit stops. A unit whose main process is pill-hub has it restart.
hup_main() {
  if [ "$(comm_of "$(cat "$U/main")")" = pill-watchdog ] && [ "\${FAKE_OLD_WATCHDOG:-0}" = 1 ]; then stop_unit; return 0; fi
  local p; for p in $(hubs); do drop "$p"; done
  rm -f "$U/holding"
  watchdog_tick
}`.replaceAll("\\${", "${"),
);

shim(
  "home-rust",
  String.raw`root="$FAKE_ROOT"; box="$PILL_DEPLOY_BOX_HOME"; src="$box/pill-src"
cmd="$1"; shift
# A tampered archive: one file inside changed, packed again; its new sum kept
# for the SHA256SUMS that follows, so only the inner sums can tell.
tamper() { local t; t="$(mktemp -d)"; tar -xzf "$1" -C "$t"; for f in "$t"/bin/*; do echo tampered >> "$f"; break; done; tar -czf "$1" -C "$t" .; rm -rf "$t"; sha256sum "$1" | cut -d' ' -f1 > "$root/tampered.sum"; }
case "$cmd" in
  run)
    id="$1"; shift
    echo "home-rust run $id" >> "$FAKE_LOG"
    for script; do :; done
    printf '%s\n----\n' "$script" >> "$root/scripts.log"
    # As home-rust runs it: in the source's pill/ on the VM.
    ( cd "$src/pill" && HOME="$box" FAKE_IN_BOX=1 "$@" )
    exit $?
    ;;
esac
echo "home-rust $cmd $*" >> "$FAKE_LOG"
case "$cmd" in
  new)
    dir="$1"; shift
    base=pill-redpill-builder; cold=0
    while [ $# -gt 0 ]; do
      case "$1" in --base) base="$2"; shift 2 ;; --cold) cold=1; shift ;; *) shift 2 ;; esac
    done
    if [ -n "\${FAKE_NEW_ERROR:-}" ]; then echo "home-rust: the home host would not make a VM: $FAKE_NEW_ERROR" >&2; exit 1; fi
    n=$(( $(cat "$root/boxes" 2>/dev/null || echo 0) + 1 )); echo "$n" > "$root/boxes"
    rm -rf "$box"
    warm=0
    if [ "$cold" = 0 ] && [ -d "$root/bases/$base" ]; then cp -a "$root/bases/$base" "$box"; warm=1; else mkdir -p "$box"; fi
    # What git keeps of <dir> (all of it when it is no checkout), copied
    # over the source by content; target/ and node_modules/ untouched.
    staging="$root/staging"; rm -rf "$staging"; mkdir -p "$staging"
    if git -C "$dir" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
      (cd "$dir" && git ls-files -z -co --exclude-standard | tar --null -T - -cf -) | tar -xf - -C "$staging"
    else
      (cd "$dir" && tar --exclude=./target --exclude=node_modules -cf - .) | tar -xf - -C "$staging"
    fi
    if [ ! -e "$src" ]; then mv "$staging" "$src"
    else rsync -rlc --delete --exclude=/target/ --exclude=/pill/target/ --exclude=node_modules/ "$staging/" "$src/"; rm -rf "$staging"; fi
    [ "$warm" = 1 ] || bash "$src/pill/scripts/boat-rust-tools.sh"
    echo "home-rust: VM hsb_$n ready" >&2
    echo "hsb_$n"
    ;;
  get)
    cp "$2" "$3"
    b="$(basename "$3")"
    [ "$b" != "\${FAKE_GET_CORRUPT:-}" ] || printf x >> "$3"
    if [ "\${FAKE_GET_TAMPER_INNER:-0}" = 1 ]; then
      case "$b" in *.tar.gz) tamper "$3" ;; SHA256SUMS) sed -i "s/^[0-9a-f]* /$(cat "$root/tampered.sum") /" "$3" ;; esac
    fi
    if [ "$b" = SHA256SUMS ]; then
      case "\${FAKE_GET_SUMS:-}" in
        extra) echo "0000000000000000000000000000000000000000000000000000000000000000  other.tar.gz" >> "$3" ;;
        name) sed -i 's/  .*/  renamed.tar.gz/' "$3" ;;
      esac
    fi
    ;;
  save)
    id="$1"; shift; base=pill-redpill-builder; drops=()
    while [ $# -gt 0 ]; do
      case "$1" in --base) base="$2"; shift 2 ;; --drop) drops+=("$2"); shift 2 ;; *) shift ;; esac
    done
    for d in "\${drops[@]}"; do rm -rf "$d"; done
    rm -rf "$root/bases/$base"; mkdir -p "$root/bases"; cp -a "$box" "$root/bases/$base"
    ;;
  delete) ;;
esac
exit 0`,
);

shim(
  "uname",
  String.raw`if [ "$1" = -m ] && [ "\${FAKE_IN_BOX:-0}" = 1 ] && [ -n "\${FAKE_BOX_ARCH:-}" ]; then echo "$FAKE_BOX_ARCH"; exit 0; fi
if [ "$1" = -s ] && [ -n "\${FAKE_UNAME_S:-}" ]; then echo "$FAKE_UNAME_S"; exit 0; fi
exec ${UNAME} "$@"`,
);

shim(
  "ssh",
  String.raw`while [ "\${1#-}" != "$1" ]; do case "$1" in -o) shift 2 ;; *) shift ;; esac; done
host="$1"; shift
echo "ssh $host $*" >> "$FAKE_LOG"
# The connection drops as the host's half starts: it goes on, unseen.
if [ "\${FAKE_SSH_DROP:-0}" = 1 ]; then
  case "$*" in *"pill-deploy-host.sh start "*) ( bash -c "$*" </dev/null >/dev/null 2>&1 & ); exit 255 ;; esac
fi
exec bash -c "$*"`,
);

shim(
  "scp",
  String.raw`dest=""; srcs=()
for a; do [ "$a" = -q ] && continue; [ -n "$dest" ] && srcs+=("$dest"); dest="$a"; done
echo "scp \${srcs[*]} $dest" >> "$FAKE_LOG"
dest="\${dest#*:}"
for s in "\${srcs[@]}"; do
  b="$(basename "$s")"; cp "$s" "$dest/$b"
  [ "$b" != "\${FAKE_SCP_CORRUPT:-}" ] || printf x >> "$dest/$b"
  if [ "\${FAKE_SCP_TAMPER_INNER:-0}" = 1 ]; then
    case "$b" in
      *.tar.gz) t="$(mktemp -d)"; tar -xzf "$dest/$b" -C "$t"; for f in "$t"/bin/*; do echo tampered >> "$f"; break; done; tar -czf "$dest/$b" -C "$t" .; rm -rf "$t" ;;
      SHA256SUMS) (cd "$dest" && a="$(awk '{print $2}' SHA256SUMS)" && sha256sum "$a" > SHA256SUMS) ;;
    esac
  fi
  [ "$b" != SHA256SUMS ] || [ "\${FAKE_SCP_SUMS:-}" != extra ] || echo "0000000000000000000000000000000000000000000000000000000000000000  other.tar.gz" >> "$dest/$b"
done`,
);

// tail -f whose output goes away at once (a dropped ssh): FAKE_TAIL_DROP.
shim(
  "tail",
  String.raw`case " $* " in *" -f "*) [ "\${FAKE_TAIL_DROP:-0}" != 1 ] || exit 141 ;; esac
exec ${TAIL} "$@"`,
);
// A slow install on the host (FAKE_INSTALL_SLOW), to hold the worker there.
shim(
  "install",
  String.raw`[ "\${FAKE_INSTALL_SLOW:-0}" != 1 ] || [ "\${FAKE_IN_BOX:-0}" = 1 ] || sleep 1
exec ${INSTALL} "$@"`,
);

shim(
  "sudo",
  String.raw`[ "$1" = -n ] && shift; echo "sudo $*" >> "$FAKE_LOG"; [ "\${FAKE_SUDO_FAIL:-0}" != 1 ] || exit 1
if [ "\${FAKE_SUDO_FAIL_KILL:-0}" = 1 ] && [ "$1 $2" = "env kill" ]; then echo "sudo: a password is required" >&2; exit 1; fi
exec "$@"`,
);
// The hub's /proc entry owned by root (FAKE_HUB_ROOT_OWNED).
shim(
  "stat",
  String.raw`if [ "\${FAKE_HUB_ROOT_OWNED:-0}" = 1 ] && [ "$1" = -c ] && [ "$2" = %u ]; then case "$3" in "$FAKE_ROOT"/proc/*) echo 0; exit 0 ;; esac; fi
exec ${STAT} "$@"`,
);

shim(
  "systemctl",
  String.raw`echo "systemctl $*" >> "$FAKE_LOG"
. ${join(shims, "unit.sh")}
# A pill-hub that restarts on its own once the new files are in (FAKE_HUB_MOVES).
if [ "\${FAKE_HUB_MOVES:-0}" = 1 ] && [ ! -e "$U/moved" ] && grep -q '^# fake pill-hub' "$FAKE_HUB_BIN" 2>/dev/null; then
  for p in $(hubs); do drop "$p"; done; spawn pill-hub >/dev/null; touch "$U/moved"
fi
case "$1" in
  show) case "$3" in ControlGroup) echo /system.slice/pill-hub.service ;; MainPID) cat "$U/main" ;; LoadState) echo loaded ;; esac ;;
  is-active) watchdog_tick; cat "$U/state"; [ "$(cat "$U/state")" = active ] ;;
  kill) hup_main ;;   # HUP to the main process
  restart) start_unit ;;
  status) echo "fake status" ;;
esac`,
);

shim(
  "kill",
  String.raw`echo "kill $*" >> "$FAKE_LOG"
. ${join(shims, "unit.sh")}
pid="$2"
[ -d "$P/$pid" ] || { echo "kill: ($pid) - No such process" >&2; exit 1; }
# It exits just as the signal is sent (its watchdog starts the next one).
if [ "\${FAKE_KILL_ESRCH:-0}" = 1 ]; then drop "$pid"; watchdog_tick; echo "kill: ($pid) - No such process" >&2; exit 1; fi
[ "\${FAKE_KILL_EPERM:-0}" != 1 ] || { echo "kill: ($pid) - Operation not permitted" >&2; exit 1; }
case "$(comm_of "$pid")" in
  # FAKE_HOLD_AFTER_HUP: the watchdog goes into its rolled_back hold
  # instead, as when the build it then ran did not come up.
  pill-hub) if [ "\${FAKE_HUB_NO_RESTART:-0}" != 1 ]; then drop "$pid"; if [ "\${FAKE_HOLD_AFTER_HUP:-0}" = 1 ]; then echo rolled_back > "$U/holding"; else watchdog_tick; fi; fi ;;
  pill-watchdog) stop_unit ;;
esac`,
);

shim(
  "curl",
  String.raw`echo "curl $*" >> "$FAKE_LOG"
. ${join(shims, "unit.sh")}
# No pill-hub, no answer (a crash loop): unless it runs where the cgroup
# and /proc do not show it (FAKE_HUB_INVISIBLE), or the watchdog holds the
# address and answers its holding page, 503 (an error for curl -f).
if [ -z "$(hubs)" ] && [ "\${FAKE_HUB_INVISIBLE:-0}" != 1 ]; then
  if [ -s "$U/holding" ]; then
    case " $* " in *" -f"*) echo "curl: (22) The requested URL returned error: 503" >&2; exit 22 ;; esac
    echo "{\"ok\":false,\"phase\":\"$(cat "$U/holding")\",\"holding\":true,\"crash_count\":0}"
    exit 0
  fi
  echo "curl: (7) Failed to connect" >&2; exit 7
fi
seq="$FAKE_ROOT/healthz.seq"
if [ -s "$seq" ]; then
  line="$(head -n 1 "$seq")"
  [ "$(wc -l < "$seq")" -le 1 ] || sed -i 1d "$seq"
else
  v="$(sed -n 's/^# fake pill-hub [^ ]* //p' "$FAKE_HUB_BIN" 2>/dev/null | head -n 1)"
  line="{\"ok\":true,\"phase\":\"healthy\",\"version\":\"0.1.0-\${v:-old}\"}"
fi
[ "$line" != FAIL ] || exit 22
echo "$line"`,
);

shim(
  "cargo",
  String.raw`echo "cargo $* @ $PWD" >> "$FAKE_LOG"
if [ "\${FAKE_CARGO_FAIL:-0}" = 1 ]; then echo "fake cargo: failing" >&2; exit 101; fi
[ "$1" = build ] || exit 0
[ -z "\${FAKE_CARGO_STARTED:-}" ] || touch "$FAKE_CARGO_STARTED"
[ -z "\${FAKE_CARGO_SLEEP:-}" ] || sleep "$FAKE_CARGO_SLEEP"
base=.; prev=""; bins=""
for a; do
  [ "$prev" = --bin ] && bins="$bins $a"
  [ "$prev" = --manifest-path ] && base="$(dirname "$a")"
  prev="$a"
done
t="\${CARGO_TARGET_DIR:-$base/target}"; mkdir -p "$t/release"
# As the hub's build.rs: PILL_GIT_SHA (empty too) names the commit, else git.
if [ -n "\${PILL_GIT_SHA+set}" ]; then v="\${PILL_GIT_SHA:-nogit}"; else v="$(git rev-parse --short=12 HEAD 2>/dev/null || echo nogit)"; fi
for b in $bins; do
  case "$b" in
    pill) body='[ "$1" = --version ] && { echo "pill 0.1.0"; exit 0; }; exit 1' ;;
    pill-hub) body='[ "$1" = --version ] && { echo "pill-hub 0.1.0"; exit 0; }; echo "pill-hub run [--data <folder>]" >&2; exit 2' ;;
    pill-sendblue|pill-linq|pill-photon|pill-whatsapp|pill-telegram) body='cat >/dev/null; exit 0' ;;
    pill-sandbox-*) body='[ "$1" = describe ] && { echo "{}"; exit 0; }; exit 1' ;;
    *) body='exit 0' ;;
  esac
  [ "$b" != "\${FAKE_BROKEN_BIN:-}" ] || body='echo "$0: error while loading shared libraries: libfoo.so.1: cannot open shared object file" >&2; exit 127'
  printf '#!/bin/sh\n# fake %s %s %s\n%s\n' "$b" "\${FAKE_BUILD_TAG:-new}" "$v" "$body" > "$t/release/$b"
  chmod 755 "$t/release/$b"
done`,
);

shim(
  "npm",
  String.raw`echo "npm $* @ $PWD" >> "$FAKE_LOG"
case "$1" in
  --version) echo 10.9.0 ;;
  ci) rm -rf node_modules; mkdir -p node_modules; touch node_modules/.installed ;;
  run)
    [ "$2" = build ] || exit 0
    [ -d node_modules ] || { echo "fake npm: no node_modules in $PWD" >&2; exit 1; }
    mkdir -p dist
    case "$PWD" in
      */client/app)
        echo '<!doctype html><title>new</title>' > dist/index.html
        dirty=false; [ "\${FAKE_BUILD_DIRTY:-0}" != 1 ] || dirty=true
        # As vite.config.ts's stampOf: the checkout's commit, else PILL_BUILD_COMMIT and PILL_BUILD_DIRTY.
        if c="$(git rev-parse HEAD 2>/dev/null)"; then printf '{"commit":"%s","dirty":%s}\n' "$c" "$dirty"
        elif [ -n "\${PILL_BUILD_COMMIT:-}" ]; then
          [ "\${FAKE_BUILD_DIRTY:-0}" = 1 ] || dirty="\${PILL_BUILD_DIRTY:-null}"
          printf '{"commit":"%s","dirty":%s}\n' "$PILL_BUILD_COMMIT" "$dirty"
        else echo '{"commit":null,"dirty":null}'; fi > dist/pill-build.json
        ;;
      *) echo 'export {};' > dist/index.js ;;
    esac
    ;;
esac`,
);

// A file holding "devid" is signed with a Developer ID (team EXAMPLE123,
// or OTHERTEAM9 for "devid-other"); any other is ad hoc. Signing with an
// identity other than - writes the team into the file (as "team=<team>":
// the one in the identity's name, or in FAKE_ROOT/identities by its SHA-1,
// else EXAMPLE123) and each --entitlements key (as "ent=<key>", none with
// FAKE_DROP_ENTS=1); signing again replaces both, and signing ad hoc drops
// them; an ad hoc signature is remembered by the content's cksum in
// FAKE_ROOT/adhoc-signed. A file holding "selfsigned" is signed with a
// self-signed certificate (no team; "selfsigned-other" another one). As
// macOS's codesign prints them: TeamIdentifier at -dv and -dvv, the
// Authority chain only at -dvv; at -d -r- the designated requirement (an ad
// hoc one's commented out, exit 1 for a file not signed at all or holding
// "no-dr"); at -d --entitlements -
// --xml (or the older :-) the entitlements' XML on one line, nothing when
// there are none, and exit 1 for a file not signed at all. An older codesign
// without --xml is FAKE_CODESIGN_NO_XML=1; one that cannot read either way,
// FAKE_CODESIGN_READ_FAIL=1.
shim(
  "codesign",
  String.raw`echo "codesign $*" >> "$FAKE_LOG"
prev=""; sign=""; ents=""
for a; do
  [ "$prev" = --identifier ] && echo "$a" > "$FAKE_ROOT/codesign-id"
  [ "$prev" = --sign ] && sign="$a"
  [ "$prev" = --entitlements ] && ents="$a"
  prev="$a"
done
for f; do :; done
case " $* " in
  *" --entitlements - "*|*" --entitlements :- "*)
    case " $* " in *" --xml "*) if [ "\${FAKE_CODESIGN_NO_XML:-0}" = 1 ]; then echo "codesign: unrecognized option --xml" >&2; exit 1; fi ;; esac
    if [ "\${FAKE_CODESIGN_READ_FAIL:-0}" = 1 ]; then echo "$f: fake codesign cannot read this signature" >&2; exit 1; fi
    echo "Executable=$f" >&2
    if grep -q -e '^team=' -e devid "$f" 2>/dev/null; then :
    elif grep -qxF "$(cksum < "$f")" "$FAKE_ROOT/adhoc-signed" 2>/dev/null; then :
    else echo "$f: code object is not signed at all" >&2; exit 1; fi
    if grep -q '^ent=' "$f"; then
      printf '<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>'
      sed -n 's/^ent=\(.*\)$/<key>\1<\/key><true\/>/p' "$f" | tr -d '\n'
      printf '</dict></plist>\n'
    fi
    ;;
  *" -d -r- "*)
    if grep -q no-dr "$f" 2>/dev/null; then echo "$f: the requirement could not be read" >&2; exit 1; fi
    team="$(sed -n 's/^team=//p' "$f" 2>/dev/null | tail -n 1)"
    if [ -n "$team" ]; then :; elif grep -q devid-other "$f" 2>/dev/null; then team=OTHERTEAM9; elif grep -q devid "$f" 2>/dev/null; then team=EXAMPLE123; fi
    echo "Executable=$f" >&2
    if [ -n "$team" ]; then echo "designated => identifier \"dev.pill.node\" and anchor apple generic and certificate leaf[subject.OU] = $team"
    elif grep -q selfsigned-other "$f" 2>/dev/null; then echo 'designated => identifier "dev.pill.node" and certificate root = H"bbbb"'
    elif grep -q selfsigned "$f" 2>/dev/null; then echo 'designated => identifier "dev.pill.node" and certificate root = H"aaaa"'
    elif grep -qxF "$(cksum < "$f")" "$FAKE_ROOT/adhoc-signed" 2>/dev/null; then echo '# designated => cdhash H"0123abcd"'
    else echo "$f: code object is not signed at all" >&2; exit 1; fi
    ;;
  *" -dv "*|*" -dvv "*)
    echo "Identifier=$(cat "$FAKE_ROOT/codesign-id" 2>/dev/null || echo dev.pill.node)" >&2
    team="$(sed -n 's/^team=//p' "$f" 2>/dev/null | tail -n 1)"
    if [ -n "$team" ]; then :; elif grep -q devid-other "$f" 2>/dev/null; then team=OTHERTEAM9; elif grep -q devid "$f" 2>/dev/null; then team=EXAMPLE123; fi
    if [ -n "$team" ]; then
      case " $* " in *" -dvv "*) printf 'Authority=Developer ID Application: Example (%s)\nAuthority=Developer ID Certification Authority\nAuthority=Apple Root CA\n' "$team" >&2 ;; esac
      printf 'TeamIdentifier=%s\n' "$team" >&2
    elif grep -q selfsigned "$f" 2>/dev/null; then
      case " $* " in *" -dvv "*) printf 'Authority=Pill Local Signing\n' >&2 ;; esac
      printf 'Signature size=1234\nTeamIdentifier=not set\n' >&2
    else
      printf 'Signature=adhoc\nTeamIdentifier=not set\n' >&2
    fi
    ;;
  *" --verify "*) [ "\${FAKE_VERIFY_FAIL:-0}" != 1 ] || exit 1 ;;
  *" --sign "*)
    if grep -q -e '^team=' -e '^ent=' "$f"; then kept="$(grep -v -e '^team=' -e '^ent=' "$f" || true)"; printf '%s\n' "$kept" > "$f"; fi
    if [ "$sign" != - ]; then
      name="$sign"
      case "$sign" in *"("*")") ;; *) name="$(grep -i "$sign" "$FAKE_ROOT/identities" 2>/dev/null | head -n 1 || true)" ;; esac
      team="$(printf '%s' "$name" | sed -n 's/.*(\([A-Z0-9]*\))"\{0,1\}$/\1/p')"
      echo "team=\${team:-EXAMPLE123}" >> "$f"
      if [ -n "$ents" ] && [ "\${FAKE_DROP_ENTS:-0}" != 1 ]; then
        grep -o '<key>[^<]*</key>' "$ents" | sed 's:</*key>::g; s/^/ent=/' >> "$f"
      fi
    else
      cksum < "$f" >> "$FAKE_ROOT/adhoc-signed"
    fi
    ;;
esac
exit 0`,
);

// The keychain's signing identities, as security find-identity -v -p
// codesigning prints them: FAKE_ROOT/identities, else none.
shim(
  "security",
  String.raw`echo "security $*" >> "$FAKE_LOG"
if [ -f "$FAKE_ROOT/identities" ]; then cat "$FAKE_ROOT/identities"; n="$(grep -c ')' "$FAKE_ROOT/identities")"; else n=0; fi
echo "     $n valid identities found"`,
);

shim(
  "launchctl",
  String.raw`echo "launchctl $*" >> "$FAKE_LOG"
case "$1" in print) if [ "\${FAKE_AGENT_DOWN:-0}" = 1 ]; then printf '\tstate = not running\n'; else printf '\tstate = running\n'; fi ;; esac
exit 0`,
);

// --- The source: a git repository with what the build reads. ---

const gitEnv = { ...process.env, GIT_AUTHOR_NAME: "t", GIT_AUTHOR_EMAIL: "t@example.invalid", GIT_COMMITTER_NAME: "t", GIT_COMMITTER_EMAIL: "t@example.invalid" };
const git = (cwd, ...args) => {
  const r = spawnSync("git", args, { cwd, encoding: "utf8", env: gitEnv });
  assert.equal(r.status, 0, `git ${args.join(" ")}: ${r.stderr}`);
  return r.stdout.trim();
};

function put(root, rel, text, mode) {
  const path = join(root, rel);
  mkdirSync(join(path, ".."), { recursive: true });
  writeFileSync(path, text);
  if (mode) chmodSync(path, mode);
}

function makeRepo(root) {
  mkdirSync(root, { recursive: true });
  git(root, "init", "-q", "-b", "main");
  put(root, ".gitignore", "node_modules/\ndist/\ntarget/\n");
  put(root, "pill/scripts/boat-rust-env.sh", read(join(PILL_ROOT, "scripts/boat-rust-env.sh")));
  put(root, "pill/scripts/boat-rust-tools.sh", 'echo "tools $0" >> "$FAKE_LOG"\n', 0o755);
  put(root, "pill/Cargo.toml", "[workspace]\n");
  put(root, "pill/crates/node/Cargo.toml", '[package]\nname = "pill-node"\n');
  for (const pkg of ["sync", "app"]) {
    put(root, `pill/client/${pkg}/package.json`, `{"name":"@pill/${pkg}"}\n`);
    put(root, `pill/client/${pkg}/package-lock.json`, `{"name":"@pill/${pkg}","lockfileVersion":3,"v":1}\n`);
  }
  for (const p of ["sendblue", "linq", "photon", "whatsapp", "telegram"]) {
    put(root, `pill/plugins/${p}/pill-plugin.json`, `{"id":"dev.pill.${p}","version":"new"}\n`);
    put(root, `pill/plugins/${p}/icon.svg`, "<svg/>\n");
  }
  git(root, "add", "-A");
  git(root, "commit", "-q", "-m", "source");
  git(root, "update-ref", "refs/remotes/origin/main", "HEAD");
  return git(root, "rev-parse", "HEAD");
}

// --- One run: its own sandbox folder, host tree, unit, log and temp folder. ---

function newRun({ unit = "active" } = {}) {
  const run = mkdtempSync(join(dir, "run-"));
  const r = {
    run,
    repo: join(run, "repo"),
    fake: join(run, "fake"),
    box: join(run, "box"),
    log: join(run, "log"),
    tmp: join(run, "tmp"),
    home: join(run, "home"),
    lock: join(run, "lock"),
    logs: join(run, "hostlogs"),
    host: join(run, "host/opt/pill"),
  };
  for (const d of [r.fake, r.tmp, r.home, r.box, r.lock, r.logs]) mkdirSync(d, { recursive: true });
  r.sha = makeRepo(r.repo);
  r.bin = join(r.host, "bin");
  r.web = join(r.host, "web");
  r.plugins = join(r.host, "plugins");
  put(r.bin, "pill-hub", "old hub\n", 0o755);
  put(r.bin, "pill", "old cli\n", 0o755);
  put(r.bin, "pill-gateway", "old gateway\n", 0o755);
  put(r.bin, "pill-hub.bak-20250101", "a loose old copy\n", 0o755);
  put(r.web, "index.html", "old web\n");
  put(r.plugins, "sendblue/pill-plugin.json", '{"version":"old"}\n');
  // The unit: pill-watchdog (its main process), pill-gateway, pill-hub, pill-sendblue.
  const cg = join(r.fake, "cg/system.slice/pill-hub.service");
  mkdirSync(cg, { recursive: true });
  mkdirSync(join(r.fake, "unit"));
  const comms = ["pill-watchdog", "pill-gateway", "pill-hub", "pill-sendblue"];
  comms.forEach((comm, i) => put(r.fake, `proc/${100 + i}/comm`, `${comm}\n`));
  writeFileSync(join(cg, "cgroup.procs"), unit === "active" ? "100\n101\n102\n103\n" : "");
  put(r.fake, "unit/next", "104\n");
  put(r.fake, "unit/main", unit === "active" ? "100\n" : "0\n");
  put(r.fake, "unit/state", `${unit === "active" ? "active" : "inactive"}\n`);
  r.procs = () => read(join(cg, "cgroup.procs")).split("\n").filter(Boolean).map(Number);
  r.comm = (pid) => read(join(r.fake, `proc/${pid}/comm`)).trim();
  return r;
}

function envOf(r, env) {
  return {
    PATH: `${shims}:${process.env.PATH}`,
    HOME: r.home,
    TMPDIR: r.tmp,
    PILL_HOME_RUST: join(shims, "home-rust"),
    PILL_DEPLOY_REPO: r.repo,
    PILL_DEPLOY_BOX_HOME: r.box,
    PILL_DEPLOY_RELOAD_WAIT: "3",
    PILL_DEPLOY_NODE_WAIT: "2",
    PILL_DEPLOY_HEALTH_HOLD: "0",
    PILL_DEPLOY_CGROUP_ROOT: join(r.fake, "cg"),
    PILL_DEPLOY_PROC_ROOT: join(r.fake, "proc"),
    PILL_DEPLOY_LOCK_DIR: r.lock,
    PILL_DEPLOY_LOG_DIR: r.logs,
    // pill-hub's builds fail closed without the Antigravity client secret; these fakes build nothing real.
    PILL_ALLOW_MISSING_PROVIDER_SECRETS: "1",
    FAKE_ROOT: r.fake,
    FAKE_LOG: r.log,
    FAKE_HUB_BIN: join(r.bin, "pill-hub"),
    ...env,
  };
}

const deploy = (r, args, env = {}) => spawnSync(PILL_DEPLOY, args, { encoding: "utf8", timeout: 120000, env: envOf(r, env) });

// The same, in its own process group, to be signalled.
function deployAsync(r, args, env = {}) {
  const child = spawn(PILL_DEPLOY, args, { env: envOf(r, env), detached: true, stdio: ["ignore", "pipe", "pipe"] });
  let stdout = "";
  let stderr = "";
  child.stdout.on("data", (d) => (stdout += d));
  child.stderr.on("data", (d) => (stderr += d));
  const done = new Promise((resolve) => child.on("close", (status, signal) => resolve({ status, signal, stdout, stderr })));
  return { child, done };
}

async function until(what, ms = 20000) {
  const end = Date.now() + ms;
  while (!what()) {
    assert.ok(Date.now() < end, "timed out");
    await sleep(50);
  }
}

const hostArgs = (r) => ["--host", "deploy@hub.example", "--bin-dir", r.bin, "--web-dir", r.web, "--plugins-dir", r.plugins];
const calls = (r) => (existsSync(r.log) ? read(r.log).split("\n").filter(Boolean) : []);
const of = (r, tool) => calls(r).filter((c) => c.startsWith(`${tool} `));
const baks = (path) => readdirSync(join(path, "..")).filter((n) => n.startsWith(`${path.split("/").pop()}.bak-`)).sort();
const tsOf = (stdout) => stdout.match(/--backup (\d{8}T\d{6}Z-[0-9a-f]{4})/)?.[1];
const signals = (r) => [...of(r, "kill"), ...of(r, "systemctl").filter((c) => /^systemctl (kill|restart)/.test(c))];
const untouched = (r) => {
  assert.equal(read(join(r.bin, "pill-hub")), "old hub\n");
  assert.equal(read(join(r.web, "index.html")), "old web\n");
  assert.equal(read(join(r.plugins, "sendblue/pill-plugin.json")), '{"version":"old"}\n');
  assert.deepEqual([...baks(r.bin), ...baks(r.web), ...baks(r.plugins)], []);
  assert.deepEqual(signals(r), []);
};

// --- Plans and arguments ---

test("dry runs plan each command and call no home-rust, ssh or scp", { skip: noTools }, () => {
  const r = newRun();
  let out = deploy(r, ["hub", ...hostArgs(r), "--dry-run"]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stdout, new RegExp(`origin/main = ${r.sha}`));
  assert.match(out.stdout, /git archive of the commit, by home-rust new/);
  assert.match(out.stdout, /pill\/scripts\/home-rust new --size large \(waits up to 600 s for room\), from the warm base pill-deploy-warm, else cold \(only when there is none\)/);
  assert.match(out.stdout, /by home-rust get, checked here/);
  assert.match(out.stdout, /targets: {2}hub dictation-worker cli sendblue linq photon whatsapp telegram sandbox-boat sandbox-instabox sandbox-daytona sandbox-e2b sandbox-boxd sandbox-sprites sandbox-modal sandbox-blaxel sandbox-morph web/);
  for (const p of ["sendblue", "linq", "photon", "whatsapp", "telegram"]) {
    assert.match(out.stdout, new RegExp(`build: {4}pill-${p} \\(--bin pill-${p}\\) -> \\S+/bin/pill-${p}; plugins/${p} -> \\S+/plugins/${p}\n`));
  }
  for (const p of ["boat", "instabox", "daytona", "e2b", "boxd", "sprites", "modal", "blaxel", "morph"]) {
    assert.match(out.stdout, new RegExp(`build: {4}pill-sandbox-${p} \\(--bin pill-sandbox-${p}\\) -> \\S+/bin/pill-sandbox-${p}\n`));
  }
  assert.match(out.stdout, /-p pill-hub -p pill-dictation-worker -p pill-plugin -p pill-sandbox-boat -p pill-sandbox-instabox -p pill-sandbox-daytona -p pill-sandbox-e2b -p pill-sandbox-boxd -p pill-sandbox-sprites -p pill-sandbox-modal -p pill-sandbox-blaxel -p pill-sandbox-morph --bin pill-hub/);
  assert.match(out.stdout, /HUP to the one pill-hub in pill-hub's cgroup \(not its main process, not the gateway\)/);
  assert.match(out.stdout, /health: {3}http:\/\/127\.0\.0\.1:7420\/healthz ok and healthy, and again 0s later/);
  assert.match(out.stdout, /the newest 5 kept/);

  // Neither the web app nor the CLI needs the hub started again.
  out = deploy(r, ["hub", ...hostArgs(r), "--targets", "cli,web", "--dry-run"]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stdout, /reload: {3}none/);
  out = deploy(r, ["hub", ...hostArgs(r), "--targets", "cli", "--reload", "restart", "--health-url", "none", "--dry-run"]);
  assert.match(out.stdout, /reload: {3}systemctl restart pill-hub\n {2}health: {3}not checked/);

  out = deploy(r, ["web", ...hostArgs(r).slice(0, 2), "--dry-run"]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stdout, /reload: {3}none \(the hub is not signalled\)/);
  assert.match(out.stdout, /pill-build\.json checked/);

  out = deploy(r, ["warm", "--dry-run"]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stdout, /pill\/scripts\/home-rust new --cold --size large \(waits up to 600 s for room\)/);
  assert.match(out.stdout, /home-rust save --base pill-deploy-warm, then deletes the VM/);

  out = deploy(r, ["node", "--stage-only", "--dry-run"]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stdout, /\(cd pill && cargo build --release --locked --manifest-path crates\/node\/Cargo\.toml --bin pill-node\)/);
  assert.match(out.stdout, /sign: {5}pill\/scripts\/macos-sign\.sh as ad hoc \(-\)/);
  assert.match(out.stdout, /swap: {5}none \(--stage-only\)/);
  out = deploy(r, ["node", "--stage-only", "--dry-run"], { PILL_MACOS_SIGN_IDENTITY: "Developer ID Application: Example" });
  assert.match(out.stdout, /as Developer ID Application: Example;/);

  // A swap can be previewed without --allow-interrupt.
  out = deploy(r, ["node", "--swap", "--dry-run"]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stdout, /launchctl kickstart -k gui\/\d+\/dev\.pill\.node/);
  assert.match(out.stdout, /a live run needs --allow-interrupt/);

  out = deploy(r, ["rollback", "--host", "deploy@hub.example", "--backup", "20261208T101500Z-3f2a", "--dry-run"]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stdout, /\/opt\/pill\/bin\.bak-20261208T101500Z-3f2a \(as its MANIFEST says\)/);
  assert.match(out.stdout, /reload: {3}hup when programs or a plugin are put back, else none/);

  // Only the keychain is read (which identity a node build would sign with): nothing remote, nothing signed.
  assert.deepEqual(calls(r).filter((c) => !c.startsWith("security find-identity ")), []);
});

test("hub, web and rollback need a host, from --host or PILL_DEPLOY_HOST", { skip: noTools }, () => {
  const r = newRun();
  for (const args of [["hub"], ["web"], ["rollback", "--backup", "20261208T101500Z"]]) {
    const out = deploy(r, [...args, "--dry-run"]);
    assert.equal(out.status, 2, args.join(" "));
    assert.match(out.stderr, /needs --host <user@host> \(or PILL_DEPLOY_HOST\)/);
  }
  const out = deploy(r, ["hub", "--dry-run"], { PILL_DEPLOY_HOST: "deploy@hub.example" });
  assert.equal(out.status, 0, out.stderr);
  assert.deepEqual(calls(r), []);
});

test("unknown targets, flags, reload modes and unsafe values are refused", { skip: noTools }, () => {
  const r = newRun();
  const h = ["--host", "deploy@hub.example", "--dry-run"];
  const cases = [
    [["hub", ...h, "--targets", "hub,nope"], /unknown target nope/],
    [["hub", ...h, "--targets", ""], /needs at least one/],
    [["hub", ...h, "--targets", " "], /needs at least one/],
    [["hub", ...h, "--targets", ","], /needs at least one/],
    [["hub", ...h, "--frobnicate"], /hub: unknown argument --frobnicate/],
    [["hub", ...h, "--reload", "bounce"], /--reload hup, hup-main, restart or none/],
    [["hub", ...h, "--health-url", "http://127.0.0.1:7420/healthz?x=1"], /--health-url: an http\(s\) address/],
    [["hub", ...h, "--health-url", "file:///etc/passwd"], /--health-url: an http\(s\) address/],
    [["hub", ...h, "--keep-backups", "five"], /--keep-backups must be a whole number/],
    [["web", ...h, "--targets", "hub"], /web: unknown argument --targets \(it is hub's\)/],
    [["web", ...h, "--ref", "main", "--dir", r.repo], /--ref or --dir, not both/],
    [["hub", ...h, "--ref", "no-such-ref"], /--ref no-such-ref is not a commit/],
    [["hub", "--host", "-oProxyCommand=touch", "--dry-run"], /--host: not a host/],
    [["hub", ...h, "--bin-dir", "opt/pill/bin"], /--bin-dir must be an absolute path/],
    [["hub", ...h, "--web-dir", "/opt/pill/web;reboot"], /--web-dir must be an absolute path/],
    [["hub", ...h, "--bin-dir", "/opt/pill/bin//"], /--bin-dir must be an absolute path .*no trailing \//],
    [["hub", ...h, "--plugins-dir", "/opt/pill/../etc"], /--plugins-dir must not hold \. or \.\./],
    [["rollback", ...h, "--backup", "20261208T101500Z", "--web-dir", "/"], /--web-dir must be an absolute path/],
    [["hub", ...h, "--service", "pill-hub; reboot"], /--service: not a name/],
    [["rollback", ...h, "--backup", "yesterday"], /--backup <ts>/],
    [["warm", "--snapshot", "pill-redpill-builder", "--dry-run"], /pill-redpill-builder is the release builder's warm base/],
    // home-rust's own rules, checked before anything runs, a dry run too.
    [["hub", ...h, "--type", "huge"], /--type: small, default, medium, large or xlarge/],
    [["hub", ...h, "--snapshot", "My_Warm.1"], /--snapshot: a warm base's name/],
    [["warm", "--snapshot", "Pill-Redpill-Builder", "--dry-run"], /--snapshot: a warm base's name/],
    [["web", ...h, "--snapshot", "-warm"], /--snapshot: a warm base's name/],
    [["node", "--stage-only", "--artifact", "/no/such/file"], /no such file/],
    [["node", "--stage-only", "--use-staged"], /--use-staged goes with --swap/],
    [["frob"], /warm \| web \| hub \| node \| rollback/],
  ];
  for (const [args, re] of cases) {
    const out = deploy(r, args);
    assert.equal(out.status, 2, `${args.join(" ")}: ${out.stderr}`);
    assert.match(out.stderr, re, args.join(" "));
  }
  for (const name of ["PILL_DEPLOY_RELOAD_WAIT", "PILL_DEPLOY_NODE_WAIT", "PILL_DEPLOY_HEALTH_HOLD", "PILL_DEPLOY_HOME_WAIT_S"]) {
    const out = deploy(r, ["hub", ...h], { [name]: "soon" });
    assert.equal(out.status, 2);
    assert.match(out.stderr, new RegExp(`${name} must be a whole number`));
  }
  // A test-only folder standing for the VM: never one home-rust save --drop would refuse.
  const plus = deploy(r, ["hub", ...h], { PILL_DEPLOY_BOX_HOME: "/tmp/a+b" });
  assert.equal(plus.status, 2);
  assert.match(plus.stderr, /PILL_DEPLOY_BOX_HOME: not a path/);
  assert.deepEqual(calls(r), []);
});

test("hub refuses a --dir with changes unless --allow-dirty", { skip: noTools }, () => {
  const r = newRun();
  writeFileSync(join(r.repo, "pill/scratch.txt"), "work in progress\n");
  let out = deploy(r, ["hub", ...hostArgs(r), "--dir", r.repo, "--dry-run"]);
  assert.equal(out.status, 2);
  assert.match(out.stderr, /has changes; commit them, or --allow-dirty/);
  out = deploy(r, ["hub", ...hostArgs(r), "--dir", r.repo, "--allow-dirty", "--dry-run"]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stdout, /the files git keeps, by home-rust new/);
  // web is for iterating on a worktree: changes are fine there.
  out = deploy(r, ["web", "--host", "deploy@hub.example", "--dir", r.repo, "--dry-run"]);
  assert.equal(out.status, 0, out.stderr);
  assert.deepEqual(calls(r), []);
});

// --- warm ---

test("warm builds a cold Home Sandbox VM from the exported commit, saves the warm base and deletes the VM", { skip: linuxOnly }, () => {
  const r = newRun();
  // Work in progress in the checkout is not what warm builds: the commit is.
  writeFileSync(join(r.repo, "pill/scratch.txt"), "work in progress\n");
  const out = deploy(r, ["warm"]);
  assert.equal(out.status, 0, out.stderr);
  const hr = of(r, "home-rust");
  const news = hr.filter((c) => c.startsWith("home-rust new "));
  assert.equal(news.length, 1);
  assert.match(news[0], / --base pill-deploy-warm --size large --ttl 10800 --name pill-deploy-warm-build --wait 600 --cold$/);
  // The source is a clean export in this run's temporary folder, never the checkout.
  assert.ok(news[0].startsWith(`home-rust new ${r.tmp}/`), news[0]);
  assert.ok(calls(r).some((c) => c.startsWith("tools ")), "a cold VM gets the tools");
  // The commit is said to the build: the VM has no .git.
  assert.ok(read(join(r.fake, "scripts.log")).includes(`export PILL_GIT_SHA=${r.sha.slice(0, 12)} PILL_BUILD_COMMIT=${r.sha} PILL_BUILD_DIRTY=false;`));
  const builds = of(r, "cargo").filter((c) => c.startsWith("cargo build "));
  assert.equal(builds.length, 1);
  assert.match(builds[0], /^cargo build --release --locked -p pill-hub -p pill-dictation-worker -p pill-plugin -p pill-sandbox-boat -p pill-sandbox-instabox -p pill-sandbox-daytona -p pill-sandbox-e2b -p pill-sandbox-boxd -p pill-sandbox-sprites -p pill-sandbox-modal -p pill-sandbox-blaxel -p pill-sandbox-morph --bin pill-hub --bin pill-dictation-worker --bin pill --bin pill-sendblue --bin pill-linq --bin pill-photon --bin pill-whatsapp --bin pill-telegram --bin pill-sandbox-boat --bin pill-sandbox-instabox --bin pill-sandbox-daytona --bin pill-sandbox-e2b --bin pill-sandbox-boxd --bin pill-sandbox-sprites --bin pill-sandbox-modal --bin pill-sandbox-blaxel --bin pill-sandbox-morph @/);
  assert.equal(of(r, "npm").filter((c) => c.startsWith("npm ci ")).length, 2);
  assert.deepEqual(hr.slice(-2), [`home-rust save hsb_1 --base pill-deploy-warm --drop ${r.box}/.pill-deploy`, "home-rust delete hsb_1"]);
  const base = join(r.fake, "bases/pill-deploy-warm/pill-src");
  for (const pkg of ["sync", "app"]) {
    assert.equal(read(join(base, `pill/client/${pkg}/node_modules/.pill-lock.sha256`)).trim(), sha256(join(r.repo, `pill/client/${pkg}/package-lock.json`)));
  }
  assert.ok(!existsSync(join(base, ".git")), "no history on the VM");
  assert.ok(!existsSync(join(base, "pill/scratch.txt")), "the commit, not the checkout's changes");
  assert.ok(!existsSync(join(r.fake, "bases/pill-deploy-warm/.pill-deploy")), "no scratch in the warm base");
  assert.deepEqual(readdirSync(r.tmp), []);
});

test("warm stops when the Home Sandbox makes no VM, saving nothing", { skip: linuxOnly }, () => {
  const r = newRun();
  const out = deploy(r, ["warm"], { FAKE_NEW_ERROR: "capacity_exhausted" });
  assert.equal(out.status, 1);
  assert.match(out.stderr, /home-rust did not make a VM \(its reason is above; pill\/scripts\/home-rust probe checks the host is there\); nothing was built or sent/);
  assert.equal(of(r, "cargo").length, 0);
  assert.ok(!existsSync(join(r.fake, "bases")));
  assert.deepEqual(of(r, "home-rust").filter((c) => !c.startsWith("home-rust new ")), [], "no VM to delete");
  assert.deepEqual(readdirSync(r.tmp), []);
});

test("warm that fails to build saves nothing and deletes the VM", { skip: linuxOnly }, () => {
  const r = newRun();
  const out = deploy(r, ["warm"], { FAKE_CARGO_FAIL: "1" });
  assert.equal(out.status, 1);
  assert.match(out.stderr, /warming did not finish; deleting hsb_1/);
  assert.ok(!existsSync(join(r.fake, "bases")));
  assert.equal(of(r, "home-rust").at(-1), "home-rust delete hsb_1");
});

for (const [sig, code] of [
  ["SIGINT", 130],
  ["SIGTERM", 143],
]) {
  test(`${sig} in the middle of a build deletes the VM and reaches no host`, { skip: linuxOnly }, async () => {
    const r = newRun();
    const started = join(r.fake, "cargo-started");
    const { child, done } = deployAsync(r, ["hub", ...hostArgs(r), "--targets", "hub"], { FAKE_CARGO_SLEEP: "30", FAKE_CARGO_STARTED: started });
    await until(() => existsSync(started));
    process.kill(-child.pid, sig);
    const out = await done;
    assert.equal(out.status, code, out.stderr);
    assert.ok(of(r, "home-rust").includes("home-rust delete hsb_1"), calls(r).join("\n"));
    assert.deepEqual([...of(r, "ssh"), ...of(r, "scp")], []);
    assert.deepEqual(readdirSync(r.tmp), []);
  });
}

// --- hub ---

test("hub boots from the warm base pill-deploy-warm, else cold with the tools; a VM the host will not make stops it", { skip: linuxOnly }, () => {
  // No warm base: home-rust starts cold and puts the tools in.
  let r = newRun();
  let out = deploy(r, ["hub", ...hostArgs(r), "--targets", "cli"]);
  assert.equal(out.status, 0, out.stderr);
  let news = of(r, "home-rust").filter((c) => c.startsWith("home-rust new "));
  assert.equal(news.length, 1);
  assert.match(news[0], / --base pill-deploy-warm --size large --ttl 7200 --name pill-deploy --wait 600$/);
  assert.ok(calls(r).some((c) => c.startsWith("tools ")));

  // A warm base: no tools; --snapshot and --type name the base and the size.
  r = newRun();
  mkdirSync(join(r.fake, "bases/my-warm"), { recursive: true });
  out = deploy(r, ["hub", ...hostArgs(r), "--targets", "cli", "--snapshot", "my-warm", "--type", "xlarge"]);
  assert.equal(out.status, 0, out.stderr);
  news = of(r, "home-rust").filter((c) => c.startsWith("home-rust new "));
  assert.match(news[0], / --base my-warm --size xlarge /);
  assert.ok(!calls(r).some((c) => c.startsWith("tools ")));

  // The host would not make one: nothing built, nothing sent.
  r = newRun();
  out = deploy(r, ["hub", ...hostArgs(r)], { FAKE_NEW_ERROR: "quota_exceeded" });
  assert.equal(out.status, 1);
  assert.match(out.stderr, /home-rust: the home host would not make a VM: quota_exceeded/);
  assert.match(out.stderr, /home-rust did not make a VM/);
  assert.equal(of(r, "cargo").length, 0);
  assert.deepEqual([...of(r, "ssh"), ...of(r, "scp")], []);
  assert.deepEqual(readdirSync(r.tmp), []);
});

test("hub --targets sandbox-modal,sandbox-morph builds and installs those providers' programs beside the hub, HUPs it, and a rollback takes them away", { skip: linuxOnly }, () => {
  const r = newRun();
  let out = deploy(r, ["hub", ...hostArgs(r), "--targets", "sandbox-modal,sandbox-morph"]);
  assert.equal(out.status, 0, out.stderr);
  const builds = of(r, "cargo").filter((c) => c.startsWith("cargo build "));
  assert.equal(builds.length, 1);
  assert.match(builds[0], /^cargo build --release --locked -p pill-hub -p pill-dictation-worker -p pill-plugin -p pill-sandbox-boat -p pill-sandbox-instabox -p pill-sandbox-daytona -p pill-sandbox-e2b -p pill-sandbox-boxd -p pill-sandbox-sprites -p pill-sandbox-modal -p pill-sandbox-blaxel -p pill-sandbox-morph --bin pill-sandbox-modal --bin pill-sandbox-morph @/);
  assert.match(out.stderr, /every program runs here/);
  for (const p of ["modal", "morph"]) assert.match(read(join(r.bin, `pill-sandbox-${p}`)), new RegExp(`^# fake pill-sandbox-${p} new`, "m"));
  assert.equal(read(join(r.bin, "pill-hub")), "old hub\n");
  const ts = tsOf(out.stdout);
  assert.ok(ts, out.stdout);
  assert.equal(read(join(`${r.bin}.bak-${ts}`, "MANIFEST")), "added pill-sandbox-modal\nadded pill-sandbox-morph\n");
  assert.deepEqual(signals(r), ["kill -HUP 102"]);
  writeFileSync(r.log, "");

  out = deploy(r, ["rollback", ...hostArgs(r), "--backup", ts]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stderr, /--reload hup/);
  for (const p of ["modal", "morph"]) assert.ok(!existsSync(join(r.bin, `pill-sandbox-${p}`)), `the deploy added pill-sandbox-${p}; the rollback takes it away`);
});

test("hub builds only the targets named with warm's packages, keeps a manifest backup, and HUPs only pill-hub", { skip: linuxOnly }, () => {
  const r = newRun();
  const out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub,sendblue"]);
  assert.equal(out.status, 0, out.stderr);
  const builds = of(r, "cargo").filter((c) => c.startsWith("cargo build "));
  assert.equal(builds.length, 1);
  assert.match(builds[0], /^cargo build --release --locked -p pill-hub -p pill-dictation-worker -p pill-plugin -p pill-sandbox-boat -p pill-sandbox-instabox -p pill-sandbox-daytona -p pill-sandbox-e2b -p pill-sandbox-boxd -p pill-sandbox-sprites -p pill-sandbox-modal -p pill-sandbox-blaxel -p pill-sandbox-morph --bin pill-hub --bin pill-sendblue @/);
  assert.equal(of(r, "npm").length, 0, "no web build");

  const hr = of(r, "home-rust");
  assert.equal(hr.filter((c) => c.startsWith("home-rust get hsb_1 ")).length, 2);
  assert.ok(hr.includes("home-rust delete hsb_1"));
  // The commit reaches the build as PILL_GIT_SHA: the VM has no .git.
  assert.ok(read(join(r.fake, "scripts.log")).includes(`export PILL_GIT_SHA=${r.sha.slice(0, 12)} `));

  assert.match(read(join(r.bin, "pill-hub")), new RegExp(`^# fake pill-hub new ${r.sha.slice(0, 12)}$`, "m"));
  assert.match(read(join(r.bin, "pill-sendblue")), /^# fake pill-sendblue new/m);
  assert.equal(read(join(r.bin, "pill")), "old cli\n");
  assert.equal(read(join(r.bin, "pill-gateway")), "old gateway\n");
  assert.equal(readdirSync(r.bin).filter((n) => n.startsWith(".")).length, 0, "no half-installed file left");

  // The backup holds the replaced program (a hard link to the old file) and
  // a MANIFEST, and nothing else: not pill, not the loose *.bak-* copies.
  const ts = tsOf(out.stdout);
  assert.ok(ts, out.stdout);
  const bak = `${r.bin}.bak-${ts}`;
  assert.deepEqual(readdirSync(bak).sort(), ["MANIFEST", "pill-hub"]);
  assert.equal(read(join(bak, "MANIFEST")), "replaced pill-hub\nadded pill-sendblue\n");
  assert.equal(read(join(bak, "pill-hub")), "old hub\n");
  assert.equal(statSync(join(bak, "pill-hub")).nlink, 1, "the old file now lives only in the backup");
  assert.equal(read(join(r.plugins, "sendblue/pill-plugin.json")), '{"id":"dev.pill.sendblue","version":"new"}\n');
  assert.equal(read(join(`${r.plugins}.bak-${ts}`, "sendblue/pill-plugin.json")), '{"version":"old"}\n');
  assert.equal(read(join(`${r.plugins}.bak-${ts}`, "MANIFEST")), "replaced sendblue\n");
  assert.deepEqual(readdirSync(r.plugins), ["sendblue"], "no staging folder inside <plugins-dir>");
  assert.deepEqual(readdirSync(r.host).filter((n) => n.startsWith(".")), []);
  assert.equal(read(join(r.web, "index.html")), "old web\n");
  assert.deepEqual(baks(r.web), []);

  // Only pill-hub was signalled; the watchdog and the gateway are the same processes.
  assert.deepEqual(signals(r), ["kill -HUP 102"]);
  assert.deepEqual(r.procs().slice(0, 2), [100, 101]);
  assert.deepEqual(r.procs().filter((p) => r.comm(p) === "pill-hub"), [104]);
  assert.ok(of(r, "curl").length >= 2, "health checked, and again after the hold");
  assert.match(out.stderr, new RegExp(`healthy: \\{"ok":true,"phase":"healthy","version":"0\\.1\\.0-${r.sha.slice(0, 12)}"\\}`));

  // The rollback command is said before the host is touched.
  const said = out.stderr.indexOf("to undo it:");
  assert.ok(said >= 0 && said < out.stderr.indexOf("pill-deploy@"), out.stderr);
  assert.match(out.stdout, /^deployed origin\/main/m);
  assert.match(out.stdout, /artifacts\.tar\.gz/);
  assert.match(out.stdout, /\.\/bin\/pill-hub/);
  assert.match(out.stdout, new RegExp(`rollback: .*pill-deploy rollback --host deploy@hub\\.example --backup ${ts} `));
  assert.deepEqual(readdirSync(r.tmp), [], "the local and host scratch folders are gone");
});

test("hub with no --targets builds and installs every channel plugin's program and package beside Sendblue's, and a rollback takes the new ones away", { skip: linuxOnly }, () => {
  const r = newRun();
  let out = deploy(r, ["hub", ...hostArgs(r)]);
  assert.equal(out.status, 0, out.stderr);
  const builds = of(r, "cargo").filter((c) => c.startsWith("cargo build "));
  assert.equal(builds.length, 1);
  assert.match(builds[0], /^cargo build --release --locked -p pill-hub -p pill-dictation-worker -p pill-plugin -p pill-sandbox-boat -p pill-sandbox-instabox -p pill-sandbox-daytona -p pill-sandbox-e2b -p pill-sandbox-boxd -p pill-sandbox-sprites -p pill-sandbox-modal -p pill-sandbox-blaxel -p pill-sandbox-morph --bin pill-hub --bin pill-dictation-worker --bin pill --bin pill-sendblue --bin pill-linq --bin pill-photon --bin pill-whatsapp --bin pill-telegram --bin pill-sandbox-boat --bin pill-sandbox-instabox --bin pill-sandbox-daytona --bin pill-sandbox-e2b --bin pill-sandbox-boxd --bin pill-sandbox-sprites --bin pill-sandbox-modal --bin pill-sandbox-blaxel --bin pill-sandbox-morph @/);
  assert.match(out.stderr, /every program runs here/);
  const ts = tsOf(out.stdout);
  assert.ok(ts, out.stdout);
  for (const p of ["sendblue", "linq", "photon", "whatsapp", "telegram"]) {
    assert.match(read(join(r.bin, `pill-${p}`)), new RegExp(`^# fake pill-${p} new`, "m"));
    assert.equal(read(join(r.plugins, `${p}/pill-plugin.json`)), `{"id":"dev.pill.${p}","version":"new"}\n`);
    assert.match(out.stdout, new RegExp(`\\./plugins/${p}/pill-plugin\\.json`));
  }
  assert.deepEqual(readdirSync(r.plugins).sort(), ["linq", "photon", "sendblue", "telegram", "whatsapp"], "no staging folder inside <plugins-dir>");
  const pbak = `${r.plugins}.bak-${ts}`;
  assert.equal(read(join(pbak, "MANIFEST")), "added linq\nadded photon\nreplaced sendblue\nadded telegram\nadded whatsapp\n");
  assert.deepEqual(readdirSync(pbak).sort(), ["MANIFEST", "sendblue"]);
  assert.equal(read(join(pbak, "sendblue/pill-plugin.json")), '{"version":"old"}\n');
  for (const p of ["linq", "photon", "whatsapp"]) assert.match(read(join(`${r.bin}.bak-${ts}`, "MANIFEST")), new RegExp(`^added pill-${p}$`, "m"));
  assert.match(read(join(`${r.bin}.bak-${ts}`, "MANIFEST")), /^added pill-telegram$/m);
  assert.deepEqual(signals(r), ["kill -HUP 102"]);
  writeFileSync(r.log, "");

  out = deploy(r, ["rollback", ...hostArgs(r), "--backup", ts]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stderr, /--reload hup/);
  for (const p of ["sendblue", "linq", "photon", "whatsapp", "telegram"]) assert.ok(!existsSync(join(r.bin, `pill-${p}`)), `the deploy added pill-${p}; the rollback takes it away`);
  assert.deepEqual(readdirSync(r.plugins), ["sendblue"]);
  assert.equal(read(join(r.plugins, "sendblue/pill-plugin.json")), '{"version":"old"}\n');
  const now = out.stdout.match(/undo: .*--backup (\d{8}T\d{6}Z-[0-9a-f]{4})/)[1];
  assert.equal(read(join(`${r.plugins}.bak-${now}`, "MANIFEST")), "replaced sendblue\nreplaced linq\nreplaced photon\nreplaced telegram\nreplaced whatsapp\n");

  // The undo puts every plugin back.
  out = deploy(r, ["rollback", ...hostArgs(r), "--backup", now]);
  assert.equal(out.status, 0, out.stderr);
  for (const p of ["sendblue", "linq", "photon", "whatsapp", "telegram"]) {
    assert.equal(read(join(r.plugins, `${p}/pill-plugin.json`)), `{"id":"dev.pill.${p}","version":"new"}\n`);
  }
});

test("--reload hup-main signals the main process: pill-watchdog passes it to pill-hub and the unit stays up", { skip: linuxOnly }, () => {
  const r = newRun();
  const out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub", "--reload", "hup-main"]);
  assert.equal(out.status, 0, out.stderr);
  assert.deepEqual(signals(r), ["systemctl kill --signal=HUP --kill-whom=main pill-hub"]);
  assert.match(out.stderr, /HUP sent to pill-hub's main process 100/);
  // The watchdog and the gateway are the same processes; only pill-hub is new.
  assert.deepEqual(r.procs().slice(0, 2), [100, 101]);
  assert.deepEqual(r.procs().filter((p) => r.comm(p) === "pill-hub"), [104]);
  assert.match(out.stderr, new RegExp(`healthy: \\{"ok":true,"phase":"healthy","version":"0\\.1\\.0-${r.sha.slice(0, 12)}"\\}`));
});

test("--reload hup-main under a pill-watchdog older than SIGHUP reloads stops the unit, and the deploy fails", { skip: linuxOnly }, () => {
  const r = newRun();
  const out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub", "--reload", "hup-main"], { FAKE_OLD_WATCHDOG: "1", PILL_DEPLOY_RELOAD_WAIT: "1" });
  assert.equal(out.status, 1);
  assert.deepEqual(signals(r), ["systemctl kill --signal=HUP --kill-whom=main pill-hub"]);
  assert.match(out.stderr, /pill-hub has no new pill-hub after 1s \(state inactive/);
  assert.match(out.stderr, /roll back with:/);
  assert.deepEqual(r.procs(), [], "the gateway went with it: why hup is the default");
});

test("hub stops before sending anything when what came back does not match its SHA256SUMS", { skip: linuxOnly }, () => {
  for (const env of [{ FAKE_GET_CORRUPT: "artifacts.tar.gz" }, { FAKE_GET_SUMS: "extra" }, { FAKE_GET_SUMS: "name" }]) {
    const r = newRun();
    const out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub"], env);
    assert.equal(out.status, 1, JSON.stringify(env));
    assert.match(out.stderr, /does not match its SHA256SUMS; nothing was sent/);
    assert.deepEqual([...of(r, "ssh"), ...of(r, "scp")], []);
    untouched(r);
    assert.ok(of(r, "home-rust").includes("home-rust delete hsb_1"));
  }
  // A file changed inside, packed again, under a SHA256SUMS that matches it.
  const r = newRun();
  const out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub"], { FAKE_GET_TAMPER_INNER: "1" });
  assert.equal(out.status, 1);
  assert.match(out.stderr, /the files in artifacts\.tar\.gz do not match their SHA256SUMS; nothing was sent/);
  assert.deepEqual([...of(r, "ssh"), ...of(r, "scp")], []);
});

test("the host fails closed on anything changed on the way: nothing live is touched", { skip: linuxOnly }, () => {
  const cases = [
    [{ FAKE_SCP_CORRUPT: "artifacts.tar.gz" }, /artifacts\.tar\.gz does not match its SHA256SUMS; nothing changed/],
    [{ FAKE_SCP_TAMPER_INNER: "1" }, /the files in artifacts\.tar\.gz do not match their SHA256SUMS; nothing changed/],
    [{ FAKE_SCP_SUMS: "extra" }, /SHA256SUMS does not name artifacts\.tar\.gz alone; nothing changed/],
    [{ FAKE_BOX_ARCH: "riscv64" }, /built for riscv64, this host is \S+; nothing changed/],
  ];
  for (const [env, re] of cases) {
    const r = newRun();
    const out = deploy(r, ["hub", ...hostArgs(r)], env);
    assert.equal(out.status, 1, JSON.stringify(env));
    assert.match(out.stderr, re);
    untouched(r);
    assert.ok(of(r, "home-rust").includes("home-rust delete hsb_1"));
    assert.deepEqual(readdirSync(r.tmp), []);
  }
});

test("pre-flight reads all of what ldd says: a library missing first of more lines than a pipe holds", { skip: linuxOnly }, () => {
  const r = newRun();
  const out = deploy(r, ["hub", ...hostArgs(r)], { FAKE_LDD_MISSING: "pill-hub" });
  assert.equal(out.status, 1, out.stderr);
  assert.match(out.stderr, /pill-hub cannot run here: \s*libgone\.so\.1 => not found ; nothing changed/);
  untouched(r);
});

test("pre-flight on the host refuses before any change: a program that cannot run, a stopped service, a backup already there, a symlinked folder", { skip: linuxOnly }, () => {
  let r = newRun();
  let out = deploy(r, ["hub", ...hostArgs(r)], { FAKE_BROKEN_BIN: "pill-hub" });
  assert.equal(out.status, 1);
  assert.match(out.stderr, /pill-hub does not run here \(exit 127, not 0 or 2\): .*error while loading shared libraries.*nothing changed/);
  untouched(r);

  r = newRun({ unit: "stopped" });
  out = deploy(r, ["hub", ...hostArgs(r)]);
  assert.equal(out.status, 1);
  assert.match(out.stderr, /pill-hub is inactive, not active: there is no pill-hub to HUP.*nothing changed/);
  untouched(r);

  r = newRun();
  const stamp = "20261208T101500Z-0001";
  mkdirSync(`${r.bin}.bak-${stamp}`);
  out = deploy(r, ["hub", ...hostArgs(r)], { PILL_DEPLOY_STAMP: stamp });
  assert.equal(out.status, 1);
  assert.match(out.stderr, new RegExp(`bin\\.bak-${stamp} is there already; nothing changed`));
  assert.equal(read(join(r.bin, "pill-hub")), "old hub\n");
  assert.deepEqual(signals(r), []);

  r = newRun();
  const link = join(r.run, "host/bin-link");
  symlinkSync(r.bin, link);
  out = deploy(r, ["hub", ...hostArgs(r), "--bin-dir", link, "--targets", "cli"]);
  assert.equal(out.status, 1);
  assert.match(out.stderr, /bin-link is a symlink; give the folder it points to; nothing changed/);
  assert.equal(read(join(r.bin, "pill")), "old cli\n");
});

test("pre-flight refuses before any change when sudo is needed and does not work", { skip: linuxOnly || (asRoot && "as root, every folder is writable") }, () => {
  const r = newRun();
  chmodSync(r.bin, 0o555);
  try {
    const out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub"], { FAKE_SUDO_FAIL: "1" });
    assert.equal(out.status, 1);
    assert.match(out.stderr, /this needs passwordless sudo \(sudo -n\).*nothing changed/);
    assert.ok(of(r, "sudo").some((c) => c === "sudo true"));
    untouched(r);
  } finally {
    chmodSync(r.bin, 0o755);
  }
});

test("hub whose build fails deletes the VM and never reaches the host", { skip: linuxOnly }, () => {
  const r = newRun();
  const out = deploy(r, ["hub", ...hostArgs(r)], { FAKE_CARGO_FAIL: "1" });
  assert.equal(out.status, 1);
  assert.match(out.stderr, /the build on hsb_1 failed/);
  assert.equal(of(r, "home-rust").at(-1), "home-rust delete hsb_1");
  assert.deepEqual([...of(r, "ssh"), ...of(r, "scp")], []);
});

test("a web build whose pill-build.json is not the commit, clean, goes nowhere", { skip: linuxOnly }, () => {
  const r = newRun();
  const out = deploy(r, ["hub", ...hostArgs(r), "--targets", "web"], { FAKE_BUILD_DIRTY: "1" });
  assert.equal(out.status, 1);
  assert.match(out.stderr, new RegExp(`pill-build\\.json says .*not commit ${r.sha} clean`));
  assert.deepEqual([...of(r, "ssh"), ...of(r, "scp")], []);
  untouched(r);
});

test("hub with web and --reload restart swaps the web folder, restarts the unit and checks health", { skip: linuxOnly }, () => {
  const r = newRun();
  const out = deploy(r, ["hub", ...hostArgs(r), "--targets", "web,hub", "--reload", "restart"]);
  assert.equal(out.status, 0, out.stderr);
  const ts = tsOf(out.stdout);
  assert.equal(read(join(r.web, "index.html")), "<!doctype html><title>new</title>\n");
  assert.equal(read(join(`${r.web}.bak-${ts}`, "index.html")), "old web\n");
  assert.deepEqual(JSON.parse(read(join(r.web, "pill-build.json"))), { commit: r.sha, dirty: false });
  assert.deepEqual(signals(r), ["systemctl restart pill-hub"]);
  assert.ok(!r.procs().includes(102));
  assert.ok(of(r, "curl").length >= 2);
  assert.match(out.stdout, /pill-build\.json \{"commit":"[0-9a-f]{40}","dirty":false\}/);
});

test("health gates the deploy: no answer, an unhealthy phase, another commit, or a hub that falls over in the hold", { skip: linuxOnly }, () => {
  const v = (version, phase = "healthy") => `{"ok":true,"phase":"${phase}","version":"${version}"}`;
  const cases = [
    [["FAIL"], {}, /pill-hub is not healthy at http:\/\/127\.0\.0\.1:7420\/healthz after 1s: no answer/],
    [[v("0.1.0-x", "starting")], {}, /is not healthy .*"phase":"starting"/],
    [[v("0.1.0-000000000000")], {}, /version is not the deployed commit [0-9a-f]{12}/],
    [null, { PILL_DEPLOY_HEALTH_HOLD: "1" }, /pill-hub was healthy, then not 1s later/],
  ];
  for (const [seq, env, re] of cases) {
    const r = newRun();
    const sha12 = r.sha.slice(0, 12);
    writeFileSync(join(r.fake, "healthz.seq"), `${(seq ?? [v(`0.1.0-${sha12}`), "FAIL"]).join("\n")}\n`);
    const out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub"], { PILL_DEPLOY_RELOAD_WAIT: "1", ...env });
    assert.equal(out.status, 1, out.stderr);
    assert.match(out.stderr, re);
    assert.match(out.stderr, /roll back with:\n.*pill-deploy rollback --host deploy@hub\.example --backup \d{8}T\d{6}Z-[0-9a-f]{4} /);
  }
});

test("no pill-hub seen but one answers /healthz: refused before any change, naming --reload restart and none", { skip: linuxOnly }, () => {
  const r = newRun();
  // It runs, but not where this looks (/proc hidepid, another name): it
  // would never be signalled, and a crash loop never answers healthy.
  writeFileSync(join(r.fake, "cg/system.slice/pill-hub.service/cgroup.procs"), "100\n101\n103\n");
  const out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub"], { FAKE_NO_WATCHDOG: "1", FAKE_HUB_INVISIBLE: "1" });
  assert.equal(out.status, 1);
  assert.match(out.stderr, /a hub answers at http:\/\/127\.0\.0\.1:7420\/healthz but none is visible in pill-hub's cgroup \(hidepid\? another name\?\); use --reload restart \(or --reload none to only put the files in place\); nothing changed/);
  untouched(r);
  assert.match(read(join(r.logs, readdirSync(r.logs)[0])), /a hub answers at/, "the failed run's log is kept");
});

test("a pill-hub that exits just as it is signalled is waited for, not failed on", { skip: linuxOnly }, () => {
  const r = newRun();
  const out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub"], { FAKE_KILL_ESRCH: "1" });
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stderr, /pill-hub 102 was gone before the HUP; waiting for the next one/);
  assert.deepEqual(r.procs().filter((p) => r.comm(p) === "pill-hub"), [104]);
});

test("a pill-hub that is there but cannot be signalled fails at once with the reason, and keeps the log", { skip: linuxOnly }, () => {
  const r = newRun();
  const began = Date.now();
  const out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub"], { FAKE_KILL_EPERM: "1", PILL_DEPLOY_RELOAD_WAIT: "30" });
  assert.equal(out.status, 1);
  assert.ok(Date.now() - began < 20000, "no wait for a restart that cannot come");
  assert.match(out.stderr, /could not HUP pill-hub 102: kill: \(102\) - Operation not permitted\. The new files are in place: roll back, or HUP it as its owner/);
  assert.match(out.stderr, /roll back with:/);
  assert.match(read(join(r.bin, "pill-hub")), /^# fake pill-hub new/m);
  const ts = out.stderr.match(/--backup (\d{8}T\d{6}Z-[0-9a-f]{4})/)[1];
  assert.match(read(join(r.logs, `pill-deploy-pill-hub-${ts}.log`)), /Operation not permitted/);
});

test("a root-owned pill-hub whose sudo kill is refused fails at once with sudo's reason", { skip: linuxOnly || (asRoot && "as root, no sudo") }, () => {
  const r = newRun();
  const out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub"], { FAKE_HUB_ROOT_OWNED: "1", FAKE_SUDO_FAIL_KILL: "1", PILL_DEPLOY_RELOAD_WAIT: "30" });
  assert.equal(out.status, 1);
  assert.ok(of(r, "sudo").includes("sudo true"), "pre-flight checked sudo");
  assert.ok(of(r, "sudo").includes("sudo env kill -HUP 102"));
  assert.match(out.stderr, /could not HUP pill-hub 102: sudo: a password is required/);
});

test("a dropped ssh is said as a lost connection, and the deploy finishes on the host", { skip: linuxOnly }, async () => {
  const r = newRun();
  const out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub"], { FAKE_SSH_DROP: "1" });
  assert.equal(out.status, 255, out.stderr);
  assert.match(out.stderr, /connection lost; the deploy continues on deploy@hub\.example\. Its log: pill-deploy-pill-hub-\S+\.log/);
  assert.match(out.stderr, /If it does not come up, roll back with: .*pill-deploy rollback --host deploy@hub\.example --backup /);
  assert.doesNotMatch(out.stderr, /the deploy on deploy@hub\.example failed/);
  await until(() => readdirSync(r.tmp).length === 0 && /^# fake pill-hub new/m.test(read(join(r.bin, "pill-hub"))));
  await until(() => of(r, "curl").length >= 2);
  assert.deepEqual(signals(r), ["kill -HUP 102"]);
});

test("a HUP whose pill-hub never comes back fails, saying how to roll back", { skip: linuxOnly }, () => {
  const r = newRun();
  const out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub"], { FAKE_HUB_NO_RESTART: "1", PILL_DEPLOY_RELOAD_WAIT: "1" });
  assert.equal(out.status, 1);
  assert.match(out.stderr, /pill-hub has no new pill-hub after 1s/);
  assert.match(out.stderr, /roll back with:/);
});

test("a second deploy of the same service waits for no one: the lock refuses it", { skip: linuxOnly }, async () => {
  const r = newRun();
  const ready = join(r.run, "locked");
  const holder = spawn("bash", ["-c", `exec 9>>"$1/pill-deploy-pill-hub.lock"; flock 9; touch "$2"; sleep 60`, "_", r.lock, ready], { detached: true, stdio: "ignore" });
  try {
    await until(() => existsSync(ready));
    const out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub"]);
    assert.equal(out.status, 1);
    assert.match(out.stderr, /another pill-deploy is deploying pill-hub on this host .*nothing changed/);
    untouched(r);
  } finally {
    process.kill(-holder.pid, "SIGKILL");
  }
});

test("old backups beyond --keep-backups are pruned; folders not named like a backup are not", { skip: linuxOnly }, () => {
  const r = newRun();
  for (const s of ["20200101T000000Z-0001", "20200101T000000Z-0002", "20200101T000000Z-0003", "manual"]) mkdirSync(`${r.bin}.bak-${s}`);
  const out = deploy(r, ["hub", ...hostArgs(r), "--targets", "cli", "--keep-backups", "2"]);
  assert.equal(out.status, 0, out.stderr);
  const ts = tsOf(out.stdout);
  assert.deepEqual(baks(r.bin), ["bin.bak-20200101T000000Z-0003", `bin.bak-${ts}`, "bin.bak-manual"].sort());
  assert.deepEqual(signals(r), [], "the CLI alone needs no reload");
});

test("a dropped ssh mid-install never pulls the folder from under the worker: it finishes the deploy", { skip: linuxOnly }, () => {
  const r = newRun();
  // tail loses its output at once, and each install on the host takes a
  // second: the start half must wait for the worker, not remove its inputs.
  const out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub,sendblue"], { FAKE_TAIL_DROP: "1", FAKE_INSTALL_SLOW: "1" });
  assert.equal(out.status, 0, out.stderr);
  assert.doesNotMatch(out.stderr, /every program runs here|installed /, "the worker's log did not reach here");
  assert.match(out.stderr, /pill-deploy@\S+: its log is kept as \S+\/pill-deploy-pill-hub-\S+\.log/);
  assert.match(read(join(r.bin, "pill-hub")), /^# fake pill-hub new/m);
  assert.match(read(join(r.bin, "pill-sendblue")), /^# fake pill-sendblue new/m);
  assert.deepEqual(signals(r), ["kill -HUP 102"]);
  assert.ok(of(r, "curl").length >= 2, "and its health was checked");
  assert.deepEqual(readdirSync(r.tmp), [], "the folder goes once the worker is done");
  // Nobody saw it end, so its log is kept.
  const ts = tsOf(out.stdout);
  assert.match(read(join(r.logs, `pill-deploy-pill-hub-${ts}.log`)), /every program runs here[\s\S]*deployed/);
});

test("a hub that crashes at start is rolled back: files restored, no HUP, the watchdog's next pill-hub must be healthy", { skip: linuxOnly }, () => {
  const r = newRun();
  // A build that never stays up: the HUP takes the old hub down, and the
  // watchdog cannot keep the new one running.
  let out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub"], { FAKE_BUILD_TAG: "crash", PILL_DEPLOY_RELOAD_WAIT: "1" });
  assert.equal(out.status, 1);
  assert.match(out.stderr, /pill-hub has no new pill-hub after 1s/);
  assert.match(out.stderr, /add --reload restart, or --reload none/);
  assert.deepEqual(r.procs().filter((p) => r.comm(p) === "pill-hub"), [], "no pill-hub runs: the watchdog is between restarts");
  const ts = out.stderr.match(/--backup (\d{8}T\d{6}Z-[0-9a-f]{4})/)[1];
  writeFileSync(r.log, "");

  out = deploy(r, ["rollback", ...hostArgs(r), "--backup", ts]);
  assert.equal(out.status, 0, out.stderr);
  assert.equal(read(join(r.bin, "pill-hub")), "old hub\n");
  assert.match(out.stderr, /active and no pill-hub runs .*no HUP/);
  assert.deepEqual(of(r, "kill"), [], "nothing to signal");
  assert.deepEqual(r.procs().filter((p) => r.comm(p) === "pill-hub").length, 1, "the watchdog started the old hub again");
  assert.ok(of(r, "curl").length >= 2, "and it had to come up healthy");
});

test("a rollback wakes a watchdog holding after a broken build (phase rolled_back) with a HUP to the main process", { skip: linuxOnly }, () => {
  const r = newRun();
  // A build that never comes up, into which the watchdog reloads: it puts
  // the databases back and holds the address with no pill-hub, until the
  // next HUP.
  let out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub"], { FAKE_BUILD_TAG: "crash", FAKE_WATCHDOG_HOLDS: "1", PILL_DEPLOY_RELOAD_WAIT: "1" });
  assert.equal(out.status, 1);
  assert.match(out.stderr, /pill-hub has no new pill-hub after 1s: its pill-watchdog holds with none \(phase rolled_back\)/);
  assert.equal(read(join(r.fake, "unit/holding")).trim(), "rolled_back");
  const ts = out.stderr.match(/--backup (\d{8}T\d{6}Z-[0-9a-f]{4})/)[1];
  writeFileSync(r.log, "");

  // The rollback puts the old build back and wakes the watchdog at once,
  // rather than wait out PILL_DEPLOY_RELOAD_WAIT for a pill-hub that would
  // never come.
  const began = Date.now();
  out = deploy(r, ["rollback", ...hostArgs(r), "--backup", ts], { PILL_DEPLOY_RELOAD_WAIT: "60" });
  assert.equal(out.status, 0, out.stderr);
  assert.ok(Date.now() - began < 30000, "woken, not waited for");
  assert.equal(read(join(r.bin, "pill-hub")), "old hub\n");
  assert.match(out.stderr, /pill-watchdog holds with no pill-hub \(phase rolled_back\): its main process gets the HUP/);
  assert.match(out.stderr, /pill-hub's pill-watchdog held with no pill-hub \(phase rolled_back\): HUP sent to its main process 100/);
  assert.deepEqual(signals(r), ["systemctl kill --signal=HUP --kill-whom=main pill-hub"], "the main process only, once");
  assert.deepEqual(r.procs().slice(0, 2), [100, 101], "the watchdog and the gateway stayed up");
  assert.equal(r.procs().filter((p) => r.comm(p) === "pill-hub").length, 1, "the watchdog started the old hub again");
  assert.ok(!existsSync(join(r.fake, "unit/holding")));
  assert.match(out.stderr, /healthy: \{"ok":true,"phase":"healthy","version":"0\.1\.0-old"\}/);
});

test("a watchdog that goes into its rolled_back hold after the HUP is woken once while the deploy waits", { skip: linuxOnly }, () => {
  // The hold comes after the pill-hub was found and signalled: woken once,
  // and the pill-hub it then starts is the one checked.
  let r = newRun();
  let out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub"], { FAKE_HOLD_AFTER_HUP: "1", PILL_DEPLOY_RELOAD_WAIT: "5" });
  assert.equal(out.status, 0, out.stderr);
  assert.deepEqual(signals(r), ["kill -HUP 102", "systemctl kill --signal=HUP --kill-whom=main pill-hub"]);
  assert.match(out.stderr, /pill-hub's pill-watchdog held with no pill-hub \(phase rolled_back\): HUP sent to its main process 100/);
  assert.deepEqual(r.procs().slice(0, 2), [100, 101], "the watchdog and the gateway stayed up");
  assert.deepEqual(r.procs().filter((p) => r.comm(p) === "pill-hub"), [104]);
  assert.match(out.stderr, new RegExp(`healthy: \\{"ok":true,"phase":"healthy","version":"0\\.1\\.0-${r.sha.slice(0, 12)}"\\}`));

  // The build itself does not come up: woken once only, then the wait
  // runs out and says it holds.
  r = newRun();
  out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub"], { FAKE_BUILD_TAG: "crash", FAKE_WATCHDOG_HOLDS: "1", PILL_DEPLOY_RELOAD_WAIT: "2" });
  assert.equal(out.status, 1);
  assert.deepEqual(signals(r), ["kill -HUP 102", "systemctl kill --signal=HUP --kill-whom=main pill-hub"], "one HUP to the main process, not one a second");
  assert.match(out.stderr, /pill-hub has no new pill-hub after 2s: its pill-watchdog holds with none \(phase rolled_back\), as the build it ran did not come up; its databases are put back\. Roll back, or put a fixed build in place and HUP pill-hub's main process/);
  assert.match(out.stderr, /roll back with:/);
  assert.equal(read(join(r.fake, "unit/holding")).trim(), "rolled_back");
});

test("with no pill-hub and a holding page that is not rolled_back, the main process is not signalled: the deploy waits", { skip: linuxOnly }, () => {
  for (const phase of ["crashed", "starting"]) {
    const r = newRun();
    // The watchdog is between restarts of a hub that fails to start: it
    // starts the next one by itself, so nothing is signalled.
    writeFileSync(join(r.fake, "cg/system.slice/pill-hub.service/cgroup.procs"), "100\n101\n103\n");
    put(r.fake, "unit/holding", `${phase}\n`);
    const out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub"], { FAKE_NO_WATCHDOG: "1", PILL_DEPLOY_RELOAD_WAIT: "1" });
    assert.equal(out.status, 1, phase);
    assert.match(out.stderr, /active and no pill-hub runs \(its watchdog is restarting it\?\): no HUP/, phase);
    assert.match(out.stderr, /no pill-hub runs in pill-hub now: no HUP; waiting for the one its watchdog starts/, phase);
    assert.match(out.stderr, /pill-hub has no new pill-hub after 1s/, phase);
    assert.deepEqual(signals(r), [], `${phase}: neither pill-hub nor the main process signalled`);
    assert.deepEqual(r.procs(), [100, 101, 103], phase);
  }
});

test("more than one pill-hub in the unit is refused before any change, naming --reload restart and none", { skip: linuxOnly }, () => {
  const r = newRun();
  put(r.fake, "proc/150/comm", "pill-hub\n");
  writeFileSync(join(r.fake, "cg/system.slice/pill-hub.service/cgroup.procs"), "100\n101\n102\n103\n150\n");
  const out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub"]);
  assert.equal(out.status, 1);
  assert.match(out.stderr, /found 2 pill-hub processes in pill-hub's cgroup, not one; use --reload restart \(or --reload none to only put the files in place\); nothing changed/);
  untouched(r);
});

test("the HUP goes to the pill-hub running at that moment, found again after the files changed", { skip: linuxOnly }, () => {
  const r = newRun();
  // Between pre-flight (hub 102) and the HUP, the hub restarts on its own
  // (as 104): signalling 102 would fail with no such process.
  const out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub"], { FAKE_HUB_MOVES: "1" });
  assert.equal(out.status, 0, out.stderr);
  assert.deepEqual(of(r, "kill"), ["kill -HUP 104"]);
  assert.deepEqual(r.procs().filter((p) => r.comm(p) === "pill-hub"), [105]);
});

test("a folder given with a trailing / keeps its backups beside it, not inside it", { skip: linuxOnly }, () => {
  const r = newRun();
  const out = deploy(r, ["web", "--host", "deploy@hub.example", "--web-dir", `${r.web}/`]);
  assert.equal(out.status, 0, out.stderr);
  const ts = tsOf(out.stdout);
  assert.equal(read(join(`${r.web}.bak-${ts}`, "index.html")), "old web\n");
  assert.deepEqual(readdirSync(r.web).sort(), ["index.html", "pill-build.json"]);
  assert.match(out.stdout, new RegExp(`--web-dir ${r.web} `));
});

test("the warm source is updated in place: target/ kept, the next commit's files copied over", { skip: linuxOnly }, () => {
  const r = newRun();
  let out = deploy(r, ["warm"]);
  assert.equal(out.status, 0, out.stderr);
  // A file of the warm build the deploy has no reason to touch.
  const marker = join(r.fake, "bases/pill-deploy-warm/pill-src/pill/target/warm-marker");
  writeFileSync(marker, "warm\n");
  put(r.repo, "pill/plugins/sendblue/icon.svg", "<svg>2</svg>\n");
  rmSync(join(r.repo, "pill/plugins/linq/icon.svg"));
  git(r.repo, "commit", "-q", "-am", "next");
  const next = git(r.repo, "rev-parse", "HEAD");
  writeFileSync(r.log, "");
  out = deploy(r, ["hub", ...hostArgs(r), "--targets", "sendblue", "--ref", "main"]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stderr, /home-rust: VM hsb_2 ready/);
  assert.equal(read(join(r.box, "pill-src/pill/target/warm-marker")), "warm\n", "target/ is where it was");
  assert.equal(read(join(r.box, "pill-src/pill/plugins/sendblue/icon.svg")), "<svg>2</svg>\n");
  assert.ok(!existsSync(join(r.box, "pill-src/pill/plugins/linq/icon.svg")), "a file gone from the commit is gone");
  assert.ok(read(join(r.fake, "scripts.log")).includes(`PILL_BUILD_COMMIT=${next} `), "the new commit said to the build");
  assert.ok(!calls(r).some((c) => c.startsWith("tools ")), "warm: no tools again");
});

// --- web ---

test("web skips npm ci while package-lock.json is unchanged, reruns it when it changes, and never signals the hub", { skip: linuxOnly }, () => {
  const r = newRun();
  let out = deploy(r, ["warm"]);
  assert.equal(out.status, 0, out.stderr);
  writeFileSync(r.log, "");

  out = deploy(r, ["web", "--host", "deploy@hub.example", "--web-dir", r.web]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stderr, /VM hsb_2$/m);
  assert.ok(!calls(r).some((c) => c.startsWith("tools ")), "booted from the warm base");
  const npm = of(r, "npm");
  assert.equal(npm.filter((c) => c.startsWith("npm ci ")).length, 0, npm.join("\n"));
  assert.equal(npm.filter((c) => c.startsWith("npm run build ")).length, 2);
  assert.match(out.stderr, /client\/sync: package-lock\.json unchanged, npm ci skipped/);
  assert.match(out.stderr, /client\/app: package-lock\.json unchanged, npm ci skipped/);
  assert.equal(of(r, "cargo").length, 0);
  assert.deepEqual([...signals(r), ...of(r, "curl")], [], "the hub is not signalled");
  const ts = tsOf(out.stdout);
  assert.equal(read(join(r.web, "index.html")), "<!doctype html><title>new</title>\n");
  assert.equal(read(join(`${r.web}.bak-${ts}`, "index.html")), "old web\n");
  assert.equal(read(join(r.bin, "pill-hub")), "old hub\n");
  assert.deepEqual(baks(r.bin), []);
  assert.match(out.stdout, new RegExp(`pill-build\\.json \\{"commit":"${r.sha}","dirty":false\\}`));

  // A new lockfile in the app: npm ci there, and only there.
  put(r.repo, "pill/client/app/package-lock.json", '{"name":"@pill/app","lockfileVersion":3,"v":2}\n');
  git(r.repo, "commit", "-q", "-am", "app lock");
  writeFileSync(r.log, "");
  out = deploy(r, ["web", "--host", "deploy@hub.example", "--web-dir", r.web, "--ref", "main"]);
  assert.equal(out.status, 0, out.stderr);
  const ci = of(r, "npm").filter((c) => c.startsWith("npm ci "));
  assert.equal(ci.length, 1, ci.join("\n"));
  assert.match(ci[0], /\/client\/app$/);
  assert.deepEqual(signals(r), []);
});

test("web from a --dir builds what is in the folder", { skip: linuxOnly }, () => {
  const r = newRun();
  writeFileSync(join(r.repo, "pill/client/app/scratch.txt"), "work in progress\n");
  const out = deploy(r, ["web", "--host", "deploy@hub.example", "--web-dir", r.web, "--dir", r.repo]);
  assert.equal(out.status, 0, out.stderr);
  assert.ok(of(r, "home-rust").some((c) => c.startsWith(`home-rust new ${r.repo} `)), "the folder itself is the source");
  assert.equal(read(join(r.box, "pill-src/pill/client/app/scratch.txt")), "work in progress\n");
  assert.doesNotMatch(read(join(r.fake, "scripts.log")), /PILL_BUILD_COMMIT|PILL_GIT_SHA/, "no commit said for a --dir");
  // No history on the VM, so the stamp names no commit.
  assert.deepEqual(JSON.parse(read(join(r.web, "pill-build.json"))), { commit: null, dirty: null });
});

// --- rollback ---

test("rollback puts back exactly what the deploy replaced, removes what it added, and HUPs pill-hub", { skip: linuxOnly }, () => {
  const r = newRun();
  let out = deploy(r, ["hub", ...hostArgs(r), "--targets", "hub,sendblue"]);
  assert.equal(out.status, 0, out.stderr);
  const ts = tsOf(out.stdout);
  // A later deploy of the CLI alone, which the rollback must leave be.
  out = deploy(r, ["hub", ...hostArgs(r), "--targets", "cli"], { FAKE_BUILD_TAG: "later" });
  assert.equal(out.status, 0, out.stderr);
  writeFileSync(r.log, "");

  out = deploy(r, ["rollback", ...hostArgs(r), "--backup", ts]);
  assert.equal(out.status, 0, out.stderr);
  assert.equal(read(join(r.bin, "pill-hub")), "old hub\n");
  assert.ok(!existsSync(join(r.bin, "pill-sendblue")), "the deploy added it; the rollback takes it away");
  assert.match(read(join(r.bin, "pill")), /^# fake pill later/m, "a later deploy's program is left alone");
  assert.equal(read(join(r.bin, "pill-gateway")), "old gateway\n");
  assert.ok(!existsSync(join(r.bin, "pill-hub.bak-20250101.bak")));
  assert.equal(read(join(r.plugins, "sendblue/pill-plugin.json")), '{"version":"old"}\n');
  const now = out.stdout.match(/undo: .*--backup (\d{8}T\d{6}Z-[0-9a-f]{4})/)[1];
  assert.notEqual(now, ts);
  assert.equal(read(join(`${r.bin}.bak-${now}`, "MANIFEST")), "replaced pill-hub\nreplaced pill-sendblue\n");
  assert.match(read(join(`${r.bin}.bak-${now}`, "pill-hub")), /^# fake pill-hub new/m);
  assert.equal(read(join(`${r.bin}.bak-${ts}`, "pill-hub")), "old hub\n", "the backup itself stays");
  assert.match(out.stderr, /--reload hup/);
  assert.equal(of(r, "kill").length, 1);
  assert.match(of(r, "kill")[0], /^kill -HUP \d+$/);
  assert.ok(of(r, "curl").length >= 2, "health is checked after a rollback too");
  assert.deepEqual(of(r, "home-rust"), [], "a rollback needs no VM");
  assert.deepEqual(readdirSync(r.tmp), []);

  // The undo puts the deploy back.
  out = deploy(r, ["rollback", ...hostArgs(r), "--backup", now]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(read(join(r.bin, "pill-hub")), /^# fake pill-hub new/m);
  assert.match(read(join(r.bin, "pill-sendblue")), /^# fake pill-sendblue new/m);

  out = deploy(r, ["rollback", ...hostArgs(r), "--backup", "20000101T000000Z"]);
  assert.equal(out.status, 1);
  assert.match(out.stderr, /no backup 20000101T000000Z/);
});

test("a web-only rollback restores the web folder and signals nothing", { skip: linuxOnly }, () => {
  const r = newRun();
  let out = deploy(r, ["web", "--host", "deploy@hub.example", "--web-dir", r.web]);
  assert.equal(out.status, 0, out.stderr);
  const ts = tsOf(out.stdout);
  writeFileSync(r.log, "");
  out = deploy(r, ["rollback", ...hostArgs(r), "--backup", ts]);
  assert.equal(out.status, 0, out.stderr);
  assert.equal(read(join(r.web, "index.html")), "old web\n");
  assert.match(out.stderr, /--reload none/);
  assert.deepEqual([...signals(r), ...of(r, "curl")], []);
});

test("a rollback of the CLI alone signals nothing", { skip: linuxOnly }, () => {
  const r = newRun();
  let out = deploy(r, ["hub", ...hostArgs(r), "--targets", "cli"]);
  assert.equal(out.status, 0, out.stderr);
  const ts = tsOf(out.stdout);
  writeFileSync(r.log, "");
  out = deploy(r, ["rollback", ...hostArgs(r), "--backup", ts]);
  assert.equal(out.status, 0, out.stderr);
  assert.equal(read(join(r.bin, "pill")), "old cli\n");
  assert.match(out.stderr, /--reload none/);
  assert.deepEqual([...signals(r), ...of(r, "curl")], []);
});

test("a backup an older pill-deploy made, without a MANIFEST, puts back its programs and nothing loose", { skip: linuxOnly }, () => {
  const r = newRun();
  const old = `${r.bin}.bak-20261201T000000Z`;
  put(old, "pill-hub", "legacy hub\n", 0o755);
  put(old, "pill-hub.bak-20250101", "a loose old copy\n", 0o755);
  mkdirSync(join(old, "zz-a-folder"));
  writeFileSync(join(r.bin, "pill-hub"), "current hub\n");
  const out = deploy(r, ["rollback", ...hostArgs(r), "--backup", "20261201T000000Z"]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stderr, /has no MANIFEST: putting back each program in it/);
  assert.equal(read(join(r.bin, "pill-hub")), "legacy hub\n");
  assert.equal(read(join(r.bin, "pill-hub.bak-20250101")), "a loose old copy\n");
  assert.equal(read(join(r.bin, "pill")), "old cli\n");
});

// --- node ---

function nodeRun({ live = "old node\n" } = {}) {
  const r = newRun();
  r.nodeBin = join(r.home, ".pill/bin/pill-node");
  put(r.home, ".pill/bin/pill-node", live, 0o755);
  r.artifact = join(r.run, "pill-node-built");
  put(r.run, "pill-node-built", "new node\n", 0o755);
  return r;
}

test("node refuses a swap without --allow-interrupt and touches nothing", { skip: noTools }, () => {
  const r = nodeRun();
  for (const args of [["node", "--artifact", r.artifact], ["node", "--swap", "--artifact", r.artifact], ["node", "--swap", "--use-staged"]]) {
    const out = deploy(r, args);
    assert.equal(out.status, 3, args.join(" "));
    assert.match(out.stderr, /refusing to swap pill-node: .*interrupts every running thread/);
    assert.match(out.stderr, /--allow-interrupt/);
  }
  assert.deepEqual(calls(r), []);
  assert.equal(read(r.nodeBin), "old node\n");
  assert.ok(!existsSync(`${r.nodeBin}.new`));
});

test("node --stage-only signs, says as what, and stages <bin>.new without launchctl or the running program", { skip: noTools }, () => {
  const r = nodeRun();
  const out = deploy(r, ["node", "--stage-only", "--allow-adhoc", "--artifact", r.artifact]);
  assert.equal(out.status, 0, out.stderr);
  assert.equal(read(`${r.nodeBin}.new`), "new node\n");
  assert.equal(read(`${r.nodeBin}.new.sha256`), `${sha256(r.artifact)}  pill-node.new\n`);
  assert.equal(read(r.nodeBin), "old node\n");
  assert.match(out.stderr, /signing as ad hoc \(-\)/);
  assert.match(out.stderr, /staged .*, signed ad hoc \(-\)/);
  const cs = of(r, "codesign");
  assert.ok(cs.some((c) => /--sign - --identifier dev\.pill\.node /.test(c)), cs.join("\n"));
  assert.ok(!cs.some((c) => /--options runtime|--entitlements/.test(c)), "ad hoc: no hardened runtime, no entitlements");
  assert.ok(cs.some((c) => c.startsWith("codesign --verify --strict ")));
  assert.equal(of(r, "launchctl").length, 0);
  assert.match(out.stdout, /--swap --use-staged --allow-interrupt/);
});

test("node builds in pill/, from --dir or from a --ref copied into its cache", { skip: noTools }, () => {
  let r = nodeRun();
  let out = deploy(r, ["node", "--stage-only", "--allow-adhoc", "--dir", r.repo], { FAKE_UNAME_S: "Darwin" });
  assert.equal(out.status, 0, out.stderr);
  assert.deepEqual(of(r, "cargo"), [`cargo build --release --locked --manifest-path crates/node/Cargo.toml --bin pill-node @ ${r.repo}/pill`]);
  assert.match(read(`${r.nodeBin}.new`), /^# fake pill-node new/m);

  r = nodeRun();
  out = deploy(r, ["node", "--stage-only", "--allow-adhoc", "--ref", "main"], { FAKE_UNAME_S: "Darwin" });
  assert.equal(out.status, 0, out.stderr);
  const cache = join(r.home, ".cache/pill-deploy/node-src");
  assert.deepEqual(of(r, "cargo"), [`cargo build --release --locked --manifest-path crates/node/Cargo.toml --bin pill-node @ ${cache}/pill`]);
  assert.ok(existsSync(join(cache, "pill/crates/node/Cargo.toml")));
  assert.match(read(`${r.nodeBin}.new`), /^# fake pill-node new/m);

  // An app's pill-printenv is built with the node, in the one call that says the version; a bare node's build asks for
  // the node alone, above.
  const nodeCall = "cargo build --release --locked --manifest-path crates/node/Cargo.toml --bin pill-node --bin pill-printenv";
  r = nodeRun();
  const cua = join(r.run, "cua");
  put(cua, "cua-driver", "cua\n", 0o755);
  out = deploy(r, ["node", "--app", "--stage-only", "--allow-adhoc", "--dir", r.repo, "--cua-dir", cua, "--dry-run"], { FAKE_UNAME_S: "Darwin" });
  assert.equal(out.status, 0, out.stderr);
  assert.ok(out.stdout.includes(`(cd pill && ${nodeCall})`), out.stdout);
  out = deploy(r, ["node", "--app", "--stage-only", "--allow-adhoc", "--dir", r.repo, "--cua-dir", cua], { FAKE_UNAME_S: "Darwin" });
  assert.deepEqual(of(r, "cargo"), [`${nodeCall} @ ${r.repo}/pill`, `cargo build --release --locked -p pill-plugin --bin pill-zoho-cliq --bin pill-dropbox-sign --bin pill-quickbooks @ ${r.repo}/pill`], out.stderr);

  // Not on macOS, only --artifact.
  out = deploy(r, ["node", "--stage-only", "--allow-adhoc", "--dir", r.repo], { FAKE_UNAME_S: "Linux" });
  assert.equal(out.status, 1);
  assert.match(out.stderr, /pill-node is built on macOS; give --artifact on Linux/);
});

test("node --swap --allow-interrupt keeps a backup, moves the new one in and restarts the LaunchAgent", { skip: noTools }, () => {
  const r = nodeRun();
  const out = deploy(r, ["node", "--swap", "--allow-interrupt", "--allow-adhoc", "--artifact", r.artifact]);
  assert.equal(out.status, 0, out.stderr);
  assert.equal(read(r.nodeBin), "new node\n");
  assert.ok(!existsSync(`${r.nodeBin}.new`) && !existsSync(`${r.nodeBin}.new.sha256`));
  const bak = readdirSync(join(r.nodeBin, "..")).filter((n) => n.startsWith("pill-node.bak-"));
  assert.equal(bak.length, 1);
  assert.equal(read(join(r.nodeBin, "..", bak[0])), "old node\n");
  const uid = process.getuid();
  assert.deepEqual(of(r, "launchctl"), [`launchctl kickstart -k gui/${uid}/dev.pill.node`, `launchctl print gui/${uid}/dev.pill.node`]);
  assert.match(out.stdout, new RegExp(`rollback: .*node --bin ${r.nodeBin} --artifact ${r.nodeBin}\\.${bak[0].split(".").pop()} --no-sign --swap --allow-interrupt --allow-adhoc --allow-adhoc-downgrade --allow-team-change$`, "m"));
  assert.match(out.stdout, /^signature: Identifier=dev\.pill\.node TeamIdentifier=not set entitlements: none$/m);
  assert.doesNotMatch(out.stdout, /NOTICE/);
});

test("node says how to roll back when the LaunchAgent does not come back", { skip: noTools }, () => {
  const r = nodeRun();
  const out = deploy(r, ["node", "--swap", "--allow-interrupt", "--allow-adhoc", "--artifact", r.artifact], { FAKE_AGENT_DOWN: "1", PILL_DEPLOY_NODE_WAIT: "1" });
  assert.equal(out.status, 1);
  assert.match(out.stderr, /dev\.pill\.node is not running after 1s/);
  assert.match(out.stderr, /roll back with: .*node --bin .* --artifact .*pill-node\.bak-\S+ --no-sign --swap --allow-interrupt/);
});

test("node refuses an ad hoc pill-node over a Developer ID one unless --allow-adhoc or --allow-adhoc-downgrade", { skip: noTools }, () => {
  const r = nodeRun({ live: "old node devid\n" });
  let out = deploy(r, ["node", "--stage-only", "--allow-adhoc", "--artifact", r.artifact]);
  assert.equal(out.status, 0, out.stderr);
  out = deploy(r, ["node", "--swap", "--use-staged", "--allow-interrupt"]);
  assert.equal(out.status, 3);
  assert.match(out.stderr, /is signed with a Developer ID \(team EXAMPLE123\) and .*pill-node\.new is ad hoc/);
  assert.equal(read(r.nodeBin), "old node devid\n");
  assert.equal(of(r, "launchctl").length, 0);

  assert.match(out.stderr, /--allow-adhoc;/);
  out = deploy(r, ["node", "--swap", "--use-staged", "--allow-interrupt", "--allow-adhoc-downgrade"]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stderr, /over one signed by team EXAMPLE123 \(--allow-adhoc-downgrade\)/);
  assert.equal(read(r.nodeBin), "new node\n");
  assert.doesNotMatch(out.stdout, /NOTICE/);

  // --allow-adhoc does the same.
  const r2 = nodeRun({ live: "old node devid\n" });
  out = deploy(r2, ["node", "--swap", "--allow-interrupt", "--allow-adhoc", "--artifact", r2.artifact]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stderr, /over one signed by team EXAMPLE123 \(--allow-adhoc\)/);
  assert.equal(read(r2.nodeBin), "new node\n");
});

test("node copies the build from where cargo put it, a relative CARGO_TARGET_DIR included", { skip: noTools }, () => {
  const r = nodeRun();
  const out = deploy(r, ["node", "--stage-only", "--allow-adhoc", "--dir", r.repo], { FAKE_UNAME_S: "Darwin", CARGO_TARGET_DIR: "elsewhere/target" });
  assert.equal(out.status, 0, out.stderr);
  assert.ok(existsSync(join(r.repo, "pill/elsewhere/target/release/pill-node")));
  assert.match(read(`${r.nodeBin}.new`), /^# fake pill-node new/m);
});

test("node reads the team at codesign -dvv and refuses another team's pill-node unless --allow-team-change", { skip: noTools }, () => {
  const r = nodeRun({ live: "old node devid\n" });
  writeFileSync(r.artifact, "new node devid-other\n");
  let out = deploy(r, ["node", "--swap", "--allow-interrupt", "--no-sign", "--artifact", r.artifact]);
  assert.equal(out.status, 3);
  assert.match(out.stderr, /is signed by team EXAMPLE123 and .*pill-node\.new by team OTHERTEAM9/);
  assert.ok(of(r, "codesign").some((c) => c.startsWith("codesign -dvv ")), "the Authority chain is only at -dvv");
  assert.equal(read(r.nodeBin), "old node devid\n");
  out = deploy(r, ["node", "--swap", "--use-staged", "--allow-interrupt", "--allow-team-change"]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stderr, /team OTHERTEAM9 over one of team EXAMPLE123 \(--allow-team-change\)/);
  assert.equal(read(r.nodeBin), "new node devid-other\n");
  assert.match(out.stdout, /NOTICE \(once\): .* is now signed by team OTHERTEAM9; before, it was team EXAMPLE123\./);
});

test("node holds a pill-node signed by a self-signed certificate to its designated requirement, as a team's", { skip: noTools }, () => {
  const ss = String.raw`a certificate of no team \(designated => identifier "dev\.pill\.node" and certificate root = H"aaaa"\)`;
  // Over a Developer ID one: another signer, refused without --allow-team-change.
  let r = nodeRun({ live: "old node devid\n" });
  writeFileSync(r.artifact, "new node selfsigned\n");
  let out = deploy(r, ["node", "--swap", "--allow-interrupt", "--no-sign", "--artifact", r.artifact]);
  assert.equal(out.status, 3, out.stderr);
  assert.match(out.stderr, new RegExp(`is signed by team EXAMPLE123 and .*pill-node\\.new by ${ss}\\.`));
  assert.ok(of(r, "codesign").some((c) => c.startsWith("codesign -d -r- ")), "its designated requirement is read");
  assert.equal(read(r.nodeBin), "old node devid\n");
  // The same certificate over it: swapped, neither ad hoc nor a team change.
  r = nodeRun({ live: "old node selfsigned\n" });
  writeFileSync(r.artifact, "new node selfsigned\n");
  out = deploy(r, ["node", "--swap", "--allow-interrupt", "--no-sign", "--artifact", r.artifact]);
  assert.equal(out.status, 0, out.stderr);
  assert.equal(read(r.nodeBin), "new node selfsigned\n");
  assert.doesNotMatch(out.stderr, /ad hoc|--allow-team-change/);
  // Another certificate: refused, then taken with --allow-team-change.
  r = nodeRun({ live: "old node selfsigned\n" });
  writeFileSync(r.artifact, "new node selfsigned-other\n");
  out = deploy(r, ["node", "--swap", "--allow-interrupt", "--no-sign", "--artifact", r.artifact]);
  assert.equal(out.status, 3, out.stderr);
  assert.match(out.stderr, new RegExp(`is signed by ${ss} and .*pill-node\\.new by a certificate of no team \\(designated => .*H"bbbb"\\)\\.`));
  assert.equal(read(r.nodeBin), "old node selfsigned\n");
  out = deploy(r, ["node", "--swap", "--use-staged", "--allow-interrupt", "--allow-team-change"]);
  assert.equal(out.status, 0, out.stderr);
  assert.equal(read(r.nodeBin), "new node selfsigned-other\n");
  // An ad hoc one over it: refused as an ad hoc one over a signed one.
  r = nodeRun({ live: "old node selfsigned\n" });
  out = deploy(r, ["node", "--swap", "--allow-interrupt", "--no-sign", "--artifact", r.artifact]);
  assert.equal(out.status, 3, out.stderr);
  assert.match(out.stderr, new RegExp(`is signed with ${ss} and .*pill-node\\.new is ad hoc`));
  assert.equal(read(r.nodeBin), "old node selfsigned\n");
});

test("node keeps a Developer ID pill-node's team when its designated requirement cannot be read", { skip: noTools }, () => {
  // Read as ad hoc, the live one would let another team's in without
  // --allow-team-change: its team and Authority chain still say who signed it.
  const r = nodeRun({ live: "old node devid no-dr\n" });
  writeFileSync(r.artifact, "new node devid-other\n");
  const out = deploy(r, ["node", "--swap", "--allow-interrupt", "--no-sign", "--artifact", r.artifact]);
  assert.equal(out.status, 3, out.stderr);
  assert.match(out.stderr, /is signed by team EXAMPLE123 and .*pill-node\.new by team OTHERTEAM9/);
  assert.ok(of(r, "codesign").some((c) => c.startsWith(`codesign -d -r- ${r.nodeBin}`)), "its requirement was asked for");
  assert.equal(read(r.nodeBin), "old node devid no-dr\n");
});

test("node --swap --use-staged takes the staged program, and refuses one that does not match its sum", { skip: noTools }, () => {
  const r = nodeRun();
  let out = deploy(r, ["node", "--stage-only", "--allow-adhoc", "--artifact", r.artifact]);
  assert.equal(out.status, 0, out.stderr);
  writeFileSync(`${r.nodeBin}.new`, "tampered\n");
  out = deploy(r, ["node", "--swap", "--use-staged", "--allow-interrupt"]);
  assert.equal(out.status, 1);
  assert.match(out.stderr, /does not match .*\.sha256; nothing changed/);
  assert.equal(read(r.nodeBin), "old node\n");
  assert.equal(of(r, "launchctl").length, 0);

  out = deploy(r, ["node", "--stage-only", "--allow-adhoc", "--artifact", r.artifact]);
  assert.equal(out.status, 0, out.stderr);
  out = deploy(r, ["node", "--swap", "--use-staged", "--allow-interrupt", "--allow-adhoc"]);
  assert.equal(out.status, 0, out.stderr);
  assert.equal(read(r.nodeBin), "new node\n");
  assert.equal(of(r, "launchctl").filter((c) => c.includes("kickstart -k")).length, 1);
});

// --- node: which identity signs it, and when ad hoc is refused ---

// Synthetic certificates: SHA-1s of one repeated hex digit, made-up teams.
const SHA_EXAMPLE = "A".repeat(40);
const SHA_OTHER = "B".repeat(40);
const SHA_RENEWED = "C".repeat(40);
const ID_EXAMPLE = "Developer ID Application: Example Corp (EXAMPLETE1)";
const ID_OTHER = "Developer ID Application: Other Corp (OTHERTEAM2)";
const ENTITLEMENT_KEYS = [
  "com.apple.security.automation.apple-events",
  "com.apple.security.personal-information.calendars",
  "com.apple.security.personal-information.addressbook",
  "com.apple.security.device.audio-input",
];
// What security find-identity -v -p codesigning lists: [sha, name] pairs.
const identities = (r, ids) =>
  writeFileSync(join(r.fake, "identities"), ids.map(([sha, name], i) => `  ${i + 1}) ${sha} "${name}"\n`).join(""));
const signCalls = (r) => of(r, "codesign").filter((c) => / --sign /.test(c));

test("node picks the keychain's one Developer ID Application identity by its SHA-1 and signs with the hardened runtime and pill-node's entitlements", { skip: noTools }, () => {
  const r = nodeRun({ live: "old node\nteam=EXAMPLETE1\n" });
  identities(r, [
    [SHA_EXAMPLE, ID_EXAMPLE],
    ["D".repeat(40), "Apple Development: Example Corp (DEVTEAM123)"],
  ]);
  let out = deploy(r, ["node", "--stage-only", "--artifact", r.artifact]);
  assert.equal(out.status, 0, out.stderr);
  assert.deepEqual(of(r, "security"), ["security find-identity -v -p codesigning"]);
  assert.match(out.stderr, new RegExp(`signing as ${ID_EXAMPLE.replace(/[()]/g, "\\$&")} \\(${SHA_EXAMPLE}\\)`));
  const signs = signCalls(r);
  assert.equal(signs.length, 1, signs.join("\n"));
  assert.match(signs[0], new RegExp(`--sign ${SHA_EXAMPLE} --options runtime --timestamp=none --entitlements \\S*/crates/node/pill-node\\.entitlements --identifier dev\\.pill\\.node `));
  assert.ok(of(r, "codesign").some((c) => c.startsWith("codesign -d --entitlements - --xml ")), "the entitlements are read back");
  assert.match(out.stderr, /signed .*pill-node as dev\.pill\.node \(A{40}, 4 entitlements from pill-node\.entitlements\)/);
  const staged = read(`${r.nodeBin}.new`);
  assert.match(staged, /^team=EXAMPLETE1$/m);
  for (const key of ENTITLEMENT_KEYS) assert.match(staged, new RegExp(`^ent=${key.replaceAll(".", "\\.")}$`, "m"));

  // The same team as the running one: swapped, its signature said, no notice.
  out = deploy(r, ["node", "--swap", "--use-staged", "--allow-interrupt"]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stdout, new RegExp(`^signature: Identifier=dev\\.pill\\.node TeamIdentifier=EXAMPLETE1 entitlements: ${ENTITLEMENT_KEYS.join(" ").replaceAll(".", "\\.")}$`, "m"));
  assert.doesNotMatch(out.stdout, /NOTICE/);
});

test("node counts a certificate in two keychains once", { skip: noTools }, () => {
  const r = nodeRun({ live: "old node\nteam=EXAMPLETE1\n" });
  identities(r, [
    [SHA_EXAMPLE, ID_EXAMPLE],
    [SHA_EXAMPLE, ID_EXAMPLE],
  ]);
  const out = deploy(r, ["node", "--stage-only", "--artifact", r.artifact]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(signCalls(r)[0], new RegExp(`--sign ${SHA_EXAMPLE} `));
  assert.match(out.stderr, /the one Developer ID Application identity in the keychain/);
});

test("node chooses between Developer IDs by the running pill-node's team, and stops (exit 2) when it cannot", { skip: noTools }, () => {
  // The running one is Other Corp's: its identity is taken.
  let r = nodeRun({ live: "old node\nteam=OTHERTEAM2\n" });
  identities(r, [
    [SHA_EXAMPLE, ID_EXAMPLE],
    [SHA_OTHER, ID_OTHER],
  ]);
  let out = deploy(r, ["node", "--stage-only", "--artifact", r.artifact]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(signCalls(r)[0], new RegExp(`--sign ${SHA_OTHER} `));
  assert.match(out.stderr, /of 2 Developer ID Application identities, the one of team OTHERTEAM2, which signed the running /);
  assert.match(read(`${r.nodeBin}.new`), /^team=OTHERTEAM2$/m);

  // An ad hoc running one says nothing about which: stopped before anything is built or signed.
  for (const live of ["old node\n", "old node\nteam=THIRDTEAM3\n"]) {
    r = nodeRun({ live });
    identities(r, [
      [SHA_EXAMPLE, ID_EXAMPLE],
      [SHA_OTHER, ID_OTHER],
    ]);
    out = deploy(r, ["node", "--swap", "--allow-interrupt", "--artifact", r.artifact]);
    assert.equal(out.status, 2, out.stderr);
    assert.match(out.stderr, /refusing to choose a signing identity: 2 Developer ID Application identities/);
    assert.match(out.stderr, new RegExp(`${SHA_EXAMPLE} "${ID_EXAMPLE.replace(/[()]/g, "\\$&")}"`));
    assert.match(out.stderr, new RegExp(`${SHA_OTHER} "${ID_OTHER.replace(/[()]/g, "\\$&")}"`));
    assert.match(out.stderr, /PILL_MACOS_SIGN_IDENTITY=<SHA-1>/);
    assert.deepEqual(signCalls(r), []);
    assert.ok(!existsSync(`${r.nodeBin}.new`));
    assert.equal(read(r.nodeBin), live);
    assert.equal(of(r, "launchctl").length, 0);
  }

  // Two certificates of the running one's team (a renewal) are as ambiguous.
  r = nodeRun({ live: "old node\nteam=EXAMPLETE1\n" });
  identities(r, [
    [SHA_EXAMPLE, ID_EXAMPLE],
    [SHA_RENEWED, ID_EXAMPLE],
  ]);
  out = deploy(r, ["node", "--stage-only", "--artifact", r.artifact]);
  assert.equal(out.status, 2, out.stderr);
  assert.match(out.stderr, /2 of them of team EXAMPLETE1/);

  // PILL_MACOS_SIGN_IDENTITY settles it, and the keychain is not asked.
  r = nodeRun();
  identities(r, [
    [SHA_EXAMPLE, ID_EXAMPLE],
    [SHA_OTHER, ID_OTHER],
  ]);
  out = deploy(r, ["node", "--stage-only", "--artifact", r.artifact], { PILL_MACOS_SIGN_IDENTITY: SHA_OTHER });
  assert.equal(out.status, 0, out.stderr);
  assert.deepEqual(of(r, "security"), []);
  assert.match(signCalls(r)[0], new RegExp(`--sign ${SHA_OTHER} --options runtime `));
});

test("node refuses to stage an ad hoc pill-node (exit 3) unless --allow-adhoc", { skip: noTools }, () => {
  // No Developer ID in the keychain.
  let r = nodeRun();
  let out = deploy(r, ["node", "--stage-only", "--artifact", r.artifact]);
  assert.equal(out.status, 3, out.stderr);
  assert.match(out.stderr, /refusing to sign pill-node ad hoc: no valid Developer ID Application identity in the keychain/);
  assert.match(out.stderr, /Full Disk Access/);
  assert.match(out.stderr, /every reinstall loses them/);
  assert.match(out.stderr, /PILL_MACOS_SIGN_IDENTITY=/);
  assert.match(out.stderr, /--allow-adhoc for a build that is meant to be ad hoc/);
  assert.deepEqual(of(r, "codesign"), []);
  assert.ok(!existsSync(`${r.nodeBin}.new`));

  // - asked for by name.
  out = deploy(r, ["node", "--swap", "--allow-interrupt", "--artifact", r.artifact], { PILL_MACOS_SIGN_IDENTITY: "-" });
  assert.equal(out.status, 3, out.stderr);
  assert.match(out.stderr, /refusing to sign pill-node ad hoc: PILL_MACOS_SIGN_IDENTITY is -/);
  assert.equal(read(r.nodeBin), "old node\n");
  assert.equal(of(r, "launchctl").length, 0);

  for (const flag of ["--allow-adhoc", "--allow-adhoc-downgrade"]) {
    r = nodeRun();
    out = deploy(r, ["node", "--stage-only", flag, "--artifact", r.artifact]);
    assert.equal(out.status, 0, `${flag}: ${out.stderr}`);
    assert.match(signCalls(r)[0], /--force --sign - --identifier dev\.pill\.node /);
    assert.equal(read(`${r.nodeBin}.new`), "new node\n");
  }

  // Not signed here (--no-sign): nothing to refuse at stage time.
  r = nodeRun();
  out = deploy(r, ["node", "--stage-only", "--no-sign", "--artifact", r.artifact]);
  assert.equal(out.status, 0, out.stderr);
});

test("node refuses to swap in an ad hoc pill-node (exit 3): over a Developer ID one, over an ad hoc one, or as the first", { skip: noTools }, () => {
  const cases = [
    { name: "Developer ID -> ad hoc", live: "old node\nteam=EXAMPLETE1\n", says: /is signed with a Developer ID \(team EXAMPLETE1\) and .*pill-node\.new is ad hoc/, ok: /over one signed by team EXAMPLETE1 \(--allow-adhoc\)/ },
    { name: "ad hoc -> ad hoc", live: "old node\n", says: /pill-node\.new is ad hoc \(or unsigned\), as is /, ok: /in place over an ad hoc one \(--allow-adhoc\)/ },
    { name: "none -> ad hoc", live: null, says: /pill-node\.new is ad hoc \(or unsigned\), and it would be the first pill-node at /, ok: /in place where there was none \(--allow-adhoc\)/ },
  ];
  for (const c of cases) {
    const r = nodeRun({ live: c.live ?? "" });
    if (c.live === null) rmSync(r.nodeBin);
    let out = deploy(r, ["node", "--stage-only", "--allow-adhoc", "--artifact", r.artifact]);
    assert.equal(out.status, 0, `${c.name}: ${out.stderr}`);
    out = deploy(r, ["node", "--swap", "--use-staged", "--allow-interrupt"]);
    assert.equal(out.status, 3, `${c.name}: ${out.stderr}`);
    assert.match(out.stderr, c.says, c.name);
    assert.match(out.stderr, /or pass --allow-adhoc; nothing changed/, c.name);
    assert.equal(existsSync(r.nodeBin) ? read(r.nodeBin) : null, c.live, c.name);
    assert.equal(of(r, "launchctl").length, 0, c.name);
    out = deploy(r, ["node", "--swap", "--use-staged", "--allow-interrupt", "--allow-adhoc"]);
    assert.equal(out.status, 0, `${c.name}: ${out.stderr}`);
    assert.match(out.stderr, c.ok, c.name);
    assert.equal(read(r.nodeBin), "new node\n", c.name);
    assert.doesNotMatch(out.stdout, /NOTICE/, c.name);
  }

  // Unsigned (--no-sign) is refused as ad hoc is; --allow-adhoc-downgrade allows it too.
  const r = nodeRun();
  let out = deploy(r, ["node", "--swap", "--allow-interrupt", "--no-sign", "--artifact", r.artifact]);
  assert.equal(out.status, 3, out.stderr);
  assert.match(out.stderr, /ad hoc \(or unsigned\), as is /);
  out = deploy(r, ["node", "--swap", "--use-staged", "--allow-interrupt", "--no-sign", "--allow-adhoc-downgrade"]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stderr, /over an ad hoc one \(--allow-adhoc-downgrade\)/);

  // The rollback a swap prints takes any backup back, an ad hoc one too.
  const rollback = out.stdout.match(/^rollback: (.*)$/m)[1].split(" ").slice(1);
  out = deploy(r, rollback);
  assert.equal(out.status, 0, out.stderr);
  assert.equal(read(r.nodeBin), "old node\n");
});

test("node --dry-run says which identity signs it, or that a live run refuses", { skip: noTools }, () => {
  let r = nodeRun();
  let out = deploy(r, ["node", "--swap", "--dry-run", "--artifact", r.artifact]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stdout, /sign: {5}pill\/scripts\/macos-sign\.sh as ad hoc \(-\)/);
  assert.match(out.stdout, /ad hoc because no valid Developer ID Application identity in the keychain .*: a live run without --allow-adhoc refuses \(exit 3\)/);
  assert.match(out.stdout, /refused if .*pill-node\.new is ad hoc or unsigned,/);
  out = deploy(r, ["node", "--swap", "--dry-run", "--allow-adhoc", "--artifact", r.artifact]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stdout, /\(allowed: --allow-adhoc\)/);
  assert.doesNotMatch(out.stdout, /exit 3/);

  identities(r, [[SHA_EXAMPLE, ID_EXAMPLE]]);
  out = deploy(r, ["node", "--stage-only", "--dry-run", "--artifact", r.artifact]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stdout, new RegExp(`as ${ID_EXAMPLE.replace(/[()]/g, "\\$&")} \\(${SHA_EXAMPLE}\\); codesign --verify --strict`));
  assert.match(out.stdout, /chosen as the one Developer ID Application identity in the keychain/);
  assert.match(out.stdout, /hardened runtime and pill\/crates\/node\/pill-node\.entitlements/);

  identities(r, [
    [SHA_EXAMPLE, ID_EXAMPLE],
    [SHA_OTHER, ID_OTHER],
  ]);
  out = deploy(r, ["node", "--swap", "--dry-run", "--artifact", r.artifact]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stdout, /sign: {5}no identity chosen: 2 Developer ID Application identities in the keychain/);
  assert.match(out.stdout, new RegExp(`^ {12}${SHA_OTHER} "`, "m"));
  assert.match(out.stdout, /a live run refuses \(exit 2\) until PILL_MACOS_SIGN_IDENTITY names one/);

  // A dry run changes nothing and signs nothing.
  assert.deepEqual(signCalls(r), []);
  assert.equal(of(r, "launchctl").length, 0);
  assert.ok(!existsSync(`${r.nodeBin}.new`));
});

test("node says, once, to grant Full Disk Access again when a Developer ID pill-node replaces an ad hoc one or another team's", { skip: noTools }, () => {
  // ad hoc -> Developer ID.
  let r = nodeRun();
  identities(r, [[SHA_EXAMPLE, ID_EXAMPLE]]);
  let out = deploy(r, ["node", "--swap", "--allow-interrupt", "--artifact", r.artifact]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stdout, new RegExp(`^signature: Identifier=dev\\.pill\\.node TeamIdentifier=EXAMPLETE1 entitlements: ${ENTITLEMENT_KEYS.join(" ").replaceAll(".", "\\.")}$`, "m"));
  assert.match(out.stdout, /NOTICE \(once\): .*pill-node is now signed by team EXAMPLETE1; before, it was ad hoc\./);
  assert.match(out.stdout, new RegExp(`Full Disk Access, remove ${r.nodeBin.replaceAll(".", "\\.")} \\(-\\) and add it again \\(\\+\\), once\\.`));
  assert.ok(of(r, "codesign").some((c) => c === `codesign -d --entitlements - --xml ${r.nodeBin}`), "the live program's entitlements are read");

  // Another team's -> this team's (allowed).
  r = nodeRun({ live: "old node\nteam=OTHERTEAM2\n" });
  out = deploy(r, ["node", "--swap", "--allow-interrupt", "--allow-team-change", "--artifact", r.artifact], { PILL_MACOS_SIGN_IDENTITY: ID_EXAMPLE });
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stdout, /NOTICE \(once\): .* is now signed by team EXAMPLETE1; before, it was team OTHERTEAM2\./);

  // The first pill-node here has no grant to move: no notice.
  r = nodeRun();
  rmSync(r.nodeBin);
  identities(r, [[SHA_EXAMPLE, ID_EXAMPLE]]);
  out = deploy(r, ["node", "--swap", "--allow-interrupt", "--artifact", r.artifact]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stdout, /^signature: .*TeamIdentifier=EXAMPLETE1 /m);
  assert.doesNotMatch(out.stdout, /NOTICE/);
});

// --- macos-sign.sh ---

const MACOS_SIGN = join(PILL_ROOT, "scripts/macos-sign.sh");

// Signs a fresh program of each name with the fake codesign.
function sign(names, env = {}, script = MACOS_SIGN, cwd = undefined) {
  const run = mkdtempSync(join(dir, "sign-"));
  const fake = join(run, "fake");
  mkdirSync(fake);
  const log = join(run, "log");
  const paths = names.map((n) => {
    put(run, n, `${n} program\n`, 0o755);
    return join(run, n);
  });
  const out = spawnSync(script, paths, { cwd: cwd ?? run, encoding: "utf8", env: { PATH: `${shims}:${process.env.PATH}`, FAKE_ROOT: fake, FAKE_LOG: log, ...env } });
  const all = existsSync(log) ? read(log).split("\n").filter(Boolean) : [];
  return { out, run, paths, all, signs: all.filter((c) => / --sign /.test(c)) };
}

test("macos-sign.sh signs pill-node with an identity under the hardened runtime and its entitlements, and checks they are embedded", () => {
  const s = sign(["pill-node"], { PILL_MACOS_SIGN_IDENTITY: ID_EXAMPLE });
  assert.equal(s.out.status, 0, s.out.stderr);
  assert.equal(s.signs.length, 1);
  assert.match(s.signs[0], /--force --sign Developer ID Application: Example Corp \(EXAMPLETE1\) --options runtime --timestamp=none --entitlements \S*\/scripts\/\.\.\/crates\/node\/pill-node\.entitlements --identifier dev\.pill\.node /);
  assert.ok(s.all.includes(`codesign -d --entitlements - --xml ${s.paths[0]}`));
  assert.ok(!s.all.some((c) => c.includes("--entitlements :-")), "no fallback when --xml works");
  assert.match(s.out.stdout, /signed .*pill-node as dev\.pill\.node \(Developer ID Application: Example Corp \(EXAMPLETE1\), 4 entitlements from pill-node\.entitlements\)/);

  // An entitlement that did not make it into the signature fails it.
  const dropped = sign(["pill-node"], { PILL_MACOS_SIGN_IDENTITY: ID_EXAMPLE, FAKE_DROP_ENTS: "1" });
  assert.equal(dropped.out.status, 1);
  assert.match(dropped.out.stderr, /pill-node is missing the entitlement com\.apple\.security\.automation\.apple-events \(from \S*pill-node\.entitlements\)/);
});

test("the shipped pill-node.entitlements holds exactly the four resource entitlements", () => {
  const text = read(join(PILL_ROOT, "crates/node/pill-node.entitlements"));
  const keys = [...text.matchAll(/<key>([^<]*)<\/key>\s*<true\/>/g)].map((m) => m[1]);
  assert.deepEqual(keys, ENTITLEMENT_KEYS);
  assert.match(text, /^<\?xml version="1\.0" encoding="UTF-8"\?>\n<!DOCTYPE plist /);
});

test("macos-sign.sh gives pill-node's entitlements to pill-node only", () => {
  let s = sign(["pill"], { PILL_MACOS_SIGN_IDENTITY: SHA_EXAMPLE });
  assert.equal(s.out.status, 0, s.out.stderr);
  assert.match(s.signs[0], new RegExp(`--sign ${SHA_EXAMPLE} --options runtime --timestamp=none --identifier dev\\.pill\\.cli `));
  assert.doesNotMatch(s.signs[0], /--entitlements/);
  assert.ok(!s.all.some((c) => / -d --entitlements /.test(c)));
  assert.match(s.out.stdout, /as dev\.pill\.cli \(A{40}, no entitlements\)/);

  s = sign(["pill", "pill-node"], { PILL_MACOS_SIGN_IDENTITY: SHA_EXAMPLE });
  assert.equal(s.out.status, 0, s.out.stderr);
  assert.equal(s.signs.length, 2);
  assert.match(s.signs[0], /--identifier dev\.pill\.cli /);
  assert.doesNotMatch(s.signs[0], /--entitlements/);
  assert.match(s.signs[1], /--entitlements \S*pill-node\.entitlements --identifier dev\.pill\.node /);
  assert.deepEqual(s.all.filter((c) => / -d --entitlements /.test(c)), [`codesign -d --entitlements - --xml ${s.paths[1]}`]);
});

test("macos-sign.sh takes PILL_MACOS_SIGN_ENTITLEMENTS: none for none, a plist for every program, a missing one as an error", () => {
  let s = sign(["pill-node"], { PILL_MACOS_SIGN_IDENTITY: SHA_EXAMPLE, PILL_MACOS_SIGN_ENTITLEMENTS: "none" });
  assert.equal(s.out.status, 0, s.out.stderr);
  assert.doesNotMatch(s.signs[0], /--entitlements/);
  assert.match(s.signs[0], /--options runtime/);
  assert.match(s.out.stdout, /no entitlements/);

  const plist = join(dir, "custom.entitlements");
  writeFileSync(plist, '<?xml version="1.0" encoding="UTF-8"?>\n<plist version="1.0"><dict><key>com.example.test-entitlement</key><true/></dict></plist>\n');
  s = sign(["pill", "pill-node"], { PILL_MACOS_SIGN_IDENTITY: SHA_EXAMPLE, PILL_MACOS_SIGN_ENTITLEMENTS: plist });
  assert.equal(s.out.status, 0, s.out.stderr);
  for (const c of s.signs) assert.match(c, new RegExp(`--entitlements ${plist.replaceAll(".", "\\.")} `));
  assert.match(read(s.paths[1]), /^ent=com\.example\.test-entitlement$/m);
  assert.match(s.out.stdout, /1 entitlements from custom\.entitlements/);

  s = sign(["pill-node"], { PILL_MACOS_SIGN_IDENTITY: SHA_EXAMPLE, PILL_MACOS_SIGN_ENTITLEMENTS: join(dir, "no-such.entitlements") });
  assert.equal(s.out.status, 1);
  assert.match(s.out.stderr, /PILL_MACOS_SIGN_ENTITLEMENTS: no plist at \S*no-such\.entitlements/);
  assert.deepEqual(s.signs, []);
});

test("macos-sign.sh never signs pill-node with an identity but without its entitlements", () => {
  const run = mkdtempSync(join(dir, "lone-"));
  put(run, "scripts/macos-sign.sh", read(MACOS_SIGN), 0o755);
  const s = sign(["pill-node"], { PILL_MACOS_SIGN_IDENTITY: SHA_EXAMPLE }, join(run, "scripts/macos-sign.sh"));
  assert.equal(s.out.status, 1);
  assert.match(s.out.stderr, /no entitlements at \S*\/crates\/node\/pill-node\.entitlements/);
  assert.deepEqual(s.signs, []);
});

test("macos-sign.sh ad hoc adds no hardened runtime and no entitlements, so a rebuild is the same bytes", () => {
  const plist = join(dir, "custom-adhoc.entitlements");
  writeFileSync(plist, "<plist><dict><key>com.example.ignored</key><true/></dict></plist>\n");
  for (const env of [{}, { PILL_MACOS_SIGN_IDENTITY: "-" }, { PILL_MACOS_SIGN_IDENTITY: "-", PILL_MACOS_SIGN_ENTITLEMENTS: plist }]) {
    const s = sign(["pill", "pill-node"], env);
    assert.equal(s.out.status, 0, s.out.stderr);
    assert.match(s.signs[0], /^codesign --force --sign - --identifier dev\.pill\.cli \S+$/);
    assert.match(s.signs[1], /^codesign --force --sign - --identifier dev\.pill\.node \S+$/);
    assert.ok(!s.all.some((c) => c.includes("--entitlements")), JSON.stringify(env));
    assert.equal(read(s.paths[1]), "pill-node program\n");
    assert.match(s.out.stdout, /as dev\.pill\.node \(ad hoc, no entitlements\)/);
  }
});

// --- Fix round: hints, readers, names and flags ---

test("node --stage-only of an ad hoc pill-node prints a swap command that works as it is", { skip: noTools }, () => {
  for (const flag of ["--allow-adhoc", "--allow-adhoc-downgrade"]) {
    const r = nodeRun();
    let out = deploy(r, ["node", "--stage-only", flag, "--artifact", r.artifact]);
    assert.equal(out.status, 0, out.stderr);
    const hint = out.stdout.match(/swap it in with: (.*)$/m)[1];
    assert.match(hint, new RegExp(` ${flag}$`));
    out = deploy(r, hint.split(" ").slice(1));
    assert.equal(out.status, 0, `${hint}: ${out.stderr}`);
    assert.equal(read(r.nodeBin), "new node\n");
  }

  // A Developer ID one needs no flag in it.
  const r = nodeRun({ live: "old node\nteam=EXAMPLETE1\n" });
  identities(r, [[SHA_EXAMPLE, ID_EXAMPLE]]);
  let out = deploy(r, ["node", "--stage-only", "--artifact", r.artifact]);
  assert.equal(out.status, 0, out.stderr);
  const hint = out.stdout.match(/swap it in with: (.*)$/m)[1];
  assert.match(hint, /--use-staged --allow-interrupt$/);
  out = deploy(r, hint.split(" ").slice(1));
  assert.equal(out.status, 0, out.stderr);
});

test("macos-sign.sh reads entitlements with - --xml, falls back to :- on an older codesign, and says codesign's reason when it cannot read them", () => {
  let s = sign(["pill-node"], { PILL_MACOS_SIGN_IDENTITY: SHA_EXAMPLE, FAKE_CODESIGN_NO_XML: "1" });
  assert.equal(s.out.status, 0, s.out.stderr);
  assert.deepEqual(
    s.all.filter((c) => / -d --entitlements /.test(c)),
    [`codesign -d --entitlements - --xml ${s.paths[0]}`, `codesign -d --entitlements :- ${s.paths[0]}`],
  );
  assert.match(s.out.stdout, /4 entitlements from pill-node\.entitlements/);
  assert.doesNotMatch(s.out.stderr, /unrecognized option/, "the --xml attempt's complaint is not shown when :- works");

  s = sign(["pill-node"], { PILL_MACOS_SIGN_IDENTITY: SHA_EXAMPLE, FAKE_CODESIGN_READ_FAIL: "1" });
  assert.equal(s.out.status, 1);
  assert.match(s.out.stderr, /macos-sign\.sh: failed to read entitlements from \S*pill-node: \S*pill-node: fake codesign cannot read this signature/);
  assert.doesNotMatch(s.out.stderr, /is missing the entitlement/);
  assert.doesNotMatch(s.out.stderr, /Executable=/);
});

test("node takes a Developer ID whose organization's name holds parentheses", { skip: noTools }, () => {
  const ACME = "Developer ID Application: Acme (US) Inc. (EXAMPLETE1)";
  const r = nodeRun({ live: "old node\nteam=EXAMPLETE1\n" });
  identities(r, [
    [SHA_EXAMPLE, ACME],
    [SHA_OTHER, ID_OTHER],
  ]);
  const out = deploy(r, ["node", "--stage-only", "--artifact", r.artifact]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(signCalls(r)[0], new RegExp(`--sign ${SHA_EXAMPLE} `));
  assert.match(out.stderr, /signing as Developer ID Application: Acme \(US\) Inc\. \(EXAMPLETE1\) \(A{40}\)/);
  assert.match(out.stderr, /the one of team EXAMPLETE1/);
  assert.match(read(`${r.nodeBin}.new`), /^team=EXAMPLETE1$/m);
});

test("node treats an empty PILL_MACOS_SIGN_IDENTITY as unset, and says a set one is why", { skip: noTools }, () => {
  let r = nodeRun();
  identities(r, [[SHA_EXAMPLE, ID_EXAMPLE]]);
  let out = deploy(r, ["node", "--stage-only", "--artifact", r.artifact], { PILL_MACOS_SIGN_IDENTITY: "" });
  assert.equal(out.status, 0, out.stderr);
  assert.deepEqual(of(r, "security"), ["security find-identity -v -p codesigning"]);
  assert.match(signCalls(r)[0], new RegExp(`--sign ${SHA_EXAMPLE} `));

  r = nodeRun();
  out = deploy(r, ["node", "--stage-only", "--dry-run", "--artifact", r.artifact], { PILL_MACOS_SIGN_IDENTITY: SHA_OTHER });
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stdout, new RegExp(`as ${SHA_OTHER}; codesign --verify --strict`));
  assert.doesNotMatch(out.stdout, /PILL_MACOS_SIGN_IDENTITY is -/);
});

test("macos-sign.sh takes a PILL_MACOS_SIGN_ENTITLEMENTS path relative to where it runs", () => {
  writeFileSync(join(dir, "relative.entitlements"), "<plist><dict><key>com.example.relative</key><true/></dict></plist>\n");
  const s = sign(["pill-node"], { PILL_MACOS_SIGN_IDENTITY: SHA_EXAMPLE, PILL_MACOS_SIGN_ENTITLEMENTS: "relative.entitlements" }, MACOS_SIGN, dir);
  assert.equal(s.out.status, 0, s.out.stderr);
  assert.match(s.signs[0], / --entitlements relative\.entitlements --identifier dev\.pill\.node /);
  assert.match(read(s.paths[0]), /^ent=com\.example\.relative$/m);
  assert.match(s.out.stdout, /1 entitlements from relative\.entitlements/);
});

test("node --no-sign and --use-staged never look in the keychain", { skip: noTools }, () => {
  const r = nodeRun();
  identities(r, [[SHA_EXAMPLE, ID_EXAMPLE]]);
  let out = deploy(r, ["node", "--stage-only", "--no-sign", "--artifact", r.artifact]);
  assert.equal(out.status, 0, out.stderr);
  out = deploy(r, ["node", "--swap", "--use-staged", "--allow-interrupt", "--allow-adhoc"]);
  assert.equal(out.status, 0, out.stderr);
  out = deploy(r, ["node", "--swap", "--use-staged", "--dry-run"]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stdout, /sign: {5}signed when it was staged/);
  assert.deepEqual(of(r, "security"), []);
});

test("node warns after a swap when a Developer ID pill-node has no entitlements", { skip: noTools }, () => {
  const r = nodeRun({ live: "old node\nteam=EXAMPLETE1\n" });
  // Signed elsewhere with the Developer ID but no entitlements, and not signed again here.
  writeFileSync(r.artifact, "new node\nteam=EXAMPLETE1\n");
  let out = deploy(r, ["node", "--swap", "--allow-interrupt", "--no-sign", "--artifact", r.artifact]);
  assert.equal(out.status, 0, out.stderr);
  assert.match(out.stdout, /^signature: Identifier=dev\.pill\.node TeamIdentifier=EXAMPLETE1 entitlements: none$/m);
  assert.match(out.stdout, /^WARN: .*pill-node is signed with a Developer ID \(team EXAMPLETE1, hardened runtime\) and no entitlements:$/m);
  assert.match(out.stdout, /^WARN: macOS denies it Apple Events, Calendars, Contacts and the microphone until it is signed again with pill\/crates\/node\/pill-node\.entitlements\.$/m);
  assert.doesNotMatch(out.stdout, /NOTICE/);

  // With its entitlements: no warning. Ad hoc (no hardened runtime): none either.
  const r2 = nodeRun({ live: "old node\nteam=EXAMPLETE1\n" });
  identities(r2, [[SHA_EXAMPLE, ID_EXAMPLE]]);
  out = deploy(r2, ["node", "--swap", "--allow-interrupt", "--artifact", r2.artifact]);
  assert.equal(out.status, 0, out.stderr);
  assert.doesNotMatch(out.stdout, /WARN/);
  const r3 = nodeRun();
  out = deploy(r3, ["node", "--swap", "--allow-interrupt", "--allow-adhoc", "--artifact", r3.artifact]);
  assert.equal(out.status, 0, out.stderr);
  assert.doesNotMatch(out.stdout, /WARN/);
});

// --- Hygiene: the script is published; nothing of one machine is in it. ---

// Names that say nothing about whoever runs this.
const GENERIC = ["root", "user", "runner", "nobody", "ubuntu", "admin"];
// The running user's name as a word of its own (a short one like "pi" must
// not match inside "pill").
const namesMe = (text) => {
  const me = userInfo().username.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return new RegExp(`(^|[^A-Za-z0-9_-])${me}([^A-Za-z0-9_-]|$)`).test(text);
};

test("pill-deploy names no private address, user or signing team", () => {
  const text = read(PILL_DEPLOY);
  assert.doesNotMatch(text, /192\.168\./);
  assert.doesNotMatch(text, /\b10\.\d+\.\d+\.\d+\b/);
  // Whoever runs this: their name must not be in it (a generic one says nothing).
  const me = userInfo().username;
  if (!GENERIC.includes(me)) assert.ok(!namesMe(text), "the running user's name");
  assert.doesNotMatch(text, /\/Users\//);
  assert.doesNotMatch(text, /\/home\/(?!user\b)[a-z]/, "a home folder other than the sandbox's");
  assert.doesNotMatch(text, /\([A-Z0-9]{10}\)/, "an Apple team id");
  assert.doesNotMatch(text, /\bboat (new|exec|push|files|forward|delete|snapshot|scp)\b/, "no out-of-band boat CLI: the Home Sandbox by home-rust");
  assert.doesNotMatch(text, /\$\{?BOAT\b/, "no BOAT");
  assert.match(text, /\$HOME\/\.pill\/bin\/pill-node/);
});

// The test file publishes no more than the script does.
test("this test names no private address or user either", () => {
  const text = read(new URL(import.meta.url));
  assert.doesNotMatch(text, /192\.168\./);
  assert.doesNotMatch(text, /\/Users\//);
  const me = userInfo().username;
  if (!GENERIC.includes(me)) assert.ok(!namesMe(text), "the running user's name");
});
