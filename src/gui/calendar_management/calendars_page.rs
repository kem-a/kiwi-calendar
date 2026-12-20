// gcal-calendars-page.c
//
// Copyright 2019-2020 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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
use std::cmp::Ordering;

use adw::prelude::*;
use adw::subclass::prelude::*;
use eds::prelude::*;

use crate::core::calendar::{GcalCalendar, GcalCalendarExt};
use crate::gui::calendar_management::calendar_management_page::{
    GcalCalendarManagementPage, GcalCalendarManagementPageExt, GcalCalendarManagementPageImpl,
};
use crate::i18n::{c_format, gettext};
use crate::utils::utils::{gcal_default_application, gcal_util_get_circle_paintable_from_color};

const G_LOG_DOMAIN: &str = "GcalCalendarsPage";

// Keys of the objects C stores on rows and toasts with g_object_set_data().
const CALENDAR_KEY: &str = "calendar";
const SOURCE_KEY: &str = "source";

/// The "calendar" data of a row or toast.
fn object_calendar(object: &impl IsA<glib::Object>) -> Option<GcalCalendar> {
    // SAFETY: CALENDAR_KEY only ever holds a GcalCalendar.
    unsafe { object.data::<GcalCalendar>(CALENDAR_KEY).map(|calendar| calendar.as_ref().clone()) }
}

