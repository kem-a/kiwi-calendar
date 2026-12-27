// gcal-search-model.c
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

use gio::prelude::*;
use gio::subclass::prelude::*;
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::time::{Duration, Instant};

use crate::core::event::GcalEvent;
use crate::core::range::{GcalRange, GcalRangeType};
use crate::core::timeline_subscriber::{GcalTimelineSubscriber, GcalTimelineSubscriberImpl};
use crate::search::search_hit::{GcalSearchHit, GcalSearchHitExt};
use crate::search::search_hit_event::GcalSearchHitEvent;

const MIN_RESULTS: u32 = 5;
// WAIT_FOR_RESULTS_MS (0.150) in C, compared with g_timer_elapsed() seconds
const WAIT_FOR_RESULTS: Duration = Duration::from_millis(150);

type WaitForHitsResult = gio::GioFutureResult<Result<(), glib::Error>>;

/*
 * Callbacks
 */

fn compare_search_hits_cb(hit_a: &GcalSearchHit, hit_b: &GcalSearchHit) -> Ordering {
    hit_a.priority().cmp(&hit_b.priority()).then_with(|| hit_a.compare(hit_b))
}

fn event_to_search_hit_func(item: &glib::Object) -> glib::Object {
    let event = item.downcast_ref::<GcalEvent>().expect("GcalSearchModel maps GcalEvents");

    GcalSearchHitEvent::new(event).upcast()
}

mod imp {
    use super::*;

    pub struct GcalSearchModel {
        pub(super) cancellable: RefCell<Option<gio::Cancellable>>,
        pub(super) range_start: RefCell<Option<glib::DateTime>>,
        pub(super) range_end: RefCell<Option<glib::DateTime>>,

        pub(super) map_model: gtk::MapListModel,
        pub(super) sort_model: gtk::SortListModel,

        pub(super) timer: Cell<Option<Instant>>,
        pub(super) idle_id: RefCell<Option<glib::SourceId>>,
    }

