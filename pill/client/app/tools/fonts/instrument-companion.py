#!/usr/bin/env python3
"""Instrument Sans's companion: the 38 signs Instrument Sans has not drawn (² ³ ½ ± µ ₹ …), from Inter, set to stand
beside its figures.

Instrument Sans 1.000 has none of these signs, so each was drawn in whatever face the system had. This cuts them out of
Inter and writes everything that makes them sit right into the file itself, not into an @font-face descriptor, so every
engine draws them the same, in the app and in a View's inline faces, and no descriptor could set most of it:

  size      Inter's "1" as tall as Instrument Sans's, by the em alone; µ is a letter, so x-height to x-height.
  weight    ₹'s bowl as thick as Instrument Sans's "1" at 400, 500, 600 and 700 (Inter's Regular is a fifth heavier).
  height    superscripts stand at the figures' height, as Instrument Sans's ° does; Inter's rise a tenth of an em above.
            ± ≠ ≤ ≥ ≈ stand as high as Instrument Sans's + − = < > ×; Inter's stand 0.09 em lower.
  sides     ₹ ₩ ₱ ₦ ₫ leave a figure after them the room € leaves it.
  line      Instrument Sans's own ascent and descent, no line gap: a line with one of them is no taller.

It is named "Pill Instrument Companion" inside, so what drew a sign can be told; the app declares it as Instrument Sans
with a `unicode-range` (src/design/fonts.css, src/views/fonts.ts), so it is fetched only for a page that has one.
Inter's license (SIL OFL 1.1) reserves no font name.

  pip install fonttools==4.60.1 brotli==1.1.0
  python3 instrument-companion.py <InterVariable.ttf> <out.woff2>    build it, then check it
  python3 instrument-companion.py --check [<woff2>]                  check the one the app ships
  python3 instrument-companion.py --rebuild <InterVariable.ttf>      build it again: the app's must be the same bytes
  python3 instrument-companion.py --range                            print its `unicode-range`

The input is `InterVariable.ttf` in https://github.com/rsms/inter/releases/download/v4.1/Inter-4.1.zip, held to its
SHA-256. The same input gives the same bytes, with the fonttools and brotli above: another version may write others.

After any edit here, build the font again and put the hash it prints in test/appearance-engine.test.mjs. CI runs
`--rebuild` with both pinned (pill/scripts/ci/companion-font.sh), so an edit without a fresh font, or a font changed by
hand, is red there.
"""

import hashlib
import sys
import tempfile
from pathlib import Path

from fontTools import subset
from fontTools.pens.boundsPen import BoundsPen
from fontTools.pens.recordingPen import DecomposingRecordingPen
from fontTools.ttLib import TTFont, newTable
from fontTools.varLib import instancer
from fontTools.varLib.hvar import add_HVAR

INTER_SHA256 = "4989b125924991b90d05b2d16e0e388c48f7d5bb8b30539bbf9c755278d0ccaf"  # Inter 4.1's InterVariable.ttf
FONTS = Path(__file__).resolve().parents[2] / "public" / "fonts"
INSTRUMENT = FONTS / "InstrumentSans-latin.woff2"
COMPANION = FONTS / "InstrumentSans-companion.woff2"

FAMILY = "Pill Instrument Companion"
SUPERSCRIPTS = "¹²³⁰⁴⁵⁶⁷⁸⁹⁻"
FRACTIONS = "¼½¾⅓⅔⅛⅜⅝⅞"
MATHS = "±≠≤≥≈"
SIGNS = SUPERSCRIPTS + FRACTIONS + MATHS + "µ′″" + "₹₩₺₽₴₪฿₫₱₦"
BEFORE_FIGURES = "₹₩₱₦₫"  # those Inter draws closer to a figure than Instrument Sans's € stands
WEIGHTS = (400, 500, 600, 700)
ASCENT, DESCENT = 0.97, 0.25
MOST_BYTES = 8 * 1024
NAMES = (0, 1, 2, 3, 4, 5, 6, 13, 14)  # copyright, the names, version and license
USE_MY_METRICS = 0x0200  # a part's flag: the whole sign is as wide as this part, whatever `hmtx` says


