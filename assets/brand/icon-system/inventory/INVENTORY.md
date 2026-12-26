# Every icon Pill drew before the system

Counted from the source by `tools/audit-icons.mjs`, on the last commit of `main` before the system (named in `icons.json`, which holds the raw data).

## Totals

| Bucket | Count | Whose |
| --- | --- | --- |
| UI symbols in the app's sprite | **157**, named 2,095 times | Pill |
| UI drawings kept outside the sprite | **164**, in 11 separate sets | Pill |
| Project picker | 22 glyphs (all sprite symbols), 8 capsules, the first letter | Pill |
| Other sprite symbols | 14: 7 demo pictures, 5 harness, 1 channel, 1 demo project | Mixed |
| Harness marks | 7 | Vendors |
| Password-manager marks | 7 | Vendors |
| Integration icons | 248: 102 solid, 146 drawn in line | Vendors and Pill |
| Channel plugin icons | 7: 5 channels, 2 templates | Pill |
| Native glyph files, iOS and Android | 112 files of 34 drawings, made from the sprite | Pill |
| Brand, app and OS files | 195 | Pill |

**321 Pill-owned icons are drawn in the app alone**, before the native copies.

## What has drifted

- **No single weight.** The CSS sets 12 different stroke widths on icons, from 1.2 to 2.6. At 18px the usual one lands at 1.2px. The stem of the 13px label beside it measures 1.35px, so the icon is the lighter of the two.
- **Six grids.** 24, 20, 18, 16, 14 and 12, so the same line comes out at different weights side by side.
- **58 ideas are drawn more than once,** 136 drawings in all. The tick alone has seven.
- **Half of it escapes the sprite.** 164 drawings sit in private sets, and 79 `<svg>` tags in 44 files.
- **14 symbols are used nowhere in the app's source:** `i-cbx`, `pg-mac`, `i-new`, `pj-cobalt`, `pg-dec`, `ph-shot1`, `ph-shot2`, `ph-board`, `ph-video`, `ph-page`, `ph-page2`, `ph-video-f`, `i-eject`, `i-para-add`. A test still names `i-eject`.
- **Pill's own nouns have no icon of their own.** The Inbox is a question mark in a speech bubble. The Sandbox is a cloud. Hive has nothing.
- **One sign, several meanings.** `i-layers` is both Views and waiting for a slot. `i-chart` is both Usage and a project glyph.
- **Stand-ins pass as vendor marks.** 146 integration icons are drawn in line. Simple Icons geometry is solid, so these are Pill's own drawings in a vendor's colour. The licence notes say most icons come from Simple Icons, which this count does not support.

## All 157 UI symbols

| What happens to it | Count |
| --- | --- |
| Drawn in the new style first | 27 |
| A bare sign: new weight, same shape | 33 |
| A hallmark takes over its Pill noun; the line icon is redrawn next | 4 |
| Redrawn in the next wave | 86 |
| Unused or a second drawing: goes | 7 |

### Navigation and shell

| Symbol | Draws | Uses | Picker | Plan |
| --- | --- | --- | --- | --- |
| `i-home` | House | 20 | yes | Drawn |
| `i-search` | Magnifier | 44 |  | Drawn |
| `i-gear` | Gear | 10 | yes | Drawn |
| `i-more` | Three dots | 28 |  | Glyph, new weight only |
| `i-chev` | Chevron right | 132 |  | Glyph, new weight only |
| `i-down` | Chevron down | 76 |  | Glyph, new weight only |
| `i-upc` | Chevron up | 15 |  | Glyph, new weight only |
| `i-back` | Back | 58 |  | Glyph, new weight only |
| `i-forward` | Forward | 8 |  | Glyph, new weight only |
| `i-go` | Arrow right | 18 |  | Glyph, new weight only |
| `i-up` | Arrow up | 27 |  | Glyph, new weight only |
| `i-arrow-d` | Arrow down | 10 |  | Glyph, new weight only |
| `i-arrow-l` | Arrow left | 6 |  | Glyph, new weight only |
| `i-layers` | Stacked sheets | 19 |  | Drawn |
| `i-overview` | Dashboard frame | 2 |  | Drawn |
| `i-sidebar` | Sidebar | 2 |  | Redraw next wave |
| `i-beside` | Split pane | 13 |  | Redraw next wave |
| `i-full` | Expand | 17 |  | Glyph, new weight only |
| `i-small` | Shrink | 3 |  | Glyph, new weight only |
| `i-open` | Open outside | 50 |  | Glyph, new weight only |
| `i-open-app` | Open in app | 4 |  | Redraw next wave |
| `i-grip` | Drag handle | 7 |  | Glyph, new weight only |
| `i-pin` | Pin | 15 |  | Redraw next wave |

