// gcal-event-widget.c
//
// Copyright (C) 2015 Erick Pérez Castellanos <erickpc@gnome.org>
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

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::sync::OnceLock;

use eds::prelude::*;
use glib::translate::IntoGlib;
use gtk::gdk;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::core::calendar::GcalCalendar;
use crate::core::clock::GcalClock;
use crate::core::context::GcalContext;
use crate::core::event::GcalEvent;
use crate::enums::{GcalTimeFormat, GcalTimestampPolicy};
use crate::gui::event_popover::GcalEventPopover;
use crate::gui::fading_label::GcalFadingLabel;
use crate::gui::overflow_bin::{GcalOverflowBin, GcalOverflowBinExt};
use crate::i18n::{c_format, gettext};
use crate::utils::date_time_utils::gcal_date_time_from_icaltime;
use crate::utils::utils::{
    gcal_default_application, gcal_util_create_activate_signal_and_shortcuts, gcal_util_get_service_name_from_url,
};

const LOCATION_MAX_LEN: usize = 50;
const DESC_MAX_CHAR: usize = 200;

/// Action chosen in the preview popover (`GcalEventPreviewAction`, no GType in C).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GcalEventPreviewAction {
    None,
    Edit,
}

type PreviewCallback = Box<dyn FnOnce(&GcalEventWidget, GcalEventPreviewAction)>;

struct PreviewData {
    event_widget: glib::WeakRef<GcalEventWidget>,
    callback: RefCell<Option<PreviewCallback>>,
    handlers: RefCell<Vec<glib::SignalHandlerId>>,
}

/// `INTENSITY()`
fn intensity(c: &gdk::RGBA) -> f64 {
    c.red() as f64 * 0.30 + c.green() as f64 * 0.59 + c.blue() as f64 * 0.11
}

/// `g_strstrip`: removes leading and trailing ASCII whitespace.
fn g_strstrip(s: &str) -> &str {
    s.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r'))
}

/// `g_date_time_format()`, empty when the format fails.
fn format_date_time(dt: &glib::DateTime, format: &str) -> String {
    dt.format(format).map(String::from).unwrap_or_default()
}

/// The first `n_chars - 1` characters plus an ellipsis.
fn ellipsize(s: &str, n_chars: usize) -> String {
    let mut truncated: String = s.chars().take(n_chars - 1).collect();
    truncated.push('…');
    truncated
}

