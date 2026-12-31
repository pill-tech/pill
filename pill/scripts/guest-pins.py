#!/usr/bin/env python3
"""Pins the builds of the harnesses an Isolated VM's guest is given.

    python3 -I pill/scripts/guest-pins.py [harness ...]

For each harness below, at the version pill/packaging/harness-pins.json pins
for the machine (`install.pinned`), and for guests on x86_64 and aarch64: gets
its maker's own Linux build, checks it against the digest the install pins (npm
packages: against the registry's `integrity`), and writes back its address, its
SHA-256 and the digest of the files kept of it (`guest`). A harness that is an
npm package, or a Python one, has its whole dependency tree resolved here, once,
and written to pill/packaging/guest-locks/<harness>.json: a node resolves nothing
itself.

Run it after a version there is moved, and review the diff. It needs npm, pip, the
network and a few GB of disk; run it in a cloud sandbox. Claude Code's and
Codex's guest builds are pinned by hand and are not touched.
"""
import base64
import collections
import hashlib
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tarfile
import tempfile
import urllib.request
import zipfile

PACKAGING = pathlib.Path(__file__).resolve().parent.parent / "packaging"
PINS = PACKAGING / "harness-pins.json"
LOCKS = PACKAGING / "guest-locks"
# As Node.js, npm and Rust name each processor.
ARCHES = {"x86_64": ("x64", "x86_64-unknown-linux-musl"), "aarch64": ("arm64", "aarch64-unknown-linux-musl")}
# Muse Code's server gives its builds to its own launcher alone.
MUSE_AGENT = "muse-code/launcher-4"

# The guest image's (pill/crates/node/vm/image/packages.lock.*).
GUEST_PYTHON = "3.13"

HERE = 'here=$(dirname -- "$(readlink -f -- "$0")")\n'
ANTIGRAVITY_SERVER = (
    "#!/bin/sh\n"
    "# pill: Antigravity's server, with the program it runs its tools by.\n"
    + HERE
    + 'export ANTIGRAVITY_HARNESS_PATH="$here/localharness_external" PYTHONUNBUFFERED=1\n'
    "# What signs for the one address this run's proxy answers for, beside the\n"
    "# authorities the system trusts, and never in their place.\n"
    'if [ -n "$PILL_VM_EGRESS_CA" ]; then\n'
    "  bundle=$(mktemp) || exit 126\n"
    '  cat /etc/ssl/certs/ca-certificates.crt "$PILL_VM_EGRESS_CA" > "$bundle" || exit 126\n'
    '  export REQUESTS_CA_BUNDLE="$bundle" SSL_CERT_FILE="$bundle"\n'
    "  unset PILL_VM_EGRESS_CA\n"
    "fi\n"
    'exec "$here/agy_acp_server.par" "$@"\n'
)


# By the guest's own Python, which takes nothing of the thread's folder or its
# variables for its own, and keeps what it compiles on the VM's disk.
HERMES = (
    "#!/bin/sh\n"
    + HERE
    + 'exec python3 -I -X pycache_prefix="${HERMES_HOME:-/tmp}/pycache" -c \'import sys\n'
    + "sys.path.insert(0, sys.argv.pop(1))\n"
    + 'sys.argv[0] = "hermes"\n'
    + "from hermes_cli.main import main\n"
    + "sys.exit(main())\n"
    + '\' "$here/../site" "$@"\n'
)
# Pill's own script, which each run brings, beside the SDK it is for.
CURSOR = (
    "#!/bin/sh\n"
    + HERE
    + '[ -f "$PILL_CURSOR_SHIM" ] || exit 126\n'
    + 'ln -s "$here/../node_modules" "$(dirname -- "$PILL_CURSOR_SHIM")/node_modules" || exit 126\n'
    + 'exec node "$PILL_CURSOR_SHIM" "$@"\n'
)


def say(*words):
    print(*words, file=sys.stderr, flush=True)


def get(url, to):
    request = urllib.request.Request(url, headers={"User-Agent": MUSE_AGENT if "lookaside.facebook.com" in url else "pill-guest-pins"})
    with urllib.request.urlopen(request, timeout=600) as answer, open(to, "wb") as out:
        shutil.copyfileobj(answer, out)


def digest(path, name):
    with open(path, "rb") as file:
        return hashlib.file_digest(file, name)


