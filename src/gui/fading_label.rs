// Copyright (C) 2021 Purism SPC
//
// SPDX-License-Identifier: LGPL-2.1-or-later
//
// Author: Alice Mikhaylenko <alice.mikhaylenko@puri.sm>
//
// Copied from libadwaita 1.8 and adapted for use in gnome-calendar.

use std::cell::{Cell, OnceCell, RefCell};

use glib::translate::*;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, graphene, gsk, pango};

const FADE_WIDTH: f32 = 18.0;

/// `PANGO_PIXELS_CEIL`.
fn pango_pixels_ceil(d: i32) -> i32 {
    (d + 1023) >> 10
}

mod imp {
    use super::*;

    #[derive(Default, glib::Properties)]
    #[properties(wrapper_type = super::GcalFadingLabel)]
    pub struct GcalFadingLabel {
        pub(super) layout: OnceCell<pango::Layout>,

        pub(super) cached_text_node: RefCell<Option<gsk::RenderNode>>,
        /// x and width of the cached logical extents.
        pub(super) cached_extents: Cell<Option<(i32, i32)>>,
        /// Ascent plus descent of the font.
        pub(super) cached_line_pixels: Cell<Option<i32>>,

        #[property(get, set = Self::set_text, explicit_notify, nullable)]
        pub(super) text: RefCell<Option<String>>,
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

            this.clear_cache();

            widget.queue_draw();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for GcalFadingLabel {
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

            let (extents_x, extents_width) = self.cached_extents.get().unwrap_or_else(|| {
                let (_, logical) = self.layout().pixel_extents();
                self.cached_extents.set(Some((logical.x(), logical.width())));
                (logical.x(), logical.width())
            });

            if self.cached_text_node.borrow().is_none() {
                let foreground_color = widget.color();

                let text_snapshot = gtk::Snapshot::new();
                text_snapshot.append_layout(self.layout(), &foreground_color);

                self.cached_text_node.replace(text_snapshot.to_node());
            }

            let Some(text_node) = self.cached_text_node.borrow().clone() else {
                return;
            };

            if extents_x + extents_width <= width {
                snapshot.append_node(&text_node);
                return;
            }

            let (width, height) = (width as f32, height as f32);
            let stops = [
                gsk::ColorStop::new(0.0, gdk::RGBA::new(0.0, 0.0, 0.0, 1.0)),
                gsk::ColorStop::new(1.0, gdk::RGBA::new(0.0, 0.0, 0.0, 0.0)),
            ];

            snapshot.push_mask(gsk::MaskMode::InvertedAlpha);

            if self.is_rtl() {
                snapshot.append_linear_gradient(
                    &graphene::Rect::new(0.0, 0.0, FADE_WIDTH, height),
                    &graphene::Point::new(0.0, 0.0),
                    &graphene::Point::new(FADE_WIDTH, 0.0),
                    &stops,
                );
            } else {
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
                Some(text) => pango::find_base_dir(text),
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
            if let Some(line_pixels) = self.cached_line_pixels.get() {
                return line_pixels;
            }

            let metrics = self.obj().pango_context().metrics(None, None);
            let line_pixels = metrics.ascent() + metrics.descent();
            self.cached_line_pixels.set(Some(line_pixels));
            line_pixels
        }

        fn clear_cache(&self) {
            self.cached_line_pixels.set(None);
            self.cached_extents.set(None);
            self.cached_text_node.replace(None);
        }

        fn set_text(&self, text: Option<String>) {
            if *self.text.borrow() == text {
                return;
            }

            self.layout().set_text(text.as_deref().unwrap_or(""));

            self.text.replace(text);

            self.clear_cache();

            self.obj().queue_draw();

            self.obj().notify_text();
        }
    }
}

glib::wrapper! {
    pub struct GcalFadingLabel(ObjectSubclass<imp::GcalFadingLabel>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

