# Shoebox

A fast, friendly photo indexer and organiser for photographers, built with
[GPUI](https://crates.io/crates/gpui). It is designed to stay smooth on a weak
Windows laptop, and it also runs on macOS and Linux.

![Shoebox](docs/screenshots/02-selected.jpg)

- **Photos stay where they are**, on a camera card, a drive or a copied folder.
  Shoebox indexes them in the background; the UI never waits.
- **Fast:** a quick metadata pass, thumbhash placeholders, DCT-scaled JPEG
  decoding, and embedded previews for RAW files.
- **Organise:**
  - shoots, with sections inside them
  - people and things
  - collections
  - suggested shoots built from capture-time gaps
- **Cull:** ratings, pick and reject, colour labels, a histogram, and rich filters
  (EXIF ranges, camera and lens, colour, duplicates).
- **Sprees:** swipe through a set of photos and sort them into buckets. Stop
  whenever you like and continue later. The buckets become collections.

Planned: develop tools, compression and archiving, Google Drive upload with share
links, optional local AI search, and cloud sync. See
[docs/ROADMAP.md](docs/ROADMAP.md).

## Build

```sh
cargo run --release -p shoebox-app
```

Requirements:
- Rust (stable).
- On Windows: the MSVC toolchain.
- On Linux: the usual GPUI dependencies (Vulkan, xkbcommon, wayland/x11 dev
  headers); see the CI workflow.

**Portable mode:** put an empty `shoebox.portable` file next to the executable,
and the catalog is kept beside it.

Docs:
- [Roadmap](docs/ROADMAP.md)
- [Architecture](docs/ARCHITECTURE.md)
- [Design](docs/DESIGN.md)
- [Decisions](docs/DECISIONS.md)