class Build:
    """One build put together as `vm::layer` does, to be summed as it does."""

    def __init__(self, work):
        self.work = work
        self.sums = {}
        self.archives = []

    def keep(self, place, body, own):
        # Twice in one archive: the last, as tar has it. In two: neither.
        assert place not in self.sums or place in own, f"{place} twice"
        own.add(place)
        assert all(part not in ("", ".", "..") for part in place.split("/")) and not set(place) & {"\\", ":"}, place
        self.sums[place] = hashlib.file_digest(body, "sha256").hexdigest()

    def add(self, url, expected, take, kind="tgz", leave=()):
        """`take` maps names there to places here; None: all, below `leave`'s caller's folder."""
        at, own = self.work / "download", set()
        get(url, at)
        algorithm, want = expected
        got = digest(at, algorithm)
        assert want in (got.hexdigest(), base64.b64encode(got.digest()).decode()), f"{url} is not as pinned"
        if callable(take):
            take = take(at)
        # As the node reads a name: some packers write `package/./dist`.
        plain = lambda name: "/".join(part for part in name.split("/") if part != ".")
        place = lambda name: next(((to + name[len(of):]) if of.endswith("/") else to for of, to in take.items() if (name.startswith(of) if of.endswith("/") else name == of)), None)
        kept = lambda name: (to := place(name)) is not None and not any(to.startswith(left) for left in leave) and to
        if kind == "file":
            with open(at, "rb") as body:
                self.keep(take[""], body, own)
        elif kind == "zip":
            with zipfile.ZipFile(at) as archive:
                for entry in archive.infolist():
                    if not entry.is_dir() and (to := kept(plain(entry.filename))):
                        with archive.open(entry) as body:
                            self.keep(to, body, own)
        else:
            with tarfile.open(at) as archive:
                for entry in archive:
                    if not entry.isdir() and (to := kept(plain(entry.name))):
                        assert entry.isreg(), f"{url}: {entry.name} is no file"
                        self.keep(to, archive.extractfile(entry), own)
        one = {"url": url, "sha256": digest(at, "sha256").hexdigest(), "take": take}
        if kind != "tgz":
            one["kind"] = kind
        if leave:
            one["leave"] = list(leave)
        self.archives.append(one)
        at.unlink()

    def write(self, files):
        for place, body in files.items():
            self.sums[place] = hashlib.sha256(body.encode()).hexdigest()

    def tree(self):
        lines = "".join(f"{sum}  {name}\n" for name, sum in sorted(self.sums.items(), key=lambda one: one[0].encode()))
        return hashlib.sha256(lines.encode()).hexdigest()


def npm_tree(package, version, node_arch, work):
    """Every package `package` needs on Linux on `node_arch`: folder, address, integrity."""
    folder = work / f"npm-{node_arch}"
    folder.mkdir()
    (folder / "package.json").write_text('{"name":"pill-guest","version":"0.0.0","private":true}')
    asked = ["npm", "install", "--package-lock-only", "--ignore-scripts", "--no-audit", "--no-fund", "--save-exact", "--registry=https://registry.npmjs.org/", f"{package}@{version}"]
    subprocess.run(asked, cwd=folder, check=True, stdout=sys.stderr)
    fits = lambda of, mine: not of or mine in of or (any(one.startswith("!") for one in of) and f"!{mine}" not in of)
    for name, at in sorted(json.loads((folder / "package-lock.json").read_text())["packages"].items()):
        if name and fits(at.get("os"), "linux") and fits(at.get("cpu"), node_arch) and fits(at.get("libc"), "glibc"):
            yield name, at["resolved"], at["integrity"].split()[0]


def npm_build(build, package, version, node_arch, leave=lambda folder: ()):
    for folder, url, integrity in npm_tree(package, version, node_arch, build.work):
        algorithm, want = integrity.split("-", 1)

        def whole(at, folder=folder):
            # Its one top folder, whatever its maker calls it (`package/`).
            with tarfile.open(at) as archive:
                tops = {entry.name.split("/")[0] for entry in archive if not entry.isdir()}
            assert len(tops) == 1, f"{url} has no one folder"
            return {tops.pop() + "/": folder + "/"}

        build.add(url, (algorithm, want), whole, leave=leave(folder))


