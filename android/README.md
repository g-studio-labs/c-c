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

## Release

Raise `versionCode` and `versionName` in `app/build.gradle.kts`, then:

```sh
CAC_ANDROID_KEYSTORE=/path/cac.jks CAC_ANDROID_KEYSTORE_PASSWORD=… ./gradlew --no-daemon -PcacAbis=arm64-v8a :app:assembleRelease
```

The key is the app's identity: a phone only updates to an APK signed with the same one, so it cannot be lost or replaced.
The GitHub release is `android-vX.Y.Z` and **never «latest»**: the Tauri app updates itself from `releases/latest`.

## Fonts

`res/font/` holds the Inter and Iosevka Term Slab of `app/src/assets/fonts`, converted from woff2 (Android does not read it) with fonttools. Their OFL licences are next to the originals.

## Calls

`calls/LiveKitCallEngine.kt` implements the core's engine with LiveKit's Android
SDK; `calls/CallService.kt` keeps the call alive in the background. The SDK was
chosen over building `voice/` (the desktop engine) for Android:

| | LiveKit Android SDK | `voice/` cross-compiled |
|---|---|---|
| Echo cancellation, audio routing, Bluetooth | included | to write: cpal gives a stream, not the phone's call audio |
| Camera and video rendering | included | to write: its camera code is for Linux, Windows and macOS |
| Native libraries per arm64 phone | about 14 MB | libwebrtc plus our own, not measured |
| Shared with iOS | the core's logic | the core's logic and the engine |

Sources: [README of the SDK](https://github.com/livekit/client-sdk-android)
(version 2.32.0, permissions, size), its AAR manifest (minSdk 21),
[AudioSwitch](https://github.com/twilio/audioswitch#permissions) (Bluetooth
needs `BLUETOOTH_CONNECT`),
[foreground service types](https://developer.android.com/develop/background-work/services/fgs/service-types)
(microphone and camera need their runtime permission and cannot be started from
the background). `audioswitch` comes from JitPack, allowed for that group only.

`LiveKitRoomTest` needs a disposable server with someone publishing a tone; it
skips without `lkUrl` and `lkToken`:

```sh
docker run -d --network host livekit/livekit-server:v1.13.5 --dev --node-ip <LAN address>
docker run -d --network host livekit/livekit-cli room join --dev --identity speaker --publish /tone.ogg proof
adb shell am instrument -w -e class dev.guzstudio.cac.LiveKitRoomTest -e lkUrl ws://10.0.2.2:7880 -e lkToken <token> dev.gstudio.cac.test/androidx.test.runner.AndroidJUnitRunner
```

`CallPrivacyTest` joins with the app's engine and looks at it from another
participant (`lkWatcher`, a second token for the same room): nothing is published
until the core asks, and a camera turned off stays off.
