// main.c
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

use gio::prelude::*;

use kiwi_calendar::core::log::gcal_log_init;
use kiwi_calendar::gui::application::GcalApplication;
use kiwi_calendar::i18n::{self, gettext};
use kiwi_calendar::resources;

fn main() -> glib::ExitCode {
    i18n::init();
    resources::ensure_schema();
    resources::register();

    glib::set_application_name(&gettext("Calendar"));

    gcal_log_init();

    let app = GcalApplication::new();

    app.run()
}
