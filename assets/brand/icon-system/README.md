# The Pill icon system

**One width. One pill.** Every icon is one line and one solid capsule. Pill's own nouns go fully solid.

The brand already says it: every stroke is a pill, one capsule, one dose of red. This carries the same law into the icons, so a Pill icon is recognisable with the logo out of sight.

| Folder | What it holds |
| --- | --- |
| `hallmarks/` | Seven masters: Hive, Outcome, Inbox, Deliverable, Vault, Sandbox, Wiki |
| `ui/` | 116 line icons on the same law |
| `glyphs/` | 34 bare signs: arrows, chevrons, letters, dots |
| `editor/` | 88 icons of the PDF, Docs, Sheets and Slides editors, the data grids and the tapbacks |
| `editions/` | Built from the masters: `tone`, `signal-on-dark`, `signal-on-light` |
| `inventory/` | Every icon Pill drew before the system (`INVENTORY.md`, `icons.json`), the first round's drawings the proof sheet compares with, the maps from master to symbol, `foreign-symbols.json`: the 14 drawings in the sprite that are not Pill's, each by its id and its drawing, `outside-sprite.json`: what may be drawn outside the sprite, and why; and `icon-weights.json`: the few line weights a stylesheet may set for itself, and why |
| `tools/` | `check-icons.mjs` (the rules), `build.mjs` (editions and sprite), `audit-icons.mjs` (the count, and what escapes), `drawings.mjs` (finds every drawing in the source), `weights.mjs` (finds every line weight a stylesheet sets on an icon), `render-proofs.mjs`, `app-shots.mjs`, `app-shots-full.mjs` |

Proof sheets and screenshots are drawn on demand (`--out <dir>`) and never committed.

## Three kinds of icon

| Kind | For | Drawn as |
| --- | --- | --- |
| **Hallmark** | A thing only Pill has | Solid, cut by one seam, holding one pill |
| **Line icon** | Everything else with a body: Home, Search, Files | One line of 2, holding one pill |
| **Glyph** | A bare sign: plus, tick, chevron, close, pause | Strokes alone. Each stroke is already a pill |

A new icon is a line icon unless it names something only Pill has. New hallmarks need the owner's yes.

## Drawing rules

| | Line icon | Hallmark |
| --- | --- | --- |
| Artboard | 24 × 24 | 48 × 48, 16 modules of 3 |
| Live area | 22, margin 1 | 42, margin 3 |
| Keylines | Circle 19, square 18, wide 20 × 16, tall 16 × 19 | Square 42, tall 36 × 42, capsule 30 × 42 |
| Line | 2, round caps and joins. A glyph's may be up to 2.5, a dot up to 3 | None. Lanes and walls are 6 or more |
| Gap | 1.5 or more around the pill, or joined to it. Never nearly touching | The seam: 3, one width everywhere |
| Pill | 4 × 8. It may stretch only where it is the working part: a bar, a shaft, a handle, a keyhole | Exactly 2:1, from 6 × 12 to 12 × 24. Solid, or cut out of the body |
| Corners | Outer 3 to 4.5, never square | Outer 9 to 15, inner 3 |
| Colour | `currentColor` | `currentColor` |

- **One pill.** Exactly one per icon. If an idea needs two, it is two icons. The one exception is Love, the tapback's heart: two capsules crossed, both solid. As a pill and a line, its other lobe closed to a nick at the 14px it is seen at. A glyph has no pill, and that holds for a bare sign with a closed outline too: the ask bubble (`ui/ask.svg`) and Stop (`ui/stop.svg`) carry `data-part="glyph"`.
- **The pill does the work.** It is the door, the handle, the hand of the clock, the clapper. Never an ornament.
- **Upright, level or 45°.** No other angle. The 12° lean belongs to Glossy Buddy.
- **On the pixel.** At 16 every straight edge and seam of a hallmark falls on a whole pixel. Where the middle falls between two, the seam moves, never blurs: the Wiki's gutter stands one module to the left.
- **Open at 14.** A hollow that closes to a dot at 14 is a smudge: draw the idea with fewer lines. The 3D mesh is three open faces.
- **Even twins.** Two parts that mean one thing weigh the same. Pause is a bare sign of two equal strokes, never a pill beside a line.
- **Whole lanes.** A lane runs from side to side unless the pill's own door cuts it. Short lanes beside a tall pill read as legs.
- **Flat.** No gradient, shadow, glow, mask or blur. No status dots.
- **Never outline or redraw the logo capsule** as an icon.

`node tools/check-icons.mjs` holds every file to the parts of this a machine can measure.

The line is 2 because of the words it stands beside. At 18px it draws at 1.5px, between the measured stems of the 13px label: 1.35px medium, 1.65px semibold.

## Sizes

| Size | Line icon | Hallmark |
| --- | --- | --- |
| 14 | Line 2.25 (`--ic-w-s`) | Not used |
| 16 | Line 2 | Seam lands on exactly 1px |
| 18 and 20 | Line 2, the app's usual size | Drawn at 16 in the same box, so both weigh the same |
| 24 and 32 | Line 2 | Solid |
| 48 and up | Not used | Solid, or tone on an empty page |

## States

The shape never changes, only its tone.

