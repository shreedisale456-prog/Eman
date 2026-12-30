# Keep eman-proto & JSON payload DTOs
-keep class com.eman.client.proto.** { *; }

# Keep TLS pinning & ReconnectPolicy classes
-keep class com.eman.client.net.** { *; }

# Keep Android Keystore store & PairedHostRecord
-keep class com.eman.client.store.** { *; }

# Keep pure-Kotlin input/viewport engines
-keep class com.eman.client.input.** { *; }

# Keep ZXing QR decoder
-keep class com.google.zxing.** { *; }
-dontwarn com.google.zxing.**
