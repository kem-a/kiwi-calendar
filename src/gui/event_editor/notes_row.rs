// gcal-notes-row.c
//
// Copyright 2020 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

//! A [`gtk::ListBoxRow`] with an embedded text view.
//!
//! This is very similar to [`adw::EntryRow`], but it comes with the added functionality of
//! allowing to use multiple lines.

use std::cell::{Cell, OnceCell};
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use glib::translate::ToGlibPtr;
use gtk::{gdk, graphene, gsk};

use crate::gui::gizmo::GcalGizmo;

const ANIMATION_DURATION: u32 = 150;
const ROW_MIN_HEIGHT: i32 = 50;
const FADE_RADIUS: f32 = 18.0;
const TITLE_SPACING: i32 = 3;

const OPAQUE: gdk::RGBA = gdk::RGBA::new(1.0, 1.0, 1.0, 1.0);
const TRANSLUCENT: gdk::RGBA = gdk::RGBA::new(0.0, 0.0, 0.0, 0.5);

fn color_stops() -> [gsk::ColorStop; 2] {
    [
        gsk::ColorStop::new(FADE_RADIUS / ROW_MIN_HEIGHT as f32, TRANSLUCENT),
        gsk::ColorStop::new(1.0, OPAQUE),
    ]
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/event-editor/gcal-notes-row.ui")]
    pub struct GcalNotesRow {
        #[template_child]
        pub(super) text_view: TemplateChild<gtk::TextView>,
        #[template_child]
        pub(super) reference_title: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) visible_title: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) edit_icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub(super) titles: TemplateChild<GcalGizmo>,

        pub(super) animation: OnceCell<adw::TimedAnimation>,

        pub(super) has_text: Cell<bool>,
        pub(super) editable: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalNotesRow {
        const NAME: &'static str = "GcalNotesRow";
        type Type = super::GcalNotesRow;
        type ParentType = adw::PreferencesRow;

        fn class_init(klass: &mut Self::Class) {
            GcalGizmo::ensure_type();

            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalNotesRow {
        /*
         * Callbacks
         */

        #[template_callback]
        fn on_row_pressed(gesture: &gtk::GestureClick, _n_press: i32, _x: f64, _y: f64, text_view: &gtk::Widget) {
            assert!(text_view.is::<gtk::TextView>());

            text_view.grab_focus();
            gesture.set_state(gtk::EventSequenceState::None);
        }
    }

    impl GcalNotesRow {
        pub(super) fn animation(&self) -> &adw::TimedAnimation {
            self.animation.get().expect("created in constructed()")
        }

        /*
         * Auxiliary methods
         */

        fn update_contains_text(&self) {
            let buffer = self.text_view.buffer();
            let (start, end) = buffer.bounds();
            let text = buffer.text(&start, &end, false);

            let layout = self.text_view.create_pango_layout(Some(&text));
            let (text_width, _text_height) = layout.pixel_size();

            self.has_text.set(text_width > 0);
        }

        pub(super) fn update_widgets(&self) {
            self.update_contains_text();

            let has_text = self.has_text.get();

            self.text_view.set_cursor_visible(self.editable.get() || has_text);

            let animation = self.animation();
            if f64::from(u8::from(has_text)) != animation.value_to() {
                let value = animation.value();
                animation.set_value_to(f64::from(u8::from(has_text)));
                animation.set_value_from(value);
                animation.play();
            }
        }

        fn on_text_changed_cb(&self) {
            self.update_contains_text();

            // HACK: Force Gtk.WidgetClass.size_allocate() and Gtk.Widget.queue_allocate()
            //       to avoid flickering when height changes
            let text_view: &gtk::Widget = self.text_view.upcast_ref();
            // SAFETY: calls the instance's own class vfunc on a live widget, as C does.
            unsafe {
                let widget_ptr: *mut gtk::ffi::GtkWidget = text_view.to_glib_none().0;
                let klass = (*(widget_ptr as *mut glib::gobject_ffi::GTypeInstance)).g_class as *const gtk::ffi::GtkWidgetClass;
                if let Some(size_allocate) = (*klass).size_allocate {
                    size_allocate(widget_ptr, text_view.width(), text_view.height(), -1);
                }
            }
            self.text_view.queue_allocate();

            self.obj().notify("text");
        }

        /*
         * GcalGizmo overrides
         */

        fn child_snapshot(&self, gizmo: &GcalGizmo, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let value = self.animation().value();

            gizmo.snapshot_child(&*self.visible_title, snapshot);
            gizmo.snapshot_child(&*self.edit_icon, snapshot);

            if self.edit_icon.is_child_visible() {
                let widget_height = obj.height();
                let widget_width = obj.width();
                let edit_icon_width = self.edit_icon.width();
                let edit_icon_height = self.edit_icon.height();

                let point = self
                    .edit_icon
                    .compute_point(
                        gizmo,
                        &graphene::Point::new(edit_icon_width as f32 / 2.0, edit_icon_height as f32 / 2.0),
                    )
                    .expect("the edit icon is inside the gizmo");

                snapshot.push_mask(gsk::MaskMode::Alpha);

                snapshot.append_radial_gradient(
                    &graphene::Rect::new(0.0, 0.0, widget_width as f32, widget_height as f32),
                    &point,
                    edit_icon_width as f32 + FADE_RADIUS,
                    edit_icon_height as f32 + FADE_RADIUS,
                    0.0,
                    1.0,
                    &color_stops(),
                );

                snapshot.pop();
            }

            snapshot.push_opacity(value.powi(2));
            gizmo.snapshot_child(&*self.text_view, snapshot);
            snapshot.pop();

            if self.edit_icon.is_child_visible() {
                snapshot.pop();
            }
        }

        fn child_size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let obj = self.obj();
            let value = self.animation().value();

            self.text_view.allocate(width, height, baseline, None);

            let (_, _reference_width, _, _) = self.reference_title.measure(gtk::Orientation::Horizontal, -1);
            let (_, reference_height, _, _) = self.reference_title.measure(gtk::Orientation::Vertical, -1);
            let (_, _visible_width, _, _) = self.visible_title.measure(gtk::Orientation::Horizontal, -1);
            let (_, visible_height, _, _) = self.visible_title.measure(gtk::Orientation::Vertical, -1);
            let (_, _edit_icon_height, _, _) = self.edit_icon.measure(gtk::Orientation::Vertical, -1);

            let transform =
                gsk::Transform::new().translate(&graphene::Point::new(0.0, (ROW_MIN_HEIGHT - height) as f32 / 2.0));
            self.edit_icon.allocate(width, height, baseline, Some(transform));

            let layout = self.text_view.create_pango_layout(None);
            let (_, text_height) = layout.pixel_size();

            let editable_min_height = f64::from(ROW_MIN_HEIGHT - visible_height);
            let title_spacing_sq = f64::from(TITLE_SPACING).powi(2);

            self.text_view
                .set_top_margin((editable_min_height / 2.0 + title_spacing_sq) as i32);
            self.text_view
                .set_bottom_margin((editable_min_height / 2.0 - title_spacing_sq) as i32);

            let start = f64::from(reference_height) / f64::from(visible_height);
            let factor = adw::lerp(1.0, start, value);

            let horizontal_offset = if obj.direction() == gtk::TextDirection::Rtl {
                f64::from(width) * (1.0 - factor)
            } else {
                0.0
            };

            let non_editable_min_height = f64::from(ROW_MIN_HEIGHT - reference_height - text_height - TITLE_SPACING);
            let vertical_offset = adw::lerp(editable_min_height / 2.0, non_editable_min_height / 2.0, value);

            let transform = gsk::Transform::new()
                .translate(&graphene::Point::new(horizontal_offset as f32, vertical_offset as f32))
                .scale(factor as f32, factor as f32);
            self.visible_title.allocate(width, height, baseline, Some(transform));
        }
    }

    // The C measure function takes no user data: the last child's size wins.
    fn child_measure(gizmo: &GcalGizmo, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
        let mut minimum = 0;
        let mut natural = 0;

        let mut child = gizmo.first_child();
        while let Some(widget) = child {
            (minimum, natural, _, _) = widget.measure(orientation, for_size);
            child = widget.next_sibling();
        }

        (minimum, natural, -1, -1)
    }

    impl ObjectImpl for GcalNotesRow {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    // GcalNotesRow:editable:
                    //
                    // Whether the text can be modified by the user.
                    glib::ParamSpecBoolean::builder("editable")
                        .default_value(false)
                        .explicit_notify()
                        .build(),
                    // GcalNotesRow:text:
                    //
                    // The text content of the GcalNotesRow.
                    glib::ParamSpecString::builder("text").explicit_notify().build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            let obj = self.obj();

            match pspec.name() {
                "editable" => obj.editable().to_value(),
                "text" => obj.text().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            let obj = self.obj();

            match pspec.name() {
                "editable" => obj.set_editable(value.get().unwrap()),
                // C passes NULL on to gtk_text_buffer_set_text(), which refuses it.
                "text" => obj.set_text(value.get::<Option<&str>>().unwrap().unwrap_or_default()),
                _ => unreachable!(),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();

            let buffer = self.text_view.buffer();
            buffer.connect_notify_local(
                Some("text"),
                glib::clone!(
                    #[weak]
                    obj,
                    move |_, _| obj.imp().on_text_changed_cb()
                ),
            );

            let target = adw::CallbackAnimationTarget::new(glib::clone!(
                #[weak]
                obj,
                move |_value| obj.imp().titles.queue_allocate()
            ));

            let animation = adw::TimedAnimation::new(&*obj, 0.0, 0.0, ANIMATION_DURATION, target);
            animation.set_easing(adw::Easing::Ease);
            self.animation.set(animation).expect("constructed once");

            let weak = obj.downgrade();
            self.titles.set_size_allocate_func(move |_, width, height, baseline| {
                if let Some(obj) = weak.upgrade() {
                    obj.imp().child_size_allocate(width, height, baseline);
                }
            });
            self.titles.set_measure_func(child_measure);
            let weak = obj.downgrade();
            self.titles.set_snapshot_func(move |gizmo, snapshot| {
                if let Some(obj) = weak.upgrade() {
                    obj.imp().child_snapshot(gizmo, snapshot);
                }
            });
        }
    }

    impl WidgetImpl for GcalNotesRow {
        fn focus(&self, direction: gtk::DirectionType) -> bool {
            self.text_view.child_focus(direction)
        }

        fn grab_focus(&self) -> bool {
            self.text_view.grab_focus()
        }

        // Like C, this does not chain up.
        fn state_flags_changed(&self, previous_flags: &gtk::StateFlags) {
            let obj = self.obj();

            let flags = obj.state_flags();
            obj.set_state_flags(flags, true);

            let focus_flags = gtk::StateFlags::FOCUS_WITHIN | gtk::StateFlags::FOCUSED | gtk::StateFlags::FOCUS_VISIBLE;
            let is_focused = flags.intersects(focus_flags);
            let was_focused = previous_flags.intersects(focus_flags);

            self.edit_icon.set_child_visible(!is_focused || !self.editable.get());

            if is_focused {
                obj.add_css_class("focused");
            } else {
                obj.remove_css_class("focused");
            }

            if self.editable.get() && !self.has_text.get() && is_focused != was_focused {
                let animation = self.animation();
                let value = animation.value();
                animation.set_value_to(f64::from(u8::from(is_focused)));
                animation.set_value_from(value);
                animation.play();
            }
        }
    }

    impl ListBoxRowImpl for GcalNotesRow {}
    impl PreferencesRowImpl for GcalNotesRow {}
}

glib::wrapper! {
    pub struct GcalNotesRow(ObjectSubclass<imp::GcalNotesRow>)
        @extends adw::PreferencesRow, gtk::ListBoxRow, gtk::Widget,
        @implements gtk::Accessible, gtk::Actionable, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalNotesRow {
    /// Creates a new notes row.
    pub fn new() -> GcalNotesRow {
        glib::Object::new()
    }

    /// Whether the text is editable.
    pub fn editable(&self) -> bool {
        self.imp().editable.get()
    }

    /// Sets the editability of `self`.
    pub fn set_editable(&self, editable: bool) {
        let imp = self.imp();

        if imp.editable.get() == editable {
            return;
        }

        imp.editable.set(editable);

        imp.text_view.set_cursor_visible(editable || imp.has_text.get());

        self.notify("editable");
    }

    /// The current text.
    pub fn text(&self) -> glib::GString {
        let buffer = self.imp().text_view.buffer();
        let (start, end) = buffer.bounds();
        buffer.text(&start, &end, false)
    }

    /// Deletes the content of `self` and inserts `text`.
    pub fn set_text(&self, text: &str) {
        let imp = self.imp();

        let current_text = self.text();

        if current_text == text {
            return;
        }

        let buffer = imp.text_view.buffer();
        buffer.set_text(text);

        imp.update_widgets();

        self.notify("text");
    }
}

impl Default for GcalNotesRow {
    fn default() -> Self {
        Self::new()
    }
}
