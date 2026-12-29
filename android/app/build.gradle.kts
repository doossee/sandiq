import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

// one version for the whole project: Cargo.toml
val version = Regex("(?m)^version = \"([^\"]+)\"").find(rootDir.resolve("../Cargo.toml").readText())!!.groupValues[1]
val keystore: String? = System.getenv("SANDIQ_KEYSTORE")


android {
    namespace = "app.sandiq"
    compileSdk = 36

    defaultConfig {
        applicationId = "app.sandiq"
        minSdk = 30
        targetSdk = 36
        versionName = version
        // Google Play takes each number once: the release workflow counts them
        versionCode = System.getenv("SANDIQ_VERSION_CODE")?.toInt() ?: 1
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }

    signingConfigs {
        if (keystore != null) create("upload") {
            storeFile = file(keystore)
            storeType = "pkcs12"
            storePassword = System.getenv("SANDIQ_KEYSTORE_PASSWORD")
            keyAlias = "upload"
            keyPassword = System.getenv("SANDIQ_KEYSTORE_PASSWORD")
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.findByName("upload")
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
    // the app speaks Russian only, like the desktop one
    lint { disable += setOf("HardcodedText", "SetTextI18n", "GradleDependency", "AndroidGradlePluginVersion", "NewerVersionAvailable") }
    // Google Play does not read this block; it only makes builds differ
    dependenciesInfo {
        includeInApk = false
        includeInBundle = false
    }
}

kotlin { compilerOptions { jvmTarget = JvmTarget.JVM_17 } }

dependencies {
    val compose = platform("androidx.compose:compose-bom:2025.09.00")
    implementation(compose)
    implementation("androidx.compose.material3:material3")
    implementation("androidx.activity:activity-compose:1.11.0")
    implementation("androidx.credentials:credentials:1.6.0")
    implementation("androidx.autofill:autofill:1.3.0")

    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
    androidTestImplementation("androidx.test.uiautomator:uiautomator:2.3.0")
}