    impl Default for GcalSearchModel {
        // gcal_search_model_init(). The models are built with glib::Object, so, as in C,
        // they do not need gtk::init().
        fn default() -> Self {
            let map_model: gtk::MapListModel = glib::Object::new();
            map_model.set_map_func(event_to_search_hit_func);

            let sorter: gtk::CustomSorter = glib::Object::new();
            sorter.set_sort_func(|a, b| {
                let hit_a = a.downcast_ref::<GcalSearchHit>().unwrap();
                let hit_b = b.downcast_ref::<GcalSearchHit>().unwrap();
                compare_search_hits_cb(hit_a, hit_b).into()
            });

            let sort_model = glib::Object::builder::<gtk::SortListModel>()
                .property("model", &map_model)
                .property("sorter", &sorter)
                .build();

            Self {
                cancellable: RefCell::default(),
                range_start: RefCell::default(),
                range_end: RefCell::default(),
                map_model,
                sort_model,
                timer: Cell::default(),
                idle_id: RefCell::default(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalSearchModel {
        const NAME: &'static str = "GcalSearchModel";
        type Type = super::GcalSearchModel;
        type ParentType = glib::Object;
        type Interfaces = (GcalTimelineSubscriber, gio::ListModel);
    }

    impl ObjectImpl for GcalSearchModel {
        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();
            self.sort_model.connect_items_changed(glib::clone!(
                #[weak]
                obj,
                move |_, position, removed, added| obj.items_changed(position, removed, added)
            ));
        }
    }

    impl Drop for GcalSearchModel {
        fn drop(&mut self) {
            if let Some(cancellable) = self.cancellable.get_mut() {
                cancellable.cancel();
            }
        }
    }

    /*
     * GcalTimelineSubscriber interface
     */

    impl GcalTimelineSubscriberImpl for GcalSearchModel {
        fn range(&self) -> GcalRange {
            let range_start = self.range_start.borrow();
            let range_end = self.range_end.borrow();

            GcalRange::new(range_start.as_ref().unwrap(), range_end.as_ref().unwrap(), GcalRangeType::Default)
                .expect("search range starts before it ends")
        }

        fn set_model(&self, model: &gio::ListModel) {
            self.map_model.set_model(Some(model));
        }
    }

    /*
     * GListModel interface
     */

    impl ListModelImpl for GcalSearchModel {
        fn item_type(&self) -> glib::Type {
            GcalSearchHit::static_type()
        }

        fn n_items(&self) -> u32 {
            self.sort_model.n_items()
        }

        fn item(&self, position: u32) -> Option<glib::Object> {
            self.sort_model.item(position)
        }
    }

    impl GcalSearchModel {
        pub(super) fn check_for_search_hits(
            &self,
            cancellable: &gio::Cancellable,
            result: &mut Option<WaitForHitsResult>,
        ) -> glib::ControlFlow {
            if let Err(error) = cancellable.set_error_if_cancelled() {
                result.take().unwrap().resolve(Err(error));
            } else if self.timer.get().unwrap().elapsed() >= WAIT_FOR_RESULTS || self.sort_model.n_items() >= MIN_RESULTS {
                result.take().unwrap().resolve(Ok(()));
            } else {
                return glib::ControlFlow::Continue;
            }

            // stop_idle
            self.timer.set(None);
            self.idle_id.take();
            glib::ControlFlow::Break
        }
    }
}

glib::wrapper! {
    /// `GListModel` of `GcalSearchHit`s for the events in a range.
    pub struct GcalSearchModel(ObjectSubclass<imp::GcalSearchModel>)
        @implements GcalTimelineSubscriber, gio::ListModel;
}

impl GcalSearchModel {
    pub fn new(
        cancellable: Option<&gio::Cancellable>,
        range_start: &glib::DateTime,
        range_end: &glib::DateTime,
    ) -> GcalSearchModel {
        let model: GcalSearchModel = glib::Object::new();
        let imp = model.imp();

        imp.cancellable.replace(cancellable.cloned());
        imp.range_start.replace(Some(range_start.clone()));
        imp.range_end.replace(Some(range_end.clone()));

        model
    }

    /// `gcal_search_model_wait_for_hits` + `_finish` (the C result is always TRUE).
    /// Cancel by dropping the future.
    pub async fn wait_for_hits(&self) -> Result<(), glib::Error> {
        gio::GioFuture::new(self, |model: &GcalSearchModel, cancellable: &gio::Cancellable, result: WaitForHitsResult| {
            let imp = model.imp();

            assert!(imp.timer.get().is_none());
            assert!(imp.idle_id.borrow().is_none());

            imp.timer.set(Some(Instant::now()));

            let model = model.clone();
            let cancellable = cancellable.clone();
            let mut result = Some(result);
            let idle_id = glib::idle_add_local_full(glib::Priority::LOW, move || {
                model.imp().check_for_search_hits(&cancellable, &mut result)
            });
            imp.idle_id.replace(Some(idle_id));
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::timeline_subscriber::GcalTimelineSubscriberExt;
    use crate::search::search_hit::{GcalSearchHitImpl, GcalSearchHitImplExt};

    mod test_imp {
        use super::*;

        /// A hit with a settable priority that compares by `rank`.
        #[derive(Default)]
        pub struct GcalTestSearchHit {
            pub(super) priority: Cell<i32>,
            pub(super) rank: Cell<i32>,
        }

        #[glib::object_subclass]
        impl ObjectSubclass for GcalTestSearchHit {
            const NAME: &'static str = "GcalTestSearchHit";
            type Type = super::GcalTestSearchHit;
            type ParentType = GcalSearchHit;
        }

        impl ObjectImpl for GcalTestSearchHit {}

        impl GcalSearchHitImpl for GcalTestSearchHit {
            fn priority(&self) -> i32 {
                self.priority.get()
            }

            fn compare(&self, b: &GcalSearchHit) -> Ordering {
                match b.downcast_ref::<super::GcalTestSearchHit>() {
                    Some(b) => self.rank.cmp(&b.imp().rank),
                    None => self.parent_compare(b),
                }
            }
        }

        /// A hit that keeps every default vfunc.
        #[derive(Default)]
        pub struct GcalTestDefaultSearchHit;

        #[glib::object_subclass]
        impl ObjectSubclass for GcalTestDefaultSearchHit {
            const NAME: &'static str = "GcalTestDefaultSearchHit";
            type Type = super::GcalTestDefaultSearchHit;
            type ParentType = GcalSearchHit;
        }

        impl ObjectImpl for GcalTestDefaultSearchHit {}

        impl GcalSearchHitImpl for GcalTestDefaultSearchHit {}
    }

    glib::wrapper! {
        pub struct GcalTestSearchHit(ObjectSubclass<test_imp::GcalTestSearchHit>) @extends GcalSearchHit;
    }

    glib::wrapper! {
        pub struct GcalTestDefaultSearchHit(ObjectSubclass<test_imp::GcalTestDefaultSearchHit>) @extends GcalSearchHit;
    }

    fn test_hit(title: &str, priority: i32, rank: i32) -> GcalSearchHit {
        let hit: GcalTestSearchHit = glib::Object::new();
        hit.imp().priority.set(priority);
        hit.imp().rank.set(rank);
        hit.set_title(Some(title));
        hit.upcast()
    }

    fn sorted_titles(mut hits: Vec<GcalSearchHit>) -> Vec<String> {
        hits.sort_by(compare_search_hits_cb);
        hits.iter().map(|hit| hit.title().unwrap().to_string()).collect()
    }

    fn utc(year: i32, month: i32, day: i32) -> glib::DateTime {
        glib::DateTime::from_utc(year, month, day, 0, 0, 0.0).unwrap()
    }

    #[test]
    fn search_hit_vfuncs_dispatch_and_chain_up() {
        crate::testing::init();

        let a = test_hit("a", 3, 7);
        let b = test_hit("b", 0, 2);
        assert_eq!(a.priority(), 3);
        assert_eq!(a.compare(&b), Ordering::Greater);
        assert_eq!(b.compare(&a), Ordering::Less);

        // Unknown hit types chain up to the base class, where all are equal
        let default_hit: GcalTestDefaultSearchHit = glib::Object::new();
        assert_eq!(a.compare(&default_hit), Ordering::Equal);
        assert_eq!(default_hit.priority(), 0);
        assert_eq!(default_hit.compare(&a), Ordering::Equal);
        assert_eq!(GcalSearchHit::new().compare(&a), Ordering::Equal);
    }

    #[test]
    fn search_hits_sort_by_priority_then_compare() {
        crate::testing::init();

        let low_rank_high_priority = test_hit("p1-r0", 1, 0);
        let high_rank = test_hit("p0-r5", 0, 5);
        assert_eq!(compare_search_hits_cb(&low_rank_high_priority, &high_rank), Ordering::Greater);
        assert_eq!(compare_search_hits_cb(&high_rank, &low_rank_high_priority), Ordering::Less);

        let hits = vec![
            test_hit("p2-r0", 2, 0),
            test_hit("p0-r9", 0, 9),
            test_hit("p1-r1", 1, 1),
            test_hit("p0-r3", 0, 3),
            test_hit("p-1-r9", -1, 9),
            test_hit("p1-r0", 1, 0),
        ];
        assert_eq!(sorted_titles(hits), ["p-1-r9", "p0-r3", "p0-r9", "p1-r0", "p1-r1", "p2-r0"]);

        // Same priority and an equal compare(): the hits are equal
        let default_hit: GcalTestDefaultSearchHit = glib::Object::new();
        assert_eq!(compare_search_hits_cb(default_hit.upcast_ref(), &GcalSearchHit::new()), Ordering::Equal);
    }

    #[test]
    fn search_model_range_and_empty_wait() {
        crate::testing::init();

        let model = GcalSearchModel::new(None, &utc(2019, 1, 1), &utc(2019, 7, 1));
        assert_eq!(model.item_type(), GcalSearchHit::static_type());
        assert_eq!(model.n_items(), 0);

        let range = GcalTimelineSubscriberExt::range(&model);
        assert_eq!(range.start(), utc(2019, 1, 1));
        assert_eq!(range.end(), utc(2019, 7, 1));
        assert_eq!(range.range_type(), GcalRangeType::Default);

        // An empty timeline model: no hits, so the wait ends on the timer
        GcalTimelineSubscriberExt::set_model(&model, gio::ListStore::new::<GcalEvent>().upcast_ref());
        let started = Instant::now();
        let result = glib::MainContext::default().block_on(model.wait_for_hits());
        assert!(result.is_ok());
        assert!(started.elapsed() >= WAIT_FOR_RESULTS);
        assert!(model.imp().timer.get().is_none());
        assert!(model.imp().idle_id.borrow().is_none());
    }

    #[test]
    fn search_model_wait_cancelled_by_drop() {
        crate::testing::init();

        let model = GcalSearchModel::new(None, &utc(2019, 1, 1), &utc(2019, 7, 1));
        let context = glib::MainContext::default();
        let _guard = context.acquire().unwrap();

        // Poll once, which starts the timer and the idle, then drop the future
        let timer = {
            let mut future = std::pin::pin!(model.wait_for_hits());
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            assert!(future.as_mut().poll(&mut cx).is_pending());
            assert!(model.imp().idle_id.borrow().is_some());
            model.imp().timer.get().unwrap()
        };

        // The idle stops on its next run, before the timer could end the wait
        while model.imp().idle_id.borrow().is_some() {
            context.iteration(true);
        }
        assert!(timer.elapsed() < WAIT_FOR_RESULTS);
        assert!(model.imp().timer.get().is_none());

        // The model can wait again
        assert!(context.block_on(model.wait_for_hits()).is_ok());
    }
}
