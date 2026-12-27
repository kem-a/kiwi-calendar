// gcal-gui-utils.c
//
// Copyright 2025 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

use std::cell::RefCell;

use gtk::prelude::*;

pub fn gcal_create_selection_widget() -> gtk::Widget {
    glib::Object::builder::<adw::Bin>().property("css-name", "selection").build().upcast()
}

pub fn gcal_create_drop_target_widget() -> gtk::Widget {
    glib::Object::builder::<adw::Bin>().property("css-name", "droptarget").build().upcast()
}

/// Signal handlers that a widget blocks while it updates its own children.
///
/// They must be really blocked, not skipped with a flag: "notify" and "value-changed" are
/// G_SIGNAL_NO_RECURSE, and GLib only ignores a nested emission when no handler or class closure
/// would run. Otherwise it restarts the outer emission, which calls the handler again.
///
/// Rust classes always have a "notify" class closure (glib-rs installs one), so a nested notify
/// on a Rust object restarts the outer emission even with the handler blocked. Handlers that can
/// re-enter that way return early when nothing changed (see `GcalDateTimeChooser`'s `on_date_changed_cb`).
#[derive(Default)]
pub struct BlockableHandlers(RefCell<Vec<(glib::Object, glib::SignalHandlerId)>>);

impl BlockableHandlers {
    pub fn add(&self, object: &impl IsA<glib::Object>, handler: glib::SignalHandlerId) {
        self.0.borrow_mut().push((object.clone().upcast(), handler));
    }

    pub fn while_blocked(&self, update: impl FnOnce()) {
        let handlers = self.0.borrow();

        for (object, handler) in handlers.iter() {
            object.block_signal(handler);
        }

        update();

        for (object, handler) in handlers.iter() {
            object.unblock_signal(handler);
        }
    }
}
