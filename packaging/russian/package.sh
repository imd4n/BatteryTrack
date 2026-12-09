#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C
export DEBIAN_FRONTEND=noninteractive

mode=$1
distribution=$2
app_id=io.github.imd4n.BatteryTrack

alt_apt() {
    apt-get -o Dir::Etc::SourceParts=- -o Acquire::Retries=2 \
        -o Acquire::https::CaInfo=/etc/ssl/certs/ca-certificates.crt "$@"
}

update_alt_repositories() {
    # The x86_64 build has no dependencies on the multilib repository.
    printf 'rpm [p11] https://mirror.yandex.ru/altlinux p11/branch/%s classic\n' \
        x86_64 noarch > /etc/apt/sources.list
    alt_apt update
}

build_deb() {
    local work=$1 version=$2
    local root="$work/deb"
    install -Dm755 /input/batterytrack "$root/usr/bin/batterytrack"
    install -Dm644 "/source/packaging/$app_id.desktop" "$root/usr/share/applications/$app_id.desktop"
    install -Dm644 "/source/packaging/$app_id.png" "$root/usr/share/icons/hicolor/256x256/apps/$app_id.png"
    install -d "$root/DEBIAN"
    cat > "$root/DEBIAN/control" <<CONTROL
Package: batterytrack
Version: $version-1+astra18
Section: utils
Priority: optional
Architecture: amd64
Maintainer: BatteryTrack contributors <noreply@github.com>
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: libc6 (>= 2.36), libgcc-s1, libegl1, libgl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxrandr2, libwayland-client0, libwayland-cursor0, libwayland-egl1, libxkbcommon0, libxkbcommon-x11-0
Homepage: https://github.com/imd4n/BatteryTrack
Description: desktop tray app for battery history
 BatteryTrack records battery charge, power state and temperature.
 It displays this history in an interactive desktop graph.
CONTROL
    dpkg-deb --root-owner-group --build "$root" "/packages/batterytrack_${version}-1+astra18_amd64.deb"
}

build_rpm() {
    local work=$1 version=$2 release=$3
    local package="batterytrack-$version-$release.x86_64.rpm"
    install -d "$work/RPMS"
    install -Dm755 /input/batterytrack "$work/SOURCES/batterytrack"
    install -Dm644 "/source/packaging/$app_id.desktop" "$work/SOURCES/$app_id.desktop"
    install -Dm644 "/source/packaging/$app_id.png" "$work/SOURCES/$app_id.png"
    local command=(rpmbuild -bb --target x86_64 \
        --define "_topdir $work" \
        --define "_rpmdir $work/RPMS" \
        --define "_rpmfilename %{NAME}-%{VERSION}-%{RELEASE}.%{ARCH}.rpm" \
        --define "batterytrack_version $version" \
        --define "batterytrack_release $release" \
        /source/packaging/russian/batterytrack.spec)
    if [[ $distribution == alt-p11 ]]; then
        chown -R nobody "$work"
        runuser -u nobody -- "${command[@]}"
    else
        "${command[@]}"
    fi
    install -m 644 "$work/RPMS/$package" "/packages/$package"
}

verify_installed() {
    test -x /usr/bin/batterytrack
    test -s "/usr/share/applications/$app_id.desktop"
    test -s "/usr/share/icons/hicolor/256x256/apps/$app_id.png"

    # Trace library resolution and relocations with the loader itself. Minimal
    # containers can have the loader without its ldd wrapper.
    local dependencies
    if ! dependencies=$(LD_TRACE_LOADED_OBJECTS=1 LD_WARN=yes LD_BIND_NOW=yes \
        /lib64/ld-linux-x86-64.so.2 /usr/bin/batterytrack 2>&1); then
        printf '%s\n' "$dependencies" >&2
        return 1
    fi
    printf '%s\n' "$dependencies"
    if [[ $dependencies == *'not found'* || $dependencies == *'undefined symbol'* ]]; then
        return 1
    fi
}

case "$mode" in
    build)
        version=$(sed -n '/^\[package\]$/,/^\[/s/^version = "\([^"]*\)"$/\1/p' /source/Cargo.toml)
        if ! [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+([+-][0-9A-Za-z.+-]+)?$ ]]; then
            printf 'Invalid BatteryTrack version: %s\n' "$version" >&2
            exit 1
        fi
        # Use the package managers' pre-release ordering for Cargo prereleases.
        version=${version/-/\~}
        version=${version//-/.}
        work=$(mktemp -d)
        trap 'rm -rf "$work"' EXIT
        case "$distribution" in
            astra18)
                build_deb "$work" "$version"
                ;;
            alt-p11)
                update_alt_repositories
                alt_apt install -y rpm-build util-linux
                build_rpm "$work" "$version" 1.altp11
                ;;
            redos8)
                dnf install -y rpm-build
                build_rpm "$work" "$version" 1.redos8
                ;;
            *)
                printf 'Unknown distribution: %s\n' "$distribution" >&2
                exit 1
                ;;
        esac
        ;;
    verify)
        case "$distribution" in
            astra18)
                apt-get update
                apt-get install -y --no-install-recommends /packages/batterytrack_*_amd64.deb
                ;;
            alt-p11)
                update_alt_repositories
                alt_apt install -y /packages/batterytrack-*.altp11.x86_64.rpm
                ;;
            redos8)
                dnf install -y /packages/batterytrack-*.redos8.x86_64.rpm
                ;;
            *)
                printf 'Unknown distribution: %s\n' "$distribution" >&2
                exit 1
                ;;
        esac
        verify_installed
        ;;
    *)
        printf 'Unknown packaging mode: %s\n' "$mode" >&2
        exit 1
        ;;
esac
