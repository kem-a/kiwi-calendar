#!/bin/sh
#
# Build AnyLinux AppImage for Kiwi Calendar using quick-sharun + sharun
#
# Produces a truly portable AppImage that works on any Linux distro,
# including old glibc, musl-based, and non-FHS systems.
#
# The script auto-detects whether it's running inside Arch Linux.
# If not, it will use podman to run itself inside a container.
#
# Usage:  ./scripts/make-anyimage.sh
# Output: ./build-anyimage/dist/KiwiCalendar-<version>-anylinux-<arch>.AppImage
#

set -eu

CONTAINER_IMAGE="ghcr.io/pkgforge-dev/archlinux:latest"

# ── Container bootstrap ─────────────────────────────────────────────
# If not running inside the Arch container, re-exec inside one.
_inside_arch() {
    [ -f /etc/arch-release ] 2>/dev/null
}

if ! _inside_arch; then
    if ! command -v podman >/dev/null 2>&1; then
        echo "Error: podman is required to build outside of Arch Linux."
        echo "Install it with your package manager, e.g.:"
        echo "  sudo dnf install podman   # Fedora"
        echo "  sudo apt install podman   # Debian/Ubuntu"
        exit 1
    fi

    # Check if image is available locally
    if ! podman image exists "$CONTAINER_IMAGE" 2>/dev/null; then
        printf "Arch container image not found locally.\n"
        printf "Pull %s? [Y/n] " "$CONTAINER_IMAGE"
        read -r answer </dev/tty || answer=""
        case "$answer" in
            [nN]*) echo "Aborted."; exit 1 ;;
        esac
        podman pull "$CONTAINER_IMAGE"
    fi

    # Throwaway container, removed after the build so nothing is left behind.
    echo "=== Building in a temporary Arch Linux container ==="
    exec podman run --rm \
        -v "$PWD":/src:Z \
        -w /src \
        "$CONTAINER_IMAGE" \
        sh scripts/make-anyimage.sh
fi

# ── From here on we are inside Arch Linux ────────────────────────────

ARCH=$(uname -m)
SHARUN_URL="https://raw.githubusercontent.com/pkgforge-dev/Anylinux-AppImages/refs/heads/main/useful-tools/quick-sharun.sh"
DEBLOATED_URL="https://raw.githubusercontent.com/pkgforge-dev/Anylinux-AppImages/refs/heads/main/useful-tools/get-debloated-pkgs.sh"

# ── Install build dependencies ──────────────────────────────────────
echo "Installing build dependencies..."
echo "---------------------------------------------------------------"
pacman -Syu --noconfirm \
    base-devel \
    rust \
    glib2 \
    gtk4 \
    libadwaita \
    evolution-data-server \
    libical \
    libgweather-4 \
    geoclue \
    libsoup3 \
    blueprint-compiler \
    gettext \
    desktop-file-utils \
    squashfs-tools \
    patchelf \
    wget \
    xorg-server-xvfb \
    zsync

# ── Install debloated packages ──────────────────────────────────────
echo "Installing debloated packages..."
echo "---------------------------------------------------------------"
if command -v get-debloated-pkgs >/dev/null 2>&1; then
    get-debloated-pkgs --add-common --prefer-nano
else
    wget --retry-connrefused --tries=30 "$DEBLOATED_URL" -O /tmp/get-debloated-pkgs.sh
    chmod +x /tmp/get-debloated-pkgs.sh
    /tmp/get-debloated-pkgs.sh --add-common --prefer-nano
fi

# The debloated gtk4 can lag behind the repo libadwaita (aarch64 gtk4-mini
# 4.22.5 vs libadwaita needing >= 4.23.1). Fall back to the repo gtk4 then.
if ! pkg-config --exists libadwaita-1; then
    echo "Debloated gtk4 too old for libadwaita, reinstalling repo gtk4..."
    pacman -S --noconfirm gtk4
fi

# ── Build and install kiwi-calendar ──────────────────────────────────
echo "Building kiwi-calendar..."
echo "---------------------------------------------------------------"
# A separate target dir keeps this build apart from the host's target/
rm -rf build-anyimage
export CARGO_TARGET_DIR="$PWD/build-anyimage/target"
make
make install PREFIX=/usr

