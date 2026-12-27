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
use std::collections::HashMap;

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

        pub(super) rows: RefCell<HashMap<gtk::ListBoxRow, GcalCalendar>>,

        /// The calendar to delete unless the user presses "Undo", and the toast that offers it.
        pub(super) pending_removal: RefCell<Option<(adw::Toast, GcalCalendar)>>,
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
            if self.rows.borrow().values().any(|c| c == calendar) {
                return;
            }

            let row = self.make_calendar_row(calendar);
            // First, as append() sorts the row in
            self.rows.borrow_mut().insert(row.clone().upcast(), calendar.clone());
            self.listbox.append(&row);
        }

        fn remove_calendar(&self, calendar: &GcalCalendar) {
            let row = self.rows.borrow().iter().find(|(_, c)| *c == calendar).map(|(row, _)| row.clone());

            if let Some(row) = row {
                self.listbox.remove(&row);
                self.rows.borrow_mut().remove(&row);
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

        /// Deletes the calendar whose removal was not undone, if any.
        fn finish_pending_removal(&self) {
            if let Some((_, calendar)) = self.pending_removal.take() {
                self.delete_calendar(&calendar);
            }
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

        fn on_toast_dismissed_cb(&self, toast: &adw::Toast) {
            // Not from an older toast
            if self.pending_removal.borrow().as_ref().is_some_and(|(pending, _)| pending == toast) {
                self.finish_pending_removal();
            }
        }

        fn on_toast_button_clicked_cb(&self) {
            if let Some((_, calendar)) = self.pending_removal.take() {
                calendar.set_visible(true);
                self.add_calendar(&calendar);
            }
        }

        fn listbox_sort_func(&self, row1: &gtk::ListBoxRow, row2: &gtk::ListBoxRow) -> Ordering {
            let rows = self.rows.borrow();
            let (calendar1, calendar2) = (&rows[row1], &rows[row2]);

            let parent_name =
                |calendar: &GcalCalendar| calendar.parent_source().and_then(|parent| parent.get_display_name());

            ascii_strcasecmp(&calendar1.name().unwrap_or_default(), &calendar2.name().unwrap_or_default())
                .then_with(|| parent_name(calendar1).cmp(&parent_name(calendar2)))
        }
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
            let calendar = this.imp().rows.borrow().get(row).cloned();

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
            let toast = self.pending_removal.borrow().as_ref().map(|(toast, _)| toast.clone());
            self.finish_pending_removal();
            if let Some(toast) = toast {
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
            let page = self.obj().downgrade();
            toast.connect_dismissed(move |toast| {
                if let Some(page) = page.upgrade() {
                    page.imp().on_toast_dismissed_cb(toast);
                }
            });

            let page = self.obj().downgrade();
            toast.connect_button_clicked(move |_| {
                if let Some(page) = page.upgrade() {
                    page.imp().on_toast_button_clicked_cb();
                }
            });
            self.toast_overlay.add_toast(toast.clone());

            self.pending_removal.replace(Some((toast, calendar.clone())));

            calendar.set_visible(false);
        }
    }

    /*
     * GtkWidget overrides
     */

    impl WidgetImpl for GcalCalendarsPage {
        fn unmap(&self) {
            self.finish_pending_removal();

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

            self.listbox.set_sort_func(glib::clone!(
                #[weak(rename_to = this)]
                self,
                #[upgrade_or]
                gtk::Ordering::Equal,
                move |row1, row2| this.listbox_sort_func(row1, row2).into()
            ));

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