class Face:
    """A variable font read at one weight, its lengths in em."""

    def __init__(self, font: TTFont, weight: float, **axes: float):
        self.em = font["head"].unitsPerEm
        self.cmap = font.getBestCmap()
        self.glyphs = font.getGlyphSet(location={"wght": weight, **axes})

    def box(self, char: str) -> tuple:
        pen = BoundsPen(self.glyphs)
        self.glyphs[self.cmap[ord(char)]].draw(pen)
        return tuple(v / self.em for v in pen.bounds)

    def sides(self, char: str) -> tuple:
        left, _, right, _ = self.box(char)
        return left, self.glyphs[self.cmap[ord(char)]].width / self.em - right

    def across(self, char: str, height: float, part: int = 0) -> list:
        """Where the outline numbered `part` of `char` crosses the line at `height`, left to right."""
        pen = DecomposingRecordingPen(self.glyphs)
        self.glyphs[self.cmap[ord(char)]].draw(pen)
        parts, y = [], height * self.em
        for op, args in pen.value:
            if op == "moveTo":
                parts.append([args[0]])
            elif op == "lineTo":
                parts[-1].append(args[0])
            elif op == "qCurveTo":
                points = list(args)
                while len(points) > 2:  # the on-curve points TrueType leaves out
                    a, b = points[0], points[1]
                    parts[-1] += curve(parts[-1][-1], a, ((a[0] + b[0]) / 2, (a[1] + b[1]) / 2))
                    points = points[1:]
                parts[-1] += curve(parts[-1][-1], *points)
        line = parts[part]
        cross = [a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]) for a, b in zip(line, line[1:] + line[:1]) if (a[1] > y) != (b[1] > y)]
        return sorted(x / self.em for x in cross)


def curve(a, b, c, steps: int = 24) -> list:
    at = lambda t, i: (1 - t) ** 2 * a[i] + 2 * t * (1 - t) * b[i] + t * t * c[i]
    return [(at(s / steps, 0), at(s / steps, 1)) for s in range(1, steps + 1)]


def middle(face: Face, char: str = "=") -> float:
    return sum(face.box(char)[1::2]) / 2


def one_stem(face: Face) -> float:
    left, right = face.across("1", 0.2)
    return right - left


def rupee_stem(face: Face) -> float:
    """₹'s one upright stroke, the right side of its bowl, at the bowl's widest (its second outline: two bars cross it)."""
    foot, top = face.box("₹")[1::2]
    *_, inner, outer = max((face.across("₹", foot + (top - foot) * s / 200, 1) for s in range(125, 156)), key=lambda xs: xs[-1])
    return outer - inner


def solve(f, want: float, lo: float, hi: float) -> float:
    """Where rising `f` is `want`."""
    for _ in range(40):
        mid = (lo + hi) / 2
        lo, hi = (mid, hi) if f(mid) < want else (lo, mid)
    return (lo + hi) / 2


def weigh(font: TTFont, name: str, wanted: dict) -> None:
    """Moves `name`'s advance by a font-unit amount at 400 and at 700 (`wanted`: weight to amount), straight between."""
    light, bold = round(wanted[400]), round(wanted[700])
    width, left = font["hmtx"][name]
    font["hmtx"][name] = (width + light, left)
    for v in font["gvar"].variations[name]:
        d = v.coordinates[-3]  # the phantom point that is the advance; tuples hold (left, right, top, bottom)
        assert d is not None, f"{name}: an advance left to be inferred"
        # Regions of one axis from 0 to 1: at each peak their sum is the line's height there.
        v.coordinates[-3] = (d[0] + round((bold - light) * share(font, name, v)), d[1])


def share(font: TTFont, name: str, of) -> float:
    """How much of a straight line from 0 (at 400) to 1 (at 700) the region `of` carries, for regions that share out 0..1."""
    regions = sorted(font["gvar"].variations[name], key=lambda v: v.axes["wght"][1])
    given = {}
    for v in regions:
        peak = v.axes["wght"][1]
        given[id(v)] = peak - sum(given[id(u)] * support(peak, u.axes["wght"]) for u in regions if id(u) in given)
    return given[id(of)]


