import java.io.File

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

// What `mobile/scripts/build.sh` leaves: never in the repository.
val native: File = rootDir.resolve("../mobile/generated")

// `-PcacAbis=arm64-v8a` to build with only one of them.
val abis = providers.gradleProperty("cacAbis").getOrElse("arm64-v8a,x86_64").split(",")

// The release key lives outside the repository. Without these variables the release APK comes out unsigned.
val releaseKey: String? = System.getenv("CAC_ANDROID_KEYSTORE")

android {
    namespace = "dev.guzstudio.cac"
    compileSdk = 36

    defaultConfig {
        applicationId = "dev.gstudio.cac"
        minSdk = 26
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        ndk { abiFilters += abis }
    }

    signingConfigs {
        if (releaseKey != null) create("release") {
            storeFile = File(releaseKey)
            storePassword = System.getenv("CAC_ANDROID_KEYSTORE_PASSWORD")
            keyAlias = "cac"
            keyPassword = storePassword
        }
    }

    buildTypes {
        debug {
            // 10.0.2.2 is this machine, seen from the emulator.
            val url = providers.gradleProperty("cacUrl").getOrElse("http://10.0.2.2:8787")
            buildConfigField("String", "CAC_URL", "\"$url\"")
            buildConfigField("boolean", "ALLOW_PLAIN_HTTP", "true")
        }
        release {
            signingConfig = signingConfigs.findByName("release")
            buildConfigField("String", "CAC_URL", "\"https://cac.guz-studio.dev\"")
            buildConfigField("boolean", "ALLOW_PLAIN_HTTP", "false")
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    sourceSets.named("main") {
        kotlin.directories.add(native.resolve("kotlin").path)
        jniLibs.directories.add(native.resolve("jniLibs").path)
    }

    // Already stripped by cargo, and the box's NDK is not on this machine.
    packaging { jniLibs.keepDebugSymbols += "**/libcac_mobile.so" }
}

dependencies {
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.material3)
    implementation(libs.compose.material3.navigation.suite)
    implementation(libs.activity.compose)
    implementation(libs.lifecycle.runtime.compose)
    implementation(libs.lifecycle.viewmodel.compose)
    implementation(libs.lifecycle.process)
    implementation(libs.core.ktx)
    // The camera for the QR of «Mi PC». No Google services.
    implementation(libs.zxing.android)
    implementation(libs.livekit)
    implementation(libs.coroutines.android)
    implementation(variantOf(libs.jna) { artifactType("aar") })
    testImplementation(libs.junit)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.junit)
}

/** Reads the colours from the web app's CSS, like `desktop/src/theme.rs`: change one there and it changes here. */
abstract class GeneratePalette : DefaultTask() {
    @get:InputFile
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val css: RegularFileProperty

    @get:OutputDirectory
    abstract val output: DirectoryProperty

    @TaskAction
    fun generate() {
        val text = css.get().asFile.readText()
        val light = colours(text, ":root")
        val dark = colours(text, ".dark")
        val names = light.keys.intersect(dark.keys).sorted()
        check("background" in names && "primary" in names) { "no palette found in ${css.get()}" }
        fun values(name: String, from: Map<String, String>) =
            names.joinToString("\n", "internal val $name = Palette(\n", "\n)\n") { "    ${kotlinName(it)} = Color(${from[it]})," }
        output.get().file("Palette.kt").asFile.writeText(
            "package dev.guzstudio.cac.ui\n\nimport androidx.compose.ui.graphics.Color\n\n" +
                names.joinToString("\n", "internal class Palette(\n", "\n)\n\n") { "    val ${kotlinName(it)}: Color," } +
                values("LightPalette", light) + "\n" + values("DarkPalette", dark),
        )
    }

    private fun kotlinName(token: String) = token.split("-").withIndex().joinToString("") { (at, part) -> if (at == 0) part else part.replaceFirstChar(Char::uppercase) }

    /** `#RRGGBB` and `#RRGGBBAA`, written as Compose wants them: alpha first. */
    private fun colours(css: String, selector: String): Map<String, String> {
        val block = css.substringAfter("\n$selector {", "").substringBefore("\n}")
        return Regex("""--([a-z0-9-]+): #([0-9A-Fa-f]{6})([0-9A-Fa-f]{2})?;""").findAll(block).associate { match ->
            val (name, rgb, alpha) = match.destructured
            name to "0x${alpha.ifEmpty { "FF" }}$rgb"
        }
    }
}

val generatePalette = tasks.register<GeneratePalette>("generatePalette") {
    css = rootDir.resolve("../app/src/index.css")
    output = layout.buildDirectory.dir("generated/palette")
}

val checkNative = tasks.register("checkNative") {
    val expected = (listOf("kotlin") + abis.map { "jniLibs/$it/libcac_mobile.so" }).map(native::resolve)
    doLast {
        val missing = expected.filterNot(File::exists)
        check(missing.isEmpty()) { "Missing $missing. From the repository root: scripts/remote.sh --out mobile/generated -- mobile/scripts/build.sh" }
    }
}

tasks.named("preBuild") { dependsOn(checkNative) }

androidComponents.onVariants { variant ->
    variant.sources.kotlin?.addGeneratedSourceDirectory(generatePalette, GeneratePalette::output)
}
