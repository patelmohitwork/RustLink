plugins {
    id("com.android.application")
}

val releaseSigningVars = mapOf(
    "ANDROID_KEYSTORE_PATH" to System.getenv("ANDROID_KEYSTORE_PATH"),
    "ANDROID_KEYSTORE_PASSWORD" to System.getenv("ANDROID_KEYSTORE_PASSWORD"),
    "ANDROID_KEY_ALIAS" to System.getenv("ANDROID_KEY_ALIAS"),
    "ANDROID_KEY_PASSWORD" to System.getenv("ANDROID_KEY_PASSWORD"),
)
val configuredSigningVars = releaseSigningVars.filterValues { !it.isNullOrBlank() }
if (configuredSigningVars.isNotEmpty() && configuredSigningVars.size < releaseSigningVars.size) {
    val missing = releaseSigningVars.keys - configuredSigningVars.keys
    throw GradleException("Incomplete release signing configuration; missing: ${missing.joinToString()}")
}
val hasReleaseSigning = configuredSigningVars.size == releaseSigningVars.size

android {
    namespace = "work.mohitpatel.rustlink"
    compileSdk = 36

    defaultConfig {
        applicationId = "work.mohitpatel.rustlink"
        minSdk = 26
        targetSdk = 35
        versionCode = 12
        versionName = "0.4.4"
    }

    signingConfigs {
        if (hasReleaseSigning) {
            create("release") {
                storeFile = file(requireNotNull(configuredSigningVars["ANDROID_KEYSTORE_PATH"]))
                storePassword = requireNotNull(configuredSigningVars["ANDROID_KEYSTORE_PASSWORD"])
                keyAlias = requireNotNull(configuredSigningVars["ANDROID_KEY_ALIAS"])
                keyPassword = requireNotNull(configuredSigningVars["ANDROID_KEY_PASSWORD"])
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
            // Use release keystore when signing env vars are provided (e.g. GitHub Actions);
            // keep debug signing so local sideload/install works out of the box.
            signingConfig = if (hasReleaseSigning) {
                signingConfigs.getByName("release")
            } else {
                signingConfigs.getByName("debug")
            }
        }
        debug {
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        viewBinding = true
        buildConfig = true
    }

    packaging {
        resources {
            excludes += setOf(
                "META-INF/LICENSE*",
                "META-INF/NOTICE*",
                "META-INF/*.kotlin_module",
                "DebugProbesKt.bin"
            )
        }
    }
}

dependencies {
    implementation("androidx.core:core-ktx:1.17.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("com.google.android.material:material:1.13.0")
    implementation("androidx.activity:activity-ktx:1.11.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
    implementation("com.squareup.okhttp3:okhttp:4.12.0")
    implementation("com.google.mlkit:barcode-scanning:17.3.0")
    implementation("androidx.camera:camera-core:1.4.1")
    implementation("androidx.camera:camera-camera2:1.4.1")
    implementation("androidx.camera:camera-lifecycle:1.4.1")
    implementation("androidx.camera:camera-view:1.4.1")
    testImplementation("junit:junit:4.13.2")
}
