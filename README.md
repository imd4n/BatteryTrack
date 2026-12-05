# BatteryTrack

A small Windows tray app that records battery level, charging state and (when the hardware
exposes it) temperature — then shows it as a chart you can zoom and measure.

![Battery graph with measurement markers](docs/graph-example.png)

## Features

- **Live tray icon** showing charge level in colour, with the current state and temperature
  on hover. Double-click it (or use **Open graph**) to show the chart.
- **Chart** with battery % on the left axis and temperature on the right (the right axis is
  hidden entirely when no temperature data is available).
  - **Blue/cyan line** = running on battery. **Pink line** = connected to power.
  - Gaps longer than 5 minutes (e.g. after sleep) are drawn as breaks in the line.
- **Time-window presets**: 4 hours, 12 hours, 24 hours, 7 days. The highlighted button shows
  the current scale; scrolling the mouse wheel zooms around the cursor and clears the preset
  highlight when the scale no longer matches.
- **Measurement markers**: drag either vertical line, or the shaded area between them, to
  select a period. The readout shows both exact times and percentages, the rate in %/h and
  the estimated time to empty/full.
- **Single instance**: launching again brings the existing graph to the front.
- Closes back to the tray; **Exit** in the tray menu quits for real, with an optional
  **Start with Windows** entry.

## Build & run

Requires the .NET 8 SDK (running the app only needs the .NET 8 Desktop runtime). Windows only.

```powershell
cd BatteryTrack
dotnet build -c Release
.\bin\Release\net8.0-windows\BatteryTrack.exe
```

> If the app is already running, stop it from the tray menu (or `Stop-Process -Name BatteryTrack`)
> before rebuilding — the running process locks `BatteryTrack.exe`.

There is no installer yet; the Release build output folder is self-contained apart from the
.NET runtime.

## Data & storage

Samples are read every **30 seconds** from `GetSystemPowerStatus` (percentage, AC online,
charging) plus temperature. To keep the graph clean and the file small, a reading is only
**written when the percentage or the power state changes**. A flat 99% for an hour is
therefore one line, not 120 identical ones.

Records live in `%LOCALAPPDATA%\BatteryTrack\samples.csv`, kept for the last **7 days**:

```csv
Timestamp,Percent,TemperatureC,AcOnline,Charging
2026-11-25T14:03:42.1234567+03:00,78,42.1,0,0
```

`Timestamp` is ISO-8601 (`O` round-trip format), temperature may be empty, and the last two
columns are `1`/`0`. The file has a header row and is rewritten on startup and at least once
a day to prune old samples. Changing this format requires updating both `TryParse` and
`RewriteFileLocked` in `Collection/SampleStore.cs`, and old files may need a migration path.

## Temperature

Windows has no public battery-temperature API. The app tries two sources in order:

1. WMI (`root\WMI` `BatteryTemperature`, `BatteryStatus`, `Win32_Battery`) via `System.Management`.
2. **LibreHardwareMonitorLib** (MPL-2.0), which reads the ACPI battery device directly via
   `IOCTL_BATTERY_QUERY_INFORMATION` (`Collection/LhmTemperatureReader.cs`).

If neither reports a temperature, the right axis and temperature line are hidden rather than
showing fake data. On the ASUS X1605ZA used for development neither source reports a value —
the hardware simply does not expose it; the fallback works on laptops that do.

## Project layout

| Path | Responsibility |
| --- | --- |
| `Program.cs` | Entry point, DPI mode, single-instance mutex, wiring, hidden invoker control. |
| `Tray/TrayAppContext.cs` | Tray icon, menu, startup registration, opening/closing the graph. |
| `Collection/BatteryReader.cs` | Reads power state from Win32 and temperature from WMI/LHM. |
| `Collection/LhmTemperatureReader.cs` | ACPI battery temperature fallback. |
| `Collection/SamplerWorker.cs` | 30-second timer and change-only persistence rule. |
| `Collection/SampleStore.cs` | Thread-safe in-memory samples + CSV read/write/prune. |
| `UI/GraphForm.cs` | Window, header/readout labels, preset buttons, refresh timer. |
| `UI/GraphView.cs` | GDI+ chart: grid, series, selection markers, mouse interaction, zoom. |
| `UI/MeasureOverlay.cs` | Selection state, drag hit-testing and rate/ETA calculation. |
| `UI/Theme.cs`, `UI/Shapes.cs`, `UI/RoundedButton.cs`, `UI/DarkTitleBar.cs` | Colours, rounded geometry, custom button, dark caption. |
| `Assets/app.ico` | Embedded application icon (also the executable icon). |

See [CONTRIBUTING.md](CONTRIBUTING.md) before making changes.

## Notes

- Battery percentage comes from `GetSystemPowerStatus`; WMI is only a fallback when Windows
  reports no percentage.
- The chart is custom-painted with GDI+ (`Control` + `DoubleBuffer`), not a chart library.
- Per-monitor DPI v2 is enabled; UI code intentionally uses pixel coordinates rather than
  automatic scaling (`AutoScaleMode.None`).
