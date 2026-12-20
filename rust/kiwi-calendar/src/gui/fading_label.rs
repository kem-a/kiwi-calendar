// Copyright (C) 2021 Purism SPC
//
// SPDX-License-Identifier: LGPL-2.1-or-later
//
// Author: Alice Mikhaylenko <alice.mikhaylenko@puri.sm>
//
// Copied from libadwaita 1.8 and adapted for use in gnome-calendar.

use std::cell::{Cell, OnceCell, RefCell};
use std::sync::OnceLock;

use glib::translate::*;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, graphene, gsk, pango};

use crate::gui::bidi::gcal_find_base_dir;

const FADE_WIDTH: f32 = 18.0;

/// `PANGO_PIXELS_CEIL`.
fn pango_pixels_ceil(d: i32) -> i32 {
    (d + 1023) >> 10
}

mod imp {
    use super::*;

    pub struct GcalFadingLabel {
        pub(super) layout: OnceCell<pango::Layout>,

        pub(super) cached_text_node: RefCell<Option<gsk::RenderNode>>,
        /// x and width of the cached logical extents.
        pub(super) cached_extents: Cell<(i32, i32)>,
        pub(super) cached_extents_valid: Cell<bool>,
        pub(super) cached_ascent: Cell<i32>,
        pub(super) cached_descent: Cell<i32>,

        pub(super) text: RefCell<Option<String>>,

        pub(super) align: Cell<f32>,
    }

    impl Default for GcalFadingLabel {
        fn default() -> Self {
            Self {
                layout: OnceCell::new(),
                cached_text_node: RefCell::default(),
                cached_extents: Cell::default(),
                cached_extents_valid: Cell::new(false),
                cached_ascent: Cell::new(-1),
                cached_descent: Cell::new(-1),
                text: RefCell::default(),
                align: Cell::new(0.0),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalFadingLabel {
        const NAME: &'static str = "GcalFadingLabel";
        type Type = super::GcalFadingLabel;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            // gtk-rs does not expose GtkWidgetClass::css_changed.
            // SAFETY: the class struct starts with GtkWidgetClass.
            unsafe {
                let widget_class = &mut *(klass as *mut Self::Class as *mut gtk::ffi::GtkWidgetClass);
                widget_class.css_changed = Some(css_changed);
            }
        }
    }

    unsafe extern "C" fn css_changed(widget: *mut gtk::ffi::GtkWidget, change: *mut gtk::ffi::GtkCssStyleChange) {
        // SAFETY: called by GTK on a live GcalFadingLabel; the parent class is a GtkWidgetClass.
        unsafe {
            let parent_class = &*(GcalFadingLabel::type_data().as_ref().parent_class() as *const gtk::ffi::GtkWidgetClass);
            if let Some(f) = parent_class.css_changed {
                f(widget, change);
            }

            let widget: glib::translate::Borrowed<gtk::Widget> = from_glib_borrow(widget);
            let this = widget.downcast_ref::<super::GcalFadingLabel>().unwrap().imp();

            this.cached_ascent.set(-1);
            this.cached_descent.set(-1);
            this.cached_extents_valid.set(false);
            this.cached_text_node.replace(None);

            widget.queue_draw();
        }
    }

    impl ObjectImpl for GcalFadingLabel {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    glib::ParamSpecString::builder("text").explicit_notify().build(),
                    glib::ParamSpecFloat::builder("align")
                        .minimum(0.0)
                        .maximum(1.0)
                        .default_value(0.0)
                        .explicit_notify()
                        .build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "text" => self.text.borrow().to_value(),
                "align" => self.obj().align().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "text" => self.obj().set_text(value.get::<Option<&str>>().unwrap()),
                "align" => self.obj().set_align(value.get().unwrap()),
                _ => unreachable!(),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();

            self.layout();
        }

        fn dispose(&self) {
            self.cached_text_node.replace(None);
        }
    }

    impl WidgetImpl for GcalFadingLabel {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let (min, nat) = match orientation {
                gtk::Orientation::Vertical => {
                    let line_pixels = self.line_pixels();
                    (line_pixels, line_pixels)
                }
                gtk::Orientation::Horizontal => (0, 0),
                _ => unreachable!(),
            };

            // The baselines stay at GTK's -1, so C never converts them.
            (pango_pixels_ceil(min), pango_pixels_ceil(nat), -1, -1)
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let width = widget.width();
            let height = widget.height();

