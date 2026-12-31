#!/usr/bin/env python3
"""The signs a View types where an icon would stand (▾ ⋯ → …): one more face of Instrument Sans for its words, and one of
JetBrains Mono for its code. The app itself takes the four arrows from them, and no more (src/design/fonts.css).

A View is written by an agent or ships with Pill, and types these in its own words: `button("Decide ▾")`, `button("⋯")`,
"W12 → W14". The Latin files the app ships have none of them, so each was drawn in whatever face the machine had, and as an
empty box where it had none. They come from two places, neither a new drawing:

  ▾ ▴ ▸ ◂ ⋯ ⋮   Pill's own icons (`chevron-*`, `more`), read from src/sidebar-pages/icons.ts. In words: the line and the
                dots a `<pill-icon>` has, at the size the kit gives them beside 13px words, on the same middle line, and
                `⋯` alone in its pill makes it 44px across to a finger. In code: as large as one character's cell takes.
  → ← ↔ ↗       The typeface's own, which its Latin file leaves out though it keeps ↑ and ↓, at every weight of the words.

In code every sign is one character wide (0.600 em), so what follows it stays in its column.

`‹` and `›` are apart, in a face of their own that holds nothing else and comes from no font ("Pill Chevrons"): in words the
two are quotation marks, so kit.css names that face only where a View types them for an icon, and holds it itself.

  pip install fonttools==4.60.1 brotli==1.1.0 skia-pathops==0.9.2
  python3 instrument-view-signs.py <InstrumentSans[wdth,wght].ttf> <JetBrainsMono[wght].ttf> <out folder>   build, then check
  python3 instrument-view-signs.py --chevrons                                            build that one into kit.css, then check
  python3 instrument-view-signs.py --check [<folder>]                                    check the two the app ships, and that one
  python3 instrument-view-signs.py --range                                               print their `unicode-range`

The inputs are `ofl/instrumentsans/InstrumentSans[wdth,wght].ttf` and `ofl/jetbrainsmono/JetBrainsMono[wght].ttf` of
github.com/google/fonts, each held to its SHA-256. The same inputs give the same bytes. Both licenses (SIL OFL 1.1) reserve
no font name, and each covers the whole of the file made from its font, Pill's icons in it too.
"""

import base64
import hashlib
import io
import re
import sys
from pathlib import Path
from typing import NamedTuple

import pathops
from fontTools import subset
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.boundsPen import BoundsPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.svgLib.path import parse_path
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

APP = Path(__file__).resolve().parents[2]
FONTS = APP / "public" / "fonts"
ICONS = APP / "src" / "sidebar-pages" / "icons.ts"
KIT = APP / "src" / "sidebar-pages" / "kit.css"

ARROWS = "→←↔↗"
MIDDLE = 0.36  # the middle of both faces' line, (0.97 - 0.25) / 2 and (1.02 - 0.3) / 2: where a flex row centres an icon
CHEVRON, DOTS = 14 / 13, 16 / 13  # the icon's 24 grid in em: 14px and 16px beside 13px words, as the kit draws them
SMALL = 2.25  # the line of an icon that states none, at 14px and under (`--ic-w-s`): a chevron's here
CELL = 0.6  # JetBrains Mono's one width


class Sign(NamedTuple):
    icon: str
    grid: float  # the icon's 24 grid in em
    room: tuple | None = None  # before and after its ink in em; None: centred in the cell
    way: str = ""  # turned upright ("turn") or drawn from the right ("flip")
    line: float | None = None  # its line on that grid, where it is not the icon's own


class Face(NamedTuple):
    family: str
    source: str
    sha256: str
    latin: str
    file: str
    weights: tuple
    drawn: dict
    cell: float | None = None  # every sign's width in em, where they have one


