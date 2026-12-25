import groovy.json.JsonSlurper
import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

// The release workflow passes the version from the tag.
val appVersion = (project.findProperty("opencutVersion") as String?) ?: "0.10.0"
// Two digits for each part of the store's version code, which has to go up with
// every upload: any other shape could give a lower one, or one already used.
require(Regex("""\d{1,2}\.\d{1,2}\.\d{1,2}""").matches(appVersion)) {
    "opencutVersion must be three numbers up to 99, as in 0.10.1: $appVersion"
}

// Both from gradle.properties, the one place to rename the app.
val appName = property("opencutAppName") as String
val appId = property("opencutAppId") as String
// It names folders in the gallery too.
require(appName.isNotBlank() && appName.none { it in "/\\:*?\"<>|" } && !appName.startsWith(".")) {
    "opencutAppName can't be a folder name: $appName"
}

// The exact source of the FFmpeg inside, which its licence asks us to point to.
val ffmpegSource = (JsonSlurper().parse(rootProject.file("../../crates/media/setup/ffmpeg.json")) as Map<*, *>)
    .let { (it["source"] as Map<*, *>)["url"] as String }

// The release key: environment variables, or else a keystore.properties beside
// gradlew, which git ignores. A path in it may be relative to that folder.
val keyFile = rootProject.file("keystore.properties")
val keyProperties = Properties().apply { if (keyFile.exists()) keyFile.inputStream().use(::load) }
val releaseKey = mapOf(
    "storeFile" to "OPENCUT_KEYSTORE",
    "storePassword" to "OPENCUT_KEYSTORE_PASSWORD",
    "keyAlias" to "OPENCUT_KEY_ALIAS",
    "keyPassword" to "OPENCUT_KEY_PASSWORD",
).mapValues { (name, variable) ->
    System.getenv(variable)?.takeIf { it.isNotEmpty() } ?: keyProperties.getProperty(name).orEmpty()
}
val hasReleaseKey = releaseKey.values.all { it.isNotEmpty() }
// Half a key is a mistake: don't quietly sign with the debug one.
require(hasReleaseKey || releaseKey.values.all { it.isEmpty() }) {
    "The release key is incomplete, missing: " + releaseKey.filterValues { it.isEmpty() }.keys.joinToString()
}

// Play compresses what it sends by itself; an APK handed out as a file doesn't.
val forPlay = gradle.startParameter.taskNames.any { it.contains("bundle", ignoreCase = true) }
// Only for the store until the shrunk app has been tried on a phone. To make
// an APK to try: -PopencutShrink=true
val shrink = forPlay || findProperty("opencutShrink") == "true"

android {
    // Not the id in the store: the engine's JNI names have it, so it stays in a rename.
    namespace = "app.opencut.android"
    compileSdk = 35

    // The one the engine was built with, to strip its symbols: a third of it.
    // Without the exact version Gradle only warns, and packages them as they are.
    val ndks = sdkDirectory.resolve("ndk").listFiles { file -> file.name.startsWith("27.") }.orEmpty()
    (System.getenv("ANDROID_NDK_HOME")?.let(::File) ?: ndks.maxByOrNull { it.name })?.let { ndk ->
        val about = Properties().apply { ndk.resolve("source.properties").inputStream().use(::load) }
        ndkPath = ndk.path
        ndkVersion = about.getProperty("Pkg.Revision")
    }

    defaultConfig {
        applicationId = appId
        // Saving to the gallery needs no permission from Android 10 on.
        minSdk = 29
        targetSdk = 35
        versionName = appVersion
        versionCode = appVersion.split(".").fold(0) { code, part -> code * 100 + part.toInt() }
        resValue("string", "app_name", "\"" + appName.replace("\\", "\\\\").replace("'", "\\'") + "\"")
        buildConfigField("String", "PRIVACY_URL", "\"${property("opencutPrivacyUrl")}\"")
        buildConfigField("String", "SOURCE_URL", "\"${property("opencutSourceUrl")}\"")
        buildConfigField("String", "FFMPEG_SOURCE", "\"$ffmpegSource\"")
        // Play sends each phone only its own. x86_64 is for emulators and Chromebooks.
        ndk {
            abiFilters += listOf("arm64-v8a", "x86_64")
        }
    }

    signingConfigs {
        if (hasReleaseKey) create("release") {
            storeFile = rootProject.file(releaseKey.getValue("storeFile"))
            storePassword = releaseKey.getValue("storePassword")
            keyAlias = releaseKey.getValue("keyAlias")
            keyPassword = releaseKey.getValue("keyPassword")
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = shrink
            isShrinkResources = shrink
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            // For crash reports in Play. They go with the bundle, not to phones.
            ndk { debugSymbolLevel = "SYMBOL_TABLE" }
            // Without a release key an APK gets the debug one, so it installs
            // directly. A bundle doesn't: see the end of this file.
            signingConfig = signingConfigs.getByName(if (hasReleaseKey) "release" else "debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions {
        jvmTarget = "17"
    }
    buildFeatures {
        compose = true
        buildConfig = true
    }
    packaging {
        jniLibs {
            // Compressed in an APK, for a smaller download. In a bundle they lie
            // uncompressed on 16 KB boundaries: the system loads them from
            // there, without a second copy on the phone.
            useLegacyPackaging = !forPlay
        }
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2024.12.01")
    implementation(composeBom)
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.8.7")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.material3:material3")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
}

// Libraries from before 16 KB pages, left in jniLibs, would only be refused by Play.
val checkPages by tasks.registering(Exec::class) {
    val libraries = fileTree("src/main/jniLibs") { include("**/*.so") }
    environment("ANDROID_NDK_HOME", android.ndkPath.orEmpty())
    commandLine(listOf(rootProject.file("check-pages.sh").path) + libraries.files.map { it.path })
}
tasks.matching { it.name == "packageReleaseBundle" }.configureEach { dependsOn(checkPages) }

// Play takes the first key it sees as the app's: never let that be the debug one.
gradle.taskGraph.whenReady {
    if (!hasReleaseKey && hasTask(":app:signReleaseBundle")) {
        throw GradleException(
            "A bundle for Google Play needs the release key. Set " +
                "OPENCUT_KEYSTORE, OPENCUT_KEYSTORE_PASSWORD, OPENCUT_KEY_ALIAS and OPENCUT_KEY_PASSWORD, or put " +
                "storeFile, storePassword, keyAlias and keyPassword in ${keyFile.path}. " +
                "To try the bundle without a key: ./gradlew :app:packageReleaseBundle",
        )
    }
}
