#!/usr/bin/env python3
"""Signs a release's Windows programs and packs them: the CLI's tarball, the
desktop app's installer (NSIS) and its .msi (WiX), and install.ps1.

    SOURCE_DATE_EPOCH=$(git log -1 --pretty=%ct) PILL_WIN_SIGN_BACKEND=<who signs> \\
      python3 -I pill/scripts/sign-windows-release.py --version <ver> --bin-dir <dir> \\
        --pill-exe <Pill.exe> --app-dist <dir> --install-ps1 <file> --unsigned-sums <file> \\
        --out-dir <dir> [--targets nsis,msi] [--backend <name>] [--timestamp-url <url>] [--defender-scan]

    --bin-dir    build-release.sh's bin/x86_64 for windows
    --pill-exe   the desktop app's program, as built (desktop/target/x86_64-pc-windows-msvc/release/Pill.exe)
    --app-dist   the web app's build, of this version (its pill-build.json)
    --unsigned-sums
                 the build's own pill-v<ver>-windows-x86_64.sums (build-release.sh), for the
                 address its app looks for updates at ("# updates from <address>"): the live
                 site's, or for a test alone another's, which PILL_DESKTOP_TEST_BUILD=1 says it is
    --out-dir    a folder that is not there yet, or is empty

The build and its rebuild on Linux stay unsigned and reproducible
(build-release.sh, build-windows-desktop.sh); this runs after them, on Windows,
since the .msi's tools (WiX 3) run nowhere else. In this order, for an installed
Pill takes itself for whole only when each file has the size its list says
(pill/desktop/src/shipped.rs), and a signature changes that:

  1. everything needed is there, plain files alone, no program needs a C
     runtime DLL, and every one of Pill's says it is this release's: none left
     from an earlier build is signed (check-windows-crt.py);
  2. the SHA-256 of each program and library as built is kept, in
     pill-v<ver>-windows-x86_64-unsigned.sha256: what a rebuild from source gives
     (named as in --bin-dir; the desktop app's own is desktop/Pill.exe);
  3. each is signed, timestamped and checked (sign-windows-file.py);
  4. the CLI's tarball is packed around them, as package.sh packs it: the same
     signed files give the same bytes;
  5. the installers are made in a copy of pill/desktop (the checkout is never
     written to), each with a list of its files as signed. The .msi's names no
     uninstall.exe: Windows Installer has its own. Then each is unpacked, and
     must hold those files byte for byte and nothing else, in the sizes its list
     says, with the offer of source naming this release, and every program in it
     signed: the uninstaller and NSIS's plugins, which are signed as the
     installer is made, too. makensis goes on when signing the uninstaller fails.
     And the script Tauri made the NSIS one from is held to what the Linux build's
     is: it removes no folder whole but the two our hooks keep it from
     (check-nsis-removes.py);
  6. install.ps1 is signed;
  7. with --defender-scan, Microsoft Defender finds nothing in any of it;
  8. pill-v<ver>-windows-x86_64.sums has the SHA-256 of each file as it was
     checked, after the build's own "# updates from" line. A file that has changed or
     gone since its check, or one nothing here made, ends it (a scanner takes files
     away when it likes, not in step 7 alone).

--out-dir is put in place whole, by one rename, once all of that has passed:
anything else leaves nothing in it. Every signature is one signer's, and but for a
test's that is PILL_WIN_SIGN_PUBLISHER, which must be set.

Needs bash and GNU tar (Git for Windows has both), 7z, the Tauri CLI
(cargo tauri) of the version build-release.sh pins, and what sign-windows-file.py
needs; msiexec unpacks the .msi, or msiextract where there is none. Another Tauri
CLI is refused before anything is signed: its installers would not be the ones
that were built and looked at. The checkout's text must be as in Git
(core.autocrlf false).

  PILL_I18N_CHINESE                               1: the installer (NSIS) speaks Chinese too, as
                                                  build-windows-desktop.sh's does; else English alone
  PILL_WIN_BASH, PILL_WIN_7Z, PILL_WIN_MPCMDRUN   the programs, where they are not found
  PILL_READOBJ                                    llvm-readobj, for check-windows-crt.py
"""

import argparse
import gzip
import hashlib
import importlib.util
import io
import json
import os
import re
import shutil
import signal
import stat
import subprocess
import sys
import tarfile
import tempfile

# Nothing is written beside the scripts, not even this one's own cache.
sys.dont_write_bytecode = True

