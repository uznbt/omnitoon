import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application") version "9.3.1"
    id("org.jetbrains.kotlin.android") version "2.2.10"
}

// The helper shares the app version so node-manifest.json can compare its
// versionCode with the installed helper. Tauri uses this same formula for the
// main Android package.
// tauri.conf.json only has one top-level "version"; avoid pulling a JSON
// parser into the Gradle script classpath just for this field.
val tauriConfig = file("../src-tauri/tauri.conf.json").readText()
val appVersion = Regex("\"version\"\\s*:\\s*\"([^\"]+)\"")
    .find(tauriConfig)
    ?.groupValues
    ?.get(1)
    ?.trim()
    .orEmpty()
    .ifEmpty { "0.1.0" }
val versionParts = appVersion.split(".").mapNotNull { it.toIntOrNull() }
val appVersionCode = if (versionParts.size >= 3) {
    versionParts[0] * 1_000_000 + versionParts[1] * 1_000 + versionParts[2]
} else {
    1
}

val helperAbi = (findProperty("toonamoraAbi") as String?)?.trim().orEmpty()
val helperAbis = if (helperAbi.isNotEmpty()) {
    listOf(helperAbi)
} else {
    listOf("arm64-v8a", "armeabi-v7a", "x86_64")
}
if (helperAbi.isNotEmpty()) {
    val binary = file("src/main/jniLibs/$helperAbi/libcloudflared.so")
    require(binary.isFile) {
        "Build helper $helperAbi membutuhkan $binary. Unduh cloudflared-linux-* lebih dulu."
    }
}

android {
    namespace = "com.toonamora.reader.node"
    compileSdk = 37

    // CI restores the same release key as the main app. The signature-level
    // service permission only lets the matching ToonAmora package bind.
    val releaseKeystorePath = System.getenv("TOONAMORA_ANDROID_KEYSTORE")?.trim().orEmpty()
    val releaseKeystoreFile = releaseKeystorePath.takeIf { it.isNotEmpty() }?.let { file(it) }
    signingConfigs {
        if (releaseKeystoreFile?.isFile == true) {
            val storePasswordValue = System.getenv("TOONAMORA_ANDROID_KEYSTORE_PASSWORD").orEmpty()
            val keyAliasValue = System.getenv("TOONAMORA_ANDROID_KEY_ALIAS").orEmpty()
            val keyPasswordValue = System.getenv("TOONAMORA_ANDROID_KEY_PASSWORD").orEmpty()
            require(
                storePasswordValue.isNotEmpty() &&
                    keyAliasValue.isNotEmpty() &&
                    keyPasswordValue.isNotEmpty()
            ) {
                "Keystore rilis ada, tetapi TOONAMORA_ANDROID_KEYSTORE_PASSWORD, " +
                    "TOONAMORA_ANDROID_KEY_ALIAS, dan TOONAMORA_ANDROID_KEY_PASSWORD harus diisi."
            }
            create("release") {
                storeFile = releaseKeystoreFile
                storeType = "PKCS12"
                storePassword = storePasswordValue
                keyAlias = keyAliasValue
                keyPassword = keyPasswordValue
            }
        }
    }

    defaultConfig {
        applicationId = "com.toonamora.reader.node"
        minSdk = 24
        targetSdk = 37
        versionCode = appVersionCode
        versionName = appVersion
        ndk {
            abiFilters.addAll(helperAbis)
        }
    }

    packaging {
        jniLibs {
            // cloudflared is executed from nativeLibraryDir. Android 10+ blocks
            // execve from writable app data, so the binary must be extracted by
            // the installer.
            useLegacyPackaging = true
        }
    }

    buildTypes {
        getByName("release") {
            signingConfig = signingConfigs.findByName("release")
                ?: signingConfigs.getByName("debug")
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}
