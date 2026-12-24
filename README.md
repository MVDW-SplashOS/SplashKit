# SplashKit

What the apps of SplashOS, the system and [the website](https://github.com/MVDW-SplashOS/website) share, so that it exists once. Rust libraries for GTK 4 and [SplashAdwaita](https://github.com/MVDW-SplashOS/SplashAdwaita). They also build to WebAssembly: the website shows the same widgets.

| | |
|---|---|
| `splash-ui` | What every app starts with: the application, its stylesheet, actions, the about dialog, a file with settings |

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

## What belongs here

Something two of them need. A page that shows things may not know where they come from: it asks through a trait, and the system and the website each have their own answer.

The versions of gtk-rs are those of the apps, in `Cargo.toml` of the workspace. All of them have to change together, because widgets of two versions do not mix.