### Threads, composer and tools

| Symbol | Draws | Uses | Picker | Plan |
| --- | --- | --- | --- | --- |
| `i-bubble` | Speech bubble | 46 |  | Drawn |
| `i-compose` | New, square and pencil | 14 |  | Drawn |
| `i-new` | New, older drawing | 0 |  | Retire, unused |
| `i-send` | Paper plane | 4 |  | Drawn |
| `i-at` | Mention | 2 |  | Redraw next wave |
| `i-cmd` | Slash command | 2 |  | Redraw next wave |
| `i-clip` | Paperclip | 16 |  | Redraw next wave |
| `i-mic` | Microphone | 8 |  | Drawn |
| `i-steer` | Steer | 2 |  | Redraw next wave |
| `i-from` | Reply from | 2 |  | Redraw next wave |
| `i-fork` | Fork | 14 |  | Redraw next wave |
| `i-pass` | Hand over | 6 |  | Redraw next wave |
| `i-words` | Lines of text | 5 |  | Glyph, new weight only |
| `i-edit` | Pencil | 26 |  | Redraw next wave |
| `i-note` | Note | 15 |  | Redraw next wave |
| `i-pick` | Pick an element | 5 |  | Redraw next wave |
| `i-draw` | Freehand | 1 |  | Redraw next wave |
| `i-rect` | Rectangle | 3 |  | Redraw next wave |
| `i-speak` | Speaker | 16 |  | Redraw next wave |
| `i-speak-off` | Speaker off | 1 |  | Redraw next wave |
| `i-undo` | Undo | 12 |  | Glyph, new weight only |
| `i-redo` | Redo | 3 |  | Glyph, new weight only |

### Hive, agents, outcomes and board

| Symbol | Draws | Uses | Picker | Plan |
| --- | --- | --- | --- | --- |
| `i-flag` | Flag | 7 | yes | Hallmark Outcome for the noun, line icon next wave |
| `i-users` | Two people | 11 |  | Drawn |
| `i-user` | Person | 5 |  | Drawn |
| `i-out` | Person leaving | 2 |  | Redraw next wave |
| `i-ring` | Working ring | 1 |  | Redraw next wave |
| `i-clock` | Clock | 39 |  | Drawn |
| `i-pulse` | Health pulse | 9 |  | Redraw next wave |
| `i-rout` | Routine | 6 |  | Drawn |
| `i-loop` | Again | 21 |  | Drawn, merged with `i-rout` |
| `i-bolt` | Bolt | 6 | yes | Redraw next wave |
| `i-star` | Star | 3 | yes | Redraw next wave |
| `i-heart` | Heart | 2 | yes | Redraw next wave |
| `i-harbor` | Anchor | 2 | yes | Redraw next wave |
| `i-leaf` | Leaf | 1 | yes | Redraw next wave |
| `i-peak` | Mountain | 1 | yes | Redraw next wave |
| `i-bag` | Bag | 2 | yes | Redraw next wave |
| `i-case` | Briefcase | 2 | yes | Redraw next wave |
| `i-box` | Box | 8 | yes | Redraw next wave |
| `i-chart` | Bar chart | 7 | yes | Drawn |
| `i-cal` | Calendar | 4 | yes | Redraw next wave |

### Inbox, asks and deliverables

