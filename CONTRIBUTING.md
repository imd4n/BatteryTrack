# Contributing to BatteryTrack

## Rust port

Run `cargo fmt --all -- --check`, `cargo test --locked`, and `cargo build --release --locked` locally. Keep platform-specific battery and tray integration in `src/battery.rs` and `src/tray.rs`. The graph, sampler, and CSV storage are shared across desktop targets.

When testing a change to the window, check charge display, time presets, pointer zoom, marker dragging, and behavior on a desktop without a battery. On a desktop with a system tray, verify that closing the window keeps sampling, launching again restores the graph, and **Exit** stops the process. See the [README](README.md) for the Wayland-only behavior and CSV paths.

Push a new version tag matching `Cargo.toml` to publish a release. GitHub Actions attaches the three platform archives and the Linux distribution packages once their builds and tests pass. The workflow also uploads package artifacts on pushes and pull requests to `main`.

## Original .NET implementation

The previous WinForms implementation is frozen on the [`dotnet-deprecated` branch](https://github.com/imd4n/BatteryTrack/tree/dotnet-deprecated). Its build instructions and internal rules are documented there, in that branch's `CONTRIBUTING.md`.
