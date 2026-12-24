//! A child that shows at most so much of its height.

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, Orientation};
use std::cell::{Cell, RefCell};

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Fold {
        pub child: RefCell<Option<gtk::Widget>>,
        pub most: Cell<i32>,
        pub open: Cell<bool>,
        pub cut: Cell<bool>,
        pub tell: RefCell<Option<Box<dyn Fn(bool)>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Fold {
        const NAME: &'static str = "SplashFold";
        type Type = super::Fold;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Fold {
        fn dispose(&self) {
            if let Some(c) = self.child.take() {
                c.unparent();
            }
        }
    }

    impl WidgetImpl for Fold {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, o: Orientation, size: i32) -> (i32, i32, i32, i32) {
            let Some(c) = self.child.borrow().clone() else { return (0, 0, -1, -1) };
            let (min, nat, _, _) = c.measure(o, size);
            if o == Orientation::Vertical && !self.open.get() && min > self.most.get() + 24 {
                return (self.most.get(), self.most.get(), -1, -1);
            }
            (min, nat, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            let Some(c) = self.child.borrow().clone() else { return };
            let full = c.measure(Orientation::Vertical, width).0;
            c.allocate(width, full.max(height), -1, None);
            let cut = full > height;
            if self.cut.replace(cut) != cut {
                if let Some(f) = &*self.tell.borrow() {
                    f(cut);
                }
            }
        }
    }
}

glib::wrapper! {
    pub struct Fold(ObjectSubclass<imp::Fold>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Fold {
    pub fn new(child: &impl IsA<gtk::Widget>, most: i32) -> Fold {
        let f: Fold = glib::Object::new();
        f.set_overflow(gtk::Overflow::Hidden);
        child.set_parent(&f);
        f.imp().child.replace(Some(child.clone().upcast()));
        f.imp().most.set(most);
        f
    }

    /// Hears when something is hidden, and when not any more.
    pub fn connect_cut(&self, f: impl Fn(bool) + 'static) {
        self.imp().tell.replace(Some(Box::new(f)));
    }

    /// Opens or closes; whether it is open now.
    pub fn toggle(&self) -> bool {
        let open = !self.imp().open.get();
        self.imp().open.set(open);
        self.queue_resize();
        open
    }
}
