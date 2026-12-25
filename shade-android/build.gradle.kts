plugins { id("com.android.application") version "9.5.3" apply false }

// Java and Kotlin read "!" in a path as the end of a jar name, so compiling inside a folder
// such as "dorks!" fails. In that case only, build outputs go to ~/.cache/shade-android.
if ("!" in rootDir.path) {
    allprojects {
        layout.buildDirectory.set(File(System.getProperty("user.home"), ".cache/shade-android/$name"))
    }
}
