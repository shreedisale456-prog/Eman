# Keep eman-proto & JSON payload DTOs
-keep class com.eman.client.proto.** { *; }

# Keep TLS pinning & ReconnectPolicy classes
-keep class com.eman.client.net.** { *; }

# Keep Android Keystore store & PairedHostRecord
-keep class com.eman.client.store.** { *; }

# Keep pure-Kotlin input/viewport engines
-keep class com.eman.client.input.** { *; }

# Keep Reverse-Mode MediaProjection & H.264 mirror classes
-keep class com.eman.client.mirror.** { *; }

# Keep ZXing QR decoder
-keep class com.google.zxing.** { *; }
-dontwarn com.google.zxing.**
