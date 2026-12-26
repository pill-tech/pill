#!/usr/bin/env bash
# Checks which release channel a built play app takes its in-app UI updates from, read from the code in it: every key of
# that channel's release root is there, and no key of the other's.
#
#   scripts/check-ota-channel.sh <file.apk|file.aab> <stable|redpill>
set -euo pipefail
FILE="${1:?usage: check-ota-channel.sh <file.apk|file.aab> <stable|redpill>}" CHANNEL="${2:?which channel: stable or redpill}"
KEYS="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../crates/release/keys" && pwd)"
[[ -f "$FILE" ]] || { echo "check-ota-channel: no such file: $FILE" >&2; exit 2; }
python3 -I - "$FILE" "$CHANNEL" "$KEYS" <<'PY'
import json, re, sys, zipfile

path, channel, folder = sys.argv[1:]
roots = {"stable": "root.json", "redpill": "redpill-root.json"}
if channel not in roots:
    sys.exit(f"check-ota-channel: the channel is stable or redpill, not {channel}")
keys = {}
for name, file in roots.items():
    with open(f"{folder}/{file}", encoding="utf-8") as text:
        # The key itself, the part of its line no other key shares.
        keys[name] = {k["id"]: max(k["key"].split(" ")[1:], key=len).encode() for k in json.load(text)["keys"]}
try:
    with zipfile.ZipFile(path) as archive:
        code = b"\n".join(archive.read(e) for e in archive.infolist() if re.search(r"(^|/)classes\d*\.dex$", e.filename))
except zipfile.BadZipFile:
    sys.exit(f"check-ota-channel: not a zip archive: {path}")
problems = [f"it lacks the {channel} key {i}" for i, key in keys[channel].items() if key not in code]
problems += [f"it holds the {other} key {i}" for other in roots if other != channel for i, key in keys[other].items() if key in code]
if problems:
    print(f"check-ota-channel: {path} is no {channel} build", *problems, sep="\n  ", file=sys.stderr)
    sys.exit(1)
print(f"check-ota-channel: in-app updates from {channel}, under its {len(keys[channel])} keys alone")
PY