def wheels_build(build, asked, arch):
    """A Python package's wheels, and those of all it needs, in one folder (`site/`)."""
    # The guest's own Python, and no wheel its C library is too old for.
    fits = [part for of in ("manylinux_2_17", "manylinux2014", "manylinux_2_28", "manylinux_2_34") for part in ("--platform", f"{of}_{arch}")]
    report = build.work / "report.json"
    subprocess.run([sys.executable, "-m", "pip", "install", "--dry-run", "--ignore-installed", "--quiet", "--index-url=https://pypi.org/simple", "--target", str(build.work / "none"), "--report", str(report), "--only-binary", ":all:", "--python-version", GUEST_PYTHON, "--implementation", "cp", "--abi", "cp" + GUEST_PYTHON.replace(".", ""), "--abi", "abi3", "--abi", "none", *fits, "--platform", "any", asked], check=True, stdout=sys.stderr)
    for one in sorted((one["download_info"] for one in json.loads(report.read_text())["install"]), key=lambda one: one["url"]):

        def whole(at):
            with zipfile.ZipFile(at) as archive:
                names = [entry.filename for entry in archive.infolist() if not entry.is_dir()]
            take = {}
            for name in names:
                top, below = name.split("/")[0], "/" in name
                if top.endswith(".data"):
                    # Its libraries, where a wheel has some there; not its own
                    # scripts, headers and shared files, which nothing here runs.
                    kind = name.split("/")[1]
                    if kind in ("purelib", "platlib"):
                        take[f"{top}/{kind}/"] = "site/"
                else:
                    take[top + "/" if below else top] = f"site/{top}" + ("/" if below else "")
            return take

        build.add(one["url"], ("sha256", one["archive_info"]["hashes"]["sha256"]), whole, kind="zip")


def script(target):
    return "#!/bin/sh\n" + HERE + f'exec node "$here/../node_modules/{target}" "$@"\n'


