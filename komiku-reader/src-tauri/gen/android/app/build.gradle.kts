import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

// google-services.json is restored from a CI secret and never committed. Skip
// the plugin when it is absent so an ordinary local build still compiles; the
// push code checks Firebase initialization at runtime.
if (file("google-services.json").exists()) {
    apply(plugin = "com.google.gms.google-services")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

// The reader APK is always reader-only. cloudflared and the tunnel supervisor
// live in the separate com.omnitoon.reader.node helper, built from
// komiku-reader/node-helper and published in the node-data release. The vault
// is fetched from that release only after the user types the passphrase.
android {
    compileSdk = 37
    namespace = "com.omnitoon.reader"

    // CI restores the release keystore from secrets and passes its path and
    // credentials through the environment. Local builds without them fall
    // back to the debug key below.
    val releaseKeystorePath = System.getenv("OMNITOON_ANDROID_KEYSTORE")?.trim().orEmpty()
    val releaseKeystoreFile = releaseKeystorePath.takeIf { it.isNotEmpty() }?.let { project.file(it) }
    signingConfigs {
        if (releaseKeystoreFile?.isFile == true) {
            val storePasswordValue = System.getenv("OMNITOON_ANDROID_KEYSTORE_PASSWORD").orEmpty()
            val keyAliasValue = System.getenv("OMNITOON_ANDROID_KEY_ALIAS").orEmpty()
            val keyPasswordValue = System.getenv("OMNITOON_ANDROID_KEY_PASSWORD").orEmpty()
            require(storePasswordValue.isNotEmpty() && keyAliasValue.isNotEmpty() && keyPasswordValue.isNotEmpty()) {
                "Keystore rilis ada, tetapi OMNITOON_ANDROID_KEYSTORE_PASSWORD, " +
                    "OMNITOON_ANDROID_KEY_ALIAS, dan OMNITOON_ANDROID_KEY_PASSWORD harus diisi."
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
        manifestPlaceholders["usesCleartextTraffic"] = "true"
        applicationId = "com.omnitoon.reader"
        minSdk = 24
        targetSdk = 37
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
    }
    packaging {
        jniLibs {
            // cloudflared belongs to the helper APK. Ignore a leftover copy
            // from an old local node build so the reader never ships it.
            excludes.add("**/libcloudflared.so")
        }
    }
    buildTypes {
        getByName("debug") {
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            packaging {
                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
                jniLibs.keepDebugSymbols.add("*/armeabi-v7a/*.so")
                jniLibs.keepDebugSymbols.add("*/x86/*.so")
                jniLibs.keepDebugSymbols.add("*/x86_64/*.so")
            }
        }
        getByName("release") {
            // Use the release key when CI provides it. Local sideload builds
            // fall back to the debug keystore so they still update over an
            // existing debug install.
            signingConfig = signingConfigs.findByName("release")
                ?: signingConfigs.getByName("debug")
            optimization {
               enable = true
            }
            proguardFiles(
                *fileTree(".") {
                  include("**/*.pro")
                  exclude("build/**")
                }.files.toTypedArray()
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    buildFeatures {
        buildConfig = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

rust {
    rootDirRel = "../../../"
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    implementation("androidx.work:work-runtime-ktx:2.12.0")
    implementation(platform("com.google.firebase:firebase-bom:35.2.0"))
    implementation("com.google.firebase:firebase-messaging")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

apply(from = file("tauri.build.gradle.kts"))
