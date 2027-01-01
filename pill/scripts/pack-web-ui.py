#!/usr/bin/env python3
"""Packs the built web app (pill/client/app/dist) into pill-web-ui-v<version>.zip,
the signed bundle the iOS and Android apps update their screens to (kind
`web-ui` in the release's manifest).

Standard library only, run with `python3 -I`.

usage:
  pack-web-ui.py --dist DIR --version V --out-dir DIR

Prints the zip's path. Before anything is written, the build is checked, and
refused when:
  - index.html, pill-build.json, or any file under assets/ or licenses/ is
    missing: the notices of what the app bundles go wherever it does;
  - index.html may load code that is not its own: a script or a link whose
    address is no plain path, a script or a handler written in the page, a
    <base> or a frame (the check pill/mobile/scripts/sync-web.mjs makes of the
    bundled one);
  - index.html does not say, above everything else in it, the frame-src policy
    pill/client/app/index.html of this checkout says: an app loads it from
    files, with no header to say which sites its frames may go to;
  - pill-build.json does not say it was built as V, or V+<12 hex digits>;
  - it holds a symlink, anything else that is no plain file or folder, a name
    an app's unpacker refuses, or two that differ in case or accents' form
    alone, which are one file on an iPhone or a Mac;
  - it is past what an app unpacks: 5,000 files, 50 MiB for one, 150 MiB in
    all.

Left out, as no app's web view asks for them: source maps (*.map), and the
brotli copies a hub sends in place of a file (<file>.br beside <file>). Nothing
under licenses/ ever is.

The same build gives the same bytes: entries sorted by path, one fixed time and
mode, no folder entries. The bytes are deflate's too, so another zlib may pack
it otherwise; release.yml packs it twice in one pinned image.
"""

import argparse
import json
import os
import re
import stat
import sys
import tempfile
import unicodedata
import zipfile

# The start of a tag, one attribute of it (its name, then its value quoted either way or not at all), and an address that
# is a plain path of the app's own: sync-web.mjs's TAG, ATTRIBUTE and OWN_PATH, letter for letter, read by the same few
# lines (pill/scripts/tests/pack-web-ui.sh holds the two alike). Spaces are HTML's own five.
TAG = re.compile(r"<([a-zA-Z][^\t\n\f\r />]*)")
ATTRIBUTE = re.compile(r"""[\t\n\f\r /]*(=?[^\t\n\f\r />=]*)(?:[\t\n\f\r ]*=[\t\n\f\r ]*(?:"([^"]*)"|'([^']*)'|([^\t\n\f\r >]*)))?""")
OWN_PATH = re.compile(r"(?:\.{0,2}/)?[A-Za-z0-9._@~+-]+(?:/[A-Za-z0-9._@~+-]+)*")
# What may stand before the page's own policy: the doctype, a comment and space. A comment that a browser may end before its
# first `-->` is not taken. sync-web.mjs's BEFORE, letter for letter.
BEFORE = re.compile(r"(?:[\t\n\f\r ]+|<!doctype html>|<!--(?!-?>)(?:(?!--!?>)[\s\S])*-->)*", re.I)
# The web client's page as it is written: what its build must still say.
APP_PAGE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../client/app/index.html")
# A release's version, as `pill-release` names one: no leading v, no +build.
VERSION = re.compile(r"[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?")
# What the apps' unpackers take (OtaUnpacker): a bundle past it would be signed, published and refused by every phone.
MOST_FILES = 5_000
MOST_ONE = 50 * 1024 * 1024
MOST_ALL = 150 * 1024 * 1024


class Refused(Exception):
    """Why a build is not packed."""