WORDS = Face(
    "Pill View Signs", "Instrument Sans 1.000", "b24f1812584816958afcf22e22d08e44318c5e51651e25d2438efdde389b33b1",
    "InstrumentSans-latin.woff2", "InstrumentSans-view-signs.woff2", (400, 700),
    {
        "▾": Sign("chevron-down", CHEVRON, (0.22, 0.08)),  # after a label and a space: "State ▾"
        "▴": Sign("chevron-up", CHEVRON, (0.22, 0.08)),
        "▸": Sign("chevron-right", CHEVRON, (0.12, 0.12)),
        "◂": Sign("chevron-right", CHEVRON, (0.12, 0.12), "flip"),  # `chevron-left` is drawn larger: typed, the two are a pair
        # Alone in a pill: 1.39 em in all, which with the pill's own room is 44px or more to a finger at 13px words.
        "⋯": Sign("more", DOTS, (0.31, 0.31)),
        "⋮": Sign("more", DOTS, (0.618, 0.618), "turn"),
    },
)
CODE = Face(
    "Pill View Signs Mono", "JetBrains Mono", "48715a42ec242c21e9f02692891e147d022299a52e48d5e413e1a942193ffeda",
    "JetBrainsMono-latin.woff2", "JetBrainsMono-view-signs.woff2", (100, 800),
    {
        "▾": Sign("chevron-down", 1),
        "▴": Sign("chevron-up", 1),
        "▸": Sign("chevron-right", 1),
        "◂": Sign("chevron-right", 1, None, "flip"),
        "⋯": Sign("more", 0.8, None, "", 3.75),  # the smaller grid's dots, as large as in words
        "⋮": Sign("more", 0.8, None, "turn", 3.75),
    },
    CELL,
)
FACES = (WORDS, CODE)
# As `▸ ◂`, each as wide as the quotation mark it stands for: a View was laid out round that, and a wider one breaks a full
# line in two. Their ink is a little wider than it, so the point hangs past the edge it is set against, as a margin's
# punctuation does: the back one further, to stand off the words after it as the mark did. One is the other's mirror, so a
# browser that turns them round in a right-to-left line has them right.
CHEVRONS = {"‹": Sign("chevron-right", CHEVRON, None, "flip"), "›": Sign("chevron-right", CHEVRON)}
HANG = {"‹": 0.08, "›": 0.03}
IN_KIT = re.compile(r'(@font-face \{ font-family: "Pill Chevrons"; src: url\(data:font/woff2;base64,)([\w+/=]*)(\))')
SIGNS = "".join(WORDS.drawn) + ARROWS
MOST_BYTES = 3 * 1024
NAMES = (0, 1, 2, 3, 4, 5, 6, 13, 14)


def icon(name: str) -> tuple:
    """An icon's one path and its line's width, as `<pill-icon>` draws it."""
    body = re.search(rf"""^  "?{re.escape(name)}"?: '<path d="([^"]+)"(?: stroke-width="([\d.]+)")?/>',$""", ICONS.read_text("utf8"), re.M)
    if not body:
        sys.exit(f"{ICONS.name}: {name} is not one path now: say here how it is drawn")
    return body[1], float(body[2] or SMALL)


def inked(sign: Sign) -> pathops.Path:
    """The icon's line as an outline, on its own grid."""
    d, width = icon(sign.icon)
    line = pathops.Path()
    parse_path(d, line.getPen(glyphSet=None))
    line.stroke(sign.line or width, pathops.LineCap.ROUND_CAP, pathops.LineJoin.ROUND_JOIN, 4)
    return line


def draw(sign: Sign, cell: float | None, em: int):
    """The icon's line as an outline in font units, and the sign's advance."""
    line = inked(sign)
    line.convertConicsToQuads(0.01)
    line.simplify(fix_winding=True, keep_starting_points=False)
    k = sign.grid * em / 24
    # The grid's middle on the line's middle, y up. Turned: a quarter, about that middle.
    up = MIDDLE * em + 12 * k
    line = line.transform(*{"": (k, 0, 0, -k, 0, up), "flip": (-k, 0, 0, -k, 24 * k, up), "turn": (0, -k, -k, 0, 24 * k, up)}[sign.way])
    left, _, right, _ = line.bounds
    before, after = (r * em for r in sign.room) if sign.room else ((cell * em - (right - left)) / 2,) * 2
    line = line.transform(1, 0, 0, 1, before - left, 0)
    pen = TTGlyphPen(None)
    line.draw(pen)
    return pen.glyph(), round(before + right - left + after)


