# Contributing to Brain

Contributions, bug reports, and ideas are welcome.

## Development setup

Make sure you have Node 18+, Rust stable, and the [Tauri v2 prerequisites](https://v2.tauri.app/start/prerequisites/) installed for your platform.

```sh
npm install
npm run tauri dev
```

## Before opening a pull request

Run the full check suite locally:

```sh
npm run build
npm run test:rust
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
```

Keep changes focused, minimal, and cross-platform where possible (Linux, macOS, Windows). Add Rust unit tests for backend logic in the corresponding module under `src-tauri/src/`.
