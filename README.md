# Kiwi Calendar

Manage your schedule.

## Requirements

Kiwi Calendar needs [Evolution Data Server](https://gitlab.gnome.org/GNOME/evolution-data-server)
(EDS) on the system. EDS stores the calendars and syncs the online ones. GNOME desktops normally
include it. On other desktops, install the `evolution-data-server` package of your distribution.
On immutable systems it has to be part of the system image or added to it.

Without EDS the app starts and shows a notice, but it has no calendars and cannot save events.

This applies to the AppImage too: it contains only the EDS client libraries. The host has to provide
the D-Bus services `org.gnome.evolution.dataserver.Sources5` and
`org.gnome.evolution.dataserver.Calendar8`.

## Origin and license

Kiwi Calendar is a fork of [GNOME Calendar](https://gitlab.gnome.org/GNOME/gnome-calendar),
changed on 2026-12-19. The changes include a new name and application ID, the removal of the
GNOME Shell search provider and the removal of GNOME and GitLab project files. On 2026-12-20
the code was ported from C to Rust.

Kiwi Calendar is free software under the GNU General Public License, version 3
or later. See [COPYING](COPYING). The copyright notices of the original
authors are kept in the source files. The icons come from GNOME Calendar; see
[data/icons/ICONS-NOTICE.txt](data/icons/ICONS-NOTICE.txt) for their authors and license.

## Building

Requires Rust (cargo), blueprint-compiler, gettext and the development files of
GTK 4 (4.22 or later), libadwaita (1.8 or later), Evolution Data Server,
libical-glib, libgweather 4, geoclue and libsoup 3.

```sh
make                    # cargo build --release, translations and data files
sudo make install       # PREFIX defaults to /usr/local
make check              # test suite
```

`cargo run` starts the app from the build tree.

### AppImage

```sh
scripts/make-anyimage.sh
```

This builds a portable AppImage inside an Arch Linux container, so all you need is podman. The result ends up in `build-anyimage/dist/`. It still needs EDS on the host, see [Requirements](#requirements). The AppImage uses [a fork of uruntime](https://github.com/kem-a/uruntime) with a suspend guard: the app is frozen ahead of its FUSE mount, so it cannot block a system suspend. The uruntime release is pinned in the script by tag and SHA-256.