def guest_of(harness, entry, arch, work):
    """The `guest` block of `harness` for `arch`, and its lock's archives."""
    node_arch, triple = ARCHES[arch]
    steps = {step["name"]: step for step in entry["install"]["pinned"]}

    def platform(name):
        at = steps[name]["platforms"][f"linux-{arch}"]
        return at["url"], (steps[name]["digest"], at[steps[name]["digest"]])

    def done(build, **more):
        return {**more, "tree_sha256": build.tree()}

    if harness == "antigravity":
        server, cli = Build(work), Build(work)
        url, sum = platform("agy_acp_server")
        server.add(url, sum, {name: f"bin/{name}" for name in ("agy_acp_server.par", "localharness_external")}, kind="zip")
        write = {"bin/agy_acp_server": ANTIGRAVITY_SERVER}
        server.write(write)
        url, sum = platform("antigravity-cli")
        cli.add(url, sum, {"antigravity": "bin/antigravity"})
        return [
            done(server, program="agy_acp_server", **server.archives[0], write=write),
            done(cli, program="antigravity", of="antigravity-cli", **cli.archives[0]),
        ], None
    build = Build(work)
    if harness == "muse":
        url, sum = platform("muse")
        build.add(url, sum, {"": "bin/muse"}, kind="file")
        return done(build, **build.archives[0]), None
    if harness == "opencode":
        # Its glibc build: the musl one needs a musl libstdc++, which the image has not.
        name = f"@opencode/cli-linux-{node_arch}"
        with urllib.request.urlopen(f"https://registry.npmjs.org/{name}/{entry['version']}", timeout=60) as answer:
            dist = json.load(answer)["dist"]
        build.add(dist["tarball"], tuple(dist["integrity"].split("-", 1)), {"package/bin/opencode": "bin/opencode"})
        return done(build, **build.archives[0]), None
    if harness in ("devin", "fx"):
        url, sum = platform(harness)
        build.add(url, sum, {steps[harness]["platforms"][f"linux-{arch}"]["entry"]: f"bin/{harness}"})
        return done(build, **build.archives[0]), None
    package = entry["install"]["pinned"][0]["package"]
    if harness == "grok":
        # The very program its npm package holds, which holds it packed in a way
        # the node does not read: its maker's own address of it.
        node_arch_package = f"{package}-linux-{node_arch}"
        with urllib.request.urlopen(f"https://registry.npmjs.org/{node_arch_package}/{entry['version']}", timeout=60) as answer:
            dist = json.load(answer)["dist"]
        packed = work / "packed"
        get(dist["tarball"], packed)
        algorithm, want = dist["integrity"].split("-", 1)
        assert base64.b64encode(digest(packed, algorithm).digest()).decode() == want, f"{node_arch_package} is not as published"
        with tarfile.open(packed) as archive, open(work / "grok.br", "wb") as out:
            shutil.copyfileobj(archive.extractfile("package/bin/grok.br"), out)
        subprocess.run(["node", "-e", "const fs=require('fs');require('stream').pipeline(fs.createReadStream(process.argv[1]),require('zlib').createBrotliDecompress(),fs.createWriteStream(process.argv[2]),e=>{if(e)throw e})", str(work / "grok.br"), str(work / "grok")], check=True)
        same = digest(work / "grok", "sha256").hexdigest()
        build.add(f"https://x.ai/cli/grok-{entry['version']}-linux-{arch}", ("sha256", same), {"": "bin/grok"}, kind="file")
        return done(build, **build.archives[0]), None
    if harness == "hermes":
        step = entry["install"]["pinned"][0]
        # What it reaches tool servers by, without which it has none and says so in
        # its log alone; and Anthropic's library, which it would otherwise install
        # as it runs.
        wheels_build(build, f"{package}[{step['extras']},mcp,anthropic]=={entry['version']}", arch)
        assert "site/mcp/__init__.py" in build.sums and "site/anthropic/__init__.py" in build.sums
        assert any(one["sha256"] == step["sha256"] for one in build.archives), "Hermes itself is not the wheel the install pins"
        write = {"bin/hermes": HERMES}
    elif harness == "cursor":
        npm_build(build, package, entry["version"], node_arch)
        write = {"bin/cursor-sdk": CURSOR}
    elif harness == "pi":
        npm_build(build, package, entry["version"], node_arch)
        write = {"bin/pi": script(f"{package}/dist/bundle/cli.js")}
    elif harness == "codex-security":
        codex = f"node_modules/@openai/codex-linux-{node_arch}/vendor/{triple}"
        npm_build(build, package, entry["version"], node_arch, leave=lambda folder: [f"{codex}/codex-resources/voice/{one}/" for one in ("bin", "lib")] if folder.startswith("node_modules/@openai/codex-linux-") else [])
        write = {
            "bin/codex-security": script(f"{package}/bin/codex-security.mjs"),
            # Codex as this package has it, which its driver starts itself.
            "bin/codex-security-codex": "#!/bin/sh\n" + HERE + f'export PATH="$here/../{codex}/codex-path:$PATH"\nexec "$here/../{codex}/bin/codex" "$@"\n',
        }
        assert f"{codex}/bin/codex" in build.sums, "Codex is not where it was"
    else:
        raise SystemExit(f"{harness}: no way to pin its guest build is written here")
    build.write(write)
    return done(build, lock=harness, write=write), build.archives


def block(guest):
    """As the pins file is written: each build a few lines of its own."""
    return json.dumps(guest, indent=2, ensure_ascii=False)


def main(wanted):
    text = PINS.read_text()
    pins = json.loads(text, object_pairs_hook=collections.OrderedDict)
    LOCKS.mkdir(exist_ok=True)
    for harness in wanted or ("antigravity", "codex-security", "cursor", "devin", "fx", "grok", "hermes", "muse", "opencode", "pi"):
        entry = pins["harnesses"][harness]
        guest, lock = {}, {"version": entry["version"]}
        for arch in ARCHES:
            with tempfile.TemporaryDirectory() as work:
                guest[f"linux-{arch}"], archives = guest_of(harness, entry, arch, pathlib.Path(work))
            if archives is not None:
                lock[f"linux-{arch}"] = archives
            say(harness, arch, "done")
        if len(lock) > 1:
            (LOCKS / f"{harness}.json").write_text(json.dumps(lock, indent=1) + "\n")
        # In place, so the rest of the file keeps its hand-made layout.
        start = text.index(f'\n    "{harness}": {{')
        install = text.index('\n      "install": {', start)
        had = text.find('\n      "guest": {', start, install)
        body = '\n      "guest": ' + block(guest).replace("\n", "\n      ") + ","
        text = text[: had if had >= 0 else install] + body + text[install:]
        json.loads(text)
        PINS.write_text(text)
        # Said too, for a machine whose files are not to be had back.
        print(json.dumps({"harness": harness, "guest": guest, "lock": lock if len(lock) > 1 else None}), flush=True)


if __name__ == "__main__":
    main(sys.argv[1:])
