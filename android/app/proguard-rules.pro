-keep class okhttp3.** { *; }
-dontwarn okhttp3.**
-dontwarn okio.**

# Google ML Kit Barcode Scanning (bundled offline model)
-keep class com.google.mlkit.** { *; }
-dontwarn com.google.mlkit.**
-keep class com.google.android.libraries.barhopper.** { *; }
-dontwarn com.google.android.libraries.barhopper.**
-dontwarn com.google.android.gms.**
-dontwarn javax.annotation.**