| Symbol | Draws | Uses | Picker | Plan |
| --- | --- | --- | --- | --- |
| `i-ask` | Question bubble | 24 |  | Hallmark Inbox for the noun, line icon next wave |
| `i-allow` | Tick in a box | 3 |  | Redraw next wave |
| `i-sign` | Signature | 3 |  | Redraw next wave |
| `i-card` | Card | 7 |  | Redraw next wave |
| `i-contact` | Contact card | 2 |  | Redraw next wave |
| `i-mail` | Envelope | 4 |  | Redraw next wave |
| `i-list` | Numbered list | 12 |  | Redraw next wave |
| `i-save` | Save | 2 |  | Redraw next wave |
| `i-textbox` | Text box | 1 |  | Redraw next wave |
| `i-spknotes` | Speaker notes | 1 |  | Redraw next wave |
| `i-bold` | Bold | 2 |  | Glyph, new weight only |
| `i-italic` | Italic | 2 |  | Glyph, new weight only |
| `i-underline` | Underline | 2 |  | Glyph, new weight only |
| `i-strike` | Strikethrough | 2 |  | Glyph, new weight only |
| `i-al-l` | Align left | 3 |  | Glyph, new weight only |
| `i-al-c` | Align centre | 3 |  | Glyph, new weight only |
| `i-al-r` | Align right | 3 |  | Glyph, new weight only |
| `i-al-j` | Justify | 2 |  | Glyph, new weight only |
| `i-outline` | Outline | 2 |  | Glyph, new weight only |
| `i-para-add` | Add a paragraph | 0 |  | Retire, unused |
| `i-fill` | Fill colour | 2 |  | Redraw next wave |
| `i-ink` | Text colour | 2 |  | Redraw next wave |
| `i-grid-add` | Add a table | 1 |  | Redraw next wave |
| `i-row-copy` | Copy a row | 1 |  | Redraw next wave |
| `i-row-add` | Add a row | 1 |  | Redraw next wave |
| `i-row-del` | Delete a row | 1 |  | Redraw next wave |
| `i-col-add` | Add a column | 1 |  | Redraw next wave |
| `i-col-name` | Name a column | 1 |  | Redraw next wave |
| `i-checker` | Transparency | 1 |  | Redraw next wave |
| `i-mesh` | 3D mesh | 13 |  | Redraw next wave |
| `i-fit-w` | Fit width | 1 |  | Redraw next wave |
| `i-fit` | Fit page | 1 |  | Redraw next wave |
| `i-actual` | Actual size | 1 |  | Redraw next wave |
| `i-zoom-in` | Zoom in | 3 |  | Redraw next wave |
| `i-zoom-out` | Zoom out | 3 |  | Redraw next wave |

### Files, wiki, code and terminal

| Symbol | Draws | Uses | Picker | Plan |
| --- | --- | --- | --- | --- |
| `i-folder` | Folder | 20 | yes | Drawn |
| `i-doc` | Page | 46 | yes | Drawn, plus hallmark Deliverable |
| `i-book` | Book | 11 | yes | Hallmark Wiki for the noun, line icon next wave |
| `i-img` | Picture | 12 |  | Redraw next wave |
| `i-image` | Picture, second drawing | 17 |  | Retire into `i-img` |
| `i-tbl` | Table | 7 |  | Redraw next wave |
| `i-code` | Code | 14 | yes | Glyph, new weight only |
| `i-term` | Terminal | 19 |  | Redraw next wave |
| `i-diff` | Diff | 1 |  | Redraw next wave |
| `i-commit` | Commit | 2 |  | Redraw next wave |
| `i-link` | Link | 27 |  | Redraw next wave |
| `i-wrap` | Wrap lines | 1 |  | Glyph, new weight only |
| `i-filter` | Filter | 4 |  | Redraw next wave |
| `i-upl` | Upload | 7 |  | Redraw next wave |
| `i-dl` | Download | 20 |  | Drawn |
| `i-memory` | History | 4 |  | Drawn |
| `i-reset` | Reset | 1 |  | Retire into `i-memory` |

### Settings, places, vault and channels

| Symbol | Draws | Uses | Picker | Plan |
| --- | --- | --- | --- | --- |
| `i-server` | Server | 15 | yes | Drawn |
| `i-laptop` | Laptop | 40 | yes | Drawn |
| `i-phone` | Phone | 5 |  | Redraw next wave |
| `i-cloud` | Cloud | 22 |  | Hallmark Sandbox for the noun, line icon next wave |
| `i-globe` | Globe | 5 |  | Redraw next wave |
| `i-drive` | Drive | 1 |  | Redraw next wave |
| `i-usb` | USB stick | 1 |  | Redraw next wave |
| `i-netdrive` | Network drive | 1 |  | Redraw next wave |
| `i-eject` | Eject | 0 |  | Retire, unused |
| `i-plug` | Plug | 22 |  | Drawn |
| `i-bell` | Bell | 1 |  | Drawn |
| `i-key` | Key | 16 |  | Drawn |
| `i-lock` | Padlock | 49 |  | Drawn. Hallmark Vault for the noun |
| `i-shield` | Shield | 19 | yes | Redraw next wave |
| `i-qr` | QR code | 6 |  | Redraw next wave |
| `i-power` | Power | 8 |  | Glyph, new weight only |
| `i-wrench` | Wrench | 3 |  | Redraw next wave |
| `i-theme` | Half disc | 2 |  | Redraw next wave |
| `i-sun` | Sun | 2 |  | Redraw next wave |
| `i-moon` | Moon | 2 |  | Redraw next wave |
| `i-swap` | Swap | 14 | yes | Redraw next wave |

