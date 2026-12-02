plugins {
    id("com.android.application") version "9.3.0"
    id("org.jetbrains.kotlin.plugin.compose") version "2.2.10"
}
android {
    namespace = "org.textamp.mobile"
    compileSdk = 36
    defaultConfig {
        applicationId = "org.textamp.mobile"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        minSdk = 26
        targetSdk = 36
        ndk { abiFilters += "arm64-v8a" }
        versionCode = 1
        versionName = "1.0"
    }
    sourceSets {
        for (profile in listOf("debug", "release")) {
            getByName(profile).jniLibs.srcDir(file("build/generated/native/$profile"))
        }
    }
    buildFeatures { compose = true }
}
dependencies {
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20250517")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation("androidx.test.uiautomator:uiautomator:2.3.0")
    implementation("androidx.media3:media3-session:1.8.0")
    implementation("androidx.activity:activity-compose:1.11.0")
    implementation(platform("androidx.compose:compose-bom:2025.10.01"))
    implementation("androidx.compose.material3:material3")
}
abstract class PackageNative : Sync() {
    @get:Internal abstract val output: DirectoryProperty
}
androidComponents.onVariants { variant ->
    val release = variant.buildType == "release"
    val profile = if (release) "release" else "debug"
    val root = rootProject.projectDir.parentFile
    val buildCore = tasks.register<Exec>("buildCore" + variant.name.replaceFirstChar { it.uppercase() }) {
        workingDir(root)
        commandLine(listOf("android/build-core.sh") + if (release) listOf("--release") else emptyList())
    }
    val nativeLibs = tasks.register<PackageNative>("packageCore" + variant.name.replaceFirstChar { it.uppercase() }) {
        dependsOn(buildCore)
        from(root.resolve("target/aarch64-linux-android/$profile/libtextamp_android.so")) { into("arm64-v8a") }
        output.set(layout.buildDirectory.dir("generated/native/$profile"))
        into(output)
    }
    tasks.matching { it.name == "merge" + variant.name.replaceFirstChar { c -> c.uppercase() } + "JniLibFolders" }.configureEach { dependsOn(nativeLibs) }
}
