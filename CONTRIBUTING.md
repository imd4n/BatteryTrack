# Contributing to BatteryTrack

## Rust port

Run `cargo fmt --all -- --check`, `cargo test --locked`, and `cargo build --release --locked` locally. Keep platform-specific battery and tray integration in `src/battery.rs` and `src/tray.rs`. The graph, sampler, and CSV storage are shared across desktop targets.

When testing a change to the window, check charge display, time presets, pointer zoom, marker dragging, and behavior on a desktop without a battery. On a desktop with a system tray, verify that closing the window keeps sampling, launching again restores the graph, and **Exit** stops the process. See the [README](README.md) for the Wayland-only behavior and CSV paths.

Push a new version tag matching `Cargo.toml` to publish a release. GitHub Actions attaches the three platform archives and the Linux distribution packages once their builds and tests pass. The packaging workflows also upload artifacts on `rust-port` branch and pull request runs.

## Original Windows implementation

Thanks for helping out. This is a small WinForms app with no MVVM framework and no chart
library — the graph is painted by hand — so a few conventions matter.

## Development setup

- Windows 10/11, **.NET 8 SDK** (desktop/Windows targets).
- Clone and build:

  ```powershell
  dotnet build
  ```

- Run `bin\Debug\net8.0-windows\BatteryTrack.exe`. It stays in the tray; double-click the
  icon to open the graph.
- There is **no automated test project** yet. Verify changes manually with the checklist below.

## Architecture and invariants

| Area | Where | What to know |
| --- | --- | --- |
| Startup / single instance | `Program.cs` | A named mutex and event make a second launch signal the first process. `Control invoker` marshals background callbacks onto the UI thread — keep using `_invoker.BeginInvoke` for anything that touches UI/resources owned by the UI thread. |
| Tray | `Tray/TrayAppContext.cs` | Owns the `NotifyIcon` and `GraphForm`. Closing the form hides it; only **Exit** disposes everything. Keep tray icon disposal in `ExitApp`. |
| Sampling | `Collection/SamplerWorker.cs` | Reads every 30s. **Only persist when percent or AC/charging state changes** — this is deliberate, it prevents stair-stepped lines and a bloated CSV. The tray still updates on every read. |
| Storage | `Collection/SampleStore.cs` | All access is under `lock (_sync)`; always snapshot with `Snapshot()`/`Latest()` rather than exposing the list. CSV format is `Timestamp,Percent,TemperatureC,AcOnline,Charging`; header + 7-day retention. Any format change must update `TryParse`, `RewriteFileLocked` and the header string together, and consider migrating existing user files. |
| Temperature | `Collection/BatteryReader.cs`, `LhmTemperatureReader.cs` | WMI first, LibreHardwareMonitorLib (MPL-2.0) second. Missing temperature is normal; never fabricate a value. WMI calls can be slow/unavailable — failures are swallowed by design. |
| Graph | `UI/GraphView.cs` | Custom `Control`, `DoubleBuffer`. Coordinates: `LeftMargin`/`RightMargin`/`TopMargin`/`BottomMargin`; percent maps to `PercentY`, time to `TimeToX`/`XToTime`. `_viewStart`/`_viewEnd` define the visible window; `SetData`, `UpdateData`, `SetViewSpan` and the wheel handler all must keep `_overlay.Clamp(...)` consistent with that window. |
| Measurement | `UI/MeasureOverlay.cs` | Two draggable times, `MinWindowTicks` guard, `Compute()` returns rate and ETA. Nearest-sample lookups are by timestamp. |
| Toolbar / theme | `UI/GraphForm.cs`, `UI/RoundedButton.cs`, `UI/Theme.cs` | Preset buttons are also *indicators*: `ViewSpanChanged` from `GraphView` drives `IsActive` by comparing the actual span (1s tolerance). A wheel zoom to a custom span highlights nothing. Keep colours in `Theme.cs`. |
| Window chrome | `UI/DarkTitleBar.cs` | DWM immersive-dark attribute (20, fallback 19) applied on handle creation. |
| Icon | `Assets/app.ico` | Embedded resource **and** `ApplicationIcon`. Keep the resource name `BatteryTrack.Assets.app.ico` in sync if moved. |

## Common tasks

- **Add a time preset**: add an `AddSpanButton(toolbar, "label", TimeSpan...)` line in
  `GraphForm`. Highlighting is automatic via `ViewSpanChanged`.
- **Change minimum zoom span**: `MinViewSpanTicks` in `GraphView`. Zoom factor is `ZoomStep`.
- **Change a colour**: add/edit a `Color` in `Theme.cs`, never hard-code one in painting code.
- **Add a new recorded field**: extend `BatterySample`, both CSV read/write paths in
  `SampleStore`, and decide the change-only rule in `SamplerWorker` (a field that changes on
  every read should not force a write on every read).
- **Change graph margins**: update the constants at the top of `GraphView` and check that the
  bottom rows of marker labels (`DrawBottomPair` Y offsets) still fit inside `BottomMargin`.

## Code style

- C# 12 / .NET 8, nullable enabled, implicit usings on. Keep files scoped to one concern.
- WinForms event handlers as small private methods or expression-bodied lambdas, as in the
  existing code; no third-party UI or chart packages.
- Never swallow an exception without a reason — the sampler's catch is intentional (a failed
  sample must not kill the tray app). WMI catches are intentional for the same reason.
- Draw with `Theme.*` colours and `Shapes.RoundedRect` for rounded rectangles so the dark
  theme stays consistent.

## Manual test checklist

1. `dotnet build` produces no warnings.
2. Launch the app, open the graph, close it — it hides to the tray, and **Exit** really quits.
3. All four presets work and exactly one is highlighted; scroll the wheel and the highlight
   clears at a custom scale; scrolling back to a preset scale restores it.
4. Drag each marker and the shaded region; the readout times, rate and ETA update sensibly.
5. At 99% / close markers, labels stack, stay inside the plot, and never overlap the axis.
6. Plug/unplug: the line and header change from cyan to pink at the transition, with no gap.
7. Watch `samples.csv`: flat levels produce no new rows; state changes do.
8. Launch a second copy — it brings the existing window forward instead of starting a new one.

## Pull requests

Keep changes focused, mention which checklist items you ran, and call out any CSV format
change explicitly (it affects existing users). The app is Windows-only; do not add packages
without noting their licence — LibreHardwareMonitorLib is MPL-2.0.

## Note for AI agents

- Stop the running `BatteryTrack` process before `dotnet build`; its exe is locked while the
  tray app is alive and the build will otherwise fail with `MSB3021`.
- User data is at `%LOCALAPPDATA%\BatteryTrack\samples.csv` — never delete or rewrite it
  casually, and do not commit sample data.
- Because the app is single-instance, launching the exe again only signals the running copy;
  to test a new build you must fully exit the old one first.
- Verify UI changes by capturing the window with `PrintWindow` (the graph may not be the
  foreground window); do not rely on a full-screen capture.
