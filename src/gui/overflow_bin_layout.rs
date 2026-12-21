// gcal-overflow-bin-layout.c
//
// Copyright (C) 2022 Purism SPC
//
// gnome-calendar is free software: you can redistribute it and/or modify it
// under the terms of the GNU General Public License as published by the
// Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// gnome-calendar is distributed in the hope that it will be useful, but
// WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.
// See the GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License along
// with this program.  If not, see <http://www.gnu.org/licenses/>.
//
// SPDX-License-Identifier: GPL-3.0-or-later
//
//
// GcalOverflowBinLayout:
//
// `GcalOverflowBinLayout` is a `GtkLayoutManager` subclass useful for create "bins" of
// widgets.
//
// `GcalOverflowBinLayout` will stack each child of a widget on top of each other,
// using the [property@Gtk.Widget:hexpand], [property@Gtk.Widget:vexpand],
// [property@Gtk.Widget:halign], and [property@Gtk.Widget:valign] properties
// of each child to determine where they should be positioned.

use std::cell::Cell;

use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod imp {
    use super::*;

    pub struct GcalOverflowBinLayout {
        pub(super) request_mode: Cell<gtk::SizeRequestMode>,
    }

    impl Default for GcalOverflowBinLayout {
        fn default() -> Self {
            Self {
                request_mode: Cell::new(gtk::SizeRequestMode::ConstantSize),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalOverflowBinLayout {
        const NAME: &'static str = "GcalOverflowBinLayout";
        type Type = super::GcalOverflowBinLayout;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for GcalOverflowBinLayout {}

    impl LayoutManagerImpl for GcalOverflowBinLayout {
        fn measure(
            &self,
            widget: &gtk::Widget,
            orientation: gtk::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let mut minimum = 0;
            let mut natural = 0;

            let clamp = match widget.request_mode() {
                gtk::SizeRequestMode::HeightForWidth => orientation == gtk::Orientation::Vertical,
                gtk::SizeRequestMode::WidthForHeight => orientation == gtk::Orientation::Horizontal,
                _ => true,
            };

            let mut child = widget.first_child();
            while let Some(c) = child {
                child = c.next_sibling();

                if !c.should_layout() {
                    continue;
                }

                let (child_min, child_nat);

                if clamp || for_size == -1 {
                    (child_min, child_nat, _, _) = c.measure(orientation, for_size);
                } else {
                    let opposite_orientation = match orientation {
                        gtk::Orientation::Horizontal => gtk::Orientation::Vertical,
                        _ => gtk::Orientation::Horizontal,
                    };

                    // We'll be clamping the child's size in the opposite
                    // orientation. The for_size value describes our size along
                    // that opposite orientation, but the child's size could be
                    // larger if we are to clamp it.
                    //
                    // As such:
                    // - measure the child's *overall* mininmum size, since its
                    //   size along the opposite orientation can be arbitrary
                    //   (we'd clamp it if it was larger than for_size);
                    // - try to measure the child's natural size at for_size, but
                    //   not any less than its minimum opposite size.
                    //
                    // When for_size = -1, we take the other branch and just
                    // measure the child' overall minimum and natural sizes
                    // directly.

                    let (child_min_opposite, _, _, _) = c.measure(opposite_orientation, -1);
                    (child_min, _, _, _) = c.measure(orientation, -1);
                    (_, child_nat, _, _) = c.measure(orientation, for_size.max(child_min_opposite));
                }

                minimum = minimum.max(child_min);
                natural = natural.max(child_nat);
            }

            if clamp {
                minimum = 0;
            }

            (minimum, natural, -1, -1)
        }

        fn allocate(&self, widget: &gtk::Widget, width: i32, height: i32, _baseline: i32) {
            let mut child = widget.first_child();
            while let Some(c) = child {
                child = c.next_sibling();

                if !c.should_layout() {
                    continue;
                }

                // Each child grows from the allocated size, not from the previous child's.
                let mut width = width;
                let mut height = height;

                match c.request_mode() {
                    gtk::SizeRequestMode::HeightForWidth => {
                        let (child_min_width, _, _, _) = c.measure(gtk::Orientation::Horizontal, -1);
                        width = width.max(child_min_width);

                        let (child_min_height, _, _, _) = c.measure(gtk::Orientation::Vertical, width);
                        height = height.max(child_min_height);
                    }

                    gtk::SizeRequestMode::WidthForHeight => {
                        let (child_min_height, _, _, _) = c.measure(gtk::Orientation::Vertical, -1);
                        height = height.max(child_min_height);

                        let (child_min_width, _, _, _) = c.measure(gtk::Orientation::Horizontal, height);
                        width = width.max(child_min_width);
                    }

                    gtk::SizeRequestMode::ConstantSize => {
                        let (child_min_width, _, _, _) = c.measure(gtk::Orientation::Horizontal, -1);
                        width = width.max(child_min_width);

                        let (child_min_height, _, _, _) = c.measure(gtk::Orientation::Vertical, -1);
                        height = height.max(child_min_height);
                    }

                    _ => {}
                }

                c.allocate(width, height, -1, None);
            }
        }

        fn request_mode(&self, _widget: &gtk::Widget) -> gtk::SizeRequestMode {
            self.request_mode.get()
        }
    }
}

glib::wrapper! {
    pub struct GcalOverflowBinLayout(ObjectSubclass<imp::GcalOverflowBinLayout>)
        @extends gtk::LayoutManager;
}

impl GcalOverflowBinLayout {
    pub fn set_request_mode(&self, request_mode: gtk::SizeRequestMode) {
        let imp = self.imp();

        if imp.request_mode.get() == request_mode {
            return;
        }

        imp.request_mode.set(request_mode);

        self.layout_changed();
    }
}
