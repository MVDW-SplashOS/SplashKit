//! An account on a real SplashCloud, from two devices:
//!   SPLASH_CLOUD=http://127.0.0.1:8080 cargo test -p splash-account --test server
//! (with SIGN_UP=open; without the variable there is nothing to do)
use gtk::glib;
use serde_json::json;
use splash_account::sync::{There, apps_of, as_value, for_device, remember, sync, App, Memory, Thing};
use splash_account::{Me, Session, Wrong};
use std::{cell::RefCell, rc::Rc};

#[test]
fn a_life() {
    let Ok(server) = std::env::var("SPLASH_CLOUD") else { return };
    glib::MainContext::default().block_on(async move {
        let email = format!("test-{}@example.org", glib::real_time());
        let (laptop, web) = (Me { name: "Laptop".into(), browser: false }, Me { name: "Web".into(), browser: true });
        let (a, code) = Session::create(&server, &email, "Ann", "a long password", &laptop).await.unwrap();
        assert_eq!(Session::create(&server, &email, "Ann", "a long password", &laptop).await.unwrap_err(), Wrong::Taken);
        assert_eq!(Session::sign_in(&server, &email, "another password", &web).await.unwrap_err(), Wrong::Password);
        assert!(Session::from_text(&a.to_text()).unwrap() == a);

        // what one keeps the other can read
        let b = Session::sign_in(&server, &email, "a long password", &web).await.unwrap();
        let v = a.put("apps", 0, Some(&json!(["org.gimp.GIMP"]))).await.unwrap();
        let (clock, items) = b.items(0).await.unwrap();
        assert_eq!((clock, items.len(), items[0].is.clone()), (v, 1, Some(("apps".into(), json!(["org.gimp.GIMP"])))));
        let w = b.put("apps", v, Some(&json!([]))).await.unwrap();
        assert_eq!(a.put("apps", v, Some(&json!(["x"]))).await, Err(Wrong::Changed));
        a.put("apps", w, None).await.unwrap();
        let (_, items) = b.items(w).await.unwrap();
        assert_eq!((items[0].id.clone(), items[0].is.clone()), (a.id("apps"), None));
        a.put("kept", 0, Some(&json!(1))).await.unwrap();

        let d = a.devices().await.unwrap();
        assert_eq!(d.iter().filter(|d| d.this).map(|d| (d.name.as_str(), d.browser)).collect::<Vec<_>>(), [("Laptop", false)]);

        // the password is changed: the other one is out, and with the new one all is there
        a.change_password("a long password", "a newer password").await.unwrap();
        assert_eq!(b.items(0).await.unwrap_err(), Wrong::SignedOut);
        let b = Session::sign_in(&server, &email, "a newer password", &web).await.unwrap();
        assert!(b.items(0).await.unwrap().1.iter().any(|i| i.is == Some(("kept".into(), json!(1)))));

        // files, larger than an item can be
        let picture: Vec<u8> = (0..2_000_000).map(|i| (i % 253) as u8).collect();
        a.put_file("one", &picture).await.unwrap();
        assert!(b.get_file("one").await.unwrap() == Some(picture));
        assert_eq!(b.get_file("two").await, Ok(None));
        b.remove_file("one").await.unwrap();
        assert_eq!(a.get_file("one").await, Ok(None));
        assert_eq!(a.put_file("big", &vec![0; 9 << 20]).await, Err(Wrong::Full));

        // forgotten
        assert_eq!(Session::rescue(&server, &email, "nonsense", "the third password", &web).await.unwrap_err(), Wrong::Code);
        let c = Session::rescue(&server, &email, &code, "the third password", &web).await.unwrap();
        assert!(c.items(0).await.unwrap().1.iter().any(|i| i.is == Some(("kept".into(), json!(1)))));
        let newer = c.new_code("the third password").await.unwrap();
        assert_eq!(Session::rescue(&server, &email, &code, "the fourth password", &web).await.unwrap_err(), Wrong::Code);
        assert!(Session::rescue(&server, &email, &newer, "the fourth password", &web).await.is_ok());

        let mut c = Session::sign_in(&server, &email, "the fourth password", &web).await.unwrap();
        c.rename("Anna").await.unwrap();
        c.refresh().await.unwrap();
        assert_eq!(c.name, "Anna");
        c.delete("the fourth password").await.unwrap();
        assert_eq!(c.items(0).await.unwrap_err(), Wrong::SignedOut);
    });
}

