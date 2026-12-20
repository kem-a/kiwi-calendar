// GTK - The GIMP Toolkit
//
// Copyright (C) 2015 Red Hat, Inc.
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

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gdk;
use glib::translate::*;
use std::cell::{Cell, OnceCell, RefCell};
use std::marker::PhantomData;

use crate::core::clock::GcalClock;
use crate::core::context::GcalContext;
use crate::core::event::GcalEvent;
use crate::core::range::{GcalRange, GcalRangeType};
use crate::core::range_tree::GcalRangeTree;
use crate::core::recurrence::GcalRecurrenceModType;
use crate::core::timeline_subscriber::{GcalTimelineSubscriber, GcalTimelineSubscriberExt, GcalTimelineSubscriberImpl};
use crate::gui::common::date_chooser_day::GcalDateChooserDay;
use crate::gui::event_editor::multi_choice::GcalMultiChoice;
use crate::gui::event_widget::GcalEventWidget;
use crate::gui::gizmo::GcalGizmo;
use crate::gui::views::view::{GcalView, GcalViewExt, GcalViewImpl};
use crate::i18n::pgettext;
use crate::utils::date_time_utils::gcal_date_time_compare_date;
use crate::utils::utils::{gcal_default_application, gcal_util_get_month_name, GCAL_N_WEEKDAYS};

const ROWS: usize = 6;
const N_WEEKDAYS: usize = GCAL_N_WEEKDAYS as usize;

const MONTH_LENGTH: [[i32; 13]; 2] = [
    [0, 31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31],
    [0, 31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31],
];

/// `g_date_valid_dmy()`.
fn g_date_valid_dmy(day: i32, month: i32, year: i32) -> bool {
    // SAFETY: a pure function of its integer arguments.
    unsafe { from_glib(glib::ffi::g_date_valid_dmy(day as u8, month, year as u16)) }
}

fn decode_combined_choice_value(value: i32) -> (i32, i32, i32) {
    let d = value % 32 + 1;
    let ym = value / 32;
    let y = ym / 12;
    let m = ym % 12 + 1;

    assert!(g_date_valid_dmy(d, m, y));

    (y, m, d)
}

fn encode_combined_choice_value(year: i32, month: i32, day: i32) -> i32 {
    assert!(g_date_valid_dmy(day, month, year));
    (year * 12 + month - 1) * 32 + day - 1
}

fn compute_prev_combined_choice_value(value: i32) -> i32 {
    let (mut year, mut month, _) = decode_combined_choice_value(value);

    month -= 1;
    if month < 1 {
        month = 12;
        year -= 1;
    }

    encode_combined_choice_value(year, month, 1)
}

fn compute_next_combined_choice_value(value: i32) -> i32 {
    let (mut year, mut month, _) = decode_combined_choice_value(value);

    month += 1;
    if month > 12 {
        month = 1;
        year += 1;
    }

    encode_combined_choice_value(year, month, 1)
}

fn leap(year: u32) -> usize {
    (((year % 4) == 0 && (year % 100) != 0) || (year % 400) == 0) as usize
}

/// `g_date_time_new_local()` for dates the chooser computed itself.
fn new_local(year: i32, month: i32, day: i32) -> glib::DateTime {
    glib::DateTime::from_local(year, month, day, 0, 0, 0.0).expect("a valid local date")
}

/// `g_set_date_time()`: the value is unchanged when it is the same instant with the same
/// timezone abbreviation (compared by pointer, as GLib does).
fn set_date_time(slot: &RefCell<glib::DateTime>, new_date_time: &glib::DateTime) -> bool {
    let mut slot = slot.borrow_mut();

    let old_ptr: *mut glib::ffi::GDateTime = slot.to_glib_none().0;
    let new_ptr: *mut glib::ffi::GDateTime = new_date_time.to_glib_none().0;

    // SAFETY: both pointers are valid GDateTimes borrowed for this call.
    let unchanged = old_ptr == new_ptr
        || (*slot == *new_date_time
            && unsafe {
                glib::ffi::g_date_time_get_timezone_abbreviation(old_ptr)
                    == glib::ffi::g_date_time_get_timezone_abbreviation(new_ptr)
            });

    if unchanged {
        return false;
    }

    *slot = new_date_time.clone();
    true
}