### Actions, status and media

| Symbol | Draws | Uses | Picker | Plan |
| --- | --- | --- | --- | --- |
| `i-check` | Tick | 138 |  | Drawn |
| `i-cbx` | Checkbox | 0 |  | Retire, unused |
| `i-x` | Close | 116 |  | Glyph, new weight only |
| `i-plus` | Plus | 62 |  | Drawn |
| `i-minus` | Minus | 29 |  | Glyph, new weight only |
| `i-copy` | Copy | 38 |  | Redraw next wave |
| `i-trash` | Bin | 9 |  | Redraw next wave |
| `i-eye` | Eye | 10 |  | Redraw next wave |
| `i-eye-off` | Eye off | 2 |  | Redraw next wave |
| `i-tip` | Info | 11 |  | Redraw next wave |
| `i-help` | Info, older drawing | 4 |  | Retire into `i-tip` |
| `i-warn` | Warning triangle | 29 |  | Redraw next wave |
| `i-fault` | Failed | 90 |  | Redraw next wave |
| `i-fail` | Stuck | 9 |  | Redraw next wave |
| `i-play` | Play | 34 |  | Redraw next wave |
| `i-pause` | Pause | 18 |  | Redraw next wave |
| `i-stop` | Stop | 8 |  | Redraw next wave |
| `i-rew` | Rewind | 1 |  | Glyph, new weight only |
| `i-ffw` | Fast forward | 1 |  | Glyph, new weight only |

## The sets outside the sprite

| Set | File | Grid | Drawings |
| --- | --- | --- | --- |
| Agent board sprite | `board/icons.tsx` | 16 | 13: bi-menu, bi-panel, bi-inspect, bi-hash, bi-plus, bi-search, bi-x, bi-reply, bi-down, bi-dots, bi-pin, bi-back, bi-link |
| Views kit `<pill-icon>` | `sidebar-pages/icons.ts` | 24 | 27: layout-dashboard, bar-chart, table, kanban, inbox, bug, git-pull-request, wallet, calendar, check-square, terminal, activity, database, layers, sliders, compass, file-text, clock, tag, bookmark, search, folder, globe, users, book-open, shield, message |
| PDF editor | `deliverables/pdf/pdfIcons.tsx` | 20 | 42: edit, select, mark, draw, text, note, stamp, sign, form, redact, pages, undo, redo, close, trash, rotl, rotr, up, down, copy, plus, highlight, underline, strike, ink, rect, arrow, align-left, align-center, align-right, minus, page-add, discard, caret, grip, tick, extract, thumbs, prev, next, marker, preview |
| Sheets editor | `deliverables/office/SpreadsheetEditor.tsx` | 24 | 16: vTop, vCenter, vBottom, wrap, sortAsc, sortDesc, sigma, decLess, decMore, check, dot, menus, merge, borders, fontLess, fontMore |
| Docs editor | `deliverables/office/DocumentEditor.tsx` | 24 | 14: indentMore, indentLess, spacing, highlight, rule, rowAbove, rowBelow, rowDelete, colLeft, colRight, colDelete, bullets, clear, menus |
| Slides editor | `deliverables/office/PresentationEditor.tsx` | 20 and 24 | 19: center-h, center-v, align-unset, rect, round-rect, ellipse, line, right-arrow, shapes, front, back, forward, backward, layout-blank, layout-title, layout-title-body, layout-two-columns, layout-section, menus |
| Sheet borders | `deliverables/office/sheetEditorModel.ts` | 24 | 5: border-all, border-outer, border-top, border-bottom, border-none |
| Integration stand-ins | `settings/integrations/parts.tsx` | 24 | 5: plugin, legacy, git, retired, blank |
| Tapbacks | `chat/InAppChat.tsx` | 16 | 6: love, like, dislike, laugh, emphasize, question |
| One-offs | `(12 files)` | 10 to 48 | 14: phone, pin, pill-mark, waveform, chevron, bolts, play, picture, picture-off, filter, chevron, check, check, tick |
| CSS masks | `(css)` | 16 and 24 | 3: deliverables/deliverables.css#1, design/sidebar-ux.css#1, wiki/wiki.css#1 |

