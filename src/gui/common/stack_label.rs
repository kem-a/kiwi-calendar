// gcal-stack-label.c
//
// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The GNOME Calendar authors

// GcalStackLabel:
//
// A wrapper for [class@Gtk.Label] which displays a string with a fixed width based
// on the widest string from an array of strings.
//
// The width is set after invoking [method@Gcal.StackLabel.compute_labels].

use std::cell::Cell;
use std::sync::OnceLock;

use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GcalStackLabel {
        pub(super) label: gtk::Label,

        pub(super) width: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalStackLabel {
        const NAME: &'static str = "GcalStackLabel";
        type Type = super::GcalStackLabel;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::AccessibleText,);

        fn class_init(klass: &mut Self::Class) {
            klass.set_accessible_role(gtk::AccessibleRole::Label);
        }
    }

    impl ObjectImpl for GcalStackLabel {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    // The contents of the label. See [property@Gtk.Label:label].
                    glib::ParamSpecString::builder("label").explicit_notify().build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "label" => self.obj().label().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "label" => self.set_label(value.get::<Option<&str>>().unwrap()),
                _ => unreachable!(),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();

            self.label.set_parent(&*obj);

            obj.update_relation(&[gtk::accessible::Relation::LabelledBy(&[self.label.upcast_ref()])]);
        }

        // C unparents in finalize; GTK expects it before the widget is finalized.
        fn dispose(&self) {
            self.label.unparent();
        }
    }

    impl WidgetImpl for GcalStackLabel {
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            if orientation == gtk::Orientation::Horizontal {
                // A label wider than the computed ones gets its own width
                let (_, label_natural_width, _, _) = self.label.measure(orientation, for_size);
                let width = self.width.get().max(label_natural_width);
                (width, width, -1, -1)
            } else {
                let (minimum, natural, _, _) = self.label.measure(orientation, for_size);
                (minimum, natural, -1, -1)
            }
        }

        fn size_allocate(&self, _width: i32, height: i32, baseline: i32) {
            let (_, label_natural_width, _, _) = self.label.measure(gtk::Orientation::Horizontal, height);

            self.label.allocate(self.width.get().max(label_natural_width), height, baseline, None);
        }
    }

    impl AccessibleImpl for GcalStackLabel {}
    // C passes a NULL iface_init: no vfunc is overridden.
    impl AccessibleTextImpl for GcalStackLabel {}

    impl GcalStackLabel {
        pub(super) fn set_label(&self, label: Option<&str>) {
            if label == Some(self.label.label().as_str()) {
                return;
            }

            self.label.set_label(label.unwrap_or(""));

            self.obj().notify("label");
        }
    }
}

glib::wrapper! {
    pub struct GcalStackLabel(ObjectSubclass<imp::GcalStackLabel>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::AccessibleText, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalStackLabel {
    /// Declared but not defined in C; the widget is built from templates.
    pub fn new() -> GcalStackLabel {
        glib::Object::new()
    }

    pub fn label(&self) -> glib::GString {
        self.imp().label.label()
    }

    pub fn set_label(&self, label: &str) {
        self.imp().set_label(Some(label));
    }

    /// Sizes the label for the widest string of `labels`.
    pub fn compute_labels(&self, labels: &gtk::StringList) {
        let imp = self.imp();
        let mut max_width = 0;

        for i in 0..labels.n_items() {
            let label = labels.string(i);
            let layout = imp.label.create_pango_layout(label.as_deref());

            let (width, _) = layout.pixel_size();
            max_width = max_width.max(width);
        }

        imp.width.set(max_width);

        self.queue_resize();
    }
}

impl Default for GcalStackLabel {
    fn default() -> Self {
        Self::new()
    }
}
