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

use std::ptr;

use glib::gobject_ffi;
use glib::translate::{from_glib, IntoGlib};
use gtk::prelude::*;

pub fn gcal_create_selection_widget() -> gtk::Widget {
    glib::Object::builder::<adw::Bin>().property("css-name", "selection").build().upcast()
}

pub fn gcal_create_drop_target_widget() -> gtk::Widget {
    glib::Object::builder::<adw::Bin>().property("css-name", "droptarget").build().upcast()
}

/// The id of the handler a template connected to `detailed_signal` on `object`: the newest one
/// there right after `init_template()`, since GtkBuilder connects template signals last.
///
/// Template handlers have no id, but g_signal_handlers_block_by_func() must become a real block,
/// not a flag checked by the handler: "notify" and "value-changed" are G_SIGNAL_NO_RECURSE, and
/// GLib only skips a nested emission when no handler or class closure would run; otherwise it
/// restarts the outer emission, which runs the (then unblocked) handler again.
///
/// Rust classes always have a "notify" class closure (glib-rs installs one), so a nested notify
/// on a Rust object restarts the outer emission even with the handler blocked. Handlers that can
/// re-enter that way return early when nothing changed (see `GcalDateTimeChooser`'s `on_date_changed_cb`).
pub fn gcal_template_handler_id(object: &impl IsA<glib::Object>, detailed_signal: &str) -> glib::SignalHandlerId {
    let object = object.upcast_ref::<glib::Object>();
    let (signal_id, detail) =
        glib::subclass::SignalId::parse_name(detailed_signal, object.type_(), true).expect("a valid signal name");
    let detail = detail.map_or(0, |quark| quark.into_glib());
    let mask = gobject_ffi::G_SIGNAL_MATCH_ID | gobject_ffi::G_SIGNAL_MATCH_DETAIL | gobject_ffi::G_SIGNAL_MATCH_UNBLOCKED;
    let instance = object.as_ptr();

    // SAFETY: GSignal calls on a live object; every handler blocked here is unblocked again.
    let ids = unsafe {
        let mut ids = Vec::new();
        loop {
            let id = gobject_ffi::g_signal_handler_find(
                instance,
                mask,
                signal_id.into_glib(),
                detail,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            );
            if id == 0 {
                break;
            }
            gobject_ffi::g_signal_handler_block(instance, id);
            ids.push(id);
        }
        for &id in &ids {
            gobject_ffi::g_signal_handler_unblock(instance, id);
        }
        ids
    };

    let id = ids.into_iter().max().expect("the template connected a handler");
    // SAFETY: the id of a connected handler.
    unsafe { from_glib(id) }
}
