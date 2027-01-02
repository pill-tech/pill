#!/usr/bin/env python3
"""Says whether the installer script Tauri wrote, with Pill's hooks in it,
removes whole only the folders pill/desktop/windows/installer-hooks.nsh keeps it
from.

    python3 -I pill/scripts/check-nsis-removes.py <folder> <installer-hooks.nsh>

<folder> is where Tauri leaves it, target/<target>/release/nsis/x64:
installer.nsi and, in there or deeper, each file it includes but the hooks,
which it includes from where they are. NSIS's RMDir /r goes through a link and
empties what it leads to (https://github.com/tauri-apps/tauri/issues/16323), so
the hooks do that work in place of Tauri's two, and have none themselves. They
know of no other: one more, one less or one written otherwise is refused, as is
a folder with no installer.nsi to look at. For build-windows-desktop.sh, and for
sign-windows-release.py, which has the installer made again.

One is found wherever it is in its line: after a /* comment */, in an
${IfThen} ... ${|}, in what a !define holds, or put together from what some do.
One in a comment is none. Not followed: what a !macro makes of its arguments;
a name that is itself put together from a !define (${D_${N}}); a word put
together from a !define given more than one value (${D}Dir, with D as RM and
then as X); and the files of NSIS's own that the script includes.
"""

import codecs
import os
import re
import sys

NAME = "check-nsis-removes.py"
KNOWN = [r'RmDir /r "$APPDATA\${BUNDLEID}"', r'RmDir /r "$LOCALAPPDATA\${BUNDLEID}"']
# In any case, among a line's words, with no quotes around them.
REMOVES = re.compile(r"(?<!\S)RMDir\s(.*\s)?/r(?!\S)", re.IGNORECASE)
QUOTES = re.compile(r"""(?:\$\\)?["'`]""")
USES = re.compile(r"\$\{([^${}]+)\}")


def text(path):
    with open(path, "rb") as f:
        data = f.read()
    # Tauri's begin with a BOM, which is no part of the first line.
    wide = data.startswith((codecs.BOM_UTF16_LE, codecs.BOM_UTF16_BE))
    return data.decode("utf-16" if wide else "utf-8-sig", "replace")


def words(line, comment):
    """The words of a line, and whether a /* comment goes on in the next.

    As NSIS has it (LineParser::doline, in its Source/lineparse.cpp): a comment
    begins where a word would, so not in quotes, nor in a word's middle."""
    found, at = [], 0
    while True:
        if comment:
            end = line.find("*/", at)
            if end < 0:
                return found, True
            comment, at = False, end + 2
        while line[at : at + 1] in (" ", "\t"):
            at += 1
        if at >= len(line) or line[at] in ";#":
            return found, False
        if line.startswith("/*", at):
            comment, at = True, at + 2
            continue
        quote = line[at] if line[at] in "\"'`" else ""
        at += len(quote)
        began = at
        while at < len(line) and line[at] not in (quote or " \t"):
            # $\" is a quote that ends nothing.
            at += 3 if re.match(r"""\$\\["'`]""", line[at : at + 3]) else 1
        found.append(line[began:at])
        at += len(quote)


def lines(path):
    """Each line of a script that has any words, and those."""
    found, comment = [], False
    # A line that ends in \ goes on in the next.
    for line in re.split(r"\r\n|\r|\n", re.sub(r"\\(?:\r\n|\r|\n)[ \t]*", "", text(path))):
        said, comment = words(line, comment)
        if said:
            found.append((line.strip(), said))
    return found


def defines(scripts):
    """What each !define holds, by its name in small letters: every value it is
    given anywhere, as which of them holds where is not looked into."""
    found = {}
    for _, said in scripts:
        if said[0].lower() == "!define":
            rest = said[1:]
            while rest and re.fullmatch(r"/[a-z]+", rest[0], re.IGNORECASE):
                rest = rest[1:] # /ifndef, /redef and the like
            if len(rest) > 1:
                found.setdefault(rest[0].lower(), []).append(" ".join(rest[1:]))
    return found


def meant(said, held, within=()):
    """Words with each ${NAME} as what its !define holds, where it has one."""

    def of(use):
        name = use[1].lower()
        if name in within or name not in held:
            return use[0]
        return meant(" ".join(held[name]), held, (*within, name))

    return USES.sub(of, said)


def removes(folder, hooks):
    """Every RMDir /r in the scripts in `folder` and in `hooks`, in order."""

    def stop(err):
        raise err

    scripts = lines(hooks)
    for top, _, names in os.walk(folder, onerror=stop):
        for name in names:
            if name.lower().endswith((".nsi", ".nsh")):
                scripts += lines(os.path.join(top, name))
    held = defines(scripts)
    return sorted(line for line, said in scripts if REMOVES.search(QUOTES.sub(" ", meant(" ".join(said), held))))


def main(argv):
    if len(argv) != 2:
        sys.exit(f"usage: {NAME} <folder> <installer-hooks.nsh>")
    folder, hooks = argv
    if not os.path.isfile(os.path.join(folder, "installer.nsi")):
        sys.exit(f"{NAME}: Tauri left no installer.nsi in {folder} to look at")
    if not os.path.isfile(hooks):
        sys.exit(f"{NAME}: there are no hooks at {hooks} to look at")
    found = removes(folder, hooks)
    if found != KNOWN:
        sys.exit(f"{NAME}: the installer's script removes other folders whole than installer-hooks.nsh keeps it from: {'; '.join(found) or 'none'}")


if __name__ == "__main__":
    main(sys.argv[1:])
