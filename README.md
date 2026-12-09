# BatteryTrack

BatteryTrack records battery level, power state, and temperature (when available) and plots them in a desktop window. The Rust port runs on Windows, Linux, and macOS.

[GitHub Releases](https://github.com/imd4n/BatteryTrack/releases) provides tagged builds for Windows x64, Linux x64, and macOS Apple Silicon.

![Battery graph in the original Windows app](docs/graph-example.png)

## Linux packages

The [Arch Linux workflow](https://github.com/imd4n/BatteryTrack/actions/workflows/package-arch.yml) and the [Russian Linux distributions workflow](https://github.com/imd4n/BatteryTrack/actions/workflows/package-russian-linux.yml) build x86_64 packages on pushes and pull requests to `rust-port`. Download the package from the run's **Artifacts** section, or get it from the assets of a version release. Each package installs a BatteryTrack entry in the desktop application menu.

| Distribution | File | Install a downloaded package |
| --- | --- | --- |
| Arch Linux | `batterytrack-…-x86_64.pkg.tar.zst` | `sudo pacman -U ./batterytrack-*.pkg.tar.zst` |
| Astra Linux SE 1.8 | `batterytrack_…+astra18_amd64.deb` | `sudo apt install ./batterytrack_*+astra18_amd64.deb` |
| ALT Linux p11 | `batterytrack-….altp11.x86_64.rpm` | `sudo apt-get install ./batterytrack-*.altp11.x86_64.rpm` |
| RED OS 8 | `batterytrack-….redos8.x86_64.rpm` | `sudo dnf install ./batterytrack-*.redos8.x86_64.rpm` |

## Build and run

Install stable Rust and run these commands from the repository root.

```sh
cargo build --release --locked
cargo test --locked
```

Open `target/release/batterytrack` on Linux or macOS and `target\release\batterytrack.exe` on Windows. For Windows builds, install the Visual Studio C++ Build Tools and Windows SDK. On Ubuntu, install the OpenGL and windowing build dependencies with the following command.

```sh
sudo apt install build-essential pkg-config libgl1-mesa-dev libwayland-dev libxkbcommon-dev
```

## Using BatteryTrack

- Select **4 hours**, **12 hours**, **24 hours**, or **7 days**, or zoom around the pointer with the scroll wheel. The graph opens on the last 24 hours of available history. A preset uses the available history when it is shorter than the selected period.
- Drag either green marker or the shaded area between them. The markers show charge, time, and date. The header shows the rate and estimated time to empty or full.
- Cyan denotes battery power and pink denotes external power. The temperature axis appears when readings are available. The graph breaks lines between samples more than five minutes apart.
- With a system tray that supports hiding the window, BatteryTrack starts in the tray and keeps sampling after you close the graph. Choose **Open graph** in the tray or launch BatteryTrack again to show it. Start with `--open` to show the graph on the first launch. Choose **Exit** to stop sampling.
- **Start at login** (**Start with Windows** on Windows) is available in the tray and in the menu you open by right-clicking the header. Keep the executable at the same path after enabling it.

On Linux, the tray uses StatusNotifierItem. The app uses X11 or XWayland when available to support hiding and reopening the window from the tray. On a Wayland-only session or when the desktop has no tray, keep the window open or minimized to continue recording.

## Battery history

BatteryTrack reads the system battery every 30 seconds. It saves a row when the charge percentage, external power, or charging state changes. The live display updates on each reading. Devices without a battery show an unavailable state.

The app keeps seven days of samples. The CSV schema is compatible with the original Windows app.

| Platform | History file |
| --- | --- |
| Windows | `%LOCALAPPDATA%\BatteryTrack\samples.csv` |
| Linux | `$XDG_DATA_HOME/BatteryTrack/samples.csv` or `~/.local/share/BatteryTrack/samples.csv` |
| macOS | `~/Library/Application Support/BatteryTrack/samples.csv` |

```csv
Timestamp,Percent,TemperatureC,AcOnline,Charging
2026-11-25T14:03:42.1234567+03:00,78,42.1,0,0
```

Battery temperature depends on the hardware and operating system. Missing temperatures are stored as an empty CSV field.

## Project layout

| Path | Responsibility |
| --- | --- |
| `src/main.rs`, `src/tray.rs` | Desktop window, tray, single instance, and start at login |
| `src/battery.rs`, `src/sampler.rs` | Battery readers and background sampler |
| `src/graph.rs`, `src/measure.rs` | Interactive chart and measurement calculations |
| `src/model.rs`, `src/store.rs` | Sample data, CSV compatibility, and retention |
| `BatteryTrack.csproj`, `Collection/`, `Tray/`, `UI/` | Original Windows implementation |

See [CONTRIBUTING.md](CONTRIBUTING.md) for development and verification.
