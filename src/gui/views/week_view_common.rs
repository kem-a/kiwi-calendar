// gcal-week-view-common.c
//
// Copyright 2022 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use gtk::graphene;
use gtk::prelude::*;

use crate::utils::utils::{gcal_aligned, GCAL_N_WEEKDAYS};

/// Draws the hour (and half-hour) lines of the week view.
pub fn gcal_week_view_common_snapshot_hour_lines(
    widget: &impl IsA<gtk::Widget>,
    snapshot: &gtk::Snapshot,
    orientation: gtk::Orientation,
    width: i32,
    height: i32,
) {
    let ltr = widget.direction() != gtk::TextDirection::Rtl;

    let manager = adw::StyleManager::default();
    let is_high_contrast = manager.is_high_contrast();

    let mut color = widget.color();
    color.set_alpha(if is_high_contrast { 0.65 } else { 0.15 });

    // C divides by a float
    let column_width = (width as f32 / GCAL_N_WEEKDAYS as f32) as f64;

    match orientation {
        gtk::Orientation::Horizontal => {
            for i in 0..GCAL_N_WEEKDAYS {
                let x = if ltr { column_width * i as f64 } else { width as f64 - column_width * i as f64 };

                snapshot.append_color(&color, &graphene::Rect::new(x as f32, 0.0, 1.0, height as f32));
            }
        }

        gtk::Orientation::Vertical => {
            // Main lines
            for i in 1..24 {
                let y = gcal_aligned((height as f64 / 24.0) * i as f64);
                snapshot.append_color(&color, &graphene::Rect::new(0.0, y as f32, width as f32, 1.0));
            }

            // In-between lines
            color.set_alpha(color.alpha() / 2.0);
            for i in 0..24 {
                let half_cell_height = (height as f64 / 24.0) / 2.0;
                snapshot.append_color(
                    &color,
                    &graphene::Rect::new(
                        0.0,
                        gcal_aligned((height as f64 / 24.0) * i as f64 + half_cell_height) as f32,
                        width as f32,
                        1.0,
                    ),
                );
            }
        }

        _ => {}
    }
}
