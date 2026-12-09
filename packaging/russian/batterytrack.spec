%global debug_package %{nil}
%global _build_id_links none

Name:           batterytrack
Version:        %{batterytrack_version}
Release:        %{batterytrack_release}
Summary:        Desktop tray app for battery history
License:        LicenseRef-Unknown
Group:          System/Configuration/Hardware
URL:            https://github.com/imd4n/BatteryTrack
ExclusiveArch:  x86_64
Source0:        batterytrack
Source1:        io.github.imd4n.BatteryTrack.desktop
Source2:        io.github.imd4n.BatteryTrack.png

# The windowing backend loads these libraries at run time.
Requires:       libEGL.so.1()(64bit)
Requires:       libGL.so.1()(64bit)
Requires:       libX11.so.6()(64bit)
Requires:       libX11-xcb.so.1()(64bit)
Requires:       libXcursor.so.1()(64bit)
Requires:       libXi.so.6()(64bit)
Requires:       libXrandr.so.2()(64bit)
Requires:       libwayland-client.so.0()(64bit)
Requires:       libwayland-cursor.so.0()(64bit)
Requires:       libwayland-egl.so.1()(64bit)
Requires:       libxkbcommon.so.0()(64bit)
Requires:       libxkbcommon-x11.so.0()(64bit)

%description
BatteryTrack records battery charge, power state and temperature and displays
the history in an interactive desktop graph.

%install
install -Dm755 %{SOURCE0} %{buildroot}%{_bindir}/batterytrack
install -Dm644 %{SOURCE1} %{buildroot}%{_datadir}/applications/io.github.imd4n.BatteryTrack.desktop
install -Dm644 %{SOURCE2} %{buildroot}%{_datadir}/icons/hicolor/256x256/apps/io.github.imd4n.BatteryTrack.png

%files
%{_bindir}/batterytrack
%{_datadir}/applications/io.github.imd4n.BatteryTrack.desktop
%{_datadir}/icons/hicolor/256x256/apps/io.github.imd4n.BatteryTrack.png