/// Two devices and one setting.
#[test]
fn shared() {
    let Ok(server) = std::env::var("SPLASH_CLOUD") else { return };
    // (each test its own context)
    let c = glib::MainContext::new();
    c.with_thread_default(|| c.block_on(async move {
        let email = format!("shared-{}@example.org", glib::real_time());
        let me = |name: &str| Me { name: name.into(), browser: false };
        let a = Session::create(&server, &email, "Ann", "a long password", &me("Laptop")).await.unwrap().0;
        let b = Session::sign_in(&server, &email, "a long password", &me("Desktop")).await.unwrap();
        let (on_a, on_b) = (Rc::new(RefCell::new(Some(json!("dark")))), Rc::new(RefCell::new(Some(json!("light")))));
        let thing = |at: &Rc<RefCell<Option<serde_json::Value>>>| {
            let (g, s) = (at.clone(), at.clone());
            [Thing { name: "setting/colour".into(), get: Box::new(move || g.borrow().clone()), set: Box::new(move |v| drop(s.replace(v.cloned()))) }]
        };
        let (ta, tb) = (thing(&on_a), thing(&on_b));
        let (mut ma, mut mb) = (Memory::new(), Memory::new());
        sync(&a, &ta, &mut ma).await.unwrap();
        // the second device gets what the account has
        sync(&b, &tb, &mut mb).await.unwrap();
        assert_eq!(*on_b.borrow(), Some(json!("dark")));
        on_b.replace(Some(json!("blue")));
        sync(&b, &tb, &mut mb).await.unwrap();
        sync(&a, &ta, &mut ma).await.unwrap();
        assert_eq!(*on_a.borrow(), Some(json!("blue")));
        // taken away on one, on both; and new again
        on_a.replace(None);
        sync(&a, &ta, &mut ma).await.unwrap();
        sync(&b, &tb, &mut mb).await.unwrap();
        assert_eq!(*on_b.borrow(), None);
        on_b.replace(Some(json!("red")));
        sync(&b, &tb, &mut mb).await.unwrap();
        sync(&a, &ta, &mut ma).await.unwrap();
        assert_eq!(*on_a.borrow(), Some(json!("red")));

        // an app for the other one
        let id = b.devices().await.unwrap().iter().find(|d| d.this).unwrap().id;
        assert!(a.shelves().await.unwrap().is_empty());
        b.put(&apps_of(id), 0, Some(&json!([{ "id": "org.gimp.GIMP", "name": "GIMP" }]))).await.unwrap();
        let shelf = a.shelves().await.unwrap().remove(0);
        assert_eq!((shelf.device.name.as_str(), shelf.apps), ("Desktop", vec![("org.gimp.GIMP".to_string(), "GIMP".to_string())]));
        for _ in 0..2 {
            a.send_app("org.example.App", id, "Laptop").await.unwrap();
            a.send_app("org.example.App", id, "Laptop").await.unwrap();
            let sent = for_device(&b.items(0).await.unwrap().1, id);
            assert_eq!(sent.iter().map(|s| (s.app.as_str(), s.from.as_str())).collect::<Vec<_>>(), [("org.example.App", "Laptop")]);
            b.received(&sent[0]).await.unwrap();
            b.received(&sent[0]).await.unwrap();
            assert!(for_device(&b.items(0).await.unwrap().1, id).is_empty());
        }

        // followed from the phone: it arrives, or cannot
        let has = |app: &'static str| { let a = &a; async move { a.shelves().await.unwrap().remove(0).has(app) } };
        assert_eq!((has("org.gimp.GIMP").await, has("org.example.New").await), (There::Installed, There::No));
        a.send_apps(&["org.example.New", "org.example.Bad"], id, "Phone").await.unwrap();
        assert!(matches!(has("org.example.New").await, There::Waiting(s) if s.from == "Phone"));
        let started = std::time::Instant::now();
        let work = async {
            // it hears of a change without asking again and again
            let (clock, items) = b.changes(0, 25).await.unwrap();
            let sent = for_device(&items, id);
            for s in &sent {
                if s.app == "org.example.New" { b.received(s).await.unwrap() } else { b.refused(s).await.unwrap() }
            }
            let (list, version) = (as_value(&[("org.example.New".into(), "New".into())]), items.iter().find(|i| i.id == b.id(&apps_of(id))).unwrap().version);
            glib::timeout_future(std::time::Duration::from_millis(300)).await;
            b.put(&apps_of(id), version, Some(&list)).await.unwrap();
            assert!(b.changes(clock, 25).await.unwrap().0 > clock);
        };
        let follow = glib::spawn_future_local({ let a = a.clone(); async move { a.arrives("org.example.New", id, 1).await } });
        work.await;
        let (new, bad) = (follow.await.unwrap(), a.arrives("org.example.Bad", id, 1).await);
        assert_eq!((new, bad), (Ok(Some(true)), Ok(Some(false))));
        assert!(started.elapsed().as_secs() < 10);
        // what failed no longer waits there, can be tried again, and be called off
        assert!(for_device(&b.items(0).await.unwrap().1, id).is_empty());
        assert_eq!(has("org.example.Bad").await, There::Failed);
        a.send_app("org.example.Bad", id, "Phone").await.unwrap();
        let There::Waiting(s) = has("org.example.Bad").await else { panic!("it was sent again") };
        a.received(&s).await.unwrap();
        assert_eq!(has("org.example.Bad").await, There::No);

        // the apps of a computer that is gone come back on a new one
        let apps = |ids: &[&str]| ids.iter().map(|i| (i.to_string(), i.to_string())).collect::<Vec<App>>();
        let had = apps(&["org.example.A", "org.example.B"]);
        assert_eq!(b.missing().await.unwrap().map(|m| m.apps), Some(vec![]));
        remember(&b, &b.items(0).await.unwrap().1, id, &had, &mut Vec::new()).await.unwrap();
        b.sign_out().await.unwrap();
        let n = Session::sign_in(&server, &email, "a long password", &me("New")).await.unwrap();
        assert_eq!(n.missing().await.unwrap(), None);
        let new = n.devices().await.unwrap().iter().find(|d| d.this).unwrap().id;
        n.put(&apps_of(new), 0, Some(&as_value(&[]))).await.unwrap();
        remember(&n, &n.items(0).await.unwrap().1, new, &[], &mut Vec::new()).await.unwrap();
        assert_eq!(n.missing().await.unwrap().unwrap().apps, had);
        n.send_apps(&["org.example.A"], new, "").await.unwrap();
        assert_eq!(n.missing().await.unwrap().unwrap().apps, had[1..]);
        n.forget_app("org.example.B").await.unwrap();
        assert!(n.missing().await.unwrap().unwrap().apps.is_empty());
        a.delete("a long password").await.unwrap();
    })).unwrap();
}
