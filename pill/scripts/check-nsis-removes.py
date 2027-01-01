#!/usr/bin/env python3
"""Says whether the installer script Tauri wrote removes whole only the folders
pill/desktop/windows/installer-hooks.nsh keeps it from.

    python3 -I pill/scripts/check-nsis-removes.py <folder>

<folder> is where Tauri leaves it, target/<target>/release/nsis/x64:
installer.nsi and, in there or deeper, each file it includes. NSIS's RMDir /r
goes through a link and empties what it leads to
(https://github.com/tauri-apps/tauri/issues/16323), so the hooks do that work in
place of Tauri's two. They know of no other: one more, one less or one written
otherwise is refused, as is a folder with no installer.nsi to look at. For
build-windows-desktop.sh, and for sign-windows-release.py, which has the
installer made again.
"""

import codecs
import os
import re
import sys

NAME = "check-nsis-removes.py"
KNOWN = [r'RmDir /r "$APPDATA\${BUNDLEID}"', r'RmDir /r "$LOCALAPPDATA\${BUNDLEID}"']
# As NSIS reads a line: in any case, its words in quotes or not.
REMOVES = re.compile(r"""^\s*RMDir\s(.*\s)?["'`]?/r["'`]?(\s|$)""", re.IGNORECASE)


def text(path):
    with open(path, "rb") as f:
        data = f.read()
    # Tauri's begin with a BOM, which is no part of the first line.
    wide = data.startswith((codecs.BOM_UTF16_LE, codecs.BOM_UTF16_BE))
    return data.decode("utf-16" if wide else "utf-8-sig", "replace")


def removes(folder):
    """Every RMDir /r in the scripts in `folder`, in order."""

    def stop(err):
        raise err

    found = []
    for top, _, names in os.walk(folder, onerror=stop):
        for name in names:
            if name.lower().endswith((".nsi", ".nsh")):
                # A line that ends in \ goes on in the next.
                lines = re.sub(r"\\\r?\n", " ", text(os.path.join(top, name))).splitlines()
                found += [line.strip() for line in lines if REMOVES.match(line)]
    return sorted(found)


def main(argv):
    if len(argv) != 1:
        sys.exit(f"usage: {NAME} <folder>")
    folder = argv[0]
    if not os.path.isfile(os.path.join(folder, "installer.nsi")):
        sys.exit(f"{NAME}: Tauri left no installer.nsi in {folder} to look at")
    found = removes(folder)
    if found != KNOWN:
        sys.exit(f"{NAME}: Tauri's installer.nsi removes other folders whole than installer-hooks.nsh keeps it from: {'; '.join(found) or 'none'}")


if __name__ == "__main__":
    main(sys.argv[1:])
