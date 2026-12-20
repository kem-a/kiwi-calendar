# Kiwi Calendar

Manage your schedule.

## Origin and license

Kiwi Calendar is a modified version of GNOME Calendar, changed on 2026-12-19.
The changes include a new name and application ID, the removal of the GNOME Shell
search provider and the removal of GNOME and GitLab project files. On 2026-12-20
the code was ported from C to Rust (see [rust/PORTING.md](rust/PORTING.md)).

Kiwi Calendar is free software under the GNU General Public License, version 3
or later. See [COPYING](COPYING). The copyright notices of the original
authors are kept in the source files.

## Building

Requires Rust (cargo), Meson, blueprint-compiler and the development files of
GTK 4 (4.22 or later), libadwaita (1.8 or later), Evolution Data Server,
libical-glib, libgweather 4, geoclue and libsoup 3.

```sh
meson setup build
meson compile -C build
meson install -C build
```

## Links

- Source and issues: https://github.com/kem-a/kiwicalendar
