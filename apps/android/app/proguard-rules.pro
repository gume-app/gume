# The Rust engine finds these by name: Java_app_opencut_android_Engine_….
# It never calls back into Kotlin, so nothing else has to keep its name.
-keep class app.opencut.android.Engine { native <methods>; }
