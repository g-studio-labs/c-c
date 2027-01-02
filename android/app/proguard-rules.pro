# JNA reaches these by name, from native code.
-keep class com.sun.jna.** { *; }
-keep class * implements com.sun.jna.** { *; }
-keep class uniffi.** { *; }
-keep class dev.guzstudio.cac.core.** { *; }
# JNA's desktop windows, which Android does not have.
-dontwarn java.awt.**
