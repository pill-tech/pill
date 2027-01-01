#!/usr/bin/env python3
"""Checks the programs and libraries shipped for Windows: none needs a C runtime
DLL, and none is one Pill never ships.

    python3 -I pill/scripts/check-windows-crt.py [--readobj <llvm-readobj>] [--check-versioninfo [--expected-version <version>]] <path>...

A clean Windows has no Visual C++ Redistributable: a program that imports
VCRUNTIME140.dll does not start there (0xC0000135). So everything shipped for
Windows links the C runtime in (+crt-static), and this reads each PE file's
import tables, load-time and delay-loaded, and fails on a CRT DLL in either.

The same for MinGW's runtime DLLs, which Windows has none of, and the C++
libraries that come with Visual Studio (MFC, ATL, OpenMP, ConcRT, C++/CX).

Nor may there be a Linux program, or one of those Pill leaves to the person or to
upstream to give (an agent's CLI, claude or codex; bwrap; GStreamer): the licence
notices shipped beside the rest say nothing of them.

<path> is a file, a folder (every PE file under it) or a .tar.gz (every PE file
in it, read without unpacking). A path that holds no PE file fails, and so does
a file whose tables name no DLL at all, or go on past its end: a check that read
nothing passes nothing. In a folder or a .tar.gz a link fails too: Windows gets
plain files and folders alone, and what a link leads to would not be read.

Reads the files itself, so it runs wherever Python does. --readobj also has
`llvm-readobj --coff-imports` read each one, and fails where the two disagree
(pill/scripts/build-release.sh, where LLVM is).

--check-versioninfo also reads each program's version resource, and fails on one
that does not say Pill made it (CompanyName, ProductName), what it is
(FileDescription) and its version (FileVersion), or that says it is another file
(OriginalFilename): Microsoft Defender holds a blank one against a program. Every
.exe is held to it but Cua's own, the installer and what NSIS puts in it, and
those too when <path> names the file itself. A run that held no program to it
fails.

--expected-version, with it alone, also holds each one to the release it is
packed in, so none left from an earlier build is shipped: MAJOR.MINOR.PATCH and
an optional -pre, a leading v dropped. ProductVersion is that version, whole.
FileVersion is its three numbers and a 0 (1.2.3.0, prerelease or not), as the
programs beside the app have it, or that version whole, as Tauri gives Pill.exe.
"""

import os
import re
import struct
import subprocess
import sys
import tarfile
import tempfile

# msvcrt.dll, with no number, is Windows' own, on every one; msvcrtd.dll is not.
CRT = re.compile(
    r"^(vcruntime|vccorlib|vcamp|vcomp|msvcp|msvcr[0-9]|msvcrtd|ucrtbase|concrt|mfcm?[0-9]|atl[0-9]|(api|ext)-ms-win-crt-"
    r"|libgcc_s|libstdc\+\+|libwinpthread|libgomp|libssp|libc\+\+|libunwind)",
    re.I,
)
NEVER = re.compile(r"^(claude|codex|bwrap|bubblewrap|(lib)?gst(reamer)?)([-_.0-9]|$)", re.I)
PROGRAM = (".exe", ".dll")
# What a program of Pill's says of itself (pill/crates/win_versioninfo.rs).
MADE_BY = {"CompanyName": "Pill Technologies O\u00dc", "ProductName": "Pill"}
# The versions a build is stamped with (pill/crates/build_version.rs), each part in Windows' 16 bits.
VERSION = re.compile(r"v?((0|[1-9][0-9]{0,4})\.(0|[1-9][0-9]{0,4})\.(0|[1-9][0-9]{0,4})(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?)", re.A)
# Programs others make: Cua Driver, and NSIS' installer and what it puts in one.
OTHERS = re.compile(r"^(cua-driver|uninstall|pill-desktop-v.*|Pill_.*-setup)\.exe$|^\$PLUGINSDIR$", re.I)


class NotRead(Exception):
    pass


def u16(b, at):
    return struct.unpack_from("<H", b, at)[0]


def u32(b, at):
    return struct.unpack_from("<I", b, at)[0]


class Pe:
    """A PE file's folders, and its bytes by their address."""

    def __init__(self, b):
        self.b = b
        if b[:2] != b"MZ":
            raise NotRead("not a PE file")
        pe = u32(b, 0x3C)
        if b[pe : pe + 4] != b"PE\0\0":
            raise NotRead("not a PE file")
        sections, opt_size = u16(b, pe + 6), u16(b, pe + 20)
        opt = pe + 24
        magic = u16(b, opt)
        if magic == 0x20B:
            self.base, self.count_at = struct.unpack_from("<Q", b, opt + 24)[0], opt + 108
        elif magic == 0x10B:
            self.base, self.count_at = u32(b, opt + 28), opt + 92
        else:
            raise NotRead(f"an optional header of an unknown kind ({magic:#x})")
        self.table = [struct.unpack_from("<IIII", b, opt + opt_size + 40 * i + 8) for i in range(sections)]

    def offset(self, rva):
        for vsize, vaddr, rsize, raw in self.table:
            if vaddr <= rva < vaddr + max(vsize, rsize):
                if rva - vaddr >= rsize:
                    break
                return raw + rva - vaddr
        raise NotRead(f"no bytes at {rva:#x}")

    def directory(self, i):
        return u32(self.b, self.count_at + 4 + 8 * i) if i < u32(self.b, self.count_at) else 0


