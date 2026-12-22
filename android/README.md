# android/ · cac on Android

Kotlin and Compose over [`mobile/`](../mobile). Needs JDK 17 and the Android SDK
(platform 36); Gradle comes with the wrapper.

```sh
scripts/remote.sh --out mobile/generated -- mobile/scripts/build.sh   # from the root: the Rust side
cd android && ./gradlew --no-daemon :app:assembleDebug
```

A debug build talks to `http://10.0.2.2:8787`, which from the emulator is this
machine: start `mobile/scripts/fake_server.py` there. Another address goes in
`-PcacUrl=`. A release build only accepts https.

State reaches the screens only as a `Stage` (`data/Stage.kt`), which is always of
whoever is in. A new screen takes a `Stage.Ready` and goes inside `Loaded`.

`./gradlew --no-daemon :app:testDebugUnitTest` needs no emulator.
`./gradlew --no-daemon :app:connectedDebugAndroidTest` needs an emulator: it
covers the Keystore and a Kotlin listener that throws.

Everything Gradle downloads is checked against `gradle/verification-metadata.xml`.
After changing a version, write the new sums and read the diff:

```sh
./gradlew --no-daemon --write-verification-metadata sha256 :app:assembleDebug :app:assembleRelease :app:testDebugUnitTest :app:assembleDebugAndroidTest
```

It was written on Linux: on another system `aapt2` is a different file, and the
same command adds it.

## Fonts

`res/font/` holds the Inter and Iosevka Term Slab of `app/src/assets/fonts`, converted from woff2 (Android does not read it) with fonttools. Their OFL licences are next to the originals.