def support(at: float, tent: tuple) -> float:
    lo, peak, hi = tent
    if at == peak:
        return 1.0
    if at <= lo or at >= hi:
        return 0.0
    return (at - lo) / (peak - lo) if at < peak else (hi - at) / (hi - peak)


def parts_of(font: TTFont, char: str) -> list:
    glyph = font["glyf"][font.getBestCmap()[ord(char)]]
    return glyph.components if glyph.isComposite() else []


def line_of(em: int) -> tuple:
    """Ascent and descent in units, never over Instrument Sans's: engines round each to a pixel, and a unit more could be one."""
    return int(ASCENT * em), int(DESCENT * em)


def build(source: str, out: str) -> None:
    found = hashlib.sha256(Path(source).read_bytes()).hexdigest()
    if found != INTER_SHA256:
        sys.exit(f"{source} is not Inter 4.1's InterVariable.ttf: its SHA-256 is {found}")
    instrument = TTFont(INSTRUMENT)
    has = [c for c in SIGNS if ord(c) in instrument.getBestCmap()]
    if has:
        sys.exit(f"{INSTRUMENT.name} has {' '.join(has)} itself now: take them out of SIGNS")
    beside = {w: Face(instrument, w) for w in WEIGHTS}
    font = TTFont(source, recalcTimestamp=False)

    # Size: the em alone, so no outline is rounded twice.
    inter = Face(font, 400, opsz=14)
    k = beside[400].box("1")[3] / inter.box("1")[3]
    em = round(font["head"].unitsPerEm / k)
    scale = font["head"].unitsPerEm / em
    # Weight: Inter's, where ₹ is as thick as Instrument Sans's "1".
    at = {w: solve(lambda v: rupee_stem(Face(font, v, opsz=14)) * scale, one_stem(beside[w]), 100, 900) for w in WEIGHTS}
    small = beside[400].box("x")[3] / (inter.box("x")[3] * scale)
    lift = beside[400].box("1")[3] - inter.box("¹")[3] * scale
    rise = middle(beside[400]) - middle(inter) * scale
    print(f"1: {beside[400].box('1')[3]:.4f} em over Inter's {inter.box('1')[3]:.4f}: k {k:.4f}, {em} units an em; µ {small * scale:.4f}; superscripts {lift:+.4f} em, maths {rise:+.4f}")
    print("wght: " + ", ".join(f"{w} is Inter's {at[w]:.1f}" for w in WEIGHTS))

    options = subset.Options(layout_features=[], hinting=False, notdef_outline=True, name_IDs=list(NAMES), glyph_names=False, recalc_timestamp=False)
    options.drop_tables += ["GDEF", "GPOS", "GSUB", "STAT", "MVAR", "HVAR"]
    cut = subset.Subsetter(options)
    cut.populate(unicodes=[ord(c) for c in SIGNS])
    cut.subset(font)
    font = instancer.instantiateVariableFont(font, {"opsz": 14, "wght": (at[400], at[400], at[700])}, optimize=False)
    font["head"].unitsPerEm = em

    cmap, glyf = font.getBestCmap(), font["glyf"]
    mu = cmap[ord("µ")]
    assert not any(glyf[cmap[ord(c)]].isComposite() for c in SUPERSCRIPTS + MATHS + "µ")
    glyf[mu].coordinates.scale((small, small))
    glyf[mu].coordinates.toInt()
    glyf[mu].recalcBounds(glyf)
    font["hmtx"][mu] = (round(font["hmtx"][mu][0] * small), glyf[mu].xMin)
    for v in font["gvar"].variations[mu]:
        v.coordinates = [d and (round(d[0] * small), round(d[1] * small)) for d in v.coordinates]
    for signs, up in ((SUPERSCRIPTS, lift), (MATHS, rise)):
        for c in signs:
            glyph = glyf[cmap[ord(c)]]
            glyph.coordinates.translate((0, round(up * em)))
            glyph.recalcBounds(glyf)

    # The axis says 400 to 700, and its middle weights are placed too: Inter's strokes do not thicken in a straight line.
    axis = font["fvar"].axes[0]
    axis.minValue, axis.defaultValue, axis.maxValue = 400, 400, 700
    font["fvar"].instances = []
    font["avar"] = avar = newTable("avar")
    avar.segments = {"wght": {-1.0: -1.0, 0.0: 0.0, 1.0: 1.0}}
    flat = {w: solve(lambda v: rupee_stem(Face(font, v)), one_stem(beside[w]), 400, 700) for w in WEIGHTS[1:-1]}
    avar.segments = {"wght": {-1.0: -1.0, 0.0: 0.0, **{(w - 400) / 300: (v - 400) / 300 for w, v in flat.items()}, 1.0: 1.0}}

    for part in parts_of(font, "₫"):  # Inter's đ gives it its width: FreeType would go by that, not by the one set here
        part.flags &= ~USE_MY_METRICS
    add_HVAR(font)  # an advance is read at a weight from here alone
    for c in BEFORE_FIGURES:
        name = cmap[ord(c)]
        weigh(font, name, {w: (beside[w].sides("€")[1] - Face(font, w).sides(c)[1]) * em for w in (400, 700)})
    del font["HVAR"]
    add_HVAR(font)

    hhea, os2 = font["hhea"], font["OS/2"]
    up, down = line_of(em)
    hhea.ascent, hhea.descent, hhea.lineGap = up, -down, 0
    os2.sTypoAscender, os2.sTypoDescender, os2.sTypoLineGap = up, -down, 0
    os2.usWinAscent, os2.usWinDescent = up, down
    os2.usWeightClass = 400
    # What Inter calls its instances and its other axis is still there, and they are gone.
    font["name"].names = [record for record in font["name"].names if record.nameID in {*NAMES, axis.axisNameID}]
    postscript = FAMILY.replace(" ", "")
    for record in list(font["name"].names):
        said = {1: FAMILY, 2: "Regular", 3: f"4.1;{postscript}", 4: FAMILY, 6: postscript}.get(record.nameID)
        if said:
            record.string = said
    font.flavor = "woff2"
    font.save(out)


