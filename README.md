# SplashKit

What the apps of SplashOS, the system and [the website](https://github.com/MVDW-SplashOS/website) share, so that it exists once. Rust libraries for GTK 4 and [SplashAdwaita](https://github.com/MVDW-SplashOS/SplashAdwaita). They also build to WebAssembly: the website shows the same widgets.

| | |
|---|---|
| `splash-ui` | What every app starts with: the application, its stylesheet, actions, the about dialog, a file with settings |
| `splash-net` | Files and pictures from the web: with curl on the system, by the browser on the website |
| `splash-store` | The Store: its front page, categories, search and the page of an app. The crate is `splash-store-ui`; `splash-store` is the app |
| `splash-remote` | Servers (SSH, SMB, WebDAV, FTP) and cloud accounts as folders, through [rclone](https://rclone.org). Settings links the accounts and has a switch for each; Files shows them. Not for the web |
| `splash-dav` | Calendars of online accounts, through CalDAV or a link. Settings links them; Calendar syncs them |
| `splash-folder` | Folders with a color and an icon or emoji of their own: how they are kept, drawn and chosen. Files changes them, the desktop shows them. `cargo run -p splash-folder --example sheet -- SplashIcons out.png` draws them all |
| `splash-translate` | Translating text and reading it from pictures, on the computer itself: Mozilla's translation models and PaddleOCR's reading models, downloaded per language, run by Rust. Nothing for the screen. `cargo run --release -p splash-translate --example translate -- nl en "Hallo" picture.png` tries it |
| `splash-translate-ui` | Its widgets: choosing and downloading languages, and translations painted over a picture. Translate and Camera use them. Not for the web |
| `splash-v4l` | Pictures from a camera, through Video4Linux. Nothing for the screen. Camera and Passwords use it. Not for the web |
| `splash-tags` | The tags of a file, for its details: giving and removing them, and what [the search](https://github.com/MVDW-SplashOS/SplashSearch) sees in a picture. Media and Files show it. Not for the web |
| `splash-account` | The SplashOS account: making one, signing in, devices, the recovery code, and what is synced. Everything is encrypted before it leaves the device; the server is [SplashCloud](https://github.com/MVDW-SplashOS/SplashCloud) |

## Using it

```toml
[dependencies]
splash-ui = { git = "https://github.com/MVDW-SplashOS/SplashKit" }
```

`Cargo.lock` says which commit an app has; `cargo update splash-ui` takes the newest. After changing something here, do that in the apps that need it, and push them: the package of an app has everything it is made of inside, also this.

To try a change in an app before pushing it, without touching its files:

```sh
cargo run --config 'patch."https://github.com/MVDW-SplashOS/SplashKit".splash-ui.path="../SplashKit/splash-ui"'
```

(the folder of `splash-store-ui` is `splash-store`)

## What belongs here

Something two of them need. A page that shows things may not know where they come from: it asks through a trait, and the system and the website each have their own answer.

`splash_store_ui::shop::Shop` is such a trait: the Store app answers it with flatpak, the website has no flatpak to ask.

There are no threads in a browser: use `async` and `splash-net` for what takes long, and `gio::spawn_blocking` only in a part that is not for the web.

The versions of gtk-rs are those of the apps, in `Cargo.toml` of the workspace. All of them have to change together, because widgets of two versions do not mix.
