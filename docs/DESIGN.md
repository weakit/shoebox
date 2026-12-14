# Design

Shoebox adapts [Restate's public Web UI dark theme](https://github.com/restatedev/restate-web-ui/blob/main/libs/util/styles/src/theme.css)
to a native photo browser. Blue-slate surfaces, quiet borders and bright blue
selection replace the original near-black and violet treatment. The tokens live in
[`crates/shoebox-app/src/theme.rs`](../crates/shoebox-app/src/theme.rs).

The surface values are sRGB conversions of Restate's dark OKLCH palette. The
toolbar uses opaque fills and simple shadows instead of backdrop blur. Inter 4.1
is bundled under the SIL Open Font License; see `crates/shoebox-app/assets/fonts/Inter-LICENSE.txt`.

## Tokens

| Token | Value | Use |
|---|---|---|
| `sunken` / `canvas` | `#111620` / `#161c26` | sidebar, photo stage and window |
| `overlay` / `subtle` | `#1c222c` / `#222833` | popovers and toolbars |
| `surface` / `raised` | `#292f3a` / `#3b414d` | cards and secondary buttons |
| `border` | white 5.5% | hairlines |
| `text` / `text2` / `muted` | `#eef0f4` / `#d7d9dd` / `#a0a1a5` | text hierarchy |
| `accent` / `accent_vivid` | `#155dfc` / `#2b7fff` | primary buttons and selection |

Radii are 6, 8, 12 and 16 px; full pills are reserved for compact badges and status indicators.

## Components
- **Button:** rounded rectangle; primary uses a blue gradient, secondary uses raised slate.
- **Chip:** compact filter, tag or toggle control with a blue tint when active.
- **Card and section:** rounded surface cards with hairline borders; inspector sections nest the card under a labeled shell.
- **stat:** a small label over a bold value, used for EXIF numbers.
- **label:** a 10.5 px uppercase muted section header.

## Layout
- **Window chrome:** a Shoebox-drawn title bar on macOS and Windows. macOS
  keeps its native traffic lights and system double-click preference; Windows
  uses native hit targets for dragging, minimizing, maximizing and closing.
  Linux keeps system decorations. Viewer and spree overlays begin below the bar.
- **Left sidebar (256 px):**
  - Dock shortcuts for Desktop, All Photos, and adding a source
  - Library (Not in a collection, Duplicates)
  - Active sprees, with progress, and a separate Spree archive entry
  - Collections
  - People & things
  - Files, with source availability dots
  - A pinned device card with connection status and a scalloped accent.
- **Top bar:**
  - view title and count
  - search
  - sort pill
  - "Start spree"
  - a second row with filter chips, view actions (+ Section, Keep collection), zoom and Info
- **Centre:** Desktop displays folder and collection tiles. Files opens a
  folder's immediate subfolders and photo gallery. Galleries offer justified
  rows and staggered columns, both rendering only the photos near the viewport.
- **Folder browsing:** Single-click selects; double-click or Enter opens.
  The address bar links to ancestors. Back and Forward work from the toolbar,
  Alt+Left/Right, and horizontal scrolling. Right-click a folder to add it
  recursively to a collection without changing files.
- **Desktop:** Right-click empty space for Refresh, wallpaper, sort order, and
  icon size. Drag over empty space to select folders; drag selected folders to
  rearrange them for the current session. This never moves originals.
  A collection with just one folder link gets a photo-stack shortcut that
  opens the collection. Right-click it and choose Explore as folder to browse
  its original files.
- **Inspector:** In Browse, shows folder or collection details, linked sources,
  capture dates and format counts when known. After about 650 ms of hovering a
  tile, the gallery pane opens a large temporary preview while the inspector
  shows that photo's histogram and metadata. Move the pointer or press Esc to
  dismiss it, or click to open the full viewer. The full viewer keeps the same
  photo details in the inspector; leaving either preview restores the folder
  or collection details.
- **Right:** the inspector card (308 px).
- **Bottom:** the indexer status pill (with Pause and Retry), and device and memory info.
- **Full-screen overlays:** the viewer and spree mode.

## Brand and motion

The Shoebox mark is a stack of mint and peach prints in a pink box. It uses
native GPUI shapes in the sidebar and first-run card; no emoji font or image
asset is required. The welcome mark lands with a small overshoot. Spree
feedback bounces once per decision or undo. Neither animation loops, and
photo tiles stay still while scrolling.

## Keyboard

| Where | Keys |
|---|---|
| Grid | arrows (shift extends) · Space/Enter open · ⌘A · `/` or ⌘F search · Esc clears · `i` inspector · `-`/`+` zoom · Delete trash · ⌘N new collection from selection |
| Desktop | arrows move focus · Shift+arrows extend selection · Cmd/Ctrl+A select all folders · Enter open · Esc clear · F5 refresh · Shift+F10 context menu |
| Grid and viewer | `0`–`5` rating · `6` red · `7` yellow · `8` green · `9` blue |
| Viewer | ←/→ browse · Histogram in the inspector · `I` EXIF line · Esc back |
| Spree | F2 rename in place · ←/→ sort · ↓ or `S` skip · ↑ previous · Backspace or ⌘Z undo · Esc saves and exits |

## Earlier screenshots

These screenshots show the original theme. Run the snapshot walkthrough in
`CLAUDE.md` to capture the current design.

| | |
|---|---|
| ![Viewer](screenshots/05-viewer.jpg) | ![Spree](screenshots/06-spree.jpg) |
