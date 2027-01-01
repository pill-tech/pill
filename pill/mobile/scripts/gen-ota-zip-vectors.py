#!/usr/bin/env python3
"""Writes test-vectors/ota-zip-vectors.json: the archives the apps' own unzippers (`OtaZip.swift`, `OtaZip.kt`) must take
or refuse alike. Made by hand, byte by byte, since no zip library writes the bad ones.

  python3 scripts/gen-ota-zip-vectors.py
"""
import base64
import importlib.util
import json
import struct
import tempfile
import zlib
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "test-vectors/ota-zip-vectors.json"


def archive(entries, comment=b"", gap=b"", count=None):
    """`entries`: dicts of name, data, and what to lie about."""
    body, directory = b"", b""
    for e in entries:
        name, data = e["name"], e.get("data", b"")
        method = e.get("method", 0)
        packed = data
        if method == 8:
            c = zlib.compressobj(9, zlib.DEFLATED, -15)
            packed = c.compress(data) + c.flush()
        packed = e.get("packed", packed) + e.get("tail", b"")
        size = e.get("size", len(data))
        crc = e.get("crc", zlib.crc32(data))
        flags = e.get("flags", 0)
        local_name = e.get("local_name", name)
        offset = e.get("offset", len(body))
        body += struct.pack("<IHHHHHIIIHH", 0x04034B50, 20, flags, method, 0, 0x21, crc, len(packed), size, len(local_name), 0) + local_name + packed
        directory += struct.pack("<IHHHHHHIIIHHHHHII", 0x02014B50, 0x0314, 20, flags, method, 0, 0x21, crc, len(packed), size, len(name), 0, 0, 0, 0, e.get("mode", 0o644) << 16, offset) + name
    n = len(entries) if count is None else count
    return body + gap + directory + struct.pack("<IHHHHIIH", 0x06054B50, 0, 0, n, n, len(directory), len(body) + len(gap), len(comment)) + comment


def packed_release(files):
    """The real packer's archive of a web build of these files: what it writes, whatever it would say of the page in them."""
    with tempfile.TemporaryDirectory() as root:
        for name, data in files.items():
            path = Path(root, "dist", name)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        spec = importlib.util.spec_from_file_location("pack_web_ui", Path(__file__).resolve().parents[2] / "scripts/pack-web-ui.py")
        packer = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(packer)
        out = Path(root, "web-ui.zip")
        packer.write(packer.packed(packer.files_of(f"{root}/dist")), str(out))
        return out.read_bytes()


def one(name=b"index.html", data=b"hello", **more):
    return archive([{"name": name, "data": data, **more}])


text = b"<!doctype html><title>Pill</title>" * 40
good = [
    {"name": b"assets/", "mode": 0o40755},
    {"name": b"assets/app-1.js", "data": b"export{}" * 500, "method": 8},
    {"name": b"index.html", "data": text, "method": 8, "mode": 0o100644},
    {"name": "assets/naïve.txt".encode(), "data": b"stored"},
    {"name": b"assets/empty.css", "data": b""},
]
bomb = {"name": b"a.bin", "data": bytes(300_000), "method": 8}

release = {
    "index.html": b'<!doctype html><script type="module" src="/assets/app-1.js"></script>',
    "pill-build.json": b'{"commit":null,"dirty":null,"app_version":"1.0.1+0123456789ab"}\n',
    "assets/app-1.js": b"export{}" * 500,
    "licenses/a.txt": b"MIT",
}

