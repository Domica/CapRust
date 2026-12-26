plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "domica.caprust.editor"
    compileSdk = 34

    defaultConfig {
        applicationId = "domica.caprust.editor"
        // API 21 is what the NDK clang wrappers are named for and what
        // covers the devices worth supporting. minSdk is set by the
        // engine, not by the UI: the app speaks JSON over a loopback
        // socket to the daemon it starts.
        minSdk = 21
        targetSdk = 34
        versionCode = 44
        versionName = "0.9.50"
    }

    buildTypes {
        release {
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    // The only dependency in the whole project, and it is not optional:
    // Kotlin has no runtime without it. org.json ships with the
    // platform, so JSON-RPC still needs nothing added, and there is no
    // networking or lifecycle library to drift against.
    kotlinOptions {
        jvmTarget = "17"
    }
}

dependencies {
    implementation("org.jetbrains.kotlin:kotlin-stdlib:1.9.24")
    // The JSON-RPC client and the timeline view, shared with the remote companion.
    implementation(project(":common"))
}

// The engine, as a native binary the app starts.
//
// Android 10 and later do not let an app run a binary out of its own
// data directory. The native library folder is the one place an app
// may run one from: the package manager extracts it there and sets
// the exec bit.
//
// Three architectures: arm64 phones, armv7 (older phones), and x86_64
// emulators. The app finds the engine in its own native library folder,
// which Android fills for the architecture it is running on, so the
// APK has to carry all three.
//
// The ffmpeg goes the same way, into the same folder: the engine runs
// it as a separate program, and a program can only be run from there.
//
// One task per architecture, each with its own destination: a Copy
// task needs one, and a destination on a child spec does not count.
// Two architectures: a phone is arm64, an emulator on a laptop is
// x86_64. The app finds the engine in its own native library folder,
// which Android fills for the architecture it is running on, so the
// APK has to carry both.
//
// Three architectures now: arm64 phones, armv7 (older phones), and
// x86_64 emulators.

val jniLibs = file("src/main/jniLibs")

val arm64Target = "aarch64-linux-android"
val armv7Target = "armv7-linux-androideabi"
val x64Target = "x86_64-linux-android"
val x86Target = "i686-linux-android"

fun engineBinary(target: String) =
    rootProject.file("../target/$target/release/caprust-androidd")

fun ffmpegBinary(abi: String) = rootProject.file("../android/ffmpeg/$abi/ffmpeg")

fun ffprobeBinary(abi: String) = rootProject.file("../android/ffmpeg/$abi/ffprobe")

val copyEngineArm64 by tasks.registering(Copy::class) {
    from(engineBinary(arm64Target))
    into(File(jniLibs, "arm64-v8a"))
    rename { "libcaprust-androidd.so" }
    // The binary is not there when the app is built without the
    // engine (a plain `gradle assembleDebug` on a laptop). The app
    // then says the engine is missing, instead of the build failing.
    onlyIf { engineBinary(arm64Target).exists() }
}

val copyEngineArmV7 by tasks.registering(Copy::class) {
    from(engineBinary(armv7Target))
    into(File(jniLibs, "armeabi-v7a"))
    rename { "libcaprust-androidd.so" }
    onlyIf { engineBinary(armv7Target).exists() }
}

val copyEngineX64 by tasks.registering(Copy::class) {
    from(engineBinary(x64Target))
    into(File(jniLibs, "x86_64"))
    rename { "libcaprust-androidd.so" }
    onlyIf { engineBinary(x64Target).exists() }
}

val copyEngineX86 by tasks.registering(Copy::class) {
    from(engineBinary(x86Target))
    into(File(jniLibs, "x86"))
    rename { "libcaprust-androidd.so" }
    onlyIf { engineBinary(x86Target).exists() }
}

val copyFfmpegArm64 by tasks.registering(Copy::class) {
    from(ffmpegBinary("arm64-v8a"))
    into(File(jniLibs, "arm64-v8a"))
    rename { "libffmpeg.so" }
    onlyIf { ffmpegBinary("arm64-v8a").exists() }
}

val copyFfmpegArmV7 by tasks.registering(Copy::class) {
    from(ffmpegBinary("armeabi-v7a"))
    into(File(jniLibs, "armeabi-v7a"))
    rename { "libffmpeg.so" }
    onlyIf { ffmpegBinary("armeabi-v7a").exists() }
}

val copyFfmpegX64 by tasks.registering(Copy::class) {
    from(ffmpegBinary("x86_64"))
    into(File(jniLibs, "x86_64"))
    rename { "libffmpeg.so" }
    onlyIf { ffmpegBinary("x86_64").exists() }
}

val copyFfmpegX86 by tasks.registering(Copy::class) {
    from(ffmpegBinary("x86"))
    into(File(jniLibs, "x86"))
    rename { "libffmpeg.so" }
    onlyIf { ffmpegBinary("x86").exists() }
}

// ffprobe is as essential as ffmpeg: the daemon probes every imported
// file with it to learn its duration. Without libffprobe.so in the APK the
// daemon's --ffprobe path points at a missing file, every probe fails, and
// every clip added to the timeline stays 0 ms (nothing can play).
val copyFfprobeArm64 by tasks.registering(Copy::class) {
    from(ffprobeBinary("arm64-v8a"))
    into(File(jniLibs, "arm64-v8a"))
    rename { "libffprobe.so" }
    onlyIf { ffprobeBinary("arm64-v8a").exists() }
}

val copyFfprobeArmV7 by tasks.registering(Copy::class) {
    from(ffprobeBinary("armeabi-v7a"))
    into(File(jniLibs, "armeabi-v7a"))
    rename { "libffprobe.so" }
    onlyIf { ffprobeBinary("armeabi-v7a").exists() }
}

val copyFfprobeX64 by tasks.registering(Copy::class) {
    from(ffprobeBinary("x86_64"))
    into(File(jniLibs, "x86_64"))
    rename { "libffprobe.so" }
    onlyIf { ffprobeBinary("x86_64").exists() }
}

val copyFfprobeX86 by tasks.registering(Copy::class) {
    from(ffprobeBinary("x86"))
    into(File(jniLibs, "x86"))
    rename { "libffprobe.so" }
    onlyIf { ffprobeBinary("x86").exists() }
}

tasks.named("preBuild") {
    dependsOn(
        copyEngineArm64, copyEngineArmV7, copyEngineX64, copyEngineX86,
        copyFfmpegArm64, copyFfmpegArmV7, copyFfmpegX64, copyFfmpegX86,
        copyFfprobeArm64, copyFfprobeArmV7, copyFfprobeX64, copyFfprobeX86,
    )
}