def build(face: Face, source: str, out: Path) -> None:
    found = hashlib.sha256(Path(source).read_bytes()).hexdigest()
    if found != face.sha256:
        sys.exit(f"{source} is not {face.source} as google/fonts has it: its SHA-256 is {found}")
    font = TTFont(source, recalcTimestamp=False)
    options = subset.Options(layout_features=[], hinting=False, notdef_outline=True, name_IDs=list(NAMES), glyph_names=False, recalc_timestamp=False)
    options.drop_tables += ["GDEF", "GPOS", "GSUB", "STAT", "MVAR", "HVAR", "meta", "DSIG"]
    cut = subset.Subsetter(options)
    cut.populate(unicodes=[ord(c) for c in ARROWS])
    cut.subset(font)
    if any(a.axisTag == "wdth" for a in font["fvar"].axes):
        font = instancer.instantiateVariableFont(font, {"wdth": 100}, optimize=False)

    em, glyf = font["head"].unitsPerEm, font["glyf"]
    for char, sign in face.drawn.items():
        glyph, width = draw(sign, face.cell, em)
        name = f"uni{ord(char):04X}"
        font.setGlyphOrder([*font.getGlyphOrder(), name])
        glyf[name] = glyph
        glyph.recalcBounds(glyf)
        font["hmtx"][name] = (width, glyph.xMin)
        for table in font["cmap"].tables:
            table.cmap[ord(char)] = name
        font["gvar"].variations[name] = []  # an icon's line is one width at every weight, as beside any words

    axis = font["fvar"].axes[0]
    font["fvar"].instances = []
    font["name"].names = [r for r in font["name"].names if r.nameID in {*NAMES, axis.axisNameID}]
    postscript = face.family.replace(" ", "")
    for r in font["name"].names:
        said = {1: face.family, 2: "Regular", 3: f"1.000;{postscript}", 4: face.family, 6: postscript}.get(r.nameID)
        if said:
            r.string = said
    font.flavor = "woff2"
    font.save(out)


def chevron(char: str, latin: TTFont) -> tuple:
    """A chevron as `draw` gives one, in the words' own width for that character."""
    sign, em, hang = CHEVRONS[char], latin["head"].unitsPerEm, HANG[char]
    left, _, right, _ = inked(sign).bounds
    inner = box(latin, char, 400)[4] - (right - left) * sign.grid / 24 + hang
    return draw(sign._replace(room=(-hang, inner) if sign.way == "flip" else (inner, -hang)), None, em)


