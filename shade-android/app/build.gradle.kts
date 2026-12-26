import java.util.Properties

plugins { id("com.android.application") }

// Your signing key, kept outside the source. Without it you can still make test builds.
val signing = rootProject.file("../shade-signing/signing.properties").takeIf { it.exists() }?.let { f -> Properties().apply { f.inputStream().use { load(it) } } }

android {
    namespace = "app.shade.chat"
    compileSdk = 36
    buildToolsVersion = "36.0.0"
    defaultConfig {
        applicationId = "app.shade.chat"
        minSdk = 26
        targetSdk = 36
        versionCode = 12
        versionName = "2.6.0"
    }
    signingConfigs {
        if (signing != null) create("own") {
            storeFile = rootProject.file("../shade-signing/shade.jks")
            storePassword = signing.getProperty("password")
            keyAlias = "shade"
            keyPassword = signing.getProperty("password")
        }
    }
    buildTypes {
        release {
            signingConfig = signingConfigs.findByName("own")
            // Every phone from the last ten years. Leaving out the Intel versions keeps the download small
            ndk { abiFilters += listOf("arm64-v8a", "armeabi-v7a") }
        }
    }
    buildFeatures { buildConfig = true }
    packaging { jniLibs { excludes += listOf("lib/mips/**", "lib/mips64/**", "lib/armeabi/**") } }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    implementation("androidx.activity:activity:1.13.1")
    implementation("androidx.webkit:webkit:1.18.0")
    implementation("su.reya:nostr-sdk-kmp-android:0.3.2") // rust-nostr, MIT
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
    implementation("androidx.credentials:credentials:1.5.0")
    implementation("androidx.credentials:credentials-play-services-auth:1.5.0")
    implementation("com.google.zxing:core:3.5.3")
    implementation("io.github.webrtc-sdk:android:150.7871.10") // Calls. WebRTC, BSD
    implementation("androidx.core:core-ktx:1.18.0")
    implementation("androidx.fragment:fragment:1.8.9") // Only to lift the old one a library brings, which breaks photo picking
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.10.0")
}