| State | Line icon | Hallmark |
| --- | --- | --- |
| At rest | Secondary ink | Secondary ink |
| Pointed at | Full ink | Full ink |
| Open | Full ink, closed bodies filled at 20% (`--ic-body`) | Full ink |
| Turned on (a starred model) | Full ink, the closed body whole (`--ic-body: currentColor`). A `fill` on the icon does not reach its body | Not used |
| Empty page | Not used | Body at 40% (`--ic-back`), the pill at full ink (`--ic-dose`) |

On light ground the 40% body is 2.6:1 against the page, so the tone edition always sits beside a heading and never carries meaning alone.

## Colour

- **In the app:** neutral, always. No Signal outside the logo.
- **On the site, in films and social:** the pill may take Signal `#FF4019`, one mark in Signal per view.

## Right to left

Hallmarks never flip. These line icons and glyphs do, because they point along the line of reading: back, forward, chevron right, arrow left, arrow right, reply, reply from, fork, hand over, undo, redo, open outside, open in app, leave, sidebar, split pane, menu, text, wrap lines, the bulleted list, outline, indent, threads (its tail). Steer is a wheel now, and does not. The numbered list does not either: its 1 and 2 would be read backwards. Nor does the ask bubble (`i-ask`), tail and all: its question mark would be backwards. A pair turns together or not at all, and a control that says a physical side (Slides' Position) holds both still.

## Keeping it this way

1. **One source.** Masters live here. `build.mjs --sprite` writes the app's sprite. No path data in components.
2. **One place to draw.** `<Ic i="…">` only. The drawings kept outside the sprite move in or go. A page that cannot reach the sprite (a View's own frame, the releases site) may keep a copy of a symbol, at rest, as `build.mjs --sprite` writes it.
3. **One weight.** Sizes and weights come from `--ic-w` and `--ic-w-s`, never a local `stroke-width`: the audit fails on one. The few that are no icon of Pill's (a gauge, Git's own signs) are in `icon-weights.json`, each with its why.
4. **Other companies' marks stay theirs.** Harness, integration, channel and password-manager marks keep their geometry and colour. Pill sets only the box they sit in.
5. **A menu's icons come for every row or for none.** One row with an icon among rows of words breaks the column its words stand in. A row that opens another menu ends on the 14px arrow, pulled to the edge its neighbours' keys end on (`--ic-go`).
6. **A word is never cut for an icon.** Where a column is too narrow for both, the icon goes.
7. **A count leaves its icon readable.** On the phone dock the Inbox's stands 2px clear of the tray.
8. **A new icon ships with** its master, a passing check, and a look at 16px in dark and light.

## The checks

CI's "Icon system" step (`.github/workflows/ci.yml`, the web job) runs all of these and the tools' own tests, on Node 24; the tools run on Node 22.4 too.

| Command | Fails when |
| --- | --- |
| `node --test tools/icon-tools.test.mjs` | A check below lets through what it should not |
| `node tools/check-icons.mjs` | A master breaks a drawing rule |
| `node tools/build.mjs --check` | The sprite, an edition, a View's icons or the releases site's are not what the masters draw |
| `node tools/audit-icons.mjs --check-coverage` | A symbol has no master and is not in `foreign-symbols.json`, or is there and was redrawn; the app names a symbol that is not there; or something is drawn outside the sprite and `outside-sprite.json` does not account for it. An arrow made of a box's borders is a drawing, in one rule or several, and so is an arrow typed as a character, or as its escape (`\u203a`, `\25BE`, `&rsaquo;`), where an icon would stand. The Views the hub ships are read too. Or a stylesheet gives an icon a `stroke-width` that is not `var(--ic-w)` or `var(--ic-w-s)`, by any class an `<Ic>` is given, or sets either token again, and `icon-weights.json` does not account for it |
| `node pill/mobile/scripts/gen-widget-assets.mjs --check`, and `gen-share-assets.mjs --check` | The phone glyphs are not what the sprite draws |

`node tools/audit-icons.mjs --diff-baseline inventory/icons.json --at origin/main` is the catch-up before a merge: every icon added or changed since the inventory was written, and which still needs a master.

**To add an icon:** draw `ui/<name>.svg` (or `glyphs/`, `editor/`), name its symbol in the map, run `build.mjs --sprite`, then both phone generators.

**The map** is `inventory/symbol-map.json`. Until there is one, it is `track1-map.json` and `track2-map.json` over the first 28, listed in `build.mjs`. It names a View's icons in two lists, and `build.mjs --sprite` writes a copy of each into `sidebar-pages/icons.ts`, as it does the releases site's:

| List | Holds | Used by |
| --- | --- | --- |
| `views` | 27 | A View's row on the sidebar, its picker and its badge; `<pill-icon>` too |
| `views_kit` | 54 more | `<pill-icon>` inside a View, alone |

They stay two: a chevron is no View's identity. The record keeps the same two (`SIDEBAR_PAGE_ICONS` and `SIDEBAR_PAGE_KIT_ICONS`), so a name added here is added there.

A map is written so:

```json
{ "masters": { "ui/bolt": ["i-bolt"], "glyphs/chev": ["i-chev"] }, "retired": { "i-new": "nothing uses it" } }
```
