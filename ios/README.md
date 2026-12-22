# ios/ · cac on iPhone and iPad

SwiftUI over [`mobile/`](../mobile). Needs an Apple Silicon Mac (the simulator
slice is arm64 only) with Xcode 26 or later and rustup (from Homebrew,
`/opt/homebrew/opt/rustup/bin` goes in the `PATH`).
Nothing else: no packages, no project generator.

```sh
rustup toolchain install 1.100.0 --profile minimal   # once
ios/scripts/build-core.sh                            # the Rust side, again after changing core/ or mobile/
open ios/Cac.xcodeproj
```

`build-core.sh` leaves the Swift bindings, `CacMobile.xcframework` and the
palette (read from the web app's CSS) in `mobile/generated/`, and the project
takes them from there. `build-core.sh simulator` skips the device.

A debug build talks to `http://127.0.0.1:8787`, which from the simulator is this
machine: start `mobile/scripts/fake_server.py` there. Another address goes in the
environment variable `CAC_URL` of the scheme. A release build only talks to
`https://cac.guz-studio.dev`. To run on a phone, choose your team in Xcode and
leave that change out of the commit.

State reaches the screens only as a `Stage` (`Data/Stage.swift`), which is always
of whoever is in. A new screen takes a `Stage.Ready` and goes inside `Loaded`.

The core has one open task. Which screen it belongs to is `TaskTurn`, and what a
task screen paints is a `TaskPage`, never `store.task` read by hand. A screen on
top of a tab is a case of `Route`. `Prose` draws any markdown of cac: it only
needs what to do with a link and with a picture.

What someone is writing, who will read it and whether it is on its way live in the
core, one per person and task. `CommentBox` is only what the screen shows of it:
it reads it again every time the core gives notice. `Data/CommentDrafts.swift` is
the only place that touches the core's drafts.

The session lives in the Keychain, which iOS keeps when the app is deleted: if
it is installed again on the same phone, whoever was in is still in.

Two names to know: the core has its own `Task` and its own `Locale`, so Swift's
are `_Concurrency.Task` and `Foundation.Locale`.

```sh
cd ios
xcodebuild test -project Cac.xcodeproj -scheme Cac -destination 'platform=iOS Simulator,name=iPhone 17' -only-testing:CacTests
xcrun swift-format lint --strict --recursive .
```

`-only-testing:CacUITests` signs in and out for real, on an iPhone, and needs the
fake server running; `TEST_RUNNER_CAC_URL=http://127.0.0.1:8790` in front of
`xcodebuild` takes it from another address. One of them deletes two tasks, and the
server forgets it only when it starts again: restart it before each run. The
Keychain tests use the simulator's own.
