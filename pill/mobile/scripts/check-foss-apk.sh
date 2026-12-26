#!/usr/bin/env bash
# Checks that a foss build carries nothing of Google's proprietary code, no updater of its own, and none of the build
# metadata that F-Droid refuses or that would keep two builds of the same source from being the same file.
#
#   scripts/check-foss-apk.sh <file.apk|file.aab>
#
# Fails on: a dex that names any class under com.google.firebase, com.google.mlkit, or com.google.android's gms, play or
# datatransport (a mention is enough, not only a class it defines); a dex that names any of the in-app updater's classes
# (src/play's `Ota*`) or an address it asks, which a minified build still says where it renames the class; the
# firebase-*.properties and play-services-*.properties those libraries leave in an APK; the dependency list (0x504b4453 in the APK's signing block, dependencies.pb in a
# bundle); the Git commit (version-control-info); a signing block that cannot be read, or that holds no signature of
# scheme v2 or v3 (the older v1 does not cover the whole file). An unsigned APK has no signing block, so only a signed one
# proves the dependency list is off, and the report says which.
set -euo pipefail
FILE="${1:?usage: check-foss-apk.sh <file.apk|file.aab>}"
[[ -f "$FILE" ]] || { echo "check-foss-apk: no such file: $FILE" >&2; exit 2; }
python3 -I - "$FILE" <<'PY'
import re, struct, sys, zipfile
from collections import Counter

path = sys.argv[1]
BANNED = re.compile(rb"L(com/google/(?:firebase|mlkit|android/gms|android/play|android/datatransport)/[\w/$]+);")
# All of src/play's `Ota*`, whatever it gains: main's own seam (`OtaBridge`) is the only one a foss build has.
UPDATER = re.compile(rb"L(dev/pill/app/Ota(?!Bridge(?:Kt)?[;$])[\w/$]*);")
ADDRESSES = [b"releases.pill.dev", b"release-assets.githubusercontent.com", b"objects.githubusercontent.com", b"pill-tech/pill/releases/download"]
problems = []
try:
    archive = zipfile.ZipFile(path)
except zipfile.BadZipFile:
    print(f"check-foss-apk: not a zip archive: {path}", file=sys.stderr)
    sys.exit(2)
with archive:
    # Entries, not names: a zip can hold one name twice, and reading by name gives the last alone.
    entries = archive.infolist()
    names = [e.filename for e in entries]
    dexes = [e for e in entries if re.search(r"(^|/)classes\d*\.dex$", e.filename)]
    if not dexes:
        problems.append("no classes.dex to check")
    for name in sorted(n for n, times in Counter(names).items() if times > 1):
        problems.append(f"more than one {name}")
    for dex in dexes:
        name = dex.filename
        code = archive.read(dex)
        for what, banned in (("Google", BANNED), ("updater", UPDATER)):
            found = sorted({m.decode() for m in banned.findall(code)})
            if found:
                problems.append(f"{name} names {len(found)} {what} classes: {', '.join(found[:5])}{' ...' if len(found) > 5 else ''}")
        for address in ADDRESSES:
            if address in code:
                problems.append(f"{name} names an updater's address: {address.decode()}")
    for name in names:
        if re.search(r"dependencies\.pb$|version-control-info", name):
            problems.append(f"build metadata: {name}")
        if re.search(r"(^|/)(firebase|play-services)-[^/]*\.properties$", name):
            problems.append(f"a Google library's file: {name}")


def signing_blocks(path):
    """The ids in an APK's signing block (just before the zip's central directory); None when it has none. ValueError when
    the zip's or the block's own sizes do not add up."""
    data = open(path, "rb").read()
    end = data.rfind(b"PK\x05\x06")
    if end < 0 or end + 22 > len(data):
        raise ValueError("no end of central directory")
    directory = struct.unpack_from("<I", data, end + 16)[0]
    if directory > end:
        raise ValueError("the central directory is past the end")
    if data[max(directory - 16, 0):directory] != b"APK Sig Block 42":
        return None
    # The size (8 bytes), the pairs, the size again, the magic (16); the size counts all but its own first copy.
    size = struct.unpack_from("<Q", data, directory - 24)[0] if directory >= 32 else 0
    if not 24 <= size <= directory - 8 or struct.unpack_from("<Q", data, directory - size - 8)[0] != size:
        raise ValueError("its size is wrong")
    at, stop, ids = directory - size, directory - 24, []
    while at < stop:
        length = struct.unpack_from("<Q", data, at)[0] if at + 12 <= stop else 0
        if not 4 <= length <= stop - at - 8:
            raise ValueError("a part of it has a wrong length")
        ids.append(struct.unpack_from("<I", data, at + 8)[0])
        at += 8 + length
    return ids


blocks = None
try:
    blocks = signing_blocks(path)
except ValueError as e:
    problems.append(f"the signing block cannot be read: {e}")
if blocks and 0x504B4453 in blocks:
    problems.append("the dependency list (DependencyInfoBlock, 0x504b4453) is in the signing block")
if blocks is not None and not {0x7109871A, 0xF05368C0} & set(blocks):
    problems.append("the signing block holds no v2 or v3 signature (0x7109871a, 0xf05368c0)")
if problems:
    print(f"check-foss-apk: {path}", *problems, sep="\n  ", file=sys.stderr)
    sys.exit(1)
signed = "not signed: no signing block to check" if blocks is None else "signing block: " + ", ".join(f"0x{b:08x}" for b in blocks)
print(f"check-foss-apk: {len(dexes)} dex, no Google classes, no updater, no build metadata ({signed})")
PY
