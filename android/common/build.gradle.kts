plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "domica.caprust.common"
    compileSdk = 34

    defaultConfig {
        minSdk = 21
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }
}

dependencies {
    implementation("org.jetbrains.kotlin:kotlin-stdlib:1.9.24")
}

// Shared code between the two apps: the JSON-RPC [Client] and the
// canvas [TimelineView]. Nothing here needs a native binary, so this
// module has no jniLibs copy tasks -- only the editor APK carries the
// engine.