def foreign_code(html):
    """Why a page may run code or styles that are not the app's own files, in words; None when it cannot.

    Every `<` before a letter is read as a tag, in a comment or a script's text too: each tag a browser sees is among
    them, whatever it makes of the rest. And an address is taken only as a plain path, so none needs decoding as a
    browser would (entities, backslashes, spaces, a scheme)."""
    for found in TAG.finditer(html):
        tag, at, own = found[1].lower(), found.end(), False
        if tag in ("base", "iframe", "frame", "object", "embed"):
            return f"holds a <{tag}>"
        while at < len(html) and html[at] != ">":
            read = ATTRIBUTE.match(html, at)
            at = read.end()
            name = read[1].lower()
            value = next((v for v in read.groups()[1:] if v is not None), "")
            if name.startswith("on"):
                return f"holds a handler ({name}) of its own"
            if (tag == "script" and name in ("src", "href", "xlink:href")) or (tag == "link" and name == "href"):
                if not OWN_PATH.fullmatch(value):
                    return f"loads {value!r}, which may be from another origin"
                own = True
        if tag == "script" and not own:
            return "holds a script of its own, which may load one from another origin"
    return None


def own_policies(html):
    """The policies a page gives itself (`<meta http-equiv="Content-Security-Policy">`) before anything in it could load,
    run or frame: each met before the first thing that is no <html>, <head>, <meta>, comment or space. A browser has each of
    them in force by then, where one further down, in a comment or after words (which begin the body) may hold nothing."""
    policies, at = [], 0
    while True:
        found = TAG.match(html, BEFORE.match(html, at).end())
        if not found or found[1].lower() not in ("html", "head", "meta"):
            return policies
        at, said = found.end(), {}
        while at < len(html) and html[at] != ">":
            read = ATTRIBUTE.match(html, at)
            at = read.end()
            # The first of a name is the one a browser takes.
            said.setdefault(read[1].lower(), next((v for v in read.groups()[1:] if v is not None), ""))
        if at >= len(html):
            return policies
        if found[1].lower() == "meta" and said.get("http-equiv", "").lower() == "content-security-policy":
            policies.append(said.get("content", ""))
        at += 1


def frame_policy_problem(html, source):
    """Why a built page does not hold its frames to the sites the app's own page (`source`) names, in words; None when it does."""
    ours = [p for p in own_policies(source) if p.startswith("frame-src ")]
    if len(ours) != 1:
        return "cannot be checked: client/app/index.html says no one frame-src policy above everything else"
    said = own_policies(html)
    if ours[0] in said:
        return None
    if said:
        return f"says {'; '.join(said)!r} where client/app/index.html says {ours[0]!r}"
    return "has lost its frame-src policy, or has it below something else: the apps have no other"


def files_of(dist):
    """Every file under dist, `(posix path, path on disk)`, sorted by the first; refuses what is no plain file."""
    out = []

    def walk(folder, at):
        with os.scandir(folder) as entries:
            for entry in entries:
                name = f"{at}{entry.name}"
                if "\\" in entry.name or any(ord(c) < 0x20 or ord(c) == 0x7F for c in entry.name):
                    raise Refused(f"{name!r} is not a name an app unpacks")
                mode = entry.stat(follow_symlinks=False).st_mode
                if stat.S_ISLNK(mode):
                    raise Refused(f"{name} is a symlink")
                if stat.S_ISDIR(mode):
                    walk(entry.path, f"{name}/")
                elif stat.S_ISREG(mode):
                    out.append((name, entry.path))
                else:
                    raise Refused(f"{name} is not a plain file")

    if os.path.islink(dist):
        raise Refused(f"{dist} is a symlink")
    if not os.path.isdir(dist):
        raise Refused(f"no web build at {dist}: run `npm run build` in pill/client/app first")
    walk(dist, "")
    return sorted(out)


def packed(files):
    """The files an app needs: no source map, and no brotli copy of a file that is there itself. Every licence stays."""
    names = {name for name, _ in files}

    def left_out(name):
        return not name.startswith("licenses/") and (name.endswith(".map") or (name.endswith(".br") and name[:-3] in names))

    return [(name, path) for name, path in files if not left_out(name)]


def one_name(name):
    """What a file system blind to case and to accents' form (APFS) knows a name by."""
    return unicodedata.normalize("NFD", unicodedata.normalize("NFD", name).casefold())


def read(path):
    with open(path, "rb") as f:
        return f.read()