def check(path: str) -> None:
    """Everything the file must be, measured on the file."""
    data = Path(path).read_bytes()
    font, instrument = TTFont(path), TTFont(INSTRUMENT)
    wrong = []

    def say(ok: bool, words: str) -> None:
        print(f"{'ok  ' if ok else 'FAIL'} {words}")
        if not ok:
            wrong.append(words)

    cps, own = set(font.getBestCmap()), set(instrument.getBestCmap())
    say(data[:4] == b"wOF2", "a WOFF2 file")
    say(len(data) <= MOST_BYTES, f"{len(data)} bytes, at most {MOST_BYTES}")
    say(cps == {ord(c) for c in SIGNS} and len(SIGNS) == 38, f"{len(cps)} signs, the 38 asked for")
    say(not cps & own, f"none of them in {INSTRUMENT.name}")
    say({font["name"].getDebugName(1), font["name"].getDebugName(4)} == {FAMILY}, f"named {font['name'].getDebugName(1)}")
    weight = font["fvar"].axes[0].axisNameID
    say({record.nameID for record in font["name"].names} == {*NAMES, weight} and font["name"].getDebugName(weight) == "Weight", f"{len(font['name'].names)} name records: its own, and its axis's")
    say(not any(part.flags & USE_MY_METRICS for c in SIGNS for part in parts_of(font, c)), "no sign takes its width from a part of it")
    say([(a.axisTag, a.minValue, a.defaultValue, a.maxValue) for a in font["fvar"].axes] == [("wght", 400, 400, 700)], "one axis, wght 400 to 700")
    say(not {"GSUB", "GPOS", "MVAR", "fpgm", "prep", "cvt "} & set(font.keys()), "no layout features, no hints, no per-weight line")
    em, hhea, os2 = font["head"].unitsPerEm, font["hhea"], font["OS/2"]
    up, down = line_of(em)
    say((hhea.ascent, hhea.descent, hhea.lineGap, os2.sTypoAscender, os2.sTypoDescender, os2.sTypoLineGap, os2.usWinAscent, os2.usWinDescent) == (up, -down, 0, up, -down, 0, up, down), f"the line: {ASCENT} over {DESCENT} em, no gap ({em} units an em)")
    his = instrument["hhea"], instrument["head"].unitsPerEm
    say((his[0].ascent / his[1], his[0].descent / his[1], his[0].lineGap) == (ASCENT, -DESCENT, 0), f"{INSTRUMENT.name}'s own line")
    for w in WEIGHTS:
        a, b = Face(instrument, w), Face(font, w)
        figure = a.box("1")[3]
        stem = rupee_stem(b) / one_stem(a)
        say(abs(stem - 1) <= 0.05, f"{w}: ₹'s stem {rupee_stem(b):.4f} em, 1's {one_stem(a):.4f} ({stem - 1:+.1%})")
        say(abs(b.box("₹")[3] - figure) <= 0.01, f"{w}: ₹ {b.box('₹')[3]:.4f} em tall, 1 {figure:.4f}")
        room = {c: b.sides(c)[1] - a.sides("€")[1] for c in BEFORE_FIGURES}
        say(all(abs(v) <= 0.015 for v in room.values()), f"{w}: room before a figure, over €'s: " + ", ".join(f"{c} {v:+.4f}" for c, v in room.items()))
        tops = {c: b.box(c)[3] - figure for c in SUPERSCRIPTS if c != "⁻"}
        say(all(abs(v) <= 0.02 for v in tops.values()), f"{w}: superscripts' tops over a figure's: {min(tops.values()):+.4f} to {max(tops.values()):+.4f}")
        mm = sum(a.sides("m"))
        gaps = {c: a.sides("m")[1] + b.sides(c)[0] for c in "²³"}
        say(all(0 < v < mm for v in gaps.values()), f"{w}: " + ", ".join(f"m{c} {v:.4f}" for c, v in gaps.items()) + f" apart, mm {mm:.4f}")
        ends = {c: (b.box(c)[1], b.box(c)[3] - figure) for c in FRACTIONS}
        clear = min(a.sides("1")[1] + b.sides(c)[0] for c in FRACTIONS)
        say(all(abs(v) <= 0.01 for pair in ends.values() for v in pair) and clear > 0, f"{w}: fractions' feet {min(v[0] for v in ends.values()):+.4f} at most, tops over a figure's {max(v[1] for v in ends.values()):+.4f}, {clear:.4f} from a 1")
        off = {c: middle(b, c) - middle(a) for c in MATHS}
        say(all(abs(v) <= 0.02 for v in off.values()), f"{w}: maths signs' middles over ='s: " + ", ".join(f"{c} {v:+.4f}" for c, v in off.items()))
        say(abs(b.box("µ")[3] - a.box("x")[3]) <= 0.01, f"{w}: µ {b.box('µ')[3]:.4f} em tall, x {a.box('x')[3]:.4f}")
    if wrong:
        sys.exit(f"{path}: {len(wrong)} wrong")
    print(f"{hashlib.sha256(data).hexdigest()}  {Path(path).name}")