/// `SOUP_HTTP_URI_FLAGS | G_URI_FLAGS_PARSE_RELAXED`
fn http_uri_flags() -> glib::UriFlags {
    glib::UriFlags::from_bits_truncate(soup::ffi::SOUP_HTTP_URI_FLAGS as u32) | glib::UriFlags::PARSE_RELAXED
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/gcal-event-widget.ui")]
    pub struct GcalEventWidget {
        // properties
        pub(super) dt_start: RefCell<Option<glib::DateTime>>,
        pub(super) dt_end: RefCell<Option<glib::DateTime>>,

        // widgets
        #[template_child]
        pub(super) horizontal_box: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) timestamp_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) edge: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) overflow_bin: TemplateChild<GcalOverflowBin>,
        #[template_child]
        pub(super) summary_label: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) vertical_box: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) drag_source: TemplateChild<gtk::DragSource>,
        pub(super) preview_popover: glib::WeakRef<GcalEventPopover>,

        // internal data
        pub(super) css_class: RefCell<Option<String>>,

        pub(super) event: RefCell<Option<GcalEvent>>,

        // None until constructed(), which starts horizontal
        pub(super) orientation: Cell<Option<gtk::Orientation>>,

        pub(super) timestamp_policy: Cell<GcalTimestampPolicy>,

        pub(super) clock_signal_group: OnceCell<glib::SignalGroup>,
        pub(super) context_signal_group: OnceCell<glib::SignalGroup>,
        pub(super) event_signal_group: OnceCell<glib::SignalGroup>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalEventWidget {
        const NAME: &'static str = "GcalEventWidget";
        type Type = super::GcalEventWidget;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::Orientable,);

        fn class_init(klass: &mut Self::Class) {
            GcalFadingLabel::ensure_type();
            // The C init ensures GcalOverflowBin; the template lookups need the other two
            GcalOverflowBin::ensure_type();
            GcalEvent::ensure_type();
            GcalCalendar::ensure_type();

            // Registers "activate"; do not declare it in signals().
            gcal_util_create_activate_signal_and_shortcuts(klass);

            klass.bind_template();
            klass.bind_template_callbacks();

            klass.set_css_name("event");
            klass.set_accessible_role(gtk::AccessibleRole::ToggleButton);

            klass.set_layout_manager_type::<gtk::BoxLayout>();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalEventWidget {
        /*
         * Callbacks
         */

        #[template_callback]
        fn on_click_gesture_pressed_cb(
            click_gesture: &gtk::GestureClick,
            _n_press: i32,
            _x: f64,
            _y: f64,
            _widget: &super::GcalEventWidget,
        ) {
            click_gesture.set_state(gtk::EventSequenceState::Claimed);
        }

        #[template_callback]
        fn on_click_gesture_release_cb(
            click_gesture: &gtk::GestureClick,
            _n_press: i32,
            x: f64,
            _y: f64,
            widget: &super::GcalEventWidget,
        ) {
            let imp = widget.imp();

            click_gesture.set_state(gtk::EventSequenceState::Claimed);
            widget.emit_by_name::<()>("activate", &[]);

            // The "activate" handlers show the preview
            let preview_popover = imp.preview_popover.upgrade();
            debug_assert!(preview_popover.is_some());
            let Some(preview_popover) = preview_popover else {
                return;
            };

            let not_inside_list_box = widget.ancestor(gtk::ListBox::static_type()).is_none();
            let is_multiday = imp.event.borrow().as_ref().is_some_and(|event| event.is_multiday());

            if not_inside_list_box && is_multiday {
                let width = widget.width();
                let height = widget.height();

                let half_width = width / 2;

                let rect_x = (x - half_width as f64).clamp(-half_width as f64, half_width as f64) as i32;

                preview_popover.set_pointing_to(Some(&gdk::Rectangle::new(rect_x, 0, width, height)));
            }
        }

        #[template_callback]
        fn on_drag_source_begin_cb(source: &gtk::DragSource, _drag: &gdk::Drag, widget: &super::GcalEventWidget) {
            let paintable = gtk::WidgetPaintable::new(Some(widget));
            source.set_icon(Some(&paintable), 0, 0);
        }

        #[template_callback]
        fn on_drag_source_prepare_cb(
            _source: &gtk::DragSource,
            _x: f64,
            _y: f64,
            widget: &super::GcalEventWidget,
        ) -> gdk::ContentProvider {
            gdk::ContentProvider::for_value(&widget.to_value())
        }

        #[template_callback(function)]
        fn read_only_to_propagation_phase_cb(read_only: bool) -> gtk::PropagationPhase {
            if read_only { gtk::PropagationPhase::None } else { gtk::PropagationPhase::Bubble }
        }
    }

    impl GcalEventWidget {
        pub(super) fn orientation(&self) -> gtk::Orientation {
            self.orientation.get().unwrap_or(gtk::Orientation::Horizontal)
        }

        /*
         * Auxiliary methods
         */

        pub(super) fn update_orientation_widgets(&self) {
            let is_vertical = self.orientation() == gtk::Orientation::Vertical;
            let is_all_day = self.event.borrow().as_ref().is_some_and(|event| event.all_day());

            if is_vertical && !is_all_day {
                self.overflow_bin.set_child(Some(&self.vertical_box.get()));
            } else {
                self.overflow_bin.set_child(Some(&self.horizontal_box.get()));
            }
        }

        pub(super) fn update_style(&self) {
            let obj = self.obj();
            let event = self.event.borrow().clone().expect("GcalEventWidget has an event");

            let mut slanted_start = false;
            let mut slanted_end = false;

            // Clear previous style classes
            obj.remove_css_class("slanted");
            obj.remove_css_class("slanted-start");
            obj.remove_css_class("slanted-end");
            obj.remove_css_class("timed");

            // If the event's dates differs from the widget's dates,
            // add a slanted edge class at the widget.

            if let Some(dt_start) = self.dt_start.borrow().as_ref() {
                slanted_start = event.date_start() != *dt_start;
            }

            if let Some(dt_end) = self.dt_end.borrow().as_ref() {
                slanted_end = event.date_end() != *dt_end;
            }

            if slanted_start && slanted_end {
                obj.add_css_class("slanted");
            } else if slanted_start {
                obj.add_css_class("slanted-start");
            } else if slanted_end {
                obj.add_css_class("slanted-end");
            }

            // Add style classes for orientation selectors
            if self.orientation() == gtk::Orientation::Horizontal {
                obj.remove_css_class("vertical");
                obj.add_css_class("horizontal");
            } else {
                obj.remove_css_class("horizontal");
                obj.add_css_class("vertical");
            }

            // If the event is a timed, single-day event, draw it differently
            // from all-day or multi-day events.
            let timed = !event.all_day() && !event.is_multiday();

            if timed {
                obj.add_css_class("timed");
            }
        }

        pub(super) fn update_color(&self) {
            let obj = self.obj();
            let event = self.event.borrow().clone().expect("GcalEventWidget has an event");

            let color = event.color();
            let now = glib::DateTime::now_local().expect("current local time");
            let dt_end = self.dt_end.borrow().clone().expect("GcalEventWidget has an end date");

            // Fades out an event that's earlier than the current date
            if dt_end < now {
                obj.add_css_class("past");
            } else {
                obj.remove_css_class("past");
            }

            // Remove the old style class
            if let Some(css_class) = self.css_class.take() {
                obj.remove_css_class(&css_class);
            }

            let color_str = color.to_str();
            let color_id = glib::Quark::from_str(color_str.as_str());
            let css_class = format!("color-{}", color_id.into_glib() as i32);

            obj.add_css_class(&css_class);

            if intensity(&color) > 0.5 {
                obj.remove_css_class("color-dark");
                obj.add_css_class("color-light");
            } else {
                obj.remove_css_class("color-light");
                obj.add_css_class("color-dark");
            }

            // Keep the current style around, so we can remove it later
            self.css_class.replace(Some(css_class));
        }

        pub(super) fn set_event_tooltip(&self, event: &GcalEvent) {
            let obj = self.obj();

            let mut tooltip_mesg = format!("<b>{}</b>", glib::markup_escape_text(&event.summary()));

            let allday = event.all_day();
            let multiday = event.is_multiday();

            let is_ltr = obj.direction() != gtk::TextDirection::Rtl;

            let start;
            let end;

            if allday {
                // All day events span from [ start, end - 1 day ]
                let tooltip_start = event.date_start();
                let tooltip_end = event.date_end().add_days(-1).expect("date in the GDateTime range");

                if multiday {
                    start = format_date_time(&tooltip_start, "%x");
                    end = Some(format_date_time(&tooltip_end, "%x"));
                } else {
                    start = format_date_time(&tooltip_start, "%x");
                    end = None;
                }
            } else {
                let context = gcal_default_application().context();
                let tooltip_start = event.date_start().to_local().expect("date in the GDateTime range");
                let tooltip_end = event.date_end().to_local().expect("date in the GDateTime range");

                let (start_format, end_format) = match (multiday, context.time_format(), is_ltr) {
                    (true, GcalTimeFormat::Format24h, true) => ("%x %R", "%x %R"),
                    (true, GcalTimeFormat::Format24h, false) => ("%R %x", "%R %x"),
                    (true, GcalTimeFormat::Format12h, true) => ("%x %I:%M %P", "%x %I:%M %P"),
                    (true, GcalTimeFormat::Format12h, false) => ("%P %M:%I %x", "%P %M:%I %x"),
                    (false, GcalTimeFormat::Format24h, true) => ("%x, %R", "%R"),
                    (false, GcalTimeFormat::Format24h, false) => ("%R ,%x", "%R"),
                    (false, GcalTimeFormat::Format12h, true) => ("%x, %I:%M %P", "%I:%M %P"),
                    (false, GcalTimeFormat::Format12h, false) => ("%P %M:%I ,%x", "%P %M:%I"),
                };

                start = format_date_time(&tooltip_start, start_format);
                end = Some(format_date_time(&tooltip_end, end_format));
            }

            if allday && !multiday {
                tooltip_mesg.push_str(&format!("\n{start}"));
            } else {
                let end = end.expect("an end date");

                tooltip_mesg.push_str(&format!(
                    "\n{} - {}",
                    if is_ltr { &start } else { &end },
                    if is_ltr { &end } else { &start }
                ));
            }

            // Append event location
            let location = event.location();
            let location = g_strstrip(&location);

            if !location.is_empty() {
                // We just check for a parse error; don't care about the URI
                let string = if glib::Uri::parse(location, http_uri_flags()).is_ok() {
                    match gcal_util_get_service_name_from_url(location) {
                        // Translators: %s is the meeting service name for the event (e.g. "Google Meet")
                        Some(service_name) => c_format(&gettext("\n\nOn %s"), &[&service_name]),
                        None => {
                            // C tests the length in bytes and cuts at a character offset
                            let truncated_location = if location.len() > LOCATION_MAX_LEN {
                                ellipsize(location, LOCATION_MAX_LEN)
                            } else {
                                location.to_owned()
                            };

                            // Translators: %s is a URL informed as the location of the event
                            c_format(&gettext("\n\nAt %s"), &[&truncated_location])
                        }
                    }
                } else {
                    // Translators: %s is the location of the event (e.g. "Downtown, 3rd Avenue")
                    c_format(&gettext("\n\nAt %s"), &[&location])
                };

                tooltip_mesg.push_str(&glib::markup_escape_text(&string));
            }

            let description = event.description();
            let description_len = description.chars().count();

            // Truncate long descriptions at a white space and ellipsize
            if description_len > 0 {
                // If the description is larger than DESC_MAX_CHAR, ellipsize it
                let tooltip_desc = if description_len > DESC_MAX_CHAR {
                    ellipsize(&description, DESC_MAX_CHAR)
                } else {
                    description.to_string()
                };

                tooltip_mesg.push_str(&format!("\n\n{}", glib::markup_escape_text(&tooltip_desc)));
            }

            obj.set_tooltip_markup(Some(&tooltip_mesg));
        }

        pub(super) fn update_timestamp(&self) {
            let event = self.event.borrow().clone();
            let timestamp_policy = self.timestamp_policy.get();
            let mut timestamp_str = None;

            if let Some(event) = event
                && timestamp_policy != GcalTimestampPolicy::None
            {
                let context = gcal_default_application().context();

                let time = if timestamp_policy == GcalTimestampPolicy::Start {
                    event.date_start()
                } else {
                    event.date_end()
                };
                let time = time.to_local().expect("date in the GDateTime range");

                timestamp_str = Some(if event.all_day() || event.is_multiday() {
                    // Translators: %a is the abbreviated day name, %B is the month name
                    // and %d is the day of the month as a number between 0 and 31.
                    // More formats can be found on the doc:
                    // https://docs.gtk.org/glib/method.DateTime.format.html
                    format_date_time(&time, &gettext("%a %B %d"))
                } else if context.time_format() == GcalTimeFormat::Format24h {
                    format_date_time(&time, "%R")
                } else {
                    format_date_time(&time, "%I:%M %P")
                });
            }

            self.timestamp_label.set_visible(timestamp_str.is_some());
            self.timestamp_label.set_label(timestamp_str.as_deref().unwrap_or(""));
        }

        /// Points the clock, context and event signal groups at `targets`.
        pub(super) fn set_signal_group_targets(&self, targets: Option<(&GcalContext, &GcalEvent)>) {
            let clock = targets.map(|(context, _)| context.clock());

            self.clock_signal_group.get().expect("constructed").set_target(clock.as_ref());
            self.context_signal_group.get().expect("constructed").set_target(targets.map(|(context, _)| context));
            self.event_signal_group.get().expect("constructed").set_target(targets.map(|(_, event)| event));
        }

        fn set_orientation(&self, orientation: gtk::Orientation) {
            self.orientation.set(Some(orientation));

            if self.event.borrow().is_some() {
                self.update_orientation_widgets();
                self.update_style();
                self.update_timestamp();
            }

            self.obj().notify("orientation");
        }
    }

    impl ObjectImpl for GcalEventWidget {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    // The event this widget represents.
                    glib::ParamSpecObject::builder::<GcalEvent>("event").explicit_notify().build(),
                    // The policy for this widget's timestamp.
                    //
                    // Whether to show the start time, end time, or no time for the
                    // event. Depending on the event's kind, it will be an hour or a day.
                    glib::ParamSpecEnum::builder_with_default("timestamp-policy", GcalTimestampPolicy::None)
                        .explicit_notify()
                        .build(),
                    // The orientation of the event widget.
                    glib::ParamSpecOverride::for_interface::<gtk::Orientable>("orientation"),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "event" => self.event.borrow().to_value(),
                "timestamp-policy" => self.timestamp_policy.get().to_value(),
                "orientation" => self.orientation().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            let obj = self.obj();

            match pspec.name() {
                "event" => obj.set_event(value.get::<Option<GcalEvent>>().unwrap().as_ref()),
                "timestamp-policy" => obj.set_timestamp_policy(value.get().unwrap()),
                "orientation" => self.set_orientation(value.get().unwrap()),
                _ => unreachable!(),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();

            obj.set_cursor_from_name(Some("pointer"));

            // Starts with horizontal
            self.orientation.set(Some(gtk::Orientation::Horizontal));
            obj.add_css_class("horizontal");

            obj.update_state(&[gtk::accessible::State::Pressed(gtk::AccessibleTristate::False)]);

            let clock_signal_group = glib::SignalGroup::new::<GcalClock>();
            let weak = obj.downgrade();
            clock_signal_group.connect_local("minute-changed", false, move |_| {
                if let Some(obj) = weak.upgrade() {
                    obj.imp().update_color();
                }
                None
            });
            let _ = self.clock_signal_group.set(clock_signal_group);

            let context_signal_group = glib::SignalGroup::new::<GcalContext>();
            let weak = obj.downgrade();
            context_signal_group.connect_notify_local(Some("time-format"), move |_, _| {
                if let Some(obj) = weak.upgrade() {
                    obj.imp().update_timestamp();
                }
            });
            let _ = self.context_signal_group.set(context_signal_group);

            let event_signal_group = glib::SignalGroup::new::<GcalEvent>();
            let weak = obj.downgrade();
            event_signal_group.connect_notify_local(Some("color"), move |_, _| {
                if let Some(obj) = weak.upgrade() {
                    obj.imp().update_color();
                }
            });
            let _ = self.event_signal_group.set(event_signal_group);
        }

        fn dispose(&self) {
            self.set_signal_group_targets(None);

            if let Some(preview_popover) = self.preview_popover.upgrade() {
                preview_popover.unparent();
            }
            self.preview_popover.set(None);

            if let Some(overflow_bin) = self.overflow_bin.try_get() {
                overflow_bin.unparent();
            }
            if let Some(edge) = self.edge.try_get() {
                edge.unparent();
            }
        }
    }

    impl WidgetImpl for GcalEventWidget {}
    impl OrientableImpl for GcalEventWidget {}
}