/// 0 == sunday
fn calendar_get_weekday_name(i: i32) -> String {
    let mut loc: libc::locale_t = std::ptr::null_mut();

    if let Some(locale) = glib::getenv("LC_TIME") {
        use std::os::unix::ffi::OsStrExt;
        if let Ok(locale) = std::ffi::CString::new(locale.as_bytes()) {
            // SAFETY: `locale` is a valid C string; a null base creates a new locale object.
            loc = unsafe { libc::newlocale(libc::LC_MESSAGES_MASK, locale.as_ptr(), std::ptr::null_mut()) };
        }
    }

    // SAFETY: `loc` is null (only queries the current locale) or a valid locale object.
    let old_loc = unsafe { libc::uselocale(loc) };

    let res = match i {
        // Translators: Calendar grid abbreviation for Sunday.
        //
        // NOTE: These grid abbreviations are always shown together
        // and in order, e.g. "S M T W T F S".
        //
        // Please make sure these abbreviations match GNOME Shell's
        // abbreviations for your language.
        0 => pgettext("grid sunday", "S"),
        // Translators: Calendar grid abbreviation for Monday
        1 => pgettext("grid monday", "M"),
        // Translators: Calendar grid abbreviation for Tuesday
        2 => pgettext("grid tuesday", "T"),
        // Translators: Calendar grid abbreviation for Wednesday
        3 => pgettext("grid wednesday", "W"),
        // Translators: Calendar grid abbreviation for Thursday
        4 => pgettext("grid thursday", "T"),
        // Translators: Calendar grid abbreviation for Friday
        5 => pgettext("grid friday", "F"),
        // Translators: Calendar grid abbreviation for Saturday
        6 => pgettext("grid saturday", "S"),
        _ => unreachable!(),
    };

    // SAFETY: restores the thread's previous locale, then frees the one created above.
    unsafe {
        libc::uselocale(old_loc);

        if !loc.is_null() {
            libc::freelocale(loc);
        }
    }

    res
}

fn combine_month_year(year: i32, month: i32) -> String {
    format!("{} {}", gcal_util_get_month_name(month - 1), year)
}

fn context() -> GcalContext {
    gcal_default_application().context()
}

/// Widgets built in code by `gcal_date_chooser_init`.
struct Widgets {
    corner: gtk::Stack,
    cols: Vec<gtk::Label>,
    rows: Vec<gtk::Label>,
    days: Vec<Vec<GcalDateChooserDay>>,
    week: Vec<adw::Bin>,
}

mod imp {
    use super::*;

    #[derive(gtk::CompositeTemplate, glib::Properties)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/common/gcal-date-chooser.ui")]
    #[properties(wrapper_type = super::GcalDateChooser)]
    pub struct GcalDateChooser {
        #[template_child]
        pub(super) month_choice: TemplateChild<GcalMultiChoice>,
        #[template_child]
        pub(super) popover_month_choice: TemplateChild<GcalMultiChoice>,
        #[template_child]
        pub(super) year_choice: TemplateChild<GcalMultiChoice>,
        #[template_child]
        pub(super) combined_choice: TemplateChild<GcalMultiChoice>,

        pub(super) selected_day_widget: glib::WeakRef<GcalDateChooserDay>,
        pub(super) selected_week_widget: glib::WeakRef<adw::Bin>,

        #[template_child]
        pub(super) gizmo: TemplateChild<GcalGizmo>,
        #[template_child]
        pub(super) grid: TemplateChild<gtk::Grid>,

        widgets: OnceCell<Widgets>,

        pub(super) date: RefCell<glib::DateTime>,
        // GSignalGroup (glib's `v2_74` feature is off): the weak target and its
        // "items-changed" handler.
        model_signal_group: RefCell<Option<(glib::WeakRef<gio::ListModel>, glib::SignalHandlerId)>>,

        week_start: Cell<i32>,