def rebuild(source: str) -> None:
    """The font the app ships is the one this script makes: built again, checked, and compared byte for byte."""
    with tempfile.TemporaryDirectory() as folder:
        fresh = Path(folder) / COMPANION.name
        build(source, str(fresh))
        check(str(fresh))
        if fresh.read_bytes() != COMPANION.read_bytes():
            sys.exit(f"{COMPANION} is not what this script builds: build it again, and put its hash in test/appearance-engine.test.mjs")
    print("the app's own, byte for byte")


def unicode_range() -> str:
    runs = []
    for cp in sorted(map(ord, SIGNS)):
        if runs and runs[-1][1] == cp - 1:
            runs[-1][1] = cp
        else:
            runs.append([cp, cp])
    return ",".join(f"U+{a:X}" + (f"-{b:X}" if b > a else "") for a, b in runs)


if __name__ == "__main__":
    args = sys.argv[1:]
    if args == ["--range"]:
        print(unicode_range())
    elif args[:1] == ["--check"] and len(args) <= 2:
        check(args[1] if len(args) == 2 else str(COMPANION))
    elif args[:1] == ["--rebuild"] and len(args) == 2:
        rebuild(args[1])
    elif len(args) == 2 and not args[0].startswith("-"):
        build(*args)
        check(args[1])
    else:
        sys.exit(__doc__)