/// `g_ascii_strcasecmp`; C passes a NULL name on (critical, 0).
fn ascii_strcasecmp(s1: &str, s2: &str) -> Ordering {
    s1.bytes().map(|b| b.to_ascii_lowercase()).cmp(s2.bytes().map(|b| b.to_ascii_lowercase()))
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/calendar-management/gcal-calendars-page.ui")]
    pub struct GcalCalendarsPage {
        #[template_child]
        pub(super) listbox: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub(super) toast_overlay: TemplateChild<adw::ToastOverlay>,

        pub(super) toast: RefCell<Option<adw::Toast>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalCalendarsPage {
        const NAME: &'static str = "GcalCalendarsPage";
        type Type = super::GcalCalendarsPage;
        type ParentType = adw::NavigationPage;
        type Interfaces = (GcalCalendarManagementPage,);

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();

            klass.install_action("calendar-management.new-local-calendar", None, |page, _, _| {
                page.on_new_local_calendar_action_activated();
            });
            klass.install_action("calendar-management.new-online-calendar", None, |page, _, _| {
                page.on_new_online_calendar_action_activated();
            });
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl GcalCalendarsPage {
        /*
         * Auxiliary methods
         */

        fn make_calendar_row(&self, calendar: &GcalCalendar) -> adw::ActionRow {
            let parent_name = calendar.parent_source().and_then(|parent| parent.dup_display_name());

            let builder =
                gtk::Builder::from_resource("/io/github/kem_a/kiwicalendar/ui/gui/calendar-management/calendar-row.ui");

            let row = builder.object::<adw::ActionRow>("row").unwrap();

            // read-only icon
            let read_only_icon = builder.object::<gtk::Widget>("read_only_icon").unwrap();
            read_only_icon.set_visible(calendar.is_read_only());

            // source color icon
            let color = calendar.color();
            let color_paintable = gcal_util_get_circle_paintable_from_color(&color, 24);
            let icon = builder.object::<gtk::Image>("icon").unwrap();
            icon.set_paintable(Some(&color_paintable));

            // source name label
            row.set_title(&calendar.name().unwrap_or_default());
            calendar.bind_property("name", &row, "title").sync_create().build();

            let listbox = self.listbox.downgrade();
            calendar.connect_notify_local(Some("name"), move |_, _| {
                if let Some(listbox) = listbox.upgrade() {
                    listbox.invalidate_sort();
                }
            });

            let weak_icon = icon.downgrade();
            calendar.connect_notify_local(Some("color"), move |calendar, _| {
                if let Some(icon) = weak_icon.upgrade() {
                    on_calendar_color_changed_cb(calendar, &icon);
                }
            });

            // visibility switch
            let sw = builder.object::<gtk::Switch>("switch").unwrap();
            calendar.bind_property("visible", &sw, "active").bidirectional().sync_create().build();

            // parent source name label
            row.set_subtitle(parent_name.as_deref().unwrap_or_default());

            row
        }

        pub(super) fn add_calendar(&self, calendar: &GcalCalendar) {
            let mut child = self.listbox.first_child();
            while let Some(c) = child {
                if object_calendar(&c).as_ref() == Some(calendar) {
                    return;
                }
                child = c.next_sibling();
            }

            let source = calendar.source();

            let row = self.make_calendar_row(calendar);
            // SAFETY: the keys hold these types only.
            unsafe {
                row.set_data(SOURCE_KEY, source);
                row.set_data(CALENDAR_KEY, calendar.clone());
            }
            self.listbox.append(&row);
        }

        fn remove_calendar(&self, calendar: &GcalCalendar) {
            let mut child = self.listbox.first_child();
            while let Some(c) = child {
                if object_calendar(&c).as_ref() == Some(calendar) {
                    self.listbox.remove(&c);
                    break;
                }
                child = c.next_sibling();
            }
        }

        fn delete_calendar(&self, calendar: &GcalCalendar) {
            let removed_source = calendar.source();

            // We don't really want to remove non-removable sources
            if !removed_source.get_removable() {
                return;
            }

            // Enable the source again to remove it's name from disabled list
            calendar.set_visible(true);

            if let Err(error) = removed_source.remove_sync(gio::Cancellable::NONE) {
                glib::g_warning!(G_LOG_DOMAIN, "[source-dialog] Error removing source: {}", error.message());
                self.add_calendar(calendar);
            }
        }

        pub(super) fn clear_toast_and_delete_calendar(&self, toast: &adw::Toast) {
            let Some(calendar) = object_calendar(toast) else {
                assert!(self.toast.borrow().is_none());
                return;
            };

            self.delete_calendar(&calendar);

            self.toast.replace(None);
        }

        /*
         * Callbacks
         */

        fn on_manager_calendar_added_cb(&self, calendar: &GcalCalendar) {
            self.add_calendar(calendar);
        }

        fn on_manager_calendar_removed_cb(&self, calendar: &GcalCalendar) {
            self.remove_calendar(calendar);
        }

        fn on_toast_button_clicked_cb(&self, toast: &adw::Toast) {
            let calendar = object_calendar(toast);
            assert!(calendar.is_some());
            let calendar = calendar.unwrap();

            calendar.set_visible(true);
            self.add_calendar(&calendar);

            // SAFETY: CALENDAR_KEY only ever holds a GcalCalendar.
            unsafe {
                toast.steal_data::<GcalCalendar>(CALENDAR_KEY);
            }

            self.toast.replace(None);
        }

        fn on_toast_dismissed_cb(&self, toast: &adw::Toast) {
            self.clear_toast_and_delete_calendar(toast);
        }
    }

    fn listbox_sort_func(row1: &gtk::ListBoxRow, row2: &gtk::ListBoxRow) -> Ordering {
        let calendar1 = object_calendar(row1).unwrap();
        let calendar2 = object_calendar(row2).unwrap();

        let retval = ascii_strcasecmp(&calendar1.name().unwrap_or_default(), &calendar2.name().unwrap_or_default());

        if retval != Ordering::Equal {
            return retval;
        }

        let parent_name1 = calendar1.parent_source().and_then(|parent| parent.get_display_name());
        let parent_name2 = calendar2.parent_source().and_then(|parent| parent.get_display_name());

        // g_strcmp0
        parent_name1.cmp(&parent_name2)
    }

    fn on_calendar_color_changed_cb(calendar: &GcalCalendar, icon: &gtk::Image) {
        let color = calendar.color();
        let color_paintable = gcal_util_get_circle_paintable_from_color(&color, 24);
        icon.set_paintable(Some(&color_paintable));
    }

    #[gtk::template_callbacks]
    impl GcalCalendarsPage {
        #[template_callback]
        fn on_listbox_row_activated_cb(_listbox: &gtk::ListBox, row: &gtk::ListBoxRow, this: &super::GcalCalendarsPage) {
            let calendar = object_calendar(row);

            this.switch_page("edit-calendar", calendar.as_ref());
        }
    }

    /*
     * GcalCalendarManagementPage iface
     */

    impl GcalCalendarManagementPageImpl for GcalCalendarsPage {
        fn activate(&self, calendar: Option<&GcalCalendar>) {
            let Some(calendar) = calendar else {
                return;
            };

            // Remove the previously deleted calendar, if any
            if let Some(toast) = self.toast.take() {
                toast.dismiss();
            }

            // Remove the listbox entry (if any)
            self.remove_calendar(calendar);

            // Create the new toast

            // TRANSLATORS: %s is a calendar name.
            let new_string = c_format(
                &gettext("Calendar “%s” removed"),
                &[&glib::markup_escape_text(&calendar.name().unwrap_or_default())],
            );

            let toast = adw::Toast::new(&new_string);
            toast.set_timeout(7);
            toast.set_button_label(Some(&gettext("_Undo")));
            // SAFETY: CALENDAR_KEY only ever holds a GcalCalendar.
            unsafe {
                toast.set_data(CALENDAR_KEY, calendar.clone());
            }

            // C connects without tracking the page
            let page = self.obj().downgrade();
            toast.connect_dismissed(move |toast| {
                if let Some(page) = page.upgrade() {
                    page.imp().on_toast_dismissed_cb(toast);
                }
            });

            let page = self.obj().downgrade();
            toast.connect_button_clicked(move |toast| {
                if let Some(page) = page.upgrade() {
                    page.imp().on_toast_button_clicked_cb(toast);
                }
            });
            self.toast_overlay.add_toast(toast.clone());

            self.toast.replace(Some(toast));

            calendar.set_visible(false);
        }
    }

    /*
     * GtkWidget overrides
     */

    impl WidgetImpl for GcalCalendarsPage {
        fn unmap(&self) {
            let toast = self.toast.borrow().clone();
            if let Some(toast) = toast {
                self.clear_toast_and_delete_calendar(&toast);
            }

            self.parent_unmap();
        }
    }

    /*
     * GObject overrides
     */

    impl ObjectImpl for GcalCalendarsPage {
        fn constructed(&self) {
            self.parent_constructed();

            // gcal_calendars_page_init after the template
            let context = gcal_default_application().context();
            let manager = context.manager();

            self.listbox.set_sort_func(|row1, row2| listbox_sort_func(row1, row2).into());

            let page = self.obj().downgrade();
            manager.connect_calendar_added(move |_, calendar| {
                if let Some(page) = page.upgrade() {
                    page.imp().on_manager_calendar_added_cb(calendar);
                }
            });

            let page = self.obj().downgrade();
            manager.connect_calendar_removed(move |_, calendar| {
                if let Some(page) = page.upgrade() {
                    page.imp().on_manager_calendar_removed_cb(calendar);
                }
            });

            for calendar in manager.calendars() {
                self.add_calendar(&calendar);
            }
        }
    }

    impl NavigationPageImpl for GcalCalendarsPage {}
}

glib::wrapper! {
    pub struct GcalCalendarsPage(ObjectSubclass<imp::GcalCalendarsPage>)
        @extends adw::NavigationPage, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, GcalCalendarManagementPage;
}

impl GcalCalendarsPage {
    fn on_new_local_calendar_action_activated(&self) {
        self.switch_page("new-local-calendar", None);
    }

    fn on_new_online_calendar_action_activated(&self) {
        self.switch_page("new-online-calendar", None);
    }
}