def check(files, version):
    """Refuses a build that is not whole, not self-contained, not of `version`, or past what an app unpacks."""
    on_disk = dict(files)
    for name in ("index.html", "pill-build.json"):
        if name not in on_disk:
            raise Refused(f"no {name}")
    for folder in ("assets", "licenses"):
        if not any(name.startswith(f"{folder}/") for name in on_disk):
            raise Refused(f"{folder}/ is missing or empty")
    try:
        html = read(on_disk["index.html"]).decode("utf-8")
    except UnicodeDecodeError:
        # A browser takes a UTF-16 page as one, whose tags would not be read here.
        raise Refused("index.html is not UTF-8") from None
    foreign = foreign_code(html)
    if foreign:
        raise Refused(f"index.html {foreign}: the app bundles everything")
    unheld = frame_policy_problem(html, read(APP_PAGE).decode("utf-8"))
    if unheld:
        raise Refused(f"index.html {unheld}")
    spelled = {}
    for name in on_disk:
        parts = name.split("/")
        for path in ("/".join(parts[: n + 1]) for n in range(len(parts))):
            other = spelled.setdefault(one_name(path), path)
            if other != path:
                raise Refused(f"{other} and {path} are one name on an iPhone or a Mac")
    try:
        stamp = json.loads(read(on_disk["pill-build.json"]).decode("utf-8"))
    except ValueError as err:
        raise Refused(f"pill-build.json is not JSON: {err}") from None
    said = stamp.get("app_version") if isinstance(stamp, dict) else None
    if not isinstance(said, str) or not re.fullmatch(re.escape(version) + r"(?:\+[0-9a-f]{12})?", said):
        raise Refused(f"pill-build.json says it was built as {said!r}, not {version} (PILL_APP_VERSION={version}+<commit's 12 hex digits> when it is built)")
    if len(files) > MOST_FILES:
        raise Refused(f"{len(files)} files: an app unpacks {MOST_FILES} at most")
    total = 0
    for name, path in files:
        size = os.path.getsize(path)
        if size > MOST_ONE:
            raise Refused(f"{name} is {size} bytes: an app unpacks a file of {MOST_ONE} at most")
        total += size
    if total > MOST_ALL:
        raise Refused(f"{total} bytes in all: an app unpacks {MOST_ALL} at most")


def write(files, out):
    """Writes the zip whole or not at all: beside its place first, then moved there."""
    fd, tmp = tempfile.mkstemp(prefix=".pack-web-ui.", dir=os.path.dirname(out))
    try:
        total = 0
        with os.fdopen(fd, "wb") as f, zipfile.ZipFile(f, "w") as z:
            for name, path in files:
                # What is packed is what was checked, however the build changed since.
                data = read(path)
                total += len(data)
                if len(data) > MOST_ONE or total > MOST_ALL:
                    raise Refused(f"{name} grew past what an app unpacks while it was packed")
                info = zipfile.ZipInfo(name, date_time=(1980, 1, 1, 0, 0, 0))
                info.compress_type = zipfile.ZIP_DEFLATED
                info.create_system = 3  # Unix, whatever packs it
                info.external_attr = 0o644 << 16
                z.writestr(info, data, compresslevel=9)
        os.chmod(tmp, 0o644)
        os.replace(tmp, out)
    except BaseException:
        os.unlink(tmp)
        raise


def main(argv):
    parser = argparse.ArgumentParser(description="Packs the built web app into pill-web-ui-v<version>.zip.")
    parser.add_argument("--dist", required=True, help="the built web app (pill/client/app/dist)")
    parser.add_argument("--version", required=True, help="the release's version, with or without its v")
    parser.add_argument("--out-dir", required=True, help="where the zip goes; made when it is not there")
    args = parser.parse_args(argv)
    version = args.version[1:] if args.version.startswith("v") else args.version
    if not VERSION.fullmatch(version):
        parser.error(f"--version {args.version} is not MAJOR.MINOR.PATCH with an optional -pre")
    try:
        files = packed(files_of(args.dist))
        check(files, version)
        os.makedirs(args.out_dir, exist_ok=True)
        out = os.path.join(args.out_dir, f"pill-web-ui-v{version}.zip")
        write(files, out)
    except (Refused, OSError) as err:
        print(f"pack-web-ui: {err}", file=sys.stderr)
        return 1
    print(out)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
