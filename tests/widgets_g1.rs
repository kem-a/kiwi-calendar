// Widget tests for the first GUI batch: bidi, fading label, gizmo, overflow bin (and layout),
// drop overlay, sync indicator, meeting row, calendar navigation button, event widget pool,
// calendar list, stack label, calendar row and calendar combo row.
//
// Tests that reach a module that is still a stub are ignored with the module named.

mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gsk, pango};

use common::stub_calendar::GcalStubCalendar;
use kiwi_calendar::core::calendar::{GcalCalendar, GcalCalendarExt};
use kiwi_calendar::core::event::GcalEvent;
use kiwi_calendar::gui::application::GcalApplication;
use kiwi_calendar::gui::bidi::gcal_find_base_dir;
use kiwi_calendar::gui::calendar_list::GcalCalendarList;
use kiwi_calendar::gui::calendar_navigation_button::GcalCalendarNavigationButton;
use kiwi_calendar::gui::common::calendar_combo_row::GcalCalendarComboRow;
use kiwi_calendar::gui::common::calendar_row::GcalCalendarRow;
use kiwi_calendar::gui::common::stack_label::GcalStackLabel;
use kiwi_calendar::gui::drop_overlay::GcalDropOverlay;
use kiwi_calendar::gui::event_widget_pool::GcalEventWidgetPool;
use kiwi_calendar::gui::fading_label::GcalFadingLabel;
use kiwi_calendar::gui::gizmo::GcalGizmo;
use kiwi_calendar::gui::meeting_row::GcalMeetingRow;
use kiwi_calendar::gui::overflow_bin::{GcalOverflowBin, GcalOverflowBinExt};
use kiwi_calendar::gui::overflow_bin_layout::GcalOverflowBinLayout;
use kiwi_calendar::gui::sync_indicator::GcalSyncIndicator;

fn init() {
    kiwi_calendar::testing::init_gtk();
    glib::log_set_always_fatal(glib::LogLevels::LEVEL_CRITICAL);
}

/// Runs `f` with a default `GcalApplication`, on a context of its own (see "Testing trap"
/// in docs/PORTING.md). The application is never registered, so its context does not start up and
/// needs no evolution-data-server: the manager has no calendars, timeline or search engine.
fn with_application(f: impl FnOnce()) {
    glib::MainContext::new()
        .with_thread_default(|| {
            let app = GcalApplication::new();
            app.set_default();
            f();
        })
        .unwrap();
}

/// Counts "notify::<name>" emissions.
fn count_notify(object: &impl IsA<glib::Object>, name: &str) -> Rc<Cell<u32>> {
    let count = Rc::new(Cell::new(0));
    let c = count.clone();
    object.connect_notify_local(Some(name), move |_, _| c.set(c.get() + 1));
    count
}

/// Measures both orientations, then allocates `width` x `height`.
fn measure_and_allocate(widget: &impl IsA<gtk::Widget>, width: i32, height: i32) {
    widget.measure(gtk::Orientation::Horizontal, -1);
    widget.measure(gtk::Orientation::Vertical, width);
    widget.allocate(width, height, -1, None);
}

const STUB_EVENT: &str = "BEGIN:VEVENT\n\
                          SUMMARY:Stub event\n\
                          UID:example@uid\n\
                          DTSTAMP:19970114T170000Z\n\
                          DTSTART:20180714T170000Z\n\
                          DTEND:20180715T035959Z\n\
                          END:VEVENT\n";

/*
 * gcal-bidi.c
 */

#[test]
fn bidi_base_dir() {
    assert_eq!(gcal_find_base_dir(""), pango::Direction::Neutral);
    assert_eq!(gcal_find_base_dir("Hello"), pango::Direction::Ltr);
    assert_eq!(gcal_find_base_dir("שלום"), pango::Direction::Rtl);
    assert_eq!(gcal_find_base_dir("مرحبا"), pango::Direction::Rtl);
    assert_eq!(gcal_find_base_dir("123 !? -"), pango::Direction::Neutral);
    // Leading neutral characters are skipped.
    assert_eq!(gcal_find_base_dir("12:30 שלום"), pango::Direction::Rtl);
    assert_eq!(gcal_find_base_dir("12:30 Hello שלום"), pango::Direction::Ltr);
    // fribidi counts LRE/LRO and RLE/RLO as strong, the isolates as neutral.
    assert_eq!(gcal_find_base_dir("\u{202B}abc"), pango::Direction::Rtl);
    assert_eq!(gcal_find_base_dir("\u{202E}abc"), pango::Direction::Rtl);
    assert_eq!(gcal_find_base_dir("\u{202A}שלום"), pango::Direction::Ltr);
    assert_eq!(gcal_find_base_dir("\u{2067}abc"), pango::Direction::Ltr);
    // C stops at a NUL.
    assert_eq!(gcal_find_base_dir("1\0שלום"), pango::Direction::Neutral);
}

