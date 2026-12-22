buildscript {
    dependencies {
        // AGP brings its own Kotlin; this raises it to the one the Compose
        // compiler plugin needs.
        classpath(libs.kotlin.gradle.plugin)
    }
}

plugins {
    alias(libs.plugins.android.application) apply false
    alias(libs.plugins.kotlin.compose) apply false
}
