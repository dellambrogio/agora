plugins {
  alias(libs.plugins.android.application)
  alias(libs.plugins.compose.compiler)
}

// The Rust core (jniLibs/) and its Kotlin bindings (kotlin/uniffi/) are built by tools/android-build.sh.

android {
  namespace = "dev.agora.android"
  compileSdk = 36
  defaultConfig {
    // -Pdemo: a separate app with its own data, for the README screenshots (tools/update-doc.sh).
    applicationId = "dev.agora.android" + if (project.hasProperty("demo")) ".demo" else ""
    minSdk = 29
    targetSdk = 36
    versionCode = 1
    versionName = "0.1.0"
    // The phone is arm64; the demo build runs on the x86_64 emulator.
    ndk { abiFilters += if (project.hasProperty("demo")) "x86_64" else "arm64-v8a" }
  }

  buildTypes {
    release {
      isMinifyEnabled = false
      proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
    }
  }
  compileOptions {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
  }
  buildFeatures {
    compose = true
    aidl = false
    buildConfig = false
    shaders = false
  }

  packaging {
    resources {
      excludes += "/META-INF/{AL2.0,LGPL2.1}"
    }
    // Native libraries stay uncompressed in the APK and are loaded from it directly.
    jniLibs { useLegacyPackaging = false }
  }
}

kotlin {
  jvmToolchain(17)
}

dependencies {
  val composeBom = platform(libs.androidx.compose.bom)
  implementation(composeBom)
  implementation(libs.androidx.core.ktx)
  implementation(libs.androidx.lifecycle.runtime.ktx)
  implementation(libs.androidx.activity.compose)
  implementation(libs.androidx.lifecycle.runtime.compose)
  implementation(libs.androidx.lifecycle.viewmodel.compose)
  implementation(libs.androidx.compose.ui)
  implementation(libs.androidx.compose.ui.tooling.preview)
  implementation(libs.androidx.compose.material3)
  implementation(libs.androidx.compose.material.icons.extended)
  debugImplementation(libs.androidx.compose.ui.tooling)
  implementation(libs.kotlinx.coroutines.android)
  // UniFFI's Kotlin bindings call the Rust library through JNA.
  implementation("net.java.dev.jna:jna:5.17.0@aar")
  // Must match the rustls-platform-verifier-android crate's version in Cargo.lock.
  implementation("org.rustls:rustls-platform-verifier:0.2.0")
}
