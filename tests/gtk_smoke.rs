// Checks that widget tests work: two #[gtk::test] tests creating libadwaita widgets.
use adw::prelude::*;

#[gtk::test]
fn first_widget() {
    kiwi_calendar::testing::init_gtk();
    let bin = adw::Bin::new();
    bin.set_child(Some(&gtk::Label::new(Some("a"))));
}

#[gtk::test]
fn second_widget() {
    kiwi_calendar::testing::init_gtk();
    let _ = adw::ActionRow::new();
}