NAME = "sign-windows-release.py"
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
TARGET = "x86_64-pc-windows-msvc"
LIST = "pill-files.json"
OFFER = "WRITTEN_OFFER.txt"
# Where a released app looks for its updates (pill/desktop/src/update.rs).
LIVE = "https://releases.pill.dev"
PLACE = b"<RELEASE_VERSION>"
# build-windows-desktop.sh's.
PLUGINS = ("sendblue", "linq", "photon", "whatsapp", "telegram")
# What tauri.windows.conf.json takes from desktop/lib/, by where --bin-dir has it.
LIB = {
    "krun.dll": "krun.dll",
    "libkrunfw.dll": "libkrunfw.dll",
    "LICENSE-libkrun": "lib/LICENSE-libkrun",
    "NOTICE-libkrun": "lib/NOTICE-libkrun",
    "LICENSES-pill-vm-net.txt": "LICENSES-pill-vm-net.txt",
}
# What a build leaves in desktop/ (its .gitignore).
MADE = ("target", "binaries", "resources", "lib", "gen", "cua")

_spec = importlib.util.spec_from_file_location("sign_windows_file", os.path.join(HERE, "sign-windows-file.py"))
signer = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(signer)
Refused, say, sha256 = signer.Refused, signer.say, signer.sha256


def step(text):
    say(f"== {text}")


def read(path):
    with open(path, "rb") as f:
        return f.read()


def write(path, data):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(data)


def is_program(path):
    with open(path, "rb") as f:
        return f.read(2) == b"MZ"


def plain(path, what):
    """`path`, a file itself with something in it."""
    if os.path.islink(path):
        raise Refused(f"{what} is a link")
    if not os.path.isfile(path) or not os.path.getsize(path):
        raise Refused(f"no {what}: it is needed, and never left out")
    return path


def copy(source, to, what):
    plain(source, what)
    os.makedirs(os.path.dirname(to), exist_ok=True)
    shutil.copyfile(source, to)


def tree(root, leave=()):
    """Every file under `root`, by its path there with /; a link, or what is no file, is
    refused. What is right in `root` by a name in `leave` is never looked at."""
    found = {}

    def stop(err):
        raise err

    for top, folders, names in os.walk(root, onerror=stop):
        if top == root:
            folders[:] = [name for name in folders if name not in leave]
            names = [name for name in names if name not in leave]
        folders.sort()
        for name in folders + names:
            at = os.path.join(top, name)
            rel = os.path.relpath(at, root).replace(os.sep, "/")
            mode = os.lstat(at).st_mode
            if stat.S_ISREG(mode):
                found[rel] = at
            elif not stat.S_ISDIR(mode):
                raise Refused(f"{rel} is a link, or no plain file")
    return found


def copy_tree(source, to, what, leave=()):
    if os.path.islink(source) or not os.path.isdir(source):
        raise Refused(f"no folder of {what}")
    for rel, at in tree(source, leave).items():
        os.makedirs(os.path.dirname(os.path.join(to, rel)), exist_ok=True)
        shutil.copyfile(at, os.path.join(to, rel))


def merged(a, b):
    """As the Tauri CLI lays one configuration over another."""
    if not (isinstance(a, dict) and isinstance(b, dict)):
        return b
    return {**a, **{k: merged(a[k], v) if k in a else v for k, v in b.items()}}


def msi_version(version):
    """A version of numbers alone, which is all Windows Installer reads."""
    core, _, pre = version.partition("-")
    numbers = core.split(".")
    if pre:
        last = pre.rsplit(".", 1)[-1]
        if not last.isdigit():
            raise Refused(f"no .msi can be made of {version}: Windows Installer needs its pre-release to end in a number")
        numbers.append(str(int(last)))
    if any(int(n) > most for n, most in zip(numbers, (255, 255, 65535, 65535))):
        raise Refused(f"no .msi can be made of {version}: Windows Installer counts to 255.255.65535.65535")
    return ".".join(numbers)


def tauri_pin():
    """The Tauri CLI the build has, as build-release.sh says."""
    said = re.findall(r"^TAURI_CLI_VERSION=([0-9]+\.[0-9]+\.[0-9]+)\s*$", read(plain(os.path.join(HERE, "build-release.sh"), "build-release.sh")).decode("utf-8", "replace"), re.MULTILINE)
    if len(said) != 1:
        raise Refused("build-release.sh does not say, once, which Tauri CLI it builds with (TAURI_CLI_VERSION)")
    return said[0]


def feed(path, version):
    """Where the build's app looks for its updates, as the build's own sums say."""
    lines = read(plain(path, "sums of the build (--unsigned-sums)")).decode("utf-8", "replace").splitlines()
    tarball = f"pill-v{version}-windows-x86_64.tar.gz"
    if not any(re.fullmatch(rf"[0-9a-f]{{64}} [ *]{re.escape(tarball)}", line) for line in lines):
        raise Refused(f"--unsigned-sums has no SHA-256 of {tarball}: it is not this version's build's")
    said = [line[len("# updates from ") :] for line in lines if line.startswith("# updates from ")]
    if len(said) != 1 or not re.fullmatch(r"https?://[A-Za-z0-9.:/_~-]+", said[0]):
        raise Refused("--unsigned-sums does not say, once, where the app looks for its updates (# updates from <address>)")
    if said[0] != LIVE:
        if os.environ.get("PILL_DESKTOP_TEST_BUILD") != "1":
            raise Refused(f"this app looks for its updates at {said[0]}, not {LIVE}: for a test alone, which PILL_DESKTOP_TEST_BUILD=1 says this is")
        say(f"{NAME}: warning: this app looks for its updates at {said[0]}: for a test, never a release")
    return said[0]