def build_chevrons() -> None:
    latin = TTFont(FONTS / WORDS.latin)
    em, line = latin["head"].unitsPerEm, latin["hhea"]
    names = {char: f"uni{ord(char):04X}" for char in CHEVRONS}
    drawn = {names[char]: chevron(char, latin) for char in CHEVRONS}
    empty = TTGlyphPen(None).glyph()
    font = FontBuilder(em, isTTF=True)
    font.setupGlyphOrder([".notdef", *drawn])
    font.setupCharacterMap({ord(char): name for char, name in names.items()})
    font.setupGlyf({".notdef": empty, **{name: glyph for name, (glyph, _) in drawn.items()}})
    font.setupHorizontalMetrics({".notdef": (em // 2, 0), **{name: (width, font.font["glyf"][name].xMin) for name, (_, width) in drawn.items()}})
    # The words' own line, so a chevron never moves the one it stands in.
    font.setupHorizontalHeader(ascent=line.ascent, descent=line.descent, lineGap=line.lineGap)
    font.setupOS2(sTypoAscender=line.ascent, sTypoDescender=line.descent, sTypoLineGap=line.lineGap, usWinAscent=line.ascent, usWinDescent=-line.descent, achVendID="PILL")
    font.setupNameTable({"copyright": "Pill's own icons (pill.dev)", "familyName": "Pill Chevrons", "styleName": "Regular", "uniqueFontIdentifier": "1.000;PillChevrons", "fullName": "Pill Chevrons", "version": "Version 1.000", "psName": "PillChevrons"}, mac=False)
    font.setupPost(keepGlyphNames=False)
    font.font["head"].created = font.font["head"].modified = 0
    font.font.recalcTimestamp = False
    font.font.flavor = "woff2"
    out = io.BytesIO()
    font.save(out)
    kit, put = IN_KIT.subn(lambda m: m[1] + base64.b64encode(out.getvalue()).decode() + m[3], KIT.read_text("utf8"))
    if put != 1:
        sys.exit(f"{KIT.name}: {put} places for the chevrons, not one")
    KIT.write_text(kit, "utf8")


def check_chevrons() -> None:
    data = base64.b64decode(IN_KIT.search(KIT.read_text("utf8"))[2])
    font, latin = TTFont(io.BytesIO(data)), TTFont(FONTS / WORDS.latin)
    a, b = font["hhea"], latin["hhea"]
    at = {char: box(font, char) for char in CHEVRONS}
    (l0, d0, l1, d1, lw), (r0, e0, r1, e1, rw) = at.values()
    tells = {
        f"{KIT.name}'s chevrons: a WOFF2 file of {len(data)} bytes, at most 1024": data[:4] == b"wOF2" and len(data) <= 1024,
        "‹ and › alone": set(font.getBestCmap()) == {ord(c) for c in CHEVRONS},
        "nothing in it from another's font": font["name"].getDebugName(0) == "Pill's own icons (pill.dev)" and font["name"].getDebugName(1) == "Pill Chevrons",
        f"{WORDS.latin}'s own line": (a.ascent, a.descent, a.lineGap, font["head"].unitsPerEm) == (b.ascent, b.descent, b.lineGap, latin["head"].unitsPerEm),
        f"‹ {l1 - l0:.3f} by {d1 - d0:.3f} em: › the other way": max(abs((l1 - l0) - (r1 - r0)), abs(d0 - e0), abs(d1 - e1), abs(lw - rw)) <= 0.0011,
        f"‹ {-l0:.3f} em past its edge and {lw - l1:.3f} off the words, › {r1 - rw:.3f} past its own": max(abs(-l0 - HANG["‹"]), abs(r1 - rw - HANG["›"])) <= 0.0011,
        f"as wide as the words' own, {lw:.3f} em": all(abs(at[char][4] - box(latin, char, 400)[4]) <= 0.0011 for char in CHEVRONS),
        "on the middle of the words' line": abs((d0 + d1) / 2 - MIDDLE) <= 0.002,
    }
    for words, ok in tells.items():
        print(f"{'ok  ' if ok else 'FAIL'} {words}")
    if not all(tells.values()):
        sys.exit(f"{KIT}: its chevrons are wrong")
    print(f"{hashlib.sha256(data).hexdigest()}  the chevrons in {KIT.name}")


def box(font: TTFont, char: str, weight: int | None = None) -> tuple:
    glyphs = font.getGlyphSet(location={"wght": weight} if weight else None)
    glyph, pen = glyphs[font.getBestCmap()[ord(char)]], BoundsPen(glyphs)
    glyph.draw(pen)
    em = font["head"].unitsPerEm
    return (*(v / em for v in pen.bounds), glyph.width / em)


def check(face: Face, path: Path) -> None:
    """Everything the file must be, measured on the file."""
    data = path.read_bytes()
    font, latin = TTFont(path), TTFont(FONTS / face.latin)
    wrong = []

    def say(ok: bool, words: str) -> None:
        print(f"{'ok  ' if ok else 'FAIL'} {words}")
        if not ok:
            wrong.append(words)

    light, bold = face.weights
    steps = sorted({light, *range(400, bold, 100), bold})
    cps = set(font.getBestCmap())
    said = {r.nameID: str(r) for r in font["name"].names}
    say(data[:4] == b"wOF2" and len(data) <= MOST_BYTES, f"{face.file}: a WOFF2 file of {len(data)} bytes, at most {MOST_BYTES}")
    say(cps == {ord(c) for c in SIGNS}, f"{len(cps)} signs: {SIGNS}")
    say(not cps & set(latin.getBestCmap()), f"none of them in {face.latin}")
    say({said.get(1), said.get(4)} == {face.family}, f"named {said.get(1)}")
    say("Copyright" in said.get(0, "") and "Open Font License" in said.get(13, "") and "Reserved" not in said[0], f"its license said, no name reserved: {said.get(0)}")
    say([(a.axisTag, a.minValue, a.maxValue) for a in font["fvar"].axes] == [("wght", light, bold)], f"one axis, wght {light} to {bold}")
    a, b = font["hhea"], latin["hhea"]
    say((a.ascent, a.descent, a.lineGap, font["head"].unitsPerEm) == (b.ascent, b.descent, b.lineGap, latin["head"].unitsPerEm), f"{face.latin}'s own line")
    for char, sign in face.drawn.items():
        x0, y0, x1, y1, width = box(font, char, light)
        say(all(abs(p - q) < 1e-9 for p, q in zip(box(font, char, bold), (x0, y0, x1, y1, width))), f"{char}: {x1 - x0:.3f} by {y1 - y0:.3f} em, {x0:.3f} before and {width - x1:.3f} after, {width:.3f} in all, one line at every weight")
        l, t, r, u = inked(sign).bounds
        across, up = ((u - t), (r - l)) if sign.way == "turn" else ((r - l), (u - t))
        middle = 12 if sign.way == "turn" else (t + u) / 2
        say(max(abs(x1 - x0 - across * sign.grid / 24), abs(y1 - y0 - up * sign.grid / 24), abs((y0 + y1) / 2 - MIDDLE - (12 - middle) * sign.grid / 24)) <= 0.003, f"{char}: `{sign.icon}` as the kit draws it")
    if face.cell:
        # Pill's stay inside the cell. JetBrains Mono draws its own `↔` 0.08 em past each side of it, and `↗` a little left.
        for w in steps:
            off = []
            for char in SIGNS:
                x0, _, x1, _, width = box(font, char, w)
                before, after = x0, width - x1
                if abs(width - face.cell) > 1e-9 or min(before, after) < (0 if char in face.drawn else -0.085) or abs(before - after) > (0.002 if char in face.drawn else 0.04):
                    off.append(f"{char} {width:.3f} em, {before:.3f} before and {after:.3f} after")
            cell = box(latin, "0", w)[4]
            say(not off and abs(cell - face.cell) < 1e-9, f"{w}: every sign one character wide, {face.cell:.3f} em, and in its middle; {face.latin}'s 0 is {cell:.3f}" + "".join(f"; {o}" for o in off))
    else:
        for w in steps:
            up, right = box(latin, "↑", w), box(font, "→", w)
            say(abs((up[3] - up[1]) - (right[2] - right[0])) <= 0.03, f"{w}: → is {right[2] - right[0]:.3f} em long, {face.latin}'s ↑ {up[3] - up[1]:.3f}")
    if wrong:
        sys.exit(f"{path}: {len(wrong)} wrong")
    print(f"{hashlib.sha256(data).hexdigest()}  {path.name}")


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
        for face in FACES:
            check(face, Path(args[1] if len(args) == 2 else FONTS) / face.file)
        check_chevrons()
    elif args == ["--chevrons"]:
        build_chevrons()
        check_chevrons()
    elif len(args) == 3 and not args[0].startswith("-"):
        for face, source in zip(FACES, args):
            build(face, source, Path(args[2]) / face.file)
            check(face, Path(args[2]) / face.file)
    else:
        sys.exit(__doc__)
