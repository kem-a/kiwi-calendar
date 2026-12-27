// gcal-search-engine.c
//
// Copyright 2019 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

use glib::prelude::*;
use glib::subclass::prelude::*;
use std::cell::{OnceCell, RefCell};

use crate::core::calendar::GcalCalendarExt;
use crate::core::timeline::GcalTimeline;
use crate::search::search_model::GcalSearchModel;
use crate::utils::utils::gcal_default_application;

const G_LOG_DOMAIN: &str = "GcalSearchEngine";

/// Months searched before and after now.
const SEARCH_RANGE_MONTHS: i32 = 6;

/// Escapes `text` for a quoted string in an EDS query, as `e_sexp_encode_string()` does.
fn escape_query_string(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '"' | '\'') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GcalSearchEngine {
        pub(super) timeline: OnceCell<GcalTimeline>,
        /// The latest search, the only one subscribed to the timeline.
        pub(super) last_model: RefCell<Option<GcalSearchModel>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalSearchEngine {
        const NAME: &'static str = "GcalSearchEngine";
        type Type = super::GcalSearchEngine;
        type ParentType = glib::Object;
    }

    impl ObjectImpl for GcalSearchEngine {
        fn constructed(&self) {
            self.parent_constructed();

            /* Set up the data model */
            let timeline = glib::Object::builder::<GcalTimeline>()
                .property("expand-recurrences", false)
                .build();
            self.timeline.set(timeline).unwrap();

            let context = gcal_default_application().context();
            let manager = context.manager();
            let obj = self.obj();

            manager.connect_calendar_added(glib::clone!(
                #[weak]
                obj,
                move |_, calendar| {
                    glib::g_debug!(G_LOG_DOMAIN, "Adding calendar {} to search results", calendar.id());

                    obj.imp().timeline().add_calendar(calendar);
                }
            ));

            manager.connect_calendar_removed(glib::clone!(
                #[weak]
                obj,
                move |_, calendar| {
                    glib::g_debug!(G_LOG_DOMAIN, "Removing calendar {} from search results", calendar.id());

                    obj.imp().timeline().remove_calendar(calendar);
                }
            ));
        }
    }

    impl GcalSearchEngine {
        pub(super) fn timeline(&self) -> &GcalTimeline {
            self.timeline.get().unwrap()
        }
    }
}

glib::wrapper! {
    pub struct GcalSearchEngine(ObjectSubclass<imp::GcalSearchEngine>);
}

impl GcalSearchEngine {
    pub fn new() -> GcalSearchEngine {
        glib::Object::new()
    }

    /// The events whose summary contains `text`: a `GListModel` of `GcalSearchHit`s.
    /// Cancel by dropping the future.
    pub async fn search(&self, text: &str) -> Result<gio::ListModel, glib::Error> {
        let context = gcal_default_application().context();
        let timezone = context.timezone();
        let now = glib::DateTime::now(&timezone).expect("current time");
        let range_start = now.add_months(-SEARCH_RANGE_MONTHS).expect("search range start");
        let range_end = now.add_months(SEARCH_RANGE_MONTHS).expect("search range end");
        let model = GcalSearchModel::new(None, &range_start, &range_end);

        let timeline = self.imp().timeline();

        if let Some(last_model) = self.imp().last_model.replace(Some(model.clone())) {
            timeline.remove_subscriber(&last_model);
        }

        timeline.set_filter(Some(&format!("(contains? \"summary\" \"{}\")", escape_query_string(text))));
        timeline.add_subscriber(&model);

        model.wait_for_hits().await?;

        Ok(model.upcast())
    }
}
