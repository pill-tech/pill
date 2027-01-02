#!/usr/bin/env bash
# The companion font the app ships (InstrumentSans-companion.woff2) is the one
# pill/client/app/tools/fonts/instrument-companion.py makes of Inter 4.1: made
# again with the pinned fonttools and brotli, measured, and compared byte for
# byte. An edit of the script without a fresh font fails here, as does a font
# changed by hand. Inter comes from its own release, pinned by SHA-256.
# Installs uv (setup-uv.sh). What it builds and downloads itself goes to a
# folder removed at the end; uv's own cache stays in its default place in the
# home folder (harmless on a runner that is thrown away).
#
#   bash pill/scripts/ci/companion-font.sh
set -euo pipefail

inter=https://github.com/rsms/inter/releases/download/v4.1/Inter-4.1.zip
sum=9883fdd4a49d4fb66bd8177ba6625ef9a64aa45899767dde3d36aa425756b11e

here="$(cd "$(dirname "$0")" && pwd)"
fonts="$here/../../client/app/tools/fonts"
bash "$here/setup-uv.sh"
uv=/usr/local/bin/uv

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
"$uv" venv --quiet --no-project --python 3.12 "$tmp/venv"
"$uv" pip install --quiet --python "$tmp/venv/bin/python" --require-hashes --only-binary :all: \
  -r "$fonts/instrument-companion.requirements.txt"

curl --proto '=https' --tlsv1.2 -fsSL --max-time 120 --retry 3 -o "$tmp/inter.zip" "$inter"
echo "$sum  $tmp/inter.zip" | sha256sum -c --quiet - || { echo "companion-font.sh: SHA-256 mismatch for Inter 4.1" >&2; exit 1; }
"$tmp/venv/bin/python" -I -c 'import sys, zipfile; open(sys.argv[2], "wb").write(zipfile.ZipFile(sys.argv[1]).read("InterVariable.ttf"))' \
  "$tmp/inter.zip" "$tmp/InterVariable.ttf"

"$tmp/venv/bin/python" -I "$fonts/instrument-companion.py" --rebuild "$tmp/InterVariable.ttf"