## Ideas drawn more than once

| Idea | Drawings |
| --- | --- |
| Tick | `i-check`, `i-cbx`, Sheets check, PDF tick, Asks option, Toast part, Setup done |
| Menu lines | `bi-menu`, Docs, Sheets, Slides |
| Close | `i-x`, `bi-x`, PDF close |
| Plus | `i-plus`, `bi-plus`, PDF plus |
| Search | `i-search`, `bi-search`, Views kit |
| Pin | `i-pin`, `bi-pin`, WikiFolder |
| Picture | `i-img`, `i-image`, ImageAdapter |
| Chevron right | `i-chev`, SidebarResize, Wiki CSS mask |
| Chevron down | `i-down`, PDF caret, Sheets list |
| Arrow down | `i-arrow-d`, `bi-down`, PDF down |
| Highlighter | Docs highlight, PDF highlight, PDF mark, PDF marker |
| Info, stuck and failed discs | `i-tip`, `i-help`, `i-fault`, `i-fail` |
| History | `i-memory`, `i-reset` |
| Again | `i-rout`, `i-loop` |
| New | `i-compose`, `i-new` |
| Clock | `i-clock`, Views kit |
| Folder | `i-folder`, Views kit |
| Page | `i-doc`, Views kit |
| Table | `i-tbl`, Views kit |
| Calendar | `i-cal`, Views kit |
| Bars | `i-chart`, Views kit |
| People | `i-users`, Views kit |
| Shield | `i-shield`, Views kit |
| Globe | `i-globe`, Views kit |
| Layers | `i-layers`, Views kit |
| Message | `i-bubble`, Views kit |
| Pulse | `i-pulse`, Views kit |
| Terminal | `i-term`, Views kit |
| Book | `i-book`, Views kit |
| Inbox | `i-ask`, Views kit |
| Back | `i-back`, `bi-back` |
| Link | `i-link`, `bi-link` |
| Dots | `i-more`, `bi-dots` |
| Sidebar | `i-sidebar`, `bi-panel` |
| Split | `i-beside`, `bi-inspect` |
| Arrow up | `i-up`, PDF up |
| Phone | `i-phone`, Onboarding |
| Play | `i-play`, MediaAdapter |
| Bolt | `i-bolt`, ModelPicker |
| Filter | `i-filter`, Sheets filter |
| Wrap | `i-wrap`, Sheets wrap |
| Undo | `i-undo`, PDF undo |
| Redo | `i-redo`, PDF redo |
| Bin | `i-trash`, PDF trash |
| Copy | `i-copy`, PDF copy |
| Pencil | `i-edit`, PDF edit |
| Eye | `i-eye`, PDF preview |
| Minus | `i-minus`, PDF minus |
| Grip | `i-grip`, PDF grip |
| Note | `i-note`, PDF note |
| Freehand | `i-draw`, PDF ink |
| Rectangle | `i-rect`, PDF rect, Slides rect |
| Underline | `i-underline`, PDF underline |
| Strikethrough | `i-strike`, PDF strike |
| Align left | `i-al-l`, PDF |
| Align centre | `i-al-c`, PDF |
| Align right | `i-al-r`, PDF |
| Signature | `i-sign`, PDF sign |

## Brand and OS files

| Where | Files |
| --- | --- |
| Assets/brand | 4 |
| App lockups, wordmarks and mascot | 5 |
| App favicons and PWA icons | 8 |
| App capsule art | 16 |
| Desktop icons | 6 |
| Mobile brand sources | 5 |
| Android launcher and drawables | 85 |
| IOS app icon and imagesets | 66 |

The desktop, favicon and launcher files are renders of Glossy Buddy and stay as they are.