            if width <= 0 {
                return;
            }

            if !self.cached_extents_valid.get() {
                let (_, logical) = self.layout().pixel_extents();
                self.cached_extents.set((logical.x(), logical.width()));
                self.cached_extents_valid.set(true);
            }

            if self.cached_text_node.borrow().is_none() {
                let foreground_color = widget.color();

                let text_snapshot = gtk::Snapshot::new();
                text_snapshot.append_layout(self.layout(), &foreground_color);

                self.cached_text_node.replace(text_snapshot.to_node());
            }

            let Some(text_node) = self.cached_text_node.borrow().clone() else {
                return;
            };

            let (extents_x, extents_width) = self.cached_extents.get();
            if extents_x + extents_width <= width {
                snapshot.append_node(&text_node);
                return;
            }

            let align = if self.is_rtl() { 1.0 - self.align.get() } else { self.align.get() };
            let (width, height) = (width as f32, height as f32);
            let stops = [
                gsk::ColorStop::new(0.0, gdk::RGBA::new(0.0, 0.0, 0.0, 1.0)),
                gsk::ColorStop::new(1.0, gdk::RGBA::new(0.0, 0.0, 0.0, 0.0)),
            ];

            snapshot.push_mask(gsk::MaskMode::InvertedAlpha);

            if align > 0.0 {
                snapshot.append_linear_gradient(
                    &graphene::Rect::new(0.0, 0.0, FADE_WIDTH, height),
                    &graphene::Point::new(0.0, 0.0),
                    &graphene::Point::new(FADE_WIDTH, 0.0),
                    &stops,
                );
            }

            if align < 1.0 {
                snapshot.append_linear_gradient(
                    &graphene::Rect::new(width - FADE_WIDTH, 0.0, FADE_WIDTH, height),
                    &graphene::Point::new(width, 0.0),
                    &graphene::Point::new(width - FADE_WIDTH, 0.0),
                    &stops,
                );
            }

            snapshot.pop();

            snapshot.push_clip(&graphene::Rect::new(0.0, 0.0, width, height));
            snapshot.append_node(&text_node);
            snapshot.pop();

            snapshot.pop();
        }
    }

    impl GcalFadingLabel {
        /// Created in C's instance init.
        pub(super) fn layout(&self) -> &pango::Layout {
            self.layout.get_or_init(|| self.obj().create_pango_layout(None))
        }

        fn is_rtl(&self) -> bool {
            let pango_direction = match self.text.borrow().as_deref() {
                Some(text) => gcal_find_base_dir(text),
                None => pango::Direction::Neutral,
            };

            if pango_direction == pango::Direction::Rtl {
                return true;
            }

            if pango_direction == pango::Direction::Ltr {
                return false;
            }

            self.obj().direction() == gtk::TextDirection::Rtl
        }

        fn line_pixels(&self) -> i32 {
            if self.cached_ascent.get() == -1 || self.cached_descent.get() == -1 {
                let context = self.obj().pango_context();
                let metrics = context.metrics(None, None);

                self.cached_ascent.set(metrics.ascent());
                self.cached_descent.set(metrics.descent());
            }

            self.cached_ascent.get() + self.cached_descent.get()
        }
    }
}

glib::wrapper! {
    pub struct GcalFadingLabel(ObjectSubclass<imp::GcalFadingLabel>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalFadingLabel {
    pub fn text(&self) -> Option<glib::GString> {
        self.imp().text.borrow().as_deref().map(Into::into)
    }

    pub fn set_text(&self, text: Option<&str>) {
        let imp = self.imp();

        if imp.text.borrow().as_deref() == text {
            return;
        }

        imp.text.replace(text.map(str::to_owned));

        imp.layout().set_text(text.unwrap_or(""));

        imp.cached_ascent.set(-1);
        imp.cached_descent.set(-1);
        imp.cached_extents_valid.set(false);
        imp.cached_text_node.replace(None);

        self.queue_draw();

        self.notify("text");
    }

    pub fn align(&self) -> f32 {
        self.imp().align.get()
    }

    pub fn set_align(&self, align: f32) {
        let imp = self.imp();
        let align = align.clamp(0.0, 1.0);

        if (imp.align.get() - align).abs() < f32::EPSILON {
            return;
        }

        imp.align.set(align);

        self.queue_draw();

        self.notify("align");
    }
}