CASES = [
    ("a release, as pack-web-ui.py packs it", packed_release(release), {}, release),
    ("a bundle, stored and deflated", archive(good), {}, {e["name"].decode(): e.get("data", b"") for e in good if not e["name"].endswith(b"/")}),
    ("exactly at every limit", archive([{"name": b"a", "data": b"12345"}, {"name": b"b", "data": b"12345"}]), {"entries": 2, "entry": 5, "total": 10}, {"a": b"12345", "b": b"12345"}),
    ("up and out", one(b"../index.html"), {}, None),
    ("up and out from within", one(b"assets/../../index.html"), {}, None),
    # Marks that Swift joins to the slash beside them, into a character that is no longer "/".
    ("up and out, a combining mark after each slash", one("../\u0301b/../\u0301evil.txt".encode()), {}, None),
    ("up and out, a prepending mark before each slash", one("b\u0600/../evil.txt".encode()), {}, None),
    ("up and out, both", one("../\u0301b\u0600/../evil.txt".encode()), {}, None),
    ("a folder whose slash is joined to a mark", one("..\u0600/".encode(), b"", mode=0o40755), {}, {}),
    ("marks in a plain name", one("a\u0301/b\u0600.txt".encode()), {}, {"a\u0301/b\u0600.txt": b"hello"}),
    ("from the root", one(b"/index.html"), {}, None),
    ("a backslash", one(b"assets\\index.html"), {}, None),
    ("a NUL", one(b"index.html\0.js"), {}, None),
    ("a dot segment", one(b"./index.html"), {}, None),
    ("an empty segment", one(b"assets//index.html"), {}, None),
    ("no name", one(b""), {}, None),
    ("the root as a folder", one(b"/", b""), {}, None),
    ("a name that is not UTF-8", one(b"\xff\xfe.html"), {}, None),
    ("a symlink", one(b"index.html", b"/etc/hosts", mode=0o120777), {}, None),
    ("a device", one(b"index.html", mode=0o020644), {}, None),
    ("a folder that says it is a file", one(b"assets/", b"", mode=0o100644), {}, None),
    ("one name twice", archive([{"name": b"index.html", "data": b"a"}, {"name": b"index.html", "data": b"b"}]), {}, None),
    ("a file and a folder of one name", archive([{"name": b"a", "data": b"a"}, {"name": b"a/", "mode": 0o40755}]), {}, None),
    ("a file where a folder must be", archive([{"name": b"a", "data": b"a"}, {"name": b"a/b", "data": b"b"}]), {}, None),
    ("too many entries", archive([{"name": b"%d" % i} for i in range(6)]), {"entries": 5}, None),
    ("one entry too large", one(data=b"123456"), {"entry": 5}, None),
    ("too large altogether", archive([{"name": b"a", "data": b"12345"}, {"name": b"b", "data": b"12345"}]), {"total": 9}, None),
    ("more inside than it says", archive([{**bomb, "size": 100}]), {}, None),
    ("less inside than it says", one(size=6), {}, None),
    ("a wrong checksum", one(crc=1), {}, None),
    ("deflate cut short", archive([{**bomb, "packed": b"\xed\xc1"}]), {}, None),
    ("deflate with no bytes", archive([{**bomb, "packed": b""}]), {}, None),
    ("not deflate", archive([{**bomb, "packed": b"\xff" * 40}]), {}, None),
    ("bytes after deflate's end", archive([{**bomb, "tail": b"more"}]), {}, None),
    ("encrypted", one(flags=1), {}, None),
    ("a method not taken", one(method=12), {}, None),
    ("another name at the file itself", one(local_name=b"other.html"), {}, None),
    ("a file past the directory", one(offset=4_000), {}, None),
    ("a comment", archive([{"name": b"index.html"}], comment=b"hi"), {}, None),
    ("fewer entries than it says", archive([{"name": b"index.html"}], count=2), {}, None),
    ("more entries than it says", archive([{"name": b"a"}, {"name": b"b"}], count=1), {}, None),
    ("no entries", archive([]), {}, None),
    ("cut short", archive(good)[:-30], {}, None),
    ("not a zip", b"<!doctype html>" * 4, {}, None),
    ("nothing", b"", {}, None),
]


def b64(data):
    return base64.b64encode(data).decode()


vectors = []
for name, data, limits, files in CASES:
    vectors.append({"name": name, "zip": b64(data), "limits": limits, "files": None if files is None else {k: b64(v) for k, v in files.items()}})
OUT.write_text(json.dumps({"about": "Archives OtaZip takes (files, base64) or refuses (null). scripts/gen-ota-zip-vectors.py writes this.", "vectors": vectors}, indent=1, ensure_ascii=False) + "\n")
print(f"{OUT.name}: {len(vectors)} archives")