/*
 * gcal-fading-label.c
 */

/// Snapshots `label` through its own vfunc (it is not mapped), returning the node.
fn snapshot_fading_label(label: &GcalFadingLabel) -> Option<gsk::RenderNode> {
    let snapshot = gtk::Snapshot::new();
    WidgetImpl::snapshot(label.imp(), &snapshot);
    snapshot.to_node()
}

#[gtk::test]
fn fading_label_text_and_align() {
    init();

    let label = glib::Object::new::<GcalFadingLabel>();
    let text_notify = count_notify(&label, "text");
    let align_notify = count_notify(&label, "align");

    assert_eq!(label.text(), None);
    assert_eq!(label.align(), 0.0);

    label.set_text(Some("Hello"));
    label.set_text(Some("Hello"));
    assert_eq!(label.text().as_deref(), Some("Hello"));
    assert_eq!(label.property::<Option<String>>("text").as_deref(), Some("Hello"));
    assert_eq!(text_notify.get(), 1);

    label.set_property("text", None::<&str>);
    assert_eq!(label.text(), None);
    assert_eq!(text_notify.get(), 2);

    label.set_align(2.0);
    assert_eq!(label.align(), 1.0);
    label.set_align(1.0);
    assert_eq!(align_notify.get(), 1);
    label.set_property("align", 0.25f32);
    assert_eq!(label.align(), 0.25);
    assert_eq!(align_notify.get(), 2);

    let (min, nat, min_baseline, nat_baseline) = label.measure(gtk::Orientation::Horizontal, -1);
    assert_eq!((min, nat, min_baseline, nat_baseline), (0, 0, -1, -1));

    let (min, nat, min_baseline, nat_baseline) = label.measure(gtk::Orientation::Vertical, -1);
    assert!(min > 0);
    assert_eq!(min, nat);
    assert_eq!((min_baseline, nat_baseline), (-1, -1));
}

#[gtk::test]
fn fading_label_fade() {
    init();

    let label = glib::Object::new::<GcalFadingLabel>();

    // No width: nothing is drawn.
    label.set_text(Some("Short"));
    assert!(snapshot_fading_label(&label).is_none());

    // Fits: the text node alone, no mask.
    measure_and_allocate(&label, 400, 20);
    let node = snapshot_fading_label(&label).expect("text node");
    assert_ne!(node.node_type(), gsk::RenderNodeType::MaskNode);

    // Overflows with align 0: a single fade on the right edge.
    label.set_text(Some("A rather long summary that does not fit in forty pixels"));
    measure_and_allocate(&label, 40, 20);
    let node = snapshot_fading_label(&label).expect("text node");
    assert_eq!(node.node_type(), gsk::RenderNodeType::MaskNode);
    let mask = node.downcast_ref::<gsk::MaskNode>().unwrap().mask();
    let gradient = mask.downcast_ref::<gsk::LinearGradientNode>().expect("one gradient");
    assert_eq!(gradient.start().x(), 40.0);

    // Align 0.5: fades on both edges.
    label.set_align(0.5);
    let node = snapshot_fading_label(&label).unwrap();
    let mask = node.downcast_ref::<gsk::MaskNode>().unwrap().mask();
    assert_eq!(mask.downcast_ref::<gsk::ContainerNode>().expect("two gradients").n_children(), 2);

    // RTL text flips the alignment: align 0 fades on the left edge.
    label.set_align(0.0);
    label.set_text(Some("שלום עולם, זהו טקסט ארוך מאוד שאינו נכנס בארבעים פיקסלים"));
    measure_and_allocate(&label, 40, 20);
    let node = snapshot_fading_label(&label).unwrap();
    let mask = node.downcast_ref::<gsk::MaskNode>().unwrap().mask();
    let gradient = mask.downcast_ref::<gsk::LinearGradientNode>().expect("one gradient");
    assert_eq!(gradient.start().x(), 0.0);
}

