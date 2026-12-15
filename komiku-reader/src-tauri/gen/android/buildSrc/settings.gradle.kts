pluginManagement {
    repositories {
        // Runner CI berbagi IP dan Maven Central sering membalas 429.
        // Mirror ini dipakai lebih dulu; portal dan Maven Central tetap fallback.
        maven("https://maven-central.storage-download.googleapis.com/maven2/")
        gradlePluginPortal()
        google()
        mavenCentral()
    }
}
