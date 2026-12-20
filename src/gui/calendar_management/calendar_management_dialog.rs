// gcal-calendar-management-dialog.c
//
// Copyright (C) 2015 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::core::calendar::GcalCalendar;
use crate::gui::calendar_management::calendar_management_page::{
    GcalCalendarManagementPage, GcalCalendarManagementPageExt,
};
use crate::gui::calendar_management::calendars_page::GcalCalendarsPage;
use crate::gui::calendar_management::edit_calendar_page::GcalEditCalendarPage;
use crate::gui::calendar_management::new_local_calendar_page::GcalNewLocalCalendarPage;
use crate::gui::calendar_management::new_online_calendar_page::GcalNewOnlineCalendarPage;

/// `GCAL_RESPONSE_REMOVE_SOURCE`.
pub const GCAL_RESPONSE_REMOVE_SOURCE: i32 = 2;

mod imp {
    use super::*;

    // The C struct also has `source`, `old_default_source` and `title_bind` fields, never used.
    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/calendar-management/gcal-calendar-management-dialog.ui")]
    pub struct GcalCalendarManagementDialog {
        #[template_child]
        pub(super) navigation_view: TemplateChild<adw::NavigationView>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalCalendarManagementDialog {
        const NAME: &'static str = "GcalCalendarManagementDialog";
        type Type = super::GcalCalendarManagementDialog;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            eds::ESourceLocal::static_type();

            // Need to make sure all types are initialized so that Builder can find them.
            GcalCalendarsPage::ensure_type();
            GcalEditCalendarPage::ensure_type();
            GcalNewLocalCalendarPage::ensure_type();
            GcalNewOnlineCalendarPage::ensure_type();

            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl GcalCalendarManagementDialog {
        /*
         * Auxiliary methods
         */

        fn set_page(&self, page_name: &str, calendar: Option<&GcalCalendar>) {
            let page = self.navigation_view.find_page(page_name);
            let page = page.and_downcast::<GcalCalendarManagementPage>().expect("a calendar management page");

            GcalCalendarManagementPageExt::activate(&page, calendar);

            self.navigation_view.pop();

            if Some(page.upcast_ref::<adw::NavigationPage>()) != self.navigation_view.visible_page().as_ref() {
                self.navigation_view.push(&page);
            }
        }
    }

    #[gtk::template_callbacks]
    impl GcalCalendarManagementDialog {
        /*
         * Callbacks
         */

        #[template_callback]
        fn on_navigation_view_popped_cb(
            _navigation_view: &adw::NavigationView,
            popped_page: &adw::NavigationPage,
            _this: &super::GcalCalendarManagementDialog,
        ) {
            let popped_page = popped_page.downcast_ref::<GcalCalendarManagementPage>().expect("a calendar management page");

            popped_page.deactivate();
        }

        #[template_callback]
        fn on_page_switched_cb(
            _page: &GcalCalendarManagementPage,
            next_page: &str,
            calendar: Option<&GcalCalendar>,
            this: &super::GcalCalendarManagementDialog,
        ) {
            this.imp().set_page(next_page, calendar);
        }
    }

    impl ObjectImpl for GcalCalendarManagementDialog {
        fn constructed(&self) {
            self.parent_constructed();

            // gcal_calendar_management_dialog_init after the template
            self.set_page("calendars", None);
        }
    }

    /*
     * GtkWidget overrides
     */

    impl WidgetImpl for GcalCalendarManagementDialog {
        fn unmap(&self) {
            self.set_page("calendars", None);

            self.parent_unmap();
        }
    }

    impl AdwDialogImpl for GcalCalendarManagementDialog {}
}

glib::wrapper! {
    pub struct GcalCalendarManagementDialog(ObjectSubclass<imp::GcalCalendarManagementDialog>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl GcalCalendarManagementDialog {
    pub fn new() -> GcalCalendarManagementDialog {
        glib::Object::new()
    }
}

impl Default for GcalCalendarManagementDialog {
    fn default() -> Self {
        Self::new()
    }
}
