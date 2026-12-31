import java.io.File

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

val cargoTomlFile = File(rootDir.parentFile, "Cargo.toml")
val resolvedVersionName: String = run {
    val fromProp = (findProperty("releaseVersion") as String?)?.trim()
    if (!fromProp.isNullOrEmpty()) return@run fromProp
    if (cargoTomlFile.isFile) {
        val match = Regex("""(?m)^version\s*=\s*"([^"]+)"""").find(cargoTomlFile.readText())
        if (match != null) return@run match.groupValues[1]
    }
    "0.0.15"
}

val resolvedVersionCode: Int = run {
    val fromEnv = System.getenv("ANDROID_VERSION_CODE")?.trim()?.toIntOrNull()
    if (fromEnv != null && fromEnv > 0) return@run fromEnv
    val base = resolvedVersionName.substringBefore('-')
    val parts = base.split('.').mapNotNull { it.toIntOrNull() }
    val computed = if (parts.size >= 3) {
        parts[0] * 10000 + parts[1] * 100 + parts[2]
    } else {
        2
    }
    maxOf(2, computed)
}

val enableAbiSplits = (findProperty("enableAbiSplits") as String?)?.toBoolean() == true

val keystorePath = System.getenv("ANDROID_KEYSTORE_PATH")?.trim().orEmpty()
val keystorePassword = System.getenv("ANDROID_KEYSTORE_PASSWORD")?.trim().orEmpty()
val keyAliasEnv = System.getenv("ANDROID_KEY_ALIAS")?.trim().orEmpty()
val keyPasswordEnv = System.getenv("ANDROID_KEY_PASSWORD")?.trim().orEmpty()
val hasReleaseSigning = keystorePath.isNotEmpty() &&
    File(keystorePath).isFile &&
    keystorePassword.isNotEmpty() &&
    keyAliasEnv.isNotEmpty() &&
    keyPasswordEnv.isNotEmpty()

android {
    namespace = "com.ohmynotes.android"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.ohmynotes.android"
        minSdk = 26
        targetSdk = 35
        versionCode = resolvedVersionCode
        versionName = resolvedVersionName

        resourceConfigurations += listOf("en", "zh-rCN", "zh")

        if (!enableAbiSplits) {
            ndk {
                abiFilters += listOf("arm64-v8a")
            }
        }
    }

    signingConfigs {
        if (hasReleaseSigning) {
            create("release") {
                storeFile = File(keystorePath)
                storePassword = keystorePassword
                keyAlias = keyAliasEnv
                keyPassword = keyPasswordEnv
                enableV1Signing = true
                enableV2Signing = true
                enableV3Signing = true
            }
        }
    }

    splits {
        abi {
            isEnable = enableAbiSplits
            reset()
            if (enableAbiSplits) {
                include("arm64-v8a", "armeabi-v7a", "x86_64")
                isUniversalApk = true
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            isDebuggable = false
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
            signingConfig = if (hasReleaseSigning) {
                signingConfigs.getByName("release")
            } else {
                signingConfigs.getByName("debug")
            }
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
        viewBinding = false
        buildConfig = true
    }

    dependenciesInfo {
        includeInApk = false
        includeInBundle = false
    }

    sourceSets["main"].jniLibs.srcDirs("src/main/jniLibs")

    packaging {
        jniLibs {
            useLegacyPackaging = true
        }
        resources {
            excludes += listOf(
                "/META-INF/{AL2.0,LGPL2.1}",
                "/META-INF/*.kotlin_module",
                "/META-INF/LICENSE*",
                "/META-INF/NOTICE*",
                "/META-INF/DEPENDENCIES",
                "DebugProbesKt.bin",
                "kotlin/**/*.kotlin_builtins",
                "kotlin-tooling-metadata.json"
            )
        }
    }
}

dependencies {
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.appcompat:appcompat:1.7.0")
    implementation("androidx.activity:activity-ktx:1.9.3")
    implementation("androidx.webkit:webkit:1.12.1")

    constraints {
        implementation("androidx.customview:customview:1.1.0") {
            because("Matches cached AndroidX version and fixes 1.0.0 issues without requiring Material")
        }
    }

    testImplementation("junit:junit:4.13.2")
}