/// Iterates the default main context until `done` or about two seconds pass.
fn iterate_until(done: impl Fn() -> bool) -> bool {
    let main_context = glib::MainContext::default();
    for _ in 0..400 {
        while main_context.iteration(false) {}
        if done() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    false
}

#[gtk::test]
fn fading_label_css_changed() {
    init();

    // Text that fits is drawn as the cached node itself.
    let label = glib::Object::new::<GcalFadingLabel>();
    label.set_text(Some("Short"));
    measure_and_allocate(&label, 400, 20);
    let node = snapshot_fading_label(&label).unwrap();
    assert_eq!(snapshot_fading_label(&label).unwrap().as_ptr(), node.as_ptr());

    // GTK runs css_changed when the label is styled in a window; the override drops the
    // cached node (only it and set_text() do).
    let window = gtk::Window::new();
    window.set_child(Some(&label));
    window.present();
    assert!(iterate_until(|| label.is_mapped() && label.width() > 0), "window not mapped");
    assert_ne!(snapshot_fading_label(&label).unwrap().as_ptr(), node.as_ptr());

    window.destroy();
}

/*
 * gcal-gizmo.c
 */

#[gtk::test]
fn gizmo_funcs() {
    init();

    let gizmo = GcalGizmo::new();

    // Without functions: GTK's defaults, no focus.
    assert_eq!(gizmo.measure(gtk::Orientation::Horizontal, -1), (0, 0, -1, -1));
    assert!(!gizmo.child_focus(gtk::DirectionType::TabForward));

    gizmo.set_measure_func(|_, orientation, _| match orientation {
        gtk::Orientation::Horizontal => (10, 20, -1, -1),
        _ => (5, 7, -1, -1),
    });
    assert_eq!(gizmo.measure(gtk::Orientation::Horizontal, -1), (10, 20, -1, -1));
    assert_eq!(gizmo.measure(gtk::Orientation::Vertical, -1), (5, 7, -1, -1));

    let allocated = Rc::new(Cell::new((0, 0)));
    let a = allocated.clone();
    gizmo.set_size_allocate_func(move |_, width, height, _| a.set((width, height)));
    measure_and_allocate(&gizmo, 30, 15);
    assert_eq!(allocated.get(), (30, 15));

    let focused = Rc::new(Cell::new(None));
    let f = focused.clone();
    gizmo.set_focus_func(move |_, direction| {
        f.set(Some(direction));
        true
    });
    assert!(gizmo.child_focus(gtk::DirectionType::Down));
    assert_eq!(focused.get(), Some(gtk::DirectionType::Down));

    let snapshotted = Rc::new(Cell::new(false));
    let s = snapshotted.clone();
    gizmo.set_snapshot_func(move |_, _| s.set(true));
    WidgetImpl::snapshot(gizmo.imp(), &gtk::Snapshot::new());
    assert!(snapshotted.get());

    // Dispose unparents the children.
    let child = gtk::Label::new(Some("child"));
    child.set_parent(&gizmo);
    // SAFETY: the gizmo is not used afterwards.
    unsafe { gizmo.run_dispose() };
    assert!(child.parent().is_none());
}

/*
 * gcal-overflow-bin.c, gcal-overflow-bin-layout.c
 */

#[gtk::test]
fn overflow_bin_child() {
    init();

    let bin = GcalOverflowBin::new();
    let child_notify = count_notify(&bin, "child");
    let label = gtk::Label::new(Some("Some text"));

    bin.set_child(Some(&label));
    bin.set_child(Some(&label));
    assert_eq!(child_notify.get(), 1);
    assert_eq!(bin.child().as_ref(), Some(label.upcast_ref()));
    assert_eq!(label.parent().as_ref(), Some(bin.upcast_ref()));
    assert_eq!(bin.property::<Option<gtk::Widget>>("child").as_ref(), Some(label.upcast_ref()));

    // compute_expand follows the children.
    assert!(!bin.compute_expand(gtk::Orientation::Horizontal));
    label.set_hexpand(true);
    assert!(bin.compute_expand(gtk::Orientation::Horizontal));
    assert!(!bin.compute_expand(gtk::Orientation::Vertical));

    bin.set_child(None::<&gtk::Widget>);
    assert!(label.parent().is_none());
    assert_eq!(child_notify.get(), 2);

    // GtkBuildable: the last widget child wins.
    let builder = gtk::Builder::from_string(
        r#"<interface>
             <object class="GcalOverflowBin" id="bin">
               <property name="request-mode">width-for-height</property>
               <child><object class="GtkLabel" id="first"/></child>
               <child><object class="GtkLabel" id="second"/></child>
             </object>
           </interface>"#,
    );
    let built = builder.object::<GcalOverflowBin>("bin").unwrap();
    let second = builder.object::<gtk::Widget>("second").unwrap();
    let first = builder.object::<gtk::Widget>("first").unwrap();
    assert_eq!(built.child(), Some(second));
    assert!(first.parent().is_none());
    assert_eq!(built.request_mode(), gtk::SizeRequestMode::WidthForHeight);
}

#[gtk::test]
fn overflow_bin_measure_and_allocate() {
    init();

    let bin = GcalOverflowBin::new();
    let label = gtk::Label::new(Some("Some rather long text"));
    bin.set_child(Some(&label));

    let (child_min_w, child_nat_w, _, _) = label.measure(gtk::Orientation::Horizontal, -1);
    let (child_min_h, child_nat_h, _, _) = label.measure(gtk::Orientation::Vertical, -1);
    assert!(child_min_w > 0 && child_min_h > 0);

    // Constant size: both orientations are clamped to a minimum of 0.
    assert_eq!(bin.request_mode(), gtk::SizeRequestMode::ConstantSize);
    assert_eq!(bin.property::<gtk::SizeRequestMode>("request-mode"), gtk::SizeRequestMode::ConstantSize);
    assert_eq!(bin.measure(gtk::Orientation::Horizontal, -1), (0, child_nat_w, -1, -1));
    assert_eq!(bin.measure(gtk::Orientation::Vertical, -1), (0, child_nat_h, -1, -1));

    // Width for height: only the width is clamped.
    let mode_notify = count_notify(&bin, "request-mode");
    bin.set_request_mode(gtk::SizeRequestMode::WidthForHeight);
    bin.set_request_mode(gtk::SizeRequestMode::WidthForHeight);
    assert_eq!(mode_notify.get(), 1);
    assert_eq!(bin.request_mode(), gtk::SizeRequestMode::WidthForHeight);
    assert_eq!(bin.measure(gtk::Orientation::Horizontal, -1).0, 0);
    assert_eq!(bin.measure(gtk::Orientation::Vertical, -1).0, child_min_h);

    // Height for width: only the height is clamped.
    bin.set_property("request-mode", gtk::SizeRequestMode::HeightForWidth);
    assert_eq!(bin.request_mode(), gtk::SizeRequestMode::HeightForWidth);
    assert_eq!(bin.measure(gtk::Orientation::Horizontal, -1).0, child_min_w);
    assert_eq!(bin.measure(gtk::Orientation::Vertical, child_min_w).0, 0);

    // Allocating less than the child's minimum still gives the child its minimum.
    bin.set_request_mode(gtk::SizeRequestMode::ConstantSize);
    bin.measure(gtk::Orientation::Horizontal, -1);
    bin.measure(gtk::Orientation::Vertical, -1);
    bin.allocate(1, 1, -1, None);
    assert_eq!(bin.width(), 1);
    assert_eq!(label.width(), child_min_w);
    assert_eq!(label.height(), child_min_h);

    // And more space than that goes to the child as it is.
    bin.allocate(child_nat_w + 50, child_nat_h + 10, -1, None);
    assert_eq!(label.width(), child_nat_w + 50);
    assert_eq!(label.height(), child_nat_h + 10);
}

#[gtk::test]
fn overflow_bin_layout_children_sized_independently() {
    init();

    // GcalOverflowBin has one child, so put the layout on a plain container with two.
    let parent = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    parent.set_layout_manager(Some(glib::Object::new::<GcalOverflowBinLayout>()));
    let big = gtk::Label::new(Some("Some rather long text"));
    let small = gtk::Label::new(Some("x"));
    parent.append(&big);
    parent.append(&small);

    let (big_min_w, _, _, _) = big.measure(gtk::Orientation::Horizontal, -1);
    let (small_min_w, _, _, _) = small.measure(gtk::Orientation::Horizontal, -1);
    let (small_min_h, _, _, _) = small.measure(gtk::Orientation::Vertical, -1);
    assert!(big_min_w > small_min_w);

    // The big child grows past the allocation; the small one does not inherit that.
    measure_and_allocate(&parent, 1, 1);
    assert_eq!(big.width(), big_min_w);
    assert_eq!(small.width(), small_min_w);
    assert_eq!(small.height(), small_min_h);
}

/*
 * gcal-drop-overlay.c
 */

#[gtk::test]
fn drop_overlay() {
    init();

    let drop_overlay = glib::Object::new::<GcalDropOverlay>();
    let child = gtk::Label::new(Some("child"));
    let overlayed = gtk::Label::new(Some("overlayed"));

    // AdwBin's child is the internal overlay; "child" is the overlay's child.
    let overlay = drop_overlay.upcast_ref::<adw::Bin>().child().and_downcast::<gtk::Overlay>().unwrap();
    assert_eq!(drop_overlay.property::<Option<gtk::Widget>>("child"), None);

    drop_overlay.set_property("child", &child);
    drop_overlay.set_property("overlayed", &overlayed);
    assert_eq!(overlay.child().as_ref(), Some(child.upcast_ref()));
    assert_eq!(drop_overlay.property::<Option<gtk::Widget>>("child").as_ref(), Some(child.upcast_ref()));
    assert_eq!(drop_overlay.property::<Option<gtk::Widget>>("overlayed").as_ref(), Some(overlayed.upcast_ref()));

    let revealer = overlayed.parent().and_downcast::<gtk::Revealer>().unwrap();
    assert!(!revealer.is_visible());
    assert!(!revealer.can_target());
    assert!(!revealer.reveals_child());
    assert_eq!(revealer.transition_type(), gtk::RevealerTransitionType::Crossfade);

    let drop_target = gtk::DropTarget::new(glib::types::Type::STRING, gtk::gdk::DragAction::COPY);
    drop_overlay.set_drop_target(&drop_target);
    // No drop in progress: notifying hides the overlay after the transition.
    drop_target.notify("current-drop");
    assert!(!revealer.reveals_child());
    assert!(!child.has_css_class("blurred"));

    // A new drop target replaces the old one, which no longer drives the overlay.
    let new_drop_target = gtk::DropTarget::new(glib::types::Type::STRING, gtk::gdk::DragAction::COPY);
    drop_overlay.set_drop_target(&new_drop_target);
    child.add_css_class("blurred");
    drop_target.notify("current-drop");
    assert!(child.has_css_class("blurred"));
    new_drop_target.notify("current-drop");
    assert!(!child.has_css_class("blurred"));
}

/*
 * gcal-sync-indicator.c
 */

#[gtk::test]
fn sync_indicator() {
    init();

    with_application(|| {
        let indicator = glib::Object::new::<GcalSyncIndicator>();
        assert_eq!(indicator.css_name(), "syncindicator");
        let stack = indicator.child().and_downcast::<gtk::Stack>().unwrap();
        assert_eq!(stack.visible_child_name().as_deref(), Some("empty"));
    });
}

/*
 * gcal-meeting-row.c
 */

/// The row's join button, found through the template's widget tree.
fn join_button(row: &GcalMeetingRow) -> gtk::Button {
    row.child().and_then(|b| b.last_child()).and_downcast::<gtk::Button>().unwrap()
}

#[gtk::test]
fn meeting_row_template_and_signal() {
    init();

    // GObject sets the construct-only "url" to NULL, so set_up_meeting() runs, as in C.
    let row = glib::Object::new::<GcalMeetingRow>();
    assert_eq!(row.css_name(), "meetingrow");
    assert!(!row.is_activatable());
    assert!(!row.is_selectable());
    assert_eq!(row.property::<Option<String>>("url"), None);

    let urls = Rc::new(RefCell::new(Vec::new()));
    let u = urls.clone();
    row.connect_join_meeting(move |_, url| u.borrow_mut().push(url.to_owned()));

    row.emit_by_name::<()>("join-meeting", &[&"https://meet.example.com/abc"]);

    // The template callback emits "join-meeting" with the (unset) URL.
    let button = join_button(&row);
    assert!(button.has_css_class("suggested-action"));
    button.emit_clicked();

    assert_eq!(*urls.borrow(), ["https://meet.example.com/abc", ""]);
}

#[gtk::test]
fn meeting_row_with_url() {
    init();

    let url = "https://meet.google.com/abc-defg-hij";
    let row = GcalMeetingRow::new(url);
    assert_eq!(row.property::<Option<String>>("url").as_deref(), Some(url));

    let urls = Rc::new(RefCell::new(Vec::new()));
    let u = urls.clone();
    row.connect_join_meeting(move |_, url| u.borrow_mut().push(url.to_owned()));
    join_button(&row).emit_clicked();
    assert_eq!(*urls.borrow(), [url]);

    let labels = row.child().and_then(|b| b.first_child()).unwrap();
    let title = labels.first_child().and_downcast::<gtk::Label>().unwrap();
    let subtitle = labels.last_child().and_downcast::<gtk::Label>().unwrap();
    assert_eq!(title.label(), "Google Meet");
    assert_eq!(subtitle.label(), format!("<a title=\"{url}\" href=\"{url}\">{url}</a>"));
}

#[gtk::test]
fn meeting_row_escapes_url() {
    init();

    let url = "https://meet.google.com/abc-defg-hij?authuser=0&hs=1";
    let row = GcalMeetingRow::new(url);

    // The URL is escaped in the markup, so the subtitle shows it as is.
    let labels = row.child().and_then(|b| b.first_child()).unwrap();
    let subtitle = labels.last_child().and_downcast::<gtk::Label>().unwrap();
    assert_eq!(subtitle.text(), url);
}

/*
 * gcal-calendar-navigation-button.c
 */

#[gtk::test]
fn calendar_navigation_button() {
    init();

    // The template holds a GcalDateChooser, which reads the week start from the context.
    with_application(|| {
        let button = glib::Object::new::<GcalCalendarNavigationButton>();
        let stack = button.child().and_downcast::<gtk::Stack>().unwrap();
        let menu_button = stack.child_by_name("active").and_downcast::<gtk::MenuButton>().unwrap();
        assert_eq!(stack.visible_child_name().as_deref(), Some("active"));
        // "active" starts at its default, matching the visible page.
        assert!(button.property::<bool>("active"));

        let date = glib::DateTime::from_local(2025, 3, 14, 0, 0, 0.0).unwrap();
        button.set_property("active-date", &date);
        assert_eq!(button.property::<glib::DateTime>("active-date"), date);
        assert_eq!(menu_button.label().unwrap(), date.format("%OB %Y").unwrap());

        button.set_property("active", false);
        assert!(!button.property::<bool>("active"));
        assert_eq!(stack.visible_child_name().as_deref(), Some("inactive"));

        button.set_property("active", true);
        assert_eq!(stack.visible_child_name().as_deref(), Some("active"));
    });
}

/*
 * gcal-event-widget-pool.c
 */

#[gtk::test]
fn event_widget_pool_reuse() {
    init();

    with_application(|| {
        let component = eds::ECalComponent::new_from_string(STUB_EVENT).unwrap();
        let calendar = GcalStubCalendar::new().unwrap();
        let event = GcalEvent::new(Some(&calendar), &component).unwrap();

        let pool = GcalEventWidgetPool::new();

        let widget = pool.take_or_create(&event);
        assert_eq!(widget.event().as_ref(), Some(&event));

        widget.set_visible(false);
        pool.reclaim(&widget);
        assert!(widget.is_visible());
        assert_eq!(widget.event(), None);

        // The last reclaimed widget is handed out first.
        let again = pool.take_or_create(&event);
        assert_eq!(again, widget);
        assert_eq!(again.event().as_ref(), Some(&event));
    });
}

/*
 * gcal-calendar-list.c
 */

#[gtk::test]
fn calendar_list() {
    init();

    with_application(|| {
        let list = glib::Object::new::<GcalCalendarList>();
        let scrolled = list.child().and_downcast::<gtk::ScrolledWindow>().unwrap();
        assert!(scrolled.propagates_natural_height());
    });
}

/// Every descendant of type `T`, depth first.
fn find_all<T: IsA<gtk::Widget>>(widget: &impl IsA<gtk::Widget>) -> Vec<T> {
    let mut found = Vec::new();
    let mut child = widget.as_ref().first_child();
    while let Some(c) = child {
        if let Some(t) = c.downcast_ref::<T>() {
            found.push(t.clone());
        }
        found.extend(find_all::<T>(&c));
        child = c.next_sibling();
    }
    found
}

/// Whether `accessible` has the "checked" state `checked`.
fn has_checked_state(accessible: &impl IsA<gtk::Accessible>, checked: bool) -> bool {
    use glib::translate::ToGlibPtr;

    let value = if checked { gtk::ffi::GTK_ACCESSIBLE_TRISTATE_TRUE } else { gtk::ffi::GTK_ACCESSIBLE_TRISTATE_FALSE };

    // SAFETY: a live accessible; the returned message (NULL on a match) is freed here.
    unsafe {
        let message = gtk::ffi::gtk_test_accessible_check_state(
            accessible.upcast_ref::<gtk::Accessible>().to_glib_none().0,
            gtk::ffi::GTK_ACCESSIBLE_STATE_CHECKED,
            value,
        );
        let matches = message.is_null();
        glib::ffi::g_free(message.cast());
        matches
    }
}

#[gtk::test]
fn calendar_list_follows_calendar() {
    init();

    with_application(|| {
        use eds::{ESourceExtManual, ESourceSelectableExt};

        let calendar = GcalStubCalendar::new().unwrap();
        calendar.set_name("Personal");
        let selectable: eds::ESourceSelectable = calendar.source().get_extension("Calendar");
        selectable.set_selected(true);

        // The manager's calendars model is a GListStore; the stub stands in for a real calendar.
        let manager = kiwi_calendar::utils::utils::gcal_default_application().context().manager();
        manager.calendars_model().downcast::<gio::ListStore>().unwrap().append(&calendar);

        let list = glib::Object::new::<GcalCalendarList>();
        let listbox = find_all::<gtk::ListBox>(&list).pop().unwrap();
        let row = listbox.row_at_index(0).unwrap();
        let label = find_all::<gtk::Label>(&row).pop().unwrap();
        assert_eq!(label.label(), "Personal");
        assert!(has_checked_state(&row, true));

        // The checked state follows the calendar, not only activation.
        selectable.set_selected(false);
        calendar.notify("visible");
        assert!(has_checked_state(&row, false));

        // The label follows renames.
        calendar.set_name("Work");
        assert_eq!(label.label(), "Work");
        assert_eq!(label.tooltip_text().as_deref(), Some("Work"));
    });
}

/*
 * gcal-stack-label.c
 */

#[gtk::test]
fn stack_label() {
    init();

    let stack_label = GcalStackLabel::new();
    let label_notify = count_notify(&stack_label, "label");
    assert_eq!(stack_label.accessible_role(), gtk::AccessibleRole::Label);

    let labels = gtk::StringList::new(&["Mon", "Wednesday", "Fri"]);
    stack_label.compute_labels(&labels);

    let widest = gtk::Label::new(Some("Wednesday")).measure(gtk::Orientation::Horizontal, -1).1;
    let (min, nat, _, _) = stack_label.measure(gtk::Orientation::Horizontal, -1);
    assert_eq!((min, nat), (widest, widest));

    stack_label.set_label("Mon");
    stack_label.set_label("Mon");
    assert_eq!(stack_label.label(), "Mon");
    assert_eq!(label_notify.get(), 1);
    assert_eq!(stack_label.measure(gtk::Orientation::Horizontal, -1).0, widest);
    let (min_h, _, _, _) = stack_label.measure(gtk::Orientation::Vertical, -1);
    assert!(min_h > 0);

    // Switching labels keeps the width; allocation fits every label.
    for text in ["Wednesday", "Fri", "Mon"] {
        stack_label.set_property("label", text);
        assert_eq!(stack_label.property::<String>("label"), text);
        assert_eq!(stack_label.measure(gtk::Orientation::Horizontal, -1).1, widest);
        measure_and_allocate(&stack_label, widest, min_h);
    }
    assert_eq!(label_notify.get(), 4);

    let inner = stack_label.first_child().and_downcast::<gtk::Label>().unwrap();
    assert_eq!(inner.width(), widest);
    assert_eq!(inner.label(), "Mon");
}

#[gtk::test]
fn stack_label_wider_than_computed() {
    init();

    let stack_label = GcalStackLabel::new();
    stack_label.compute_labels(&gtk::StringList::new(&["Mon"]));

    // A label that is not among the computed ones is sized for itself.
    stack_label.set_label("Wednesday");
    let wednesday = gtk::Label::new(Some("Wednesday")).measure(gtk::Orientation::Horizontal, -1).1;
    assert_eq!(stack_label.measure(gtk::Orientation::Horizontal, -1).1, wednesday);

    let (min_h, _, _, _) = stack_label.measure(gtk::Orientation::Vertical, -1);
    measure_and_allocate(&stack_label, wednesday, min_h);
    let inner = stack_label.first_child().and_downcast::<gtk::Label>().unwrap();
    assert_eq!(inner.width(), wednesday);
}

/*
 * gcal-calendar-row.c
 */

#[gtk::test]
fn calendar_row_template() {
    init();

    // GObject sets the construct-only "calendar" to NULL, and set_calendar() emits the C
    // critical for it. Everything else works without a calendar.
    glib::log_set_always_fatal(glib::LogLevels::LEVEL_ERROR);
    let row = glib::Object::new::<GcalCalendarRow>();
    glib::log_set_always_fatal(glib::LogLevels::LEVEL_CRITICAL);
    let header_box = row.child().and_downcast::<gtk::Box>().unwrap();

    assert_eq!(row.first_suffix_child(), None);
    let suffix = gtk::Button::new();
    row.add_suffix(&suffix);
    assert_eq!(row.first_suffix_child().as_ref(), Some(suffix.upcast_ref()));
    assert!(suffix.parent().unwrap().is_visible());

    row.add_header_class();
    assert!(header_box.has_css_class("header"));
    row.remove_header_class();
    assert!(!header_box.has_css_class("header"));

    // The title label follows AdwPreferencesRow:title.
    row.set_title("Personal");
    let title_label = header_box.first_child().and_then(|w| w.next_sibling()).and_downcast::<gtk::Label>().unwrap();
    assert_eq!(title_label.label(), "Personal");
}

#[gtk::test]
fn calendar_row_with_calendar() {
    init();

    let calendar = GcalStubCalendar::new().unwrap();
    calendar.set_name("Stub calendar");
    let row = GcalCalendarRow::new(&calendar);
    assert_eq!(row.calendar(), calendar);
    assert_eq!(row.title(), "Stub calendar");

    let header_box = row.child().unwrap();
    let visibility_image = header_box.last_child().and_then(|b| b.first_child()).unwrap();

    // The stub calendar skips GcalCalendar's initable, which connects the source handlers and
    // caches "visible" (as in C), so drive the source extension and the notification directly.
    use eds::{ESourceExtManual, ESourceSelectableExt};
    let selectable: eds::ESourceSelectable = calendar.source().get_extension("Calendar");
    selectable.set_selected(true);
    calendar.notify("visible");
    assert!(!visibility_image.is_visible());
    selectable.set_selected(false);
    calendar.notify("visible");
    assert!(visibility_image.is_visible());
}

/*
 * gcal-calendar-combo-row.c
 */

#[gtk::test]
fn calendar_combo_row_without_calendars() {
    init();

    let row = GcalCalendarComboRow::new();
    let calendar_notify = count_notify(&row, "calendar");

    // No model: nothing selected, set_calendar() returns early.
    assert_eq!(row.calendar(), None);
    row.set_calendar(None);
    assert_eq!(calendar_notify.get(), 0);
    assert_eq!(row.property::<Option<GcalCalendar>>("calendar"), None);

    // An empty model: nothing matched, so no notification.
    row.set_model(Some(&gio::ListStore::new::<GcalCalendar>()));
    row.set_property("calendar", None::<&GcalCalendar>);
    assert_eq!(calendar_notify.get(), 0);
    assert_eq!(row.calendar(), None);
}

#[gtk::test]
fn calendar_combo_row_with_calendars() {
    init();

    let first = GcalStubCalendar::new().unwrap();
    let second = GcalStubCalendar::new().unwrap();
    let model = gio::ListStore::new::<GcalCalendar>();
    model.extend_from_slice(&[first.clone(), second.clone()]);

    let row = GcalCalendarComboRow::new();
    row.set_model(Some(&model));
    assert_eq!(row.calendar().as_ref(), Some(&first));

    row.set_calendar(Some(&second));
    assert_eq!(row.selected(), 1);
    assert_eq!(row.calendar().as_ref(), Some(&second));
}

#[gtk::test]
fn calendar_combo_row_rebinds_one_row() {
    init();

    let model = gio::ListStore::new::<GcalCalendar>();
    model.extend_from_slice(&[GcalStubCalendar::new().unwrap(), GcalStubCalendar::new().unwrap()]);

    let row = GcalCalendarComboRow::new();
    let factory = row.factory().and_downcast::<gtk::SignalListItemFactory>().unwrap();
    let items = Rc::new(RefCell::new(Vec::new()));
    let i = items.clone();
    factory.connect_bind(move |_, item| i.borrow_mut().push(item.downcast_ref::<gtk::ListItem>().unwrap().clone()));

    // List items are set up and bound once rooted.
    row.set_model(Some(&model));
    let window = gtk::Window::new();
    window.set_child(Some(&row));
    measure_and_allocate(&row, 300, 60);
    let bound = items.borrow().clone();
    assert!(!bound.is_empty());

    // A list item may be unbound and bound again; it keeps one calendar row.
    for item in &bound {
        factory.emit_by_name::<()>("unbind", &[item]);
        factory.emit_by_name::<()>("bind", &[item]);
        assert_eq!(find_all::<GcalCalendarRow>(&item.child().unwrap()).len(), 1);
    }

    window.destroy();
}
