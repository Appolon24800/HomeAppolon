import java.util.Properties

plugins {
    id("com.android.application")
}

val root: File = rootProject.projectDir.parentFile

// Another checkout can hold the key: HOMELAB_KEYS names its folder.
val keyFolder: File = providers.environmentVariable("HOMELAB_KEYS").orNull?.let { File(it) } ?: File(root, "keystore")

val signing = Properties().apply {
    val file = File(keyFolder, "signing.properties")
    if (file.isFile) file.inputStream().use { load(it) }
}

fun secret(name: String): String? =
    providers.environmentVariable(name).orNull ?: signing.getProperty(name)

val keystore: String? =
    secret("ANDROID_KEYSTORE_FILE") ?: File(keyFolder, "homelab.jks").takeIf { it.isFile }?.path

val abis = providers.gradleProperty("homelabAbis").orElse("arm64-v8a,x86_64")

android {
    namespace = "dev.appolon.homelab"
    compileSdk = 36
    ndkVersion = providers.gradleProperty("homelabNdkVersion").get()

    defaultConfig {
        applicationId = "dev.appolon.homelab"
        minSdk = providers.gradleProperty("homelabMinSdk").get().toInt()
        targetSdk = 36
        versionCode = providers.gradleProperty("appVersionCode").orElse("1").get().toInt()
        versionName = providers.gradleProperty("appVersionName").orElse("2.0-local").get()
        ndk {
            abiFilters += abis.get().split(',')
        }
    }

    signingConfigs {
        // Without a key the release APK stays unsigned, which suits a local size check.
        if (keystore != null) {
            create("release") {
                storeFile = File(keystore)
                storePassword = secret("ANDROID_KEYSTORE_PASSWORD")
                keyAlias = secret("ANDROID_KEY_ALIAS")
                keyPassword = secret("ANDROID_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        getByName("release") {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.findByName("release")
        }
        getByName("debug") {
            applicationIdSuffix = ".dev"
        }
        // The release build beside the user's app, for tests.
        create("staging") {
            initWith(getByName("release"))
            applicationIdSuffix = ".dev"
            signingConfig = signingConfigs.getByName("debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    // scripts/android.py puts the Rust library here before Gradle packages it.
    sourceSets {
        for (variant in listOf("debug", "release", "staging")) {
            getByName(variant).jniLibs.directories.add("build/rust/$variant")
        }
    }

    packaging {
        jniLibs {
            // Compressed, which makes the download less than half as large. Android unpacks the
            // library of the phone's own processor when it installs the app.
            useLegacyPackaging = true
            // The script strips the library and keeps its symbols beside it.
            keepDebugSymbols += "**/*.so"
        }
    }

    lint {
        abortOnError = true
        // Updates are made on purpose, not when lint finds one.
        disable += setOf("GradleDependency", "AndroidGradlePluginVersion", "OldTargetApi")
        checkReleaseBuilds = false
    }
}

dependencies {
    implementation("androidx.core:core:1.17.0")
    implementation("androidx.credentials:credentials:1.6.0")
}