def imports(b):
    """The DLL names of a PE file's (load-time, delay) import tables."""
    try:
        pe = Pe(b)

        def name(rva):
            at = pe.offset(rva)
            return b[at : b.index(b"\0", at)].decode("ascii")

        def entries(i, size):
            """Directory i's entries, to the empty one that ends it."""
            if not pe.directory(i):
                return
            at = pe.offset(pe.directory(i))
            while True:
                # A slice past the end is empty, and would pass for that one.
                if at + size > len(b):
                    raise NotRead("an import table with no end")
                if not any(b[at : at + size]):
                    return
                yield at
                at += size

        load = {name(u32(b, at + 12)) for at in entries(1, 20)}
        # An old linker's table holds addresses, not offsets from the base.
        delay = {name(u32(b, at + 4) if u32(b, at) & 1 else u32(b, at + 4) - pe.base) for at in entries(13, 32)}
        return load, delay
    except (struct.error, IndexError, ValueError) as err:
        raise NotRead(f"its import tables cannot be read ({err})") from err


def version_strings(b):
    """What a PE file's version resource says, by key; None when it has none."""
    try:
        pe = Pe(b)
        if not pe.directory(2):
            return None
        top = pe.offset(pe.directory(2))

        def inside(at, kind=None):
            """The first entry of the resource folder at `at`, or the one numbered `kind`."""
            for i in range(u16(b, at + 12) + u16(b, at + 14)):
                number, to = struct.unpack_from("<II", b, at + 16 + 8 * i)
                if kind in (None, number):
                    return to
            return None

        # By type (16, RT_VERSION), name and language, to the entry they lead to.
        to = inside(top, 16)
        if to is None:
            return None
        for _ in range(2):
            to = inside(top + (to & 0x7FFFFFFF)) if to is not None and to >> 31 else None
        if to is None or to >> 31:
            raise NotRead("a version resource that leads nowhere")
        rva, size = struct.unpack_from("<II", b, top + to)
        at = pe.offset(rva)
        info = b[at : at + size]
        if len(info) != size:
            raise NotRead("a version resource past the file's end")
        said = {}

        def block(at, depth):
            """Reads the block at `at`; gives where it ends."""
            length, count, text = struct.unpack_from("<HHH", info, at)
            end = at + length
            if length < 6 or end > size:
                raise NotRead("a version resource cut short")
            key_end = at + 6
            while u16(info, key_end):
                key_end += 2
            key = info[at + 6 : key_end].decode("utf-16-le")
            if depth == 0 and key != "VS_VERSION_INFO":
                raise NotRead("a version resource of an unknown kind")
            value = (key_end + 2 + 3) & ~3
            if depth == 3:
                if text and count:
                    said[key] = info[value : min(value + 2 * count, end)].decode("utf-16-le").split("\0")[0]
                return end
            if depth == 1 and key != "StringFileInfo":
                return end
            inner = (value + (2 * count if text else count) + 3) & ~3
            while inner < end:
                inner = (block(inner, depth + 1) + 3) & ~3
            return end

        block(0, 0)
        return said
    except (struct.error, IndexError, ValueError) as err:
        raise NotRead(f"its version resource cannot be read ({err})") from err


def release_version(text):
    """The version `text` gives, with no leading v; None when it is none a build is stamped with."""
    found = VERSION.fullmatch(text)
    return found[1] if found and all(int(part) <= 0xFFFF for part in found.group(2, 3, 4)) else None


def wrong_versioninfo(name, said, version=None):
    """All that is wrong in what the program `name` says of itself, built for `version` when one is given."""
    if said is None:
        return ["has no version resource: it does not say who made it"]
    bad = [f"says its {key} is {said.get(key)!r}, not {want!r}" for key, want in MADE_BY.items() if said.get(key) != want]
    bad += [f"says no {key}" for key in ("FileDescription", "FileVersion") if not said.get(key)]
    if version:
        numbers = version.split("-")[0] + ".0"
        if said.get("FileVersion") and said["FileVersion"] not in (numbers, version):
            bad.append(f"says its FileVersion is {said['FileVersion']!r}, not {numbers!r} or {version!r}: it is not of version {version}")
        if said.get("ProductVersion") != version:
            bad.append(f"says its ProductVersion is {said.get('ProductVersion')!r}, not {version!r}")
    file = said.get("OriginalFilename")
    if file and file.lower() != name.lower():
        bad.append(f"says it is {file}")
    return bad