glib::wrapper! {
    pub struct GcalEventWidget(ObjectSubclass<imp::GcalEventWidget>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

fn reply_preview_callback(event_popover: &GcalEventPopover, data: &PreviewData, action: GcalEventPreviewAction) {
    let event_widget = data.event_widget.upgrade();
    let callback = data.callback.take();

    if let (Some(callback), Some(event_widget)) = (callback, event_widget.as_ref()) {
        callback(event_widget, action);
    }

    for handler_id in data.handlers.take() {
        event_popover.disconnect(handler_id);
    }

    event_popover.popdown();
    event_popover.unparent();

    if let Some(event_widget) = event_widget {
        event_widget.update_state(&[gtk::accessible::State::Pressed(gtk::AccessibleTristate::False)]);
    }
}

impl GcalEventWidget {
    pub fn new(event: &GcalEvent) -> GcalEventWidget {
        glib::Object::builder().property("event", event).build()
    }

    /// `None` only for widgets reclaimed by `GcalEventWidgetPool`.
    pub fn event(&self) -> Option<GcalEvent> {
        self.imp().event.borrow().clone()
    }

    /// Sets the event of this widget to `event`.
    pub fn set_event(&self, event: Option<&GcalEvent>) {
        let imp = self.imp();

        if imp.event.borrow().as_ref() == event {
            return;
        }

        imp.event.replace(event.cloned());

        if let Some(event) = event {
            let context = gcal_default_application().context();

            self.set_date_start(&event.date_start());
            self.set_date_end(&event.date_end());

            imp.set_signal_group_targets(Some((&context, event)));

            imp.update_color();
            imp.update_orientation_widgets();
            imp.set_event_tooltip(event);
            imp.update_style();
            imp.update_timestamp();
        } else {
            imp.set_signal_group_targets(None);
        }

        self.notify("event");
    }

    /// Start of the visible part; never before the event's start.
    pub fn date_start(&self) -> glib::DateTime {
        self.imp().dt_start.borrow().clone().expect("GcalEventWidget has a start date")
    }

    /// Sets the visible start date of this widget. This may differ from the event's start
    /// date, but cannot be before it.
    ///
    /// For example, if the event spans more than one month and we're in Month View, the
    /// start date marks the first day this event widget is visible.
    pub fn set_date_start(&self, date_start: &glib::DateTime) {
        let imp = self.imp();

        if imp.dt_start.borrow().as_ref() != Some(date_start) {
            let event = imp.event.borrow().clone().expect("GcalEventWidget has an event");

            // The start date should never be before the event's start date
            if *date_start < event.date_start() {
                return;
            }

            imp.dt_start.replace(Some(date_start.clone()));

            imp.update_style();
        }
    }

    /// End of the visible part; falls back to `date_start()` when unset.
    pub fn date_end(&self) -> glib::DateTime {
        let imp = self.imp();
        let dt_end = imp.dt_end.borrow().clone();

        dt_end.unwrap_or_else(|| self.date_start())
    }

    /// Sets the visible end date of this widget. This may differ from the event's end date,
    /// but cannot be after it.
    ///
    /// For example, if the event spans more than one month and we're in Month View, the end
    /// date marks the last day this event widget is visible.
    pub fn set_date_end(&self, date_end: &glib::DateTime) {
        let imp = self.imp();

        if imp.dt_end.borrow().as_ref() != Some(date_end) {
            let event = imp.event.borrow().clone().expect("GcalEventWidget has an event");

            // The end date should never be after the event's end date
            if *date_end > event.date_end() {
                return;
            }

            imp.dt_end.replace(Some(date_end.clone()));

            imp.update_style();
        }
    }

    /// Sets whether to show the start time, end time, or no time for the event. Depending
    /// on the event's kind, it will be an hour or a day.
    pub fn set_timestamp_policy(&self, timestamp_policy: GcalTimestampPolicy) {
        let imp = self.imp();

        if imp.timestamp_policy.get() != timestamp_policy {
            imp.timestamp_policy.set(timestamp_policy);

            imp.update_timestamp();

            self.notify("timestamp-policy");
        }
    }

    /// Pops up a `GcalEventPopover`; `callback` runs once when it is dismissed or its edit
    /// button is clicked.
    pub fn show_preview<F: FnOnce(&GcalEventWidget, GcalEventPreviewAction) + 'static>(&self, callback: F) {
        let imp = self.imp();

        if let Some(preview_popover) = imp.preview_popover.upgrade() {
            preview_popover.unparent();
        }
        imp.preview_popover.set(None);

        let data = Rc::new(PreviewData {
            event_widget: self.downgrade(),
            callback: RefCell::new(Some(Box::new(callback))),
            handlers: RefCell::default(),
        });

        let event = imp.event.borrow().clone().expect("GcalEventWidget has an event");
        let preview_popover = GcalEventPopover::new(&event);
        imp.preview_popover.set(Some(&preview_popover));

        preview_popover.set_parent(self);

        let closed_data = data.clone();
        let closed_id = preview_popover.connect_closed(move |event_popover| {
            reply_preview_callback(event_popover, &closed_data, GcalEventPreviewAction::None);
        });

        let edit_data = data.clone();
        let edit_id = preview_popover.connect_edit(move |event_popover| {
            reply_preview_callback(event_popover, &edit_data, GcalEventPreviewAction::Edit);
        });

        data.handlers.replace(vec![closed_id, edit_id]);

        preview_popover.popup();
        self.update_state(&[gtk::accessible::State::Pressed(gtk::AccessibleTristate::True)]);
    }

    /// `gcal_event_widget_clone`: a new widget for the same event. Renamed so it does not
    /// shadow `Clone::clone`.
    pub fn clone_widget(&self) -> GcalEventWidget {
        glib::Object::builder().property("event", self.event()).build()
    }

    /// Same event UID.
    pub fn equal(&self, other: &GcalEventWidget) -> bool {
        self.event().map(|event| event.uid()) == other.event().map(|event| event.uid())
    }

    /// Longer widgets first (C: negative when `self` lasts longer).
    pub fn compare_by_length(&self, other: &GcalEventWidget) -> i32 {
        let span = |widget: &GcalEventWidget| {
            let imp = widget.imp();
            let time_s = widget.date_start().to_unix();
            let time_e = imp.dt_end.borrow().as_ref().map_or(time_s, |dt_end| dt_end.to_unix());

            time_e - time_s
        };

        (span(other) - span(self)).signum() as i32
    }

    pub fn compare_by_start_date(&self, other: &GcalEventWidget) -> i32 {
        self.date_start().cmp(&other.date_start()) as i32
    }

    pub fn sort_events(&self, other: &GcalEventWidget) -> i32 {
        let event1 = self.event().expect("GcalEventWidget has an event");
        let event2 = other.event().expect("GcalEventWidget has an event");

        let diff = event2.is_multiday() as i32 - event1.is_multiday() as i32;

        if diff != 0 {
            return diff;
        }

        let diff = self.compare_by_start_date(other);

        if diff != 0 {
            return diff;
        }

        let diff = self.compare_by_length(other);

        if diff != 0 {
            return diff;
        }

        let last_modified =
            |event: &GcalEvent| event.component().get_last_modified().and_then(|itt| gcal_date_time_from_icaltime(&itt));

        match (last_modified(&event1), last_modified(&event2)) {
            (Some(dt_time1), Some(dt_time2)) => dt_time2.cmp(&dt_time1) as i32,
            _ => 0,
        }
    }

    /// "activate" is created by `gcal_util_create_activate_signal_and_shortcuts`.
    pub fn connect_activate<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("activate", false, move |args| {
            let obj = args[0].get::<Self>().unwrap();
            f(&obj);
            None
        })
    }
}
