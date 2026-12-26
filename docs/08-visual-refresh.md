# 08 — The visual refresh (2026-12-26)

The look of the app since 26 December 2026. **Where this and `docs/02-design-system.md` differ,
this wins**; everything it does not mention is still `docs/02`'s. The interaction model of
`docs/01` is unchanged, and so is the token system: three tiers, no raw values in a component,
density and theme each swapped from one place.

Asked for as: _"update the ui of the whole app and make it a bit modern and elegant"_. That moves
the goal in `PROMPT.md` from "as close to macOS Mail as Windows allows" to "Mail's structure and
manners, in a look of our own". The standing design rules still hold, except where §4 says.

## What was wrong

Measured or seen in the app as it was, light and dark, at 1400 × 900:

- The message preview, most of the text in the list, was black at 26%: about 1.9:1 on white.
  The section titles, which are the names of the accounts, were the same.
- The unread count of the open folder was white on grey, so in light mode it could not be seen.
- Every sidebar icon was the accent, the selected folder was the accent and the selected message
  was a solid block of it. Nothing was left for the accent to mean.
- The subject of the open message was 13px, like everything around it.
- Rules crossed the whole window under the headers, down both sides of the list and under the last
  message.

## Where the decisions come from

Read on 2026-12-26:

| Source | Taken from it |
| --- | --- |
| Linear, [How we redesigned the Linear UI](https://linear.app/now/how-we-redesigned-the-linear-ui) and [A calmer interface](https://linear.app/now/behind-the-latest-design-refresh) | Navigation a few notches quieter than the content; softer and fewer separators; smaller, fewer, uncoloured icons; darker text and less accent; a warmer grey that stops short of muddy |
| Microsoft, [Layering](https://learn.microsoft.com/en-us/windows/apps/design/signature-experiences/layering), [Geometry](https://learn.microsoft.com/en-us/windows/apps/design/signature-experiences/geometry), [Mica](https://learn.microsoft.com/en-us/windows/apps/design/style/mica) | Two layers: navigation on the base, content on a layer over it; the material on the base only, and once |
| Apple, WWDC25 [310](https://developer.apple.com/videos/play/wwdc2025/310/) and [356](https://developer.apple.com/videos/play/wwdc2025/356/) | Concentric corners (inner radius = outer − padding); group a toolbar by layout, not by fills; the primary action apart and tinted; a soft scroll edge instead of a rule |
| Superhuman, [How to design delightful dark themes](https://blog.superhuman.com/how-to-design-delightful-dark-themes/) | Nearer surfaces lighter; no pure black; body text at about 90% white; no large bright blocks |
| Shortwave, Mimestream (product pages: marketing, not design writing) | Sender pictures in the list; a command palette |

Microsoft and Apple disagree about which layer is raised: Apple floats the sidebar over the
content, Microsoft lays the content over the navigation. This is a Windows app, so it is
Microsoft's.

**Not from any source**: no page read gave row measurements, spacing or type sizes, and none
described hover actions. Those are this project's own judgement. Spark's site and one Linear page
could not be read.

## 1. Canvas and sheet

The window is one canvas, the DWM material with an 82% tint over it, and the sidebar lies on it with
no surface of its own. The list and the reader share one sheet: `--content-sheet-radius`,
`--sheet-inset` from the right and bottom, and from the left when there is no sidebar. Its edge is
a ring (`--ring-sheet`), because standing rule 4 keeps shadows for what floats. Settings is built
the same way. In one pane the sheet is the window.

Windows draws the material and the caption, in its own theme unless told otherwise. The app tells it
(`setFrameTheme`, `appearance::set_frame`), so both wear the theme pinned in Settings.

## 2. Colour

Warm neutrals (`--stone-*`, `--coal-*`) instead of Apple's bluish ones. In dark mode the ladder now
climbs towards the reader: canvas, sheet, raised, menu.

| | Light | Dark | For |
| --- | --- | --- | --- |
| `--label-1` | 92% | 90% | What is being read |
| `--label-2` | 66% | 66% | Everything else that must be read |
| `--label-3` | 48% | 42% | Placeholders, disabled controls, idle glyphs, **never text to be read** |

`tests/e2e/contrast.spec.ts` holds `--label-2` to 4.5:1 on every ground, including the selection
tint in all eleven accents. Tightest: 5.21 in light, 4.63 in dark.

## 3. Chrome

- Sidebar icons are `--label-2`; the selected one takes the accent. Flag and account colours stay.
- Sidebar rows have a hover, which `docs/01` §3 forbids. The reason is in `Sidebar.module.css`.
- Toolbar groups are separated by space, with no capsules. New Message is filled with the accent.
- No rule under a header. The reader's content fades out beneath its own (`--scroll-edge`).

## 4. One selection

`--fill-selected`, a tint of the accent, means "the focus is here", in messages, mailboxes, menus,
Settings, the pickers and the palette. `--fill-selected-inactive` means "selected, and the focus is
elsewhere". Text keeps its own colours on both. This replaces the solid accent of `docs/02` §6.2,
§6.3 and §6.9.

The solid accent is left in two places: the primary button, and the folder a drag is over, which
the user asked to be able to see.

Somebody on the keyboard also gets a ring on the selected row: a tint against a grey is not a
difference everybody can see.

## 5. Reading

- Rows are 54, 71 and 88 for no, one and two lines of preview (compact 44/60/76, comfortable
  60/79/98). At 80 the text took 78, and compact clipped its last line.
- The preview is a size smaller and in `--label-2`, not fainter.
- Contact photos are on by default, and remembered. They were off at every launch.
- The title, the date headings and the photos share one left edge, `--list-content-x`; the unread
  dots hang outside it.
- The subject is the title of the reader (`--t-title1`), once, above the conversation. A message
  shows its own only if it differs. This goes back to `docs/01` §5 from the macOS 26 reference.
- The column stops at 920px. Reply, Reply All and Forward are repeated where the message ends.
- The words in a table stay whole where they fit, and a table of figures too wide for the column
  scrolls in a box of its own (`wideTables.ts`). Layout tables are left alone.
- HTML mail is written for white and stays on white; in dark mode the paper has a margin and corners. A message that paints a ground behind all of itself
  has the margin in that colour (`messageGround.ts`).

## 6. Quick actions

Archive, read or unread, and Trash, over the date of the row under the pointer. That row only, never
the selection. Nothing in the row moves. Hidden from assistive technology and the Tab order, because
an option may not contain buttons and each action has a shortcut.

## 7. Command palette

`Ctrl+K`, or the button beside Settings. Every action that applies now, with its shortcut, and every
mailbox. Names and keys come from the shortcut table. **Delete permanently is not in it**: it cannot
be undone, and a mistyped letter and Enter is too short a way there.
