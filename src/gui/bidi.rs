// GDK - The GIMP Drawing Kit
// Copyright (C) 1995-1997 Peter Mattis, Spencer Kimball and Josh MacDonald
//
// This library is free software; you can redistribute it and/or
// modify it under the terms of the GNU Lesser General Public
// License as published by the Free Software Foundation; either
// version 2 of the License, or (at your option) any later version.
//
// This library is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
// Lesser General Public License for more details.
//
// You should have received a copy of the GNU Lesser General Public
// License along with this library. If not, see <http://www.gnu.org/licenses/>.
//
//
// Modified by the GTK+ Team and others 1997-2000.  See the AUTHORS
// file for a list of people on the GTK+ Team.  See the ChangeLog
// files for a list of changes.  These files are distributed with
// GTK+ at ftp://ftp.gtk.org/pub/gtk/..
//
// Bits taken from GTK 4.0.2 and tweaked to be used by libadwaita.
// Copied from libadwaita 1.8 and adapted for use in gnome-calendar.

use gtk::pango;
use unicode_bidi::BidiClass;

/// fribidi's strong types: L, R, AL and the LRE/RLE/LRO/RLO embeddings and overrides.
fn gcal_unichar_direction(ch: char) -> pango::Direction {
    match unicode_bidi::bidi_class(ch) {
        BidiClass::L | BidiClass::LRE | BidiClass::LRO => pango::Direction::Ltr,
        BidiClass::R | BidiClass::AL | BidiClass::RLE | BidiClass::RLO => pango::Direction::Rtl,
        _ => pango::Direction::Neutral,
    }
}

/// Base direction of `text` from its first strong character (`gcal_find_base_dir`).
/// The C `length` argument is the slice length here.
pub fn gcal_find_base_dir(text: &str) -> pango::Direction {
    let mut dir = pango::Direction::Neutral;

    // C stops at an embedded NUL.
    for wc in text.chars().take_while(|&c| c != '\0') {
        dir = gcal_unichar_direction(wc);

        if dir != pango::Direction::Neutral {
            break;
        }
    }

    dir
}