        // If true, a heading is displayed
        #[property(get, set = Self::set_show_heading, explicit_notify, default = true, nick = "Show Heading", blurb = "If TRUE, a heading is displayed")]
        show_heading: Cell<bool>,
        // If true, day names are displayed
        #[property(get, set = Self::set_show_day_names, default = true, nick = "Show Day Names", blurb = "If TRUE, day names are displayed")]
        show_day_names: Cell<bool>,
        // If true, week numbers are displayed
        #[property(get, set = Self::set_show_week_numbers, default = true, nick = "Show Week Numbers", blurb = "If TRUE, week numbers are displayed")]
        show_week_numbers: Cell<bool>,
        // Whether the selected week is highlighted or not.
        #[property(get, set = Self::set_show_selected_week, default = true, nick = "Show Selected Week", blurb = "If TRUE, week numbers are displayed")]
        show_selected_week: Cell<bool>,
        // If true, events are displayed
        #[property(get, set = Self::set_show_events, default = true, nick = "Show Events", blurb = "If TRUE, events are displayed")]
        show_events: Cell<bool>,
        // If true, the month and year selectors are split
        #[property(get, set = Self::set_split_month_year, default = true, nick = "Split Month Year", blurb = "If TRUE, the month and year selectors are split")]
        split_month_year: Cell<bool>,

        update_indicators_idle_id: RefCell<Option<glib::SourceId>>,

        #[property(name = "active-date", get = Self::active_date, set = Self::set_active_date, override_interface = GcalView)]
        active_date: PhantomData<Option<glib::DateTime>>,
        #[property(name = "time-direction", get = Self::time_direction, override_interface = GcalView)]
        time_direction: PhantomData<gtk::Orientation>,
    }

