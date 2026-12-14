plugins {
    id("com.android.application")
}

val workspaceVersion = providers.fileContents(rootProject.layout.projectDirectory.file("../Cargo.toml")).asText.map {
    Regex("""^version = "(\d+\.\d+\.\d+)"$""", RegexOption.MULTILINE).find(it)?.groupValues?.get(1)
        ?: error("no version line in Cargo.toml")
}.get()

android {
    namespace = "io.github.valeronm.sparedongle"
    compileSdk = 37
    ndkVersion = "30.0.16248370"

    defaultConfig {
        applicationId = "io.github.valeronm.sparedongle"
        minSdk = 26
        targetSdk = 37
        versionCode = 1
        versionName = workspaceVersion
        ndk.abiFilters += "arm64-v8a"
    }
}

val ndkDirectory = androidComponents.sdkComponents.ndkDirectory

val cargoNdk = tasks.register<Exec>("cargoNdk") {
    val workspace = rootDir.parentFile
    workingDir = workspace
    doFirst { environment("ANDROID_NDK_HOME", ndkDirectory.get().asFile.absolutePath) }
    commandLine("cargo", "ndk", "-t", "arm64-v8a", "-o", "android/app/src/main/jniLibs",
        "build", "--release", "-p", "diagjni")
}
tasks.named("preBuild") { dependsOn(cargoNdk) }

kotlin {
    compilerOptions { allWarningsAsErrors = true }
}
