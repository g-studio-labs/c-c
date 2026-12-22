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

`./gradlew --no-daemon :app:connectedDebugAndroidTest` needs an emulator: it
covers the Keystore and a Kotlin listener that throws.