def said_by_readobj(readobj, path):
    out = subprocess.run([readobj, "--coff-imports", path], check=True, capture_output=True, text=True).stdout
    tables, now = {"Import {": set(), "DelayImport {": set()}, None
    for line in out.splitlines():
        if line in tables:
            now = tables[line]
        elif now is not None and line.startswith("  Name: "):
            now.add(line[len("  Name: ") :].strip())
    return tables["Import {"], tables["DelayImport {"]


def programs(path):
    """(name, bytes) of every PE file at `path`; bytes None for what is no plain file or folder."""
    if os.path.isdir(path):
        for top, dirs, files in os.walk(path):
            dirs.sort()
            for file in sorted(dirs + files):
                at = os.path.join(top, file)
                if os.path.islink(at) or not (os.path.isdir(at) or os.path.isfile(at)):
                    yield os.path.relpath(at, path), None
                    continue
                if os.path.isdir(at):
                    continue
                with open(at, "rb") as f:
                    if file.lower().endswith(PROGRAM) or f.read(4).startswith((b"MZ", b"\x7fELF")):
                        f.seek(0)
                        yield os.path.relpath(at, path), f.read()
    elif path.endswith(".tar.gz"):
        with tarfile.open(path, "r:gz") as tar:
            for member in tar:
                if member.isdir():
                    continue
                if not member.isreg():
                    yield member.name, None
                    continue
                data = tar.extractfile(member).read()
                if member.name.lower().endswith(PROGRAM) or data.startswith((b"MZ", b"\x7fELF")):
                    yield member.name, data
    else:
        with open(path, "rb") as f:
            yield os.path.basename(path), f.read()


def main(args):
    readobj, versioninfo, version = None, False, None
    while args[:1] in (["--readobj"], ["--check-versioninfo"], ["--expected-version"]):
        if args[0] == "--check-versioninfo":
            versioninfo, args = True, args[1:]
            continue
        if len(args) < 2:
            sys.exit(f"check-windows-crt.py: {args[0]} needs a {'program' if args[0] == '--readobj' else 'version'}")
        if args[0] == "--readobj":
            readobj = args[1]
        else:
            version = release_version(args[1])
            if not version:
                sys.exit(f"check-windows-crt.py: --expected-version is MAJOR.MINOR.PATCH with an optional -pre, not {args[1]!r}")
        args = args[2:]
    if not args or args[0].startswith("-"):
        sys.exit("usage: check-windows-crt.py [--readobj <llvm-readobj>] [--check-versioninfo [--expected-version <version>]] <file, folder or .tar.gz>...")
    if version and not versioninfo:
        sys.exit("check-windows-crt.py: --expected-version is read with --check-versioninfo alone: without it no version would be checked")
    bad = 0

    def wrong(name, why):
        nonlocal bad
        bad += 1
        print(f"check-windows-crt.py: {name}: {why}", file=sys.stderr)

    total = held = 0
    for path in args:
        found = 0
        itself = os.path.isfile(path) and not path.endswith(".tar.gz")
        try:
            for name, data in programs(path):
                if data is None:
                    wrong(name, "is a link, or no plain file")
                    continue
                found += 1
                if NEVER.match(os.path.basename(name)):
                    wrong(name, "is a program Pill never ships")
                if data.startswith(b"\x7fELF"):
                    wrong(name, "is a Linux program")
                    continue
                try:
                    load, delay = imports(data)
                except NotRead as err:
                    wrong(name, err)
                    continue
                if not load:
                    wrong(name, "names no DLL it loads: its import table was not read")
                crt = sorted(d for d in load | delay if CRT.match(d))
                if crt:
                    wrong(name, f"needs the C runtime's DLLs ({', '.join(crt)}): it must link it in (+crt-static)")
                if versioninfo and name.lower().endswith(".exe") and (itself or not any(OTHERS.match(part) for part in re.split(r"[/\\]", name))):
                    held += 1
                    try:
                        for why in wrong_versioninfo(os.path.basename(name), version_strings(data), version):
                            wrong(name, why)
                    except NotRead as err:
                        wrong(name, err)
                if readobj:
                    with tempfile.NamedTemporaryFile(suffix=".bin") as copy:
                        copy.write(data)
                        copy.flush()
                        said = said_by_readobj(readobj, copy.name)
                    if said != (load, delay):
                        wrong(name, f"llvm-readobj reads {sorted(said[0])} and {sorted(said[1])}, not {sorted(load)} and {sorted(delay)}")
        except (OSError, EOFError, tarfile.TarError, subprocess.CalledProcessError) as err:
            wrong(path, err)
        if not found:
            wrong(path, "holds no Windows program or library")
        total += found
    if versioninfo and not held:
        wrong(" ".join(args), "holds no program of Pill's to read a version resource in")
    if bad:
        sys.exit(1)
    print(f"check-windows-crt.py: none of {total} programs and libraries needs a C runtime DLL, or is one never shipped" + (", as llvm-readobj reads them too" if readobj else ""))
    if versioninfo:
        print(f"check-windows-crt.py: {held} programs say Pill made them, what they are and their version" + (f", {version}" if version else ""))


main(sys.argv[1:])
