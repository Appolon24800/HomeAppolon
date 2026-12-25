# Rust finds these classes and methods by name through JNI.
-keep class dev.appolon.homelab.Native { *; }
-keep class dev.appolon.homelab.Host { *; }
-keepclassmembers class dev.appolon.homelab.MainActivity { public void gpui*(...); }
