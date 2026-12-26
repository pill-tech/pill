#!/usr/bin/env python3
"""Newsreader's vertical metrics, set so its words sit in the middle of a line as Instrument Sans's do.

As published (ascent 0.735, descent 0.265) Newsreader stands about 0.1 em high in its line box. This writes ascent 0.97
and descent 0.30 into the file itself (`hhea` and `OS/2`, no line gap), rather than an `ascent-override` in the
@font-face rule, so every engine draws it the same. Outlines, names and widths are untouched. Newsreader's license (SIL
OFL 1.1) reserves no font name, so the changed file may keep its own.

  pip install fonttools==4.60.1 brotli==1.1.0
  python3 newsreader-metrics.py <in.woff2> <out.woff2>

The inputs are Fontsource's Latin files: `@fontsource-variable/newsreader@6.0.0`,
`files/newsreader-latin-wght-{normal,italic}.woff2`.
"""

import sys

from fontTools.ttLib import TTFont

ASCENT = 0.97
DESCENT = 0.30


def main(src: str, out: str) -> None:
    font = TTFont(src, recalcTimestamp=False)
    em = font["head"].unitsPerEm
    up, down = round(ASCENT * em), round(DESCENT * em)
    hhea, os2 = font["hhea"], font["OS/2"]
    hhea.ascent, hhea.descent, hhea.lineGap = up, -down, 0
    os2.sTypoAscender, os2.sTypoDescender, os2.sTypoLineGap = up, -down, 0
    os2.usWinAscent, os2.usWinDescent = up, down
    if "MVAR" in font:
        # Per-weight metric deltas would move the line again: these faces vary in weight alone.
        keep = [r for r in font["MVAR"].table.ValueRecord if r.ValueTag not in {"hasc", "hdsc", "hlgp", "hcla", "hcld"}]
        font["MVAR"].table.ValueRecord = keep
        font["MVAR"].table.ValueRecordCount = len(keep)
    font.flavor = "woff2"
    font.save(out)


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(sys.argv[1], sys.argv[2])
