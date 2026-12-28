plugins { id("com.android.application") }

// The key stays on the owner's computer; see docs/RELEASING.md. Without it only a debug app can be built.
val keyFolder: String? = System.getenv("SM_ANDROID_KEYS")

android {
    namespace = "net.scannermap.app"
    compileSdk = 37
    defaultConfig {
        applicationId = "net.scannermap.app"
        minSdk = 29
        targetSdk = 36
        // Raise both for every app that is given out: phones only ever take a higher number.
        versionCode = 2
        versionName = "1.1"
        // Another place can be given for trying an update out before it is public.
        buildConfigField("String", "UPDATES", "\"${System.getenv("SM_ANDROID_UPDATES") ?: "https://github.com/poisonednumber/Scanner-map/releases/latest/download"}\"")
    }
    signingConfigs {
        if (keyFolder != null) create("release") {
            storeFile = file("$keyFolder/scanner-map.p12")
            storePassword = file("$keyFolder/password.txt").readText().trim()
            keyAlias = "scanner-map"
            keyPassword = storePassword
        }
    }
    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
            signingConfig = signingConfigs.findByName("release")
        }
    }
    buildFeatures { buildConfig = true }
    compileOptions { sourceCompatibility = JavaVersion.VERSION_17; targetCompatibility = JavaVersion.VERSION_17 }
    testOptions { unitTests.isReturnDefaultValues = true }
    lint { abortOnError = true; checkReleaseBuilds = false }
}

dependencies {
    implementation("androidx.webkit:webkit:1.18.0")
    implementation("com.squareup.okhttp3:okhttp:5.5.1")
    testImplementation("junit:junit:4.13.2")
    // Android has its own copy, which tests on a computer can't use.
    testImplementation("org.json:json:20250517")
}
