plugins {
    kotlin("jvm")
    id("org.jetbrains.compose")
    id("org.jetbrains.kotlin.plugin.compose")
}

kotlin {
    jvmToolchain(21)
}

dependencies {
    implementation(compose.desktop.currentOs)
    implementation(compose.material3)
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-swing:1.10.2")
    // Binding spike: JNA → Rust cdylib (ffi.rs). UniFFI remains the
    // alternative pending the spike report + DECISION.
    implementation("net.java.dev.jna:jna:5.14.0")
}

compose.desktop {
    application {
        mainClass = "MainKt"
        nativeDistributions {
            packageName = "infi-g"
            packageVersion = "0.1.0"
        }
    }
}
