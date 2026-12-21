// gcal-new-local-calendar-page.c
//
// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2019 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
// SPDX-FileCopyrightText: 2026 The GNOME Calendar authors

use std::cell::RefCell;

use adw::prelude::*;
use adw::subclass::prelude::*;
use eds::prelude::*;

use crate::gui::calendar_management::calendar_management_page::{
    GcalCalendarManagementPage, GcalCalendarManagementPageExt, GcalCalendarManagementPageImpl,
};
use crate::i18n::{c_format, ngettext, pgettext};
use crate::utils::utils::gcal_default_application;

/// `g_strstrip`: removes leading and trailing ASCII whitespace.
fn g_strstrip(s: &str) -> &str {
    s.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r'))
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/calendar-management/gcal-new-local-calendar-page.ui")]
    pub struct GcalNewLocalCalendarPage {
        #[template_child]
        pub(super) add_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub(super) local_calendar_color_button: TemplateChild<gtk::ColorDialogButton>,
        #[template_child]
        pub(super) local_calendar_name_row: TemplateChild<adw::EntryRow>,

        pub(super) local_source: RefCell<Option<eds::ESource>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalNewLocalCalendarPage {
        const NAME: &'static str = "GcalNewLocalCalendarPage";
        type Type = super::GcalNewLocalCalendarPage;
        type ParentType = adw::NavigationPage;
        type Interfaces = (GcalCalendarManagementPage,);

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl GcalNewLocalCalendarPage {
        /*
         * Auxiliary methods
         */

        fn update_add_button(&self) {
            let valid = self.local_source.borrow().is_some();
            self.add_button.set_sensitive(valid);

            let mut n_calendars: u32 = 0;
            if self.local_source.borrow().is_some() {
                n_calendars += 1;
            }

            let add_button_label = if n_calendars > 0 {
                c_format(&ngettext("Add Calendar", "Add %1$u Calendars", n_calendars), &[&n_calendars])
            } else {
                pgettext("button", "Add Calendar")
            };

            self.add_button.set_label(&add_button_label);
        }

        fn update_local_source(&self) {
            self.local_source.replace(None);

            let text = self.local_calendar_name_row.text();
            let calendar_name = g_strstrip(&text);

            if !calendar_name.is_empty() {
                let color = self.local_calendar_color_button.rgba();
                let color_string = color.to_str();

                // Create the new source and add the needed extensions
                let source = eds::ESource::new_scratch().expect("a new scratch source");
                source.set_parent(Some("local-stub"));
                source.set_display_name(calendar_name);

                let ext = source.get_extension::<eds::ESourceCalendar>(eds::E_SOURCE_EXTENSION_CALENDAR);
                ext.set_backend_name(Some("local"));
                ext.set_color(Some(&color_string));

                ext.set_backend_name(Some("local"));

                self.local_source.replace(Some(source));
            }

            self.update_add_button();
        }
    }

    #[gtk::template_callbacks]
    impl GcalNewLocalCalendarPage {
        /*
         * Callbacks
         */

        #[template_callback]
        fn on_add_button_clicked_cb(_button: &gtk::Button, this: &super::GcalNewLocalCalendarPage) {
            let context = gcal_default_application().context();
            let manager = context.manager();

            // Commit the new source once; nothing is left to add
            let local_source = this.imp().local_source.take();
            if let Some(local_source) = local_source {
                manager.save_source(&local_source);
            }
            this.imp().update_add_button();

            this.switch_page("calendars", None);
        }

        #[template_callback]
        fn on_local_calendar_name_row_text_changed_cb(
            _entry_row: &adw::EntryRow,
            _pspec: &glib::ParamSpec,
            this: &super::GcalNewLocalCalendarPage,
        ) {
            this.imp().update_local_source();
        }

        #[template_callback]
        fn on_local_calendar_color_button_rgba_changed_cb(
            _chooser: &gtk::ColorDialogButton,
            _pspec: &glib::ParamSpec,
            this: &super::GcalNewLocalCalendarPage,
        ) {
            this.imp().update_local_source();
        }
    }

    /*
     * GcalCalendarManagementPage iface
     */

    impl GcalCalendarManagementPageImpl for GcalNewLocalCalendarPage {
        fn deactivate(&self) {
            self.local_source.replace(None);
            self.update_add_button();

            self.local_calendar_name_row.set_text("");
        }
    }

    /*
     * GObject overrides
     */

    impl ObjectImpl for GcalNewLocalCalendarPage {
        fn dispose(&self) {
            self.dispose_template();
        }
    }

    impl WidgetImpl for GcalNewLocalCalendarPage {}
    impl NavigationPageImpl for GcalNewLocalCalendarPage {}
}

glib::wrapper! {
    pub struct GcalNewLocalCalendarPage(ObjectSubclass<imp::GcalNewLocalCalendarPage>)
        @extends adw::NavigationPage, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, GcalCalendarManagementPage;
}
