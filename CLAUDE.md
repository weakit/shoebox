# Shoebox: notes for agents

Shoebox is a GPUI photo indexer and organiser. Start with:
- [docs/ROADMAP.md](docs/ROADMAP.md) for what is done and what is next.
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for how it is built.

## Rules
- **Track progress in the repo.** Tick `docs/ROADMAP.md` in the same commit as the work.
  Log any non-obvious choice in `docs/DECISIONS.md`.
- **Commit as you go**, in small, working steps.
- Keep `shoebox-core` and `shoebox-index` free of UI code. Put logic there, with tests.
- **The UI thread never does I/O heavier than a single-row SQLite write.** Decoding,
  queries over many rows and file operations go to `cx.background_executor()` or the indexer.

## Toolchain
Rust comes from Homebrew's keg-only `rustup`. Its PATH entry is in `~/.zprofile` and
`~/.profile`. Non-login shells may still need:

```sh
export PATH=/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH
```

## Commands
```sh
cargo test --workspace                                   # 33 tests: core, index, app
cargo run --release -p shoebox-app                       # run the app
cargo run --release -p shoebox-app -- --data-dir /tmp/sb --add-source <folder>
cargo run --release -p shoebox-index --example gen_fixtures -- <out> 400 3000   # test photos with EXIF
./target/release/shoebox --bench-index <folder> [--workers 1]                   # throughput per phase
cargo build --release -p shoebox-app --features snapshots
SHOEBOX_DEMO=<out> ./target/release/shoebox --data-dir /tmp/sb --add-source <folder>   # PNG snapshots of each screen
```

Environment knobs:
- `SHOEBOX_WORKERS`: number of indexer threads.
- `SHOEBOX_THUMB_MB`: GPU thumbnail cache budget.
- `RUST_LOG`: log level.

## GPUI 0.3 gotchas
- Use `gpui_platform::application()`. `Application::new()` does not exist.
- `open_window` returns a Task, so call `.detach_and_log_err(cx)` on it.
- gpui exports names that clash with ours (`View`, `Menu`). Import ours explicitly:
  `use crate::app::{Menu, View};`.
- Children of a scrolling flex column shrink. Put `.flex_none()` on fixed-height children.
- Release evicted `RenderImage`s with `cx.drop_image(img, Some(window))`.