    // gcal_date_chooser_init sets these before gtk_widget_init_template, so template
    // bindings start from the right values.
    impl Default for GcalDateChooser {
        fn default() -> Self {
            let date = glib::DateTime::now_local().expect("current local time");

            Self {
                month_choice: Default::default(),
                popover_month_choice: Default::default(),
                year_choice: Default::default(),
                combined_choice: Default::default(),
                selected_day_widget: Default::default(),
                selected_week_widget: Default::default(),
                gizmo: Default::default(),
                grid: Default::default(),
                widgets: OnceCell::new(),
                date: RefCell::new(date),
                model_signal_group: RefCell::new(None),
                week_start: Cell::new(0),
                show_heading: Cell::new(true),
                show_day_names: Cell::new(true),
                show_week_numbers: Cell::new(true),
                show_selected_week: Cell::new(true),
                show_events: Cell::new(true),
                split_month_year: Cell::new(true),
                update_indicators_idle_id: RefCell::new(None),
                active_date: PhantomData,
                time_direction: PhantomData,
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalDateChooser {
        const NAME: &'static str = "GcalDateChooser";
        type Type = super::GcalDateChooser;
        type ParentType = adw::Bin;
        type Interfaces = (GcalView, GcalTimelineSubscriber);

        fn class_init(klass: &mut Self::Class) {
            GcalMultiChoice::ensure_type();
            GcalGizmo::ensure_type();

            klass.bind_template();
            klass.bind_template_callbacks();

            klass.set_css_name("datechooser");
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalDateChooser {
        #[template_callback(function)]
        fn get_combined_choice_visible(show_heading: bool, split_month_year: bool) -> bool {
            show_heading && !split_month_year
        }

        #[template_callback(function)]
        fn get_split_choice_visible(show_heading: bool, split_month_year: bool) -> bool {
            show_heading && split_month_year
        }

        #[template_callback]
        fn on_combined_multi_choice_user_changed(&self) {
            let value = self.combined_choice.value();
            let (year, month, _) = decode_combined_choice_value(value);

            self.multi_choice_changed(year, month, 1);
        }

        #[template_callback]
        fn on_split_multi_choice_user_changed(&self) {
            let year = self.year_choice.value();
            let month = self.month_choice.value() + 1;

            self.multi_choice_changed(year, month, 1);
        }

        #[template_callback]
        fn on_split_multi_choice_wrapped(&self) {
            let mut year = self.year_choice.value();
            let month = self.month_choice.value() + 1;

            match month {
                1 => year += 1,
                12 => year -= 1,
                _ => unreachable!(),
            }

            self.multi_choice_changed(year, month, 1);
        }
    }

    impl GcalDateChooser {
        fn widgets(&self) -> &Widgets {
            self.widgets.get().expect("built in constructed()")
        }

        fn calendar_compute_days(&self) {
            let w = self.widgets();
            let (year, month, _) = self.date.borrow().ymd();

            let ndays_in_month = MONTH_LENGTH[leap(year as u32)][month as usize];

            let date = new_local(year, month, 1);
            let mut first_day = date.day_of_week();

            first_day = (first_day + GCAL_N_WEEKDAYS - self.week_start.get()) % GCAL_N_WEEKDAYS;
            if first_day == 0 {
                first_day = GCAL_N_WEEKDAYS;
            }

            // Compute days of previous month
            let ndays_in_prev_month = if month > 1 {
                MONTH_LENGTH[leap(year as u32)][month as usize - 1]
            } else {
                MONTH_LENGTH[leap((year - 1) as u32)][12]
            };
            let mut day = ndays_in_prev_month - first_day + 1;

            let mut other_year = year;
            let mut other_month = month - 1;
            if other_month == 0 {
                other_month = 12;
                other_year -= 1;
            }

            for col in 0..first_day as usize {
                let d = &w.days[0][col];
                d.set_date(&new_local(other_year, other_month, day));
                d.set_other_month(true);
                day += 1;
            }

            // Compute days of current month
            let mut row = first_day as usize / N_WEEKDAYS;
            let mut col = first_day as usize % N_WEEKDAYS;

            for day in 1..=ndays_in_month {
                let d = &w.days[row][col];
                d.set_date(&new_local(year, month, day));
                d.set_other_month(false);

                col += 1;
                if col == N_WEEKDAYS {
                    row += 1;
                    col = 0;
                }
            }

            // Compute days of next month

            let mut other_year = year;
            let mut other_month = month + 1;
            if other_month == 13 {
                other_month = 1;
                other_year += 1;
            }

            let mut day = 1;
            while row < ROWS {
                while col < N_WEEKDAYS {
                    let d = &w.days[row][col];
                    d.set_date(&new_local(other_year, other_month, day));
                    d.set_other_month(true);
                    day += 1;
                    col += 1;
                }
                col = 0;
                row += 1;
            }

            // update week numbers
            for row in 0..ROWS {
                let date = w.days[row][N_WEEKDAYS - 1].date().expect("set above");
                let text = format!("{}", date.week_of_year());
                w.rows[row].set_label(&text);
            }
        }

        fn calendar_init_weekday_display(&self) {
            let w = self.widgets();

            for i in 0..GCAL_N_WEEKDAYS {
                let text = calendar_get_weekday_name((i + self.week_start.get()) % GCAL_N_WEEKDAYS);
                w.cols[i as usize].set_label(&text);
            }
        }

        fn format_month_year(&self, value: i32) -> String {
            let now = glib::DateTime::now(&self.date.borrow().timezone()).expect("current time");
            let (year, month, _) = decode_combined_choice_value(value);

            if now.year() == year {
                gcal_util_get_month_name(month - 1).into()
            } else {
                combine_month_year(year, month)
            }
        }

        fn calendar_init_month_display(&self) {
            let combined_list = gtk::StringList::new(&[]);
            let month_list = gtk::StringList::new(&[]);
            let year_list = gtk::StringList::new(&[]);

            let max_year = self.year_choice.max_value();
            year_list.append(&format!("{max_year}"));

            for i in 0..12 {
                month_list.append(&gcal_util_get_month_name(i));
                // C passes `i`, so January reads month_item[-1] (out of bounds) and December
                // is missing; the list only sizes the label, so the intended month is used.
                combined_list.append(&combine_month_year(max_year, i + 1));
            }

            self.month_choice.set_string_list(&month_list);
            self.year_choice.set_string_list(&year_list);
            self.combined_choice.set_string_list(&combined_list);

            let weak = self.obj().downgrade();
            self.combined_choice.set_format_callback(move |_, value| {
                weak.upgrade().map(|obj| obj.imp().format_month_year(value)).unwrap_or_default()
            });
        }

        fn calendar_update_selected_day_display(&self) {
            let w = self.widgets();

            if let Some(selected_day_widget) = self.selected_day_widget.upgrade() {
                selected_day_widget.set_selected(false);
                self.selected_day_widget.set(None);
            }
            if let Some(selected_week_widget) = self.selected_week_widget.upgrade() {
                selected_week_widget.set_visible(false);
                self.selected_week_widget.set(None);
            }

            let date = self.date.borrow().clone();

            for row in 0..ROWS {
                for col in 0..N_WEEKDAYS {
                    let d = &w.days[row][col];

                    if gcal_date_time_compare_date(d.date().as_ref(), Some(&date)) == 0 {
                        d.set_selected(true);
                        self.selected_day_widget.set(Some(d));
                        break;
                    }
                }

                if self.selected_day_widget.upgrade().is_some() {
                    w.week[row].set_visible(self.show_selected_week.get());
                    self.selected_week_widget.set(Some(&w.week[row]));
                    break;
                }
            }
        }

        fn calendar_update_selected_day(&self) {
            let (year, month, day) = self.date.borrow().ymd();

            let month_len = MONTH_LENGTH[leap(year as u32)][month as usize];

            if month_len < day {
                let date = new_local(year, month, month_len);
                GcalViewImpl::set_date(self, &date);
            } else {
                self.calendar_update_selected_day_display();
            }
        }

        fn update_event_indicators(&self) {
            let w = self.widgets();

            let events = self.model_signal_group_dup_target();
            let events_at_range = events.map(|events| {
                let events_at_range = GcalRangeTree::<GcalEvent>::new();

                // The timeline's sort model may report G_TYPE_OBJECT as item type.
                for i in 0..events.n_items() {
                    let event = events.item(i).and_downcast::<GcalEvent>().expect("a GcalEvent");

                    events_at_range.add_range(&event.range(), event);
                }

                events_at_range
            });

            for row in 0..ROWS {
                for col in 0..N_WEEKDAYS {
                    let day = &w.days[row][col];

                    if let Some(events_at_range) = &events_at_range {
                        let date = day.date().expect("set by calendar_compute_days()");
                        let range = GcalRange::new_take(
                            date.clone(),
                            date.add_days(1).expect("a valid date"),
                            GcalRangeType::Default,
                        )
                        .expect("a valid range");

                        let n_events = events_at_range.count_entries_at_range(&range);

                        day.set_dot_visible(n_events > 0);
                    } else {
                        day.set_dot_visible(false);
                    }
                }
            }
        }

        fn queue_update_event_indicators(&self) {
            if self.update_indicators_idle_id.borrow().is_some() {
                return;
            }

            let weak = self.obj().downgrade();
            let id = glib::idle_add_local_full(glib::Priority::LOW, move || {
                if let Some(obj) = weak.upgrade() {
                    update_event_indicators_in_idle_cb(&obj);
                }
                glib::ControlFlow::Break
            });

            self.update_indicators_idle_id.replace(Some(id));
        }

        fn model_signal_group_dup_target(&self) -> Option<gio::ListModel> {
            self.model_signal_group.borrow().as_ref().and_then(|(target, _)| target.upgrade())
        }

        fn model_signal_group_set_target(&self, model: Option<&gio::ListModel>) {
            if self.model_signal_group_dup_target().as_ref() == model {
                return;
            }

            if let Some((target, handler_id)) = self.model_signal_group.take() {
                if let Some(target) = target.upgrade() {
                    target.disconnect(handler_id);
                }
            }

            let Some(model) = model else {
                return;
            };

            let weak = self.obj().downgrade();
            let handler_id = model.connect_items_changed(move |model, position, removed, added| {
                if let Some(obj) = weak.upgrade() {
                    obj.imp().on_event_model_items_changed_cb(model, position, removed, added);
                }
            });

            self.model_signal_group.replace(Some((model.downgrade(), handler_id)));
        }

        fn on_event_model_items_changed_cb(&self, _model: &gio::ListModel, _position: u32, _removed: u32, _added: u32) {
            self.queue_update_event_indicators();
        }

        fn day_selected_cb(&self, d: &GcalDateChooserDay) {
            GcalViewImpl::set_date(self, &d.date().expect("set by calendar_compute_days()"));
        }

        fn on_clock_day_changed_cb(&self) {
            // FIXME Update the widget to the new day.
        }

        fn on_week_start_day_changed_cb(&self) {
            self.obj().first_weekday_changed();
        }

        /*
         * GcalGizmo overrides
         */

        fn gcal_gizmo_focus(&self, gizmo: &GcalGizmo, direction: gtk::DirectionType) -> bool {
            if matches!(direction, gtk::DirectionType::TabForward | gtk::DirectionType::TabBackward) {
                if gizmo.focus_child().is_some() {
                    return false;
                }

                return self.selected_day_widget.upgrade().is_some_and(|day| day.grab_focus());
            }

            if matches!(direction, gtk::DirectionType::Left | gtk::DirectionType::Right) {
                let is_rtl = gizmo.direction() == gtk::TextDirection::Rtl;
                let focus_widget = gizmo.root().and_then(|root| root.focus());

                assert!(focus_widget.as_ref().is_some_and(|widget| widget.is::<GcalDateChooserDay>()));
                let focus_widget = focus_widget.unwrap();

                let forward = if is_rtl { gtk::DirectionType::Left } else { gtk::DirectionType::Right };
                let new_focus = if direction == forward {
                    focus_widget.next_sibling()
                } else {
                    focus_widget.prev_sibling()
                };

                if let Some(new_focus) = new_focus {
                    return new_focus.grab_focus();
                }
            }

            // SAFETY: the parent class of GcalGizmo is GtkWidget, whose focus vfunc is always set.
            let handled: bool = unsafe {
                let widget_class = glib::gobject_ffi::g_type_class_peek(gtk::Widget::static_type().into_glib())
                    as *const gtk::ffi::GtkWidgetClass;
                let focus = (*widget_class).focus.expect("GtkWidget focus vfunc");
                from_glib(focus(gizmo.upcast_ref::<gtk::Widget>().to_glib_none().0, direction.into_glib()))
            };

            if !handled {
                return gizmo.keynav_failed(direction);
            }

            true
        }

        fn multi_choice_changed(&self, year: i32, month: i32, day: i32) {
            let date = new_local(year, month, day);
            GcalViewImpl::set_date(self, &date);
        }

        fn on_drop_target_drop_cb(&self, value: &glib::Value) -> bool {
            let mut gdate = glib::Date::from_julian(1).expect("a valid julian day");

            let text = value.get::<Option<&str>>().ok().flatten();

            let parsed = match text {
                Some(text) => gdate.set_parse(text).is_ok(),
                None => false,
            };

            if !parsed {
                return false;
            }

            let mut year = gdate.year() as i32;
            let mut month = gdate.month().into_glib();
            let day = gdate.day() as i32;

            if !self.show_heading.get() {
                let (y, m, _) = self.date.borrow().ymd();
                year = y;
                month = m;
            }

            let date = new_local(year, month, day);
            GcalViewImpl::set_date(self, &date);

            true
        }

        /*
         * Properties
         */

        fn active_date(&self) -> Option<glib::DateTime> {
            Some(self.date.borrow().clone())
        }

        fn set_active_date(&self, date: Option<glib::DateTime>) {
            if let Some(date) = date {
                GcalViewImpl::set_date(self, &date);
            }
        }

        fn time_direction(&self) -> gtk::Orientation {
            gtk::Orientation::Vertical
        }

        fn set_show_heading(&self, setting: bool) {
            if self.show_heading.get() == setting {
                return;
            }

            self.show_heading.set(setting);

            self.obj().notify_show_heading();
        }

        fn set_show_day_names(&self, setting: bool) {
            if self.show_day_names.get() == setting {
                return;
            }

            self.show_day_names.set(setting);

            self.widgets()
                .corner
                .set_visible(self.show_day_names.get() && self.show_week_numbers.get());

            self.obj().notify_show_day_names();
        }

        fn set_show_week_numbers(&self, setting: bool) {
            if self.show_week_numbers.get() == setting {
                return;
            }

            self.show_week_numbers.set(setting);

            self.widgets()
                .corner
                .set_visible(self.show_day_names.get() && self.show_week_numbers.get());

            self.obj().notify_show_week_numbers();
        }

        fn set_show_selected_week(&self, setting: bool) {
            if self.show_selected_week.get() == setting {
                return;
            }

            self.show_selected_week.set(setting);

            self.calendar_update_selected_day_display();

            self.obj().notify_show_selected_week();
        }

        fn set_show_events(&self, setting: bool) {
            if self.show_events.get() == setting {
                return;
            }

            self.show_events.set(setting);

            self.calendar_update_selected_day_display();

            self.obj().notify_show_events();
        }

        fn set_split_month_year(&self, setting: bool) {
            if self.split_month_year.get() == setting {
                return;
            }

            self.split_month_year.set(setting);

            self.obj().notify_split_month_year();
        }
    }

    fn update_event_indicators_in_idle_cb(obj: &super::GcalDateChooser) {
        let imp = obj.imp();

        imp.update_event_indicators();
        imp.update_indicators_idle_id.replace(None);
    }

    #[glib::derived_properties]
    impl ObjectImpl for GcalDateChooser {
        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();
            let context = context();

            self.week_start.set(context.week_start_day() as i32);

            let weak = obj.downgrade();
            self.gizmo.set_focus_func(move |gizmo, direction| {
                weak.upgrade().is_some_and(|obj| obj.imp().gcal_gizmo_focus(gizmo, direction))
            });

            let mut cols = Vec::with_capacity(N_WEEKDAYS);
            for col in 0..N_WEEKDAYS {
                let label = gtk::Label::new(Some(""));

                obj.bind_property("show-day-names", &label, "visible").sync_create().build();

                label.add_css_class("weekday");

                self.grid.attach(&label, col as i32, -1, 1, 1);
                cols.push(label);
            }

            let layout_manager = self.grid.layout_manager().expect("GtkGrid has a layout manager");

            let mut rows = Vec::with_capacity(ROWS);
            let mut week = Vec::with_capacity(ROWS);
            for row in 0..ROWS {
                let label = gtk::Label::new(Some(""));

                obj.bind_property("show-week-numbers", &label, "visible").sync_create().build();

                label.add_css_class("weeknum");
                self.grid.attach(&label, -1, row as i32, 1, 1);
                rows.push(label);

                let week_bin = adw::Bin::new();
                week_bin.set_visible(false);
                week_bin.add_css_class("current-week");
                self.grid.attach(&week_bin, -1, row as i32, 8, 1);

                let layout_child = layout_manager.layout_child(&week_bin);

                obj.bind_property("show-week-numbers", &layout_child, "column")
                    .sync_create()
                    .transform_to(|_, show: bool| Some(if show { -1 } else { 0 }))
                    .build();

                obj.bind_property("show-week-numbers", &layout_child, "column-span")
                    .sync_create()
                    .transform_to(|_, show: bool| Some(if show { GCAL_N_WEEKDAYS + 1 } else { GCAL_N_WEEKDAYS }))
                    .build();

                week.push(week_bin);
            }

            // We are using a stack here to keep the week number column from shrinking
            // when all the weeks are single-digit
            let corner = gtk::Stack::new();
            self.grid.attach(&corner, -1, -1, 1, 1);

            let label = gtk::Label::new(Some(""));
            label.add_css_class("weekday");
            corner.add_named(&label, Some("weekday"));

            let label = gtk::Label::new(Some("99"));
            label.add_css_class("weeknum");
            corner.add_named(&label, Some("weeknum"));

            let day_grid = glib::Object::builder::<gtk::Grid>()
                .property("valign", gtk::Align::Fill)
                .property("halign", gtk::Align::Fill)
                .property("row-spacing", 2)
                .property("column-spacing", 2)
                .property("visible", true)
                .build();
            self.grid.attach(&day_grid, 0, 0, GCAL_N_WEEKDAYS, ROWS as i32);

            let mut days = Vec::with_capacity(ROWS);
            for row in 0..ROWS {
                let mut days_row = Vec::with_capacity(N_WEEKDAYS);
                for col in 0..N_WEEKDAYS {
                    let day = GcalDateChooserDay::new();

                    obj.bind_property("show-events", &day, "has-dot").sync_create().build();

                    let weak = obj.downgrade();
                    day.connect_clicked(move |d| {
                        if let Some(obj) = weak.upgrade() {
                            obj.imp().day_selected_cb(d);
                        }
                    });

                    day_grid.attach(&day, col as i32, row as i32, 1, 1);
                    days_row.push(day);
                }
                days.push(days_row);
            }

            let _ = self.widgets.set(Widgets { corner, cols, rows, days, week });

            self.calendar_init_month_display();
            self.calendar_init_weekday_display();

            self.calendar_compute_days();
            let (year, month, day) = self.date.borrow().ymd();
            self.year_choice.set_value(year);
            self.month_choice.set_value(month - 1);
            self.combined_choice.set_value(encode_combined_choice_value(year, month, day));
            self.calendar_update_selected_day_display();

            self.combined_choice
                .set_value_callbacks(compute_prev_combined_choice_value, compute_next_combined_choice_value);

            let drop_target = gtk::DropTarget::new(glib::Type::STRING, gdk::DragAction::COPY);
            drop_target.set_preload(true);
            // C connects this without user data, so `self` is NULL there and a drop of a
            // valid date crashes; the chooser is passed here.
            let weak = obj.downgrade();
            drop_target.connect_drop(move |_, value, _, _| {
                weak.upgrade().is_some_and(|obj| obj.imp().on_drop_target_drop_cb(value))
            });
            obj.add_controller(drop_target);

            // g_signal_connect_object(): the handlers go away with the chooser.
            let this: super::GcalDateChooser = (*obj).clone();
            context.clock().connect_closure(
                "day-changed",
                false,
                glib::closure_local!(
                    #[watch]
                    this,
                    move |_: GcalClock| this.imp().on_clock_day_changed_cb()
                ),
            );

            context.connect_closure(
                "notify::week-start-day",
                false,
                glib::closure_local!(
                    #[watch]
                    this,
                    move |_: GcalContext, _: glib::ParamSpec| this.imp().on_week_start_day_changed_cb()
                ),
            );
        }

        fn dispose(&self) {
            self.selected_day_widget.set(None);
            self.selected_week_widget.set(None);

            // C does both in finalize; the day widgets are disposed by now, so a pending
            // update would read days without dates.
            if let Some(id) = self.update_indicators_idle_id.take() {
                id.remove();
            }
            self.model_signal_group_set_target(None);
        }
    }

    impl Drop for GcalDateChooser {
        fn drop(&mut self) {
            if let Some(id) = self.update_indicators_idle_id.take() {
                id.remove();
            }
        }
    }

    impl WidgetImpl for GcalDateChooser {}
    impl BinImpl for GcalDateChooser {}

    /*
     * GcalView interface
     */

    impl GcalViewImpl for GcalDateChooser {
        fn date(&self) -> glib::DateTime {
            self.date.borrow().clone()
        }

        fn set_date(&self, date: &glib::DateTime) {
            let obj = self.obj();

            let (y1, m1, _) = self.date.borrow().ymd();
            let (y2, m2, d2) = date.ymd();

            if !set_date_time(&self.date, date) {
                return;
            }

            self.combined_choice.set_value(encode_combined_choice_value(y2, m2, d2));

            if y1 != y2 || m1 != m2 {
                self.year_choice.set_value(y2);
                self.month_choice.set_value(m2 - 1);
                self.calendar_compute_days();
                obj.range_changed();
            }

            self.calendar_update_selected_day();
            obj.notify("active-date");
        }

        fn next_date(&self) -> glib::DateTime {
            self.date.borrow().add_months(1).expect("a valid date")
        }

        fn previous_date(&self) -> glib::DateTime {
            self.date.borrow().add_months(-1).expect("a valid date")
        }

        // C leaves clear_marks unset (gcal_view_clear_marks only warns); keep it a no-op.
        fn clear_marks(&self) {}

        fn children_by_uuid(&self, _mod: GcalRecurrenceModType, _uuid: &str) -> Vec<GcalEventWidget> {
            Vec::new()
        }

        fn first_weekday_changed(&self) {
            let context = context();

            self.week_start.set(context.week_start_day() as i32);

            self.calendar_init_weekday_display();
            self.calendar_compute_days();
            self.calendar_update_selected_day_display();
        }
    }

    /*
     * GcalTimelineSubscriber implementation
     */

    impl GcalTimelineSubscriberImpl for GcalDateChooser {
        fn range(&self) -> GcalRange {
            let w = self.widgets();
            let start = w.days[0][0].date().expect("set by calendar_compute_days()");
            let end = start.add_days((ROWS * N_WEEKDAYS) as i32).expect("a valid date");

            GcalRange::new(&start, &end, GcalRangeType::Default).expect("a valid range")
        }

        fn set_model(&self, model: &gio::ListModel) {
            self.model_signal_group_set_target(Some(model));
            self.queue_update_event_indicators();
        }
    }
}

glib::wrapper! {
    pub struct GcalDateChooser(ObjectSubclass<imp::GcalDateChooser>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, GcalView, GcalTimelineSubscriber;
}

// The show-* and split-month-year getters and setters are generated from the properties.
impl GcalDateChooser {
    pub fn new() -> GcalDateChooser {
        glib::Object::new()
    }
}

impl Default for GcalDateChooser {
    fn default() -> Self {
        Self::new()
    }
}
