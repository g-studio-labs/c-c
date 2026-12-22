# mobile/ · cac-core for Kotlin and Swift

A thin UniFFI facade over [`core/`](../core): the same source gives the Kotlin
that [`android/`](../android) uses and the Swift an iOS app would. It decides
nothing. If a rule is missing, it goes in the core and every app gets it.

What it does own:

- **The runtime.** Parts of the core start tokio tasks from plain methods. Every
  call here enters a runtime of its own, so any thread will do.
- **Cancellation.** Cancelling a coroutine or a `Task` stops the waiting, not the
  work. A token renewal cut halfway would sign the person out everywhere.
- **Failures on your side.** A listener or a store that throws loses that one
  call. It does not take the app down.

## Building

Rust is compiled on the build box (see the root `CLAUDE.md`), from the root:

```sh
scripts/remote.sh -- mobile/scripts/box-setup.sh                      # once: targets and NDK
scripts/remote.sh --out mobile/generated -- mobile/scripts/build.sh   # everything
scripts/remote.sh --out mobile/generated -- mobile/scripts/build.sh bindings x86_64
(cd mobile && ../scripts/remote.sh -- bash -c 'source scripts/box-env.sh; cargo test --test facade')
```

`mobile/generated/` (ignored by git) ends up with `kotlin/`, `swift/` and
`jniLibs/<abi>/libcac_mobile.so`. `android/` reads it from there.

`mobile/scripts/fake_server.py` is a pretend backend with invented data, for
trying an app by hand. Its header says how.

Two things UniFFI 0.29 gets wrong with the core's types, and where they are
handled: an error with a `message` field (`ApiError` is `flat_error`; use
`CacError`), and `InboxTarget.Conversation`, fixed in the generated Kotlin by
`build.sh`. A new type that breaks the Kotlin only shows when `android/` compiles.

## From Swift

Written from what the generator emits; **nobody has built it on a Mac yet**.

`generated/swift/` has two modules, because the core's types live in their own
crate: `cac_core.swift` (records and enums: `Session`, `MyWorkState`,
`WorkLens`…) and `cac_mobile.swift` (`CacCore`, `SecureStorage`,
`CoreListener`, the free functions). Each one has its `…FFI.h` and its
`…FFI.modulemap`.

1. On a Mac, build the static library for the device and the simulator:

   ```sh
   cd mobile
   rustup target add aarch64-apple-ios aarch64-apple-ios-sim
   cargo build --release --lib --target aarch64-apple-ios
   cargo build --release --lib --target aarch64-apple-ios-sim
   ```

2. Put both headers in one folder with a single `module.modulemap` that joins
   the two generated ones, and make the xcframework:

   ```sh
   mkdir -p generated/headers
   cp generated/swift/*.h generated/headers/
   cat generated/swift/*.modulemap > generated/headers/module.modulemap
   xcodebuild -create-xcframework \
     -library target/aarch64-apple-ios/release/libcac_mobile.a -headers generated/headers \
     -library target/aarch64-apple-ios-sim/release/libcac_mobile.a -headers generated/headers \
     -output generated/CacMobile.xcframework
   ```

3. Add the xcframework to the app target **and both `.swift` files to that same
   target**. They refer to each other's types without an `import`, so they
   cannot be split into two Swift modules.

### Storage in the Keychain

`SecureStorage` is yours to implement: `kSecClassGenericPassword`, the key as
`kSecAttrAccount`, and `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`. The
`ThisDeviceOnly` part matters: a session restored on another phone brings a
refresh token already spent, which the server takes for theft. `set` must not
return before the value is stored. Never log a value.

```swift
final class KeychainStorage: SecureStorage, @unchecked Sendable {
    func get(key: String) throws -> String? { /* SecItemCopyMatching; nil on errSecItemNotFound */ }
    func set(key: String, value: String) throws { /* SecItemUpdate, or SecItemAdd if it was not there */ }
    func remove(key: String) throws { /* SecItemDelete */ }
}
```

Throw `HostError.Failed(reason:)` with the `OSStatus`, not with the value.

### Notices on the main thread

`CoreListener` is called from the core's threads, and two notices of the same
kind can arrive in the wrong order. So use a notice as «read again» and take the
state from the core, on the main actor:

```swift
@MainActor @Observable final class CoreStore {
    private(set) var myWork: MyWorkState?
    private(set) var session: Session?
    @ObservationIgnored private var core: CacCore!

    func start() async throws {
        let listener = Listener { [weak self] in Task { @MainActor in self?.read() } }
        core = try await Task.detached {
            try CacCore(
                config: MobileConfig(baseUrl: "https://cac.guz-studio.dev", allowPlainHttp: false),
                storage: KeychainStorage(), listener: listener)
        }.value
        read()
        if core.gate() == .open { await core.openWorkspace() }
    }

    private func read() {
        guard core != nil else { return }
        myWork = core.myWork()
        session = core.session()
    }
}

final class Listener: CoreListener {
    private let changed: @Sendable () -> Void
    init(_ changed: @escaping @Sendable () -> Void) { self.changed = changed }
    func sessionChanged(session: Session?) { changed() }
    func orgsChanged(state: OrgsState) { changed() }
    func treeChanged(state: TreeState) { changed() }
    func myWorkChanged(state: MyWorkState) { changed() }
    func connectionChanged(state: ConnectionState) { changed() }
    func serverEvent(event: ServerEvent) {}
}
```

### What the app has to do

- `openWorkspace()` after signing in, on starting with `gate() == .open`, and on
  coming back to the foreground: it opens the stream and reloads what changed
  meanwhile. `stopStream()` on going to the background.
- `sessionChanged` also fires when a token is renewed. Compare the person's `id`
  before reloading anything.
- Paint due dates from `WorkRow.due`, never from `dueAt`: it is a date kept as an
  instant, and the phone's calendar moves it a day west of Greenwich.
- Texts come from `text(locale:key:)`, the catalog every app shares
  (`app/src/locales`), and failures from `errorPhrase`.
- `../android` does all of this in `data/CoreRepository.kt`.