# ── Get version ──────────────────────────────────────────────────────
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

# ── Configure AppImage ───────────────────────────────────────────────
export ARCH VERSION
export APPDIR=./build-anyimage/AppDir
export OUTPATH=./build-anyimage/dist
export OUTNAME="KiwiCalendar-${VERSION}-anylinux-${ARCH}.AppImage"
export UPINFO="gh-releases-zsync|kem-a|kiwi-calendar|latest|*anylinux*${ARCH}.AppImage.zsync"
export ICON=/usr/share/icons/hicolor/scalable/apps/io.github.kem_a.kiwicalendar.svg
export DESKTOP=/usr/share/applications/io.github.kem_a.kiwicalendar.desktop
export ANYLINUX_LIB=1
export USE_HOST_DRIVERS=1

# ── Download quick-sharun if not already available ───────────────────
if command -v quick-sharun >/dev/null 2>&1; then
    QS=quick-sharun
else
    wget --retry-connrefused --tries=30 "$SHARUN_URL" -O /tmp/quick-sharun
    chmod +x /tmp/quick-sharun
    QS=/tmp/quick-sharun
fi

# ── Bundle with quick-sharun ────────────────────────────────────────
echo "Bundling AppImage..."
echo "---------------------------------------------------------------"

# quick-sharun auto-detects GTK4, libadwaita, the EDS client libraries and
# their deps. Calendars still come from the host's evolution-data-server
# over D-Bus, so the host needs it installed.
"$QS" \
    /usr/bin/kiwi-calendar

# ── Restore locale files removed by quick-sharun debloating ─────────
# quick-sharun deletes .mo files that do not match a bundled binary name.
# Restore the app domain and the toolkit domains for the shipped languages.
echo "Restoring locale files..."

restore_locale_domain() {
    domain=$1
    while IFS= read -r lang; do
        case "$lang" in \#*|"") continue ;; esac
        src="/usr/share/locale/$lang/LC_MESSAGES/$domain.mo"
        dst="$APPDIR/share/locale/$lang/LC_MESSAGES"
        if [ -f "$src" ]; then
            mkdir -p "$dst"
            cp "$src" "$dst/"
        fi
    done < po/LINGUAS
}

for domain in kiwi-calendar gtk40 glib20 libadwaita evolution-data-server libgweather-4.0; do
    restore_locale_domain "$domain"
done

# ── Bundle AppStream metainfo ───────────────────────────────────────
# quick-sharun copies a share/ folder only when its name is a string in
# the binary, so it leaves the metainfo out.
install -Dm644 /usr/share/metainfo/io.github.kem_a.kiwicalendar.metainfo.xml \
    "$APPDIR/share/metainfo/io.github.kem_a.kiwicalendar.metainfo.xml"

# ── Bundle license files ────────────────────────────────────────────
# COPYING and the crate licenses; not named in the binary either.
mkdir -p "$APPDIR/share/licenses"
cp -r /usr/share/licenses/kiwi-calendar "$APPDIR/share/licenses/"

# ── Bundle the weather locations database ───────────────────────────
# Read by libgweather, not named in the binary, so quick-sharun skips it.
if [ -d /usr/share/libgweather-4 ]; then
    mkdir -p "$APPDIR/share"
    cp -r /usr/share/libgweather-4 "$APPDIR/share/"
fi

# ── Bundle third-party licenses ─────────────────────────────────────
# Last step before packing: it lists everything now in the AppDir and
# fails on a bundled binary that does not come from a package.
bash scripts/bundled-licenses.sh "$APPDIR" "$QS"

# ── Create AppImage ─────────────────────────────────────────────────
"$QS" --make-appimage

# ── Clean up intermediate artifacts ─────────────────────────────────
rm -rf "$APPDIR"
rm -f "$OUTPATH"/appinfo

echo ""
echo "=== AnyLinux AppImage created ==="
echo "Output: $OUTPATH/$OUTNAME"
