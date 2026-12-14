# Design

The direction is dark and soft, inspired by Restate Cloud: generous radii,
pill-shaped controls and layered near-black surfaces, with dense, readable
information inside them. There is one violet-to-blue accent. The tokens live in
[`crates/shoebox-app/src/theme.rs`](../crates/shoebox-app/src/theme.rs).

The values below are our own, picked to fit that feel. They have not yet been
compared side by side with restate.dev; a quick visual pass against it is a TODO.

![Grid and inspector](screenshots/02-selected.jpg)

## Tokens

| Token | Value | Use |
|---|---|---|
| `bg` | `#0a0b0f` | window |
| `panel` | `#111218` | sidebar |
| `raised` | `#181a22` | cards, chips |
| `raised2` | `#20222d` | stat tiles, secondary buttons |
| `hover` | `#272a37` | hover |
| `border` | white 8 % | hairlines |
| `text` / `text2` / `muted` | `#eceef5` / `#a4a8ba` / `#6c7085` | text hierarchy |
| `accent` → `accent2` | `#7c6cff` → `#4f8cff` | primary buttons (135° gradient), selection |
| `green` / `red` / `star` | `#4ade80` / `#ff5c6c` / `#ffd166` | pick, reject, ratings |

Radii are 8, 12 and 18, plus pill (999). Body text is 13 px; titles are 20 px semibold.

## Components
- **pill:** a 30 px button. The primary one uses the gradient; secondary ones use `raised2` with a hairline border.
- **chip:** 26 px, for filters and tags. When active it has an accent outline on `accent_soft`.
- **card:** a `raised` surface with an 18 px radius and a hairline border.
- **stat:** a small label over a bold value, used for EXIF numbers.
- **label:** a 10.5 px uppercase muted section header.

## Layout
- **Left sidebar (248 px):**
  - Library (All, Not in a shoot, Picks, Rejects, Duplicates, Suggested shoots)
  - Shoots, with their sections
  - Sprees, with progress
  - Collections
  - People & things
  - Sources, with online dots
- **Top bar:**
  - view title and count
  - search
  - sort pill
  - "Start spree"
  - a second row with filter chips, view actions (+ Section, Keep collection), zoom and Info
- **Centre:** the virtualized grid.
- **Right:** the inspector card (300 px).
- **Bottom:** the indexer status pill (with Pause and Retry), and device and memory info.
- **Full-screen overlays:** the viewer and spree mode.

## Keyboard

| Where | Keys |
|---|---|
| Grid | arrows (shift extends) · Space/Enter open · ⌘A · `/` or ⌘F search · Esc clears · `i` inspector · `-`/`+` zoom · Delete trash · ⌘N new shoot from selection |
| Grid and viewer | `0`–`5` rating · `P` pick · `X` reject · `U` unflag · `6` red · `7` yellow · `8` green · `9` blue |
| Viewer | ←/→ browse · `H` histogram · `I` EXIF line · Esc back |
| Spree | bucket keys (←/→/↑ or 1–9) · ↓ or `S` skip · ↑ previous (when no bucket uses ↑) · Backspace or ⌘Z undo · Esc saves and exits |

## Screens

| | |
|---|---|
| ![Viewer](screenshots/05-viewer.jpg) | ![Spree](screenshots/06-spree.jpg) |
| ![Suggested shoots](screenshots/04-suggestions.jpg) | ![Shoot with sections](screenshots/07-after-spree.jpg) |