class Release:
    def __init__(self, args, work):
        self.version, self.targets, self.scan = args.version, args.targets, args.defender_scan
        self.backend, self.url = args.backend, args.timestamp_url
        self.args, self.work = args, work
        self.bin = os.path.join(work, "bin")  # as --bin-dir
        self.shell = os.path.join(work, "shell", "Pill.exe")  # not beside pill.exe, which Windows takes for the same
        self.app = os.path.join(work, "app")
        self.stage = None
        self.signers = set()
        with open(os.path.join(REPO, "pill", "desktop", "tauri.windows.conf.json"), encoding="utf-8") as f:
            self.conf = json.load(f)
        self.sidecars = [s.rsplit("/", 1)[-1] for s in self.conf["bundle"]["externalBin"]]
        self.programs = {}  # name in unsigned.sha256: its copy here
        self.signed = {}  # the same: its SHA-256 once signed
        self.made = {}  # what goes in --out-dir: its SHA-256 as it was checked

    # --- Tools. ---

    def run(self, argv, what, env=None, cwd=None, quiet=False, limit=1800):
        code, said = signer.run(argv, env=signer.without_secrets() if env is None else env, cwd=cwd, quiet=quiet, limit=limit)
        if code != 0:
            if quiet:
                say("  " + said.strip().replace("\n", "\n  "))
            raise Refused(f"{what} (exit {code})")

    def crt(self, *paths, ours=True):
        """No program at `paths` needs a C runtime DLL, and, but for an installer itself
        (not `ours`: its stub is Tauri's), each of Pill's says it is of this version."""
        readobj = os.environ.get("PILL_READOBJ")
        says = ["--check-versioninfo", "--expected-version", self.version] if ours else []
        self.run(
            [sys.executable, "-I", os.path.join(HERE, "check-windows-crt.py"), *(["--readobj", readobj] if readobj else []), *says, *paths],
            "a program cannot ship (above)",
        )

    def by_one(self, path, by):
        """One release, one signer: what somebody else signed is not ours."""
        self.signers.add(by)
        if len(self.signers) > 1:
            raise Refused(f"{os.path.basename(path)}: signed by another than the rest: {', '.join(sorted(self.signers))}")

    def verify(self, path):
        self.by_one(path, signer.verify(path, self.backend))

    def sign(self, path, was=None):
        """Its SHA-256, as it was checked once signed: never what it was before, which
        is `was` where that is written down already."""
        before = sha256(path) if was is None else was
        by, after = signer.sign(path, self.backend, self.url, before)
        self.by_one(path, by)
        if after == before:
            raise Refused(f"{os.path.basename(path)} is as it was before it was signed")
        return after

    def settle(self, path, check):
        """Checks a file of the release, and keeps the SHA-256 it had all through that."""
        name = os.path.basename(path)
        digest = sha256(path)
        check()
        if sha256(path) != digest:
            raise Refused(f"{name} changed while it was checked")
        self.made[name] = digest

    def intact(self):
        """All that was made is there, as it was checked, and nothing else is."""
        there = set(os.listdir(self.stage))
        wrong = [f"no {name}, which was made and checked" for name in sorted(set(self.made) - there)]
        wrong += [f"{name}, which nothing here made" for name in sorted(there - set(self.made))]
        for name in sorted(there & set(self.made)):
            at = os.path.join(self.stage, name)
            if os.path.islink(at) or not os.path.isfile(at) or sha256(at) != self.made[name]:
                wrong.append(f"a {name} that has changed since it was checked")
        self.wrong(wrong, "what was made")

    def tauri(self):
        """The Tauri CLI here is the build's own version."""
        pin = tauri_pin()
        code, said = signer.run([self.cargo(), "tauri", "--version"], env=signer.without_secrets(), quiet=True, limit=300)
        here = re.findall(r"^tauri-cli (\S+)\s*$", said, re.MULTILINE)
        if code != 0 or len(here) != 1:
            raise Refused(f"no Tauri CLI answers here (cargo tauri --version, exit {code}): install {pin}, which the build has (cargo install tauri-cli --version ={pin} --locked)")
        if here[0] != pin:
            raise Refused(f"the Tauri CLI here is {here[0]}, not {pin}, which the build has (cargo install tauri-cli --version ={pin} --locked)")

    def cargo(self):
        return signer.tool("PILL_WIN_CARGO", "cargo")

    # --- 1 and 2: what came. ---

    def take(self):
        step("what is to be signed")
        given = self.args
        for f in ("LICENSE", "NOTICE", "THIRD_PARTY_NOTICES.md", "pill/packaging/" + OFFER, "pill/scripts/package.sh"):
            if b"\r" in read(plain(os.path.join(REPO, f), f)):
                raise Refused(f"{f} has Windows' line ends: the checkout is not as in Git (git config core.autocrlf false)")
        if PLACE not in read(os.path.join(REPO, "pill", "packaging", OFFER)):
            raise Refused(f"pill/packaging/{OFFER} names no release")
        names = {("cua/" if s == "cua-driver" else "") + s + ".exe" for s in self.sidecars} | {"pill.exe"}
        names |= {at for at in LIB.values() if at.endswith(".dll")}
        for rel in sorted(names | set(LIB.values())):
            copy(os.path.join(given.bin_dir, rel), os.path.join(self.bin, rel), rel)
        for rel in sorted(names):
            self.programs[rel] = os.path.join(self.bin, rel)
        copy(given.pill_exe, self.shell, "Pill.exe")
        self.programs["desktop/Pill.exe"] = self.shell
        copy_tree(given.app_dist, self.app, "the web app")
        plain(os.path.join(self.app, "index.html"), "index.html in the web app")
        self.app_version(plain(os.path.join(self.app, "pill-build.json"), "pill-build.json in the web app"))
        # Signed there, and not in the stage, which holds what is made and nothing else.
        self.installer = os.path.join(self.work, "installer", "install.ps1")
        copy(given.install_ps1, self.installer, "install.ps1")
        self.crt(self.bin, os.path.dirname(self.shell))
        self.unsigned = {rel: sha256(at) for rel, at in self.programs.items()}
        name = f"pill-v{self.version}-windows-x86_64-unsigned.sha256"
        hashes = "".join(f"{self.unsigned[rel]}  {rel}\n" for rel in sorted(self.unsigned)).encode()
        write(os.path.join(self.stage, name), hashes)
        self.made[name] = hashlib.sha256(hashes).hexdigest()

    def app_version(self, stamp):
        """The web app is this version's: as pack-web-ui.py reads what its build says."""
        try:
            said = json.loads(read(stamp).decode("utf-8")).get("app_version")
        except (ValueError, AttributeError):
            said = None
        if not isinstance(said, str) or not re.fullmatch(re.escape(self.version) + r"(\+[0-9a-f]{12})?", said):
            raise Refused(f"the web app says it was built as {said!r}, not {self.version} (pill-build.json)")

    # --- 3: signed. ---

    def sign_programs(self):
        step(f"{len(self.programs)} programs and libraries, signed")
        for rel, at in self.programs.items():
            # The very bytes unsigned.sha256 names, or none.
            self.signed[rel] = self.sign(at, self.unsigned[rel])
        self.done = os.path.join(self.work, "signed.txt")
        write(self.done, "".join(f"{d}\n" for d in sorted(self.signed.values())).encode())

    # --- 4: the CLI's tarball. ---

    def bash(self):
        # On Windows never the one on PATH first: System32's is WSL's.
        given = os.environ.get("PILL_WIN_BASH")
        if os.name == "nt" and not given:
            git = os.path.expandvars(r"${ProgramFiles}\Git\bin\bash.exe")
            if not os.path.isfile(git):
                raise Refused("no bash of Git for Windows: name one in PILL_WIN_BASH")
            return git
        return signer.tool("PILL_WIN_BASH", "bash")

    def pack(self):
        top = f"pill-v{self.version}-windows-x86_64"
        step(top + ".tar.gz")
        env = signer.without_secrets()
        env.pop("PILL_PACKAGE_ALLOW_MISSING", None)
        packed = os.path.join(self.work, "packed")
        slashes = [p.replace(os.sep, "/") for p in (os.path.join(HERE, "package.sh"), self.bin, self.app, packed)]
        self.run([self.bash(), slashes[0], self.version, "windows", "x86_64", *slashes[1:]], "package.sh packed no tarball", env=env)
        out = os.path.join(self.stage, top + ".tar.gz")
        # Again, with modes said here: Windows' disks keep none, so there the
        # ones package.sh sets are not the ones its tar reads back.
        held = {}
        with tarfile.open(os.path.join(packed, top + ".tar.gz"), "r:gz") as old:
            for m in old:
                if not (m.isreg() or m.isdir()) or not (m.name + "/").startswith(top + "/") or ".." in m.name.split("/"):
                    raise Refused(f"{top}.tar.gz holds {m.name}, which is no plain file or folder of its own")
                held[m.name] = old.extractfile(m).read() if m.isreg() else None
        with open(out, "wb") as raw, gzip.GzipFile(filename="", mode="wb", compresslevel=9, fileobj=raw, mtime=0) as zipped:
            with tarfile.open(fileobj=zipped, mode="w", format=tarfile.PAX_FORMAT) as new:
                for name in sorted(held):
                    entry = tarfile.TarInfo(name)
                    entry.mtime = int(os.environ["SOURCE_DATE_EPOCH"])
                    if held[name] is None:
                        entry.type, entry.mode = tarfile.DIRTYPE, 0o755
                        new.addfile(entry)
                    else:
                        entry.size = len(held[name])
                        entry.mode = 0o755 if name.lower().endswith(signer.PE) else 0o644
                        new.addfile(entry, io.BytesIO(held[name]))
        self.settle(out, lambda: self.check_tarball(out, top))

    def check_tarball(self, path, top):
        inside = os.path.join(self.work, "unpacked-cli")
        with tarfile.open(path, "r:gz") as tar:
            for m in tar:
                if m.isreg():
                    write(os.path.join(inside, *m.name.split("/")), tar.extractfile(m).read())
        root = os.path.join(inside, top)
        files = tree(root)
        wrong = [f"no {rel} as signed" for rel in self.programs if rel != "desktop/Pill.exe" and (rel not in files or sha256(files[rel]) != self.signed[rel])]
        wrong += self.unsigned_in(files, set())
        wrong += self.offer_wrong(files, OFFER)
        self.wrong(wrong, os.path.basename(path))
        self.crt(path)

    # --- 5: the installers. ---

    def desktop(self):
        """A copy of pill/desktop, with what its configuration names in place."""
        root = os.path.join(self.work, "r")
        desktop = os.path.join(root, "pill", "desktop")
        copy_tree(os.path.join(REPO, "pill", "desktop"), desktop, "the desktop app", leave=MADE)
        # Nothing is compiled, but Cargo reads the manifests desktop's names.
        copy(os.path.join(REPO, "pill", "Cargo.toml"), os.path.join(root, "pill", "Cargo.toml"), "pill/Cargo.toml")
        for rel in re.findall(r'path\s*=\s*"\.\./(crates/[\w-]+)"', read(os.path.join(desktop, "Cargo.toml")).decode()):
            copy_tree(os.path.join(REPO, "pill", rel), os.path.join(root, "pill", rel), "pill/" + rel, leave=("target",))
        for name in self.sidecars:
            rel = ("cua/" if name == "cua-driver" else "") + name + ".exe"
            copy(self.programs[rel], os.path.join(desktop, "binaries", f"{name}-{TARGET}.exe"), rel)
        for source in self.conf["bundle"]["resources"]:
            if source.startswith("../"):
                rel = os.path.normpath(os.path.join("pill", "desktop", source))
                if rel.startswith(".."):
                    raise Refused(f"{source} is outside the repository")
                copy(os.path.join(REPO, rel), os.path.join(root, rel), rel)
            elif source.startswith("lib/"):
                name = source[len("lib/") :]
                if name not in LIB:
                    raise Refused(f"tauri.windows.conf.json names {source}, and nothing here says where it is from")
                copy(os.path.join(self.bin, LIB[name]), os.path.join(desktop, "lib", name), name)
            elif source not in ("resources/app/", "resources/plugins/"):
                raise Refused(f"tauri.windows.conf.json names {source}, and nothing here makes it")
        copy_tree(self.app, os.path.join(desktop, "resources", "app"), "the web app")
        for plugin in PLUGINS:
            at = os.path.join(REPO, "pill", "plugins", plugin)
            plain(os.path.join(at, "pill-plugin.json"), f"pill/plugins/{plugin}/pill-plugin.json")
            copy_tree(at, os.path.join(desktop, "resources", "plugins", plugin), f"pill/plugins/{plugin}", leave=("tests",))
        offer = read(os.path.join(REPO, "pill", "packaging", OFFER))
        write(os.path.join(desktop, "resources", OFFER), offer.replace(PLACE, self.version.encode()))
        return desktop

    def bundle(self, kind, desktop):
        nsis = kind == "nsis"
        name = f"pill-desktop-v{self.version}-windows-x86_64.{'exe' if nsis else 'msi'}"
        step(name)
        release = os.path.join(self.work, "t", TARGET, "release")
        shutil.rmtree(release, ignore_errors=True)
        shell = os.path.join(release, "Pill.exe")
        copy(self.shell, shell, "Pill.exe")
        powershell = signer.tool("PILL_WIN_POWERSHELL", "powershell")
        windows = {"signCommand": {"cmd": powershell, "args": ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", os.path.join(HERE, "sign-windows-file.ps1"), "%1"]}}
        if nsis:
            windows["nsis"] = {"installerHooks": os.path.join(desktop, "windows", "installer-hooks.nsh")}
        else:
            windows["wix"] = {"version": msi_version(self.version)}
        more = {
            "version": self.version,
            "bundle": {"resources": {f"resources/{LIST}": LIST, f"resources/{OFFER}": f"notices/{OFFER}"}, "windows": windows},
        }
        more_file, conf_file = (os.path.join(self.work, f"{kind}-{f}.json") for f in ("more", "conf"))
        conf = merged(self.conf, more)
        for at, what in ((more_file, more), (conf_file, conf)):
            write(at, json.dumps(what).encode())
        listed = os.path.join(desktop, "resources", LIST)
        if os.path.exists(listed):
            os.remove(listed)
        self.run(
            [sys.executable, "-I", os.path.join(HERE, "windows-files-list.py"), *([] if nsis else ["--no-uninstaller"]), conf_file, desktop, self.version, TARGET, shell, listed],
            "no list could be made of what the installer holds",
        )
        # What each file must be, before Tauri has had it in hand.
        expected = self.expected(conf, desktop, shell)
        # Tauri's own children sign, so it has what the backend signs with, and no
        # other secret: makensis and WiX are given all it has.
        env = {
            **signer.without_secrets(keep=signer.OWN[self.backend]),
            "CARGO_TARGET_DIR": os.path.join(self.work, "t"),
            "PILL_PYTHON": sys.executable,
            "PILL_WIN_SIGN_BACKEND": self.backend,
            "PILL_WIN_SIGN_TIMESTAMP_URL": self.url,
            "PILL_WIN_SIGN_DONE": self.done,
        }
        if self.backend != "command":
            env["TAURI_WINDOWS_SIGNTOOL_PATH"] = signer.signtool()
        # The languages, as build-windows-desktop.sh has them: the installer is made again here.
        chinese = ["--config", os.path.join(desktop, "chinese", "tauri.windows.json")] if nsis and os.environ.get("PILL_I18N_CHINESE") == "1" else []
        # --no-binary-patching: as in build-windows-desktop.sh. `bundle` compiles nothing.
        self.run(
            [self.cargo(), "tauri", "bundle", "--ci", "--target", TARGET, "--bundles", kind, "--no-binary-patching", "--config", more_file, *chinese],
            f"Tauri made no {name}", env=env, cwd=desktop, limit=3600,
        )
        if nsis:
            self.run(
                [sys.executable, "-I", os.path.join(HERE, "check-nsis-removes.py"), os.path.join(release, "nsis", "x64"), windows["nsis"]["installerHooks"]],
                "the uninstaller could remove what is not Pill's (above)",
            )
        folder = os.path.join(release, "bundle", kind)
        made = sorted(f for f in os.listdir(folder) if f.lower().endswith(name[-4:])) if os.path.isdir(folder) else []
        if len(made) != 1 or not made[0].startswith(f"Pill_{self.version}_x64"):
            raise Refused(f"Tauri made no {name}: {' '.join(made) or 'nothing'}")
        out = os.path.join(self.stage, name)
        copy(os.path.join(folder, made[0]), out, made[0])

        def check():
            self.verify(out)
            self.check_installer(out, kind, expected)

        self.settle(out, check)

    def expected(self, conf, desktop, shell):
        """The SHA-256 of each file the installer puts in the app's folder, by its place there."""
        want = {"Pill.exe": sha256(shell)}
        for name in self.sidecars:
            want[name + ".exe"] = sha256(os.path.join(desktop, "binaries", f"{name}-{TARGET}.exe"))
        for source, to in conf["bundle"]["resources"].items():
            at = os.path.join(desktop, source)
            if source.endswith("/"):
                files = tree(at)
                if not files:
                    raise Refused(f"{source} is empty")
                want.update({to + rel: sha256(f) for rel, f in files.items()})
            else:
                want[to] = sha256(at)
        return want

    def unpack(self, path, kind):
        """The folder the installer's files are in, once unpacked."""
        to = os.path.join(self.work, f"in-{kind}")
        os.mkdir(to)
        why = f"{os.path.basename(path)} cannot be unpacked"
        if kind == "nsis":
            self.run([signer.tool("PILL_WIN_7Z", "7z", "7zz", places=(r"${ProgramFiles}\7-Zip\7z.exe",)), "x", "-y", "-bd", f"-o{to}", path], why, quiet=True)
            return to
        if shutil.which("msiexec"):
            # An administrative install: the files alone, and nothing registered.
            # Its own reading of a command line: a property's value is quoted, not
            # the whole of it.
            self.run_line(f'msiexec /a "{path}" /qn /norestart TARGETDIR="{to}"', why)
        else:
            self.run([signer.tool("PILL_WIN_MSIEXTRACT", "msiextract"), "-C", to, path], why, quiet=True)
        found = [os.path.dirname(at) for rel, at in tree(to).items() if rel.rsplit("/", 1)[-1] == "Pill.exe"]
        if len(found) != 1:
            raise Refused(f"{os.path.basename(path)} holds {len(found)} of Pill.exe")
        root = found[0]
        # The .msi itself is copied there too, right in the folder, with no files in it.
        more = [rel for rel, at in tree(to).items() if not at.startswith(root + os.sep) and not ("/" not in rel and rel.lower().endswith(".msi"))]
        if more:
            raise Refused(f"{os.path.basename(path)} puts files outside the app's folder: {', '.join(more[:10])}")
        return root

    def run_line(self, line, what):
        try:
            code = subprocess.run(line, env=signer.without_secrets(), stdin=subprocess.DEVNULL, check=False, timeout=1800).returncode
        except subprocess.TimeoutExpired:
            raise Refused(f"{what} (msiexec did not end in 1800 seconds)") from None
        if code != 0:
            raise Refused(f"{what} (msiexec's exit {code})")

    def check_installer(self, path, kind, expected):
        nsis = kind == "nsis"
        root = self.unpack(path, kind)
        files = tree(root)
        # NSIS's own: its plugins, and the script 7z writes of it.
        own = {rel for rel in files if nsis and (rel.startswith("$PLUGINSDIR/") or rel.startswith("[NSIS]"))}
        want = dict(expected)
        if nsis:
            want["pill-files.part.json"] = want[LIST]  # written first and taken away (installer-hooks.nsh)
        wrong = []
        for rel, digest in sorted(want.items()):
            if rel not in files:
                wrong.append(f"no {rel}")
            elif sha256(files[rel]) != digest:
                wrong.append(f"another {rel} than the one made for it")
        wrong += [f"{rel}, which nothing here put in it" for rel in sorted(set(files) - set(want) - own - ({"uninstall.exe"} if nsis else set()))]
        wrong += self.list_wrong(files, expected, nsis)
        wrong += self.offer_wrong(files, f"notices/{OFFER}")
        made_there = {rel for rel in own if rel.startswith("$PLUGINSDIR/")}
        if nsis:
            made_there.add("uninstall.exe")
            if "uninstall.exe" not in files:
                wrong.append("no uninstall.exe")
        wrong += self.unsigned_in(files, made_there)
        self.wrong(wrong, os.path.basename(path))
        if nsis:
            self.crt(path, ours=False)
        self.crt(root)
        say(f"{NAME}: {os.path.basename(path)}: {len(want)} files as made, and every program in it signed")

    def list_wrong(self, files, expected, nsis):
        """What the list in the installer says that is not so of what is beside it."""
        if LIST not in files:
            return []  # said already
        try:
            listed = json.loads(read(files[LIST]))
            version, sizes = listed["version"], dict(listed["files"])
        except (ValueError, KeyError, TypeError):
            return ["a list that cannot be read"]
        wrong = [] if version == self.version else ["a list of another version"]
        unsized = {LIST, "uninstall.exe"} if nsis else {LIST}
        wrong += [f"a list that is wrong about {rel}" for rel in sorted(set(sizes) ^ (set(expected) | unsized))]
        for rel, size in sorted(sizes.items()):
            if (size is None) != (rel in unsized):
                wrong.append(f"a list that says {rel} is {size} bytes")
            elif size is not None and rel in files and os.path.getsize(files[rel]) != size:
                wrong.append(f"a list that says {rel} is {size} bytes, not {os.path.getsize(files[rel])}")
        return wrong

    def offer_wrong(self, files, rel):
        if rel not in files:
            return [f"no {rel}"]
        text = read(files[rel])
        return [f"a {rel} that names no release"] if PLACE in text or self.version.encode() not in text else []

    def unsigned_in(self, files, made_there):
        """Every program among `files` is one signed above, or is signed itself, as those `made_there` are."""
        wrong, ours = [], set(self.signed.values())
        for rel, at in sorted(files.items()):
            if not (is_program(at) or rel.lower().endswith(signer.PE)):
                continue
            if rel not in made_there and sha256(at) in ours:
                continue
            if rel not in made_there:
                wrong.append(f"{rel}, a program that is not one signed here")
                continue
            try:
                self.verify(at)
            except signer.Leaked:
                raise
            except Refused as err:
                wrong.append(f"{rel}, not signed as it must be ({err})")
        return wrong

    def wrong(self, all_of_it, name):
        # All of it is said, not the first alone: a run takes long.
        if all_of_it:
            for what in all_of_it[:40]:
                say(f"  holds {what}")
            raise Refused(f"{name} is not what it must be: {len(all_of_it)} wrong in it (above)")

    # --- 6 to 8. ---

    def finish(self):
        step("install.ps1")
        self.made["install.ps1"] = self.sign(self.installer)
        copy(self.installer, os.path.join(self.stage, "install.ps1"), "install.ps1")
        self.intact()
        if self.scan:
            step("Microsoft Defender")
            # -DisableRemediation: what it finds is said, and not taken away.
            self.run([self.defender(), "-Scan", "-ScanType", "3", "-File", self.stage, "-DisableRemediation"], "Microsoft Defender found something, or did not scan")
            self.intact()
        # The build's own first line stays: pill-redpill-release ships no app without it.
        sums = f"# updates from {self.args.feed}\n" + "".join(f"{self.made[name]}  {name}\n" for name in sorted(self.made))
        write(os.path.join(self.stage, f"pill-v{self.version}-windows-x86_64.sums"), sums.encode())
        return sums

    def defender(self):
        return signer.tool(
            "PILL_WIN_MPCMDRUN", "MpCmdRun",
            places=(r"${ProgramData}\Microsoft\Windows Defender\Platform\*\MpCmdRun.exe", r"${ProgramFiles}\Windows Defender\MpCmdRun.exe"),
        )

    def make(self):
        self.tauri()
        self.take()
        self.sign_programs()
        self.pack()
        if self.targets:
            desktop = self.desktop()
            for kind in self.targets:
                self.bundle(kind, desktop)
        return self.finish()


def arguments(argv):
    parser = argparse.ArgumentParser(prog=NAME, description="Signs a release's Windows programs and packs them.", allow_abbrev=False)
    for name in ("version", "bin-dir", "pill-exe", "app-dist", "install-ps1", "unsigned-sums", "out-dir"):
        parser.add_argument(f"--{name}", required=True)
    parser.add_argument("--targets", default="nsis,msi")
    parser.add_argument("--backend")
    parser.add_argument("--timestamp-url")
    parser.add_argument("--defender-scan", action="store_true")
    args = parser.parse_args(argv)
    args.version = args.version[1:] if args.version.startswith("v") else args.version
    # As check-windows-crt.py's --expected-version, which each program is held to.
    found = re.fullmatch(r"(0|[1-9][0-9]{0,4})\.(0|[1-9][0-9]{0,4})\.(0|[1-9][0-9]{0,4})(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?", args.version)
    if not found or any(int(part) > 0xFFFF for part in found.group(1, 2, 3)):
        raise Refused(f"--version: {args.version!r} is not a version (MAJOR.MINOR.PATCH, each at most 65535, with an optional -pre)")
    args.targets = args.targets.split(",")
    if not set(args.targets) <= {"nsis", "msi"} or len(set(args.targets)) != len(args.targets):
        raise Refused("--targets is nsis, msi or both, with a comma between")
    if "msi" in args.targets:
        msi_version(args.version)
    if not re.fullmatch(r"[0-9]+", os.environ.get("SOURCE_DATE_EPOCH", "")):
        raise Refused("SOURCE_DATE_EPOCH is not set to a time (git log -1 --pretty=%ct)")
    args.backend = signer.chosen(args.backend)
    args.timestamp_url = signer.timestamp_url(args.backend, args.timestamp_url)
    if args.backend == "command":
        say(f"{NAME}: warning: signed by a test's stand-in: for a test, never a release")
    elif not os.environ.get("PILL_WIN_SIGN_PUBLISHER", "").strip():
        raise Refused("PILL_WIN_SIGN_PUBLISHER is not set: the name on the certificate, which every signature is held to")
    args.feed = feed(args.unsigned_sums, args.version)
    args.out_dir = os.path.abspath(args.out_dir)
    if os.path.islink(args.out_dir) or (os.path.lexists(args.out_dir) and (not os.path.isdir(args.out_dir) or os.listdir(args.out_dir))):
        raise Refused("--out-dir is there already, and not an empty folder")
    out = os.path.realpath(args.out_dir)
    for name in ("bin_dir", "app_dist"):
        at = os.path.realpath(getattr(args, name))
        if out == at or out.startswith(at + os.sep):
            raise Refused(f"--out-dir is in --{name.replace('_', '-')}")
    return args


def main(argv):
    # A run told to stop cleans up as one that failed.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(f"{NAME}: stopped"))
    # What was signed already is this run's to say, to Tauri alone: never the caller's.
    os.environ.pop("PILL_WIN_SIGN_DONE", None)
    stage = None
    try:
        args = arguments(argv)
        parent = os.path.dirname(args.out_dir)
        os.makedirs(parent, exist_ok=True)
        # Short: the .msi's tools stop at paths of 260 characters.
        with tempfile.TemporaryDirectory(prefix="pws-", ignore_cleanup_errors=True) as work:
            release = Release(args, os.path.realpath(work))
            # Beside --out-dir, so putting it there is one rename.
            release.stage = stage = tempfile.mkdtemp(prefix=".signing-", dir=parent)
            sums = release.make()
        os.chmod(stage, 0o755)
        if os.path.isdir(args.out_dir):
            os.rmdir(args.out_dir)
        signer.put(stage, args.out_dir)
        stage = None
        print(sums, end="")
        say(f"{NAME}: all of it in {args.out_dir}, signed by {', '.join(release.signers)}")
    except (Refused, OSError, tarfile.TarError, EOFError) as err:
        # Never a traceback, which would show what a call was given.
        sys.exit(f"{NAME}: {signer.redact(str(err), signer.secrets())[0]}")
    finally:
        if stage:
            shutil.rmtree(stage, ignore_errors=True)


if __name__ == "__main__":
    main(sys.argv[1:])
