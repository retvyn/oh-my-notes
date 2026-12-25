-keepattributes *Annotation*,Signature,InnerClasses,EnclosingMethod

# Keep Rust JNI entrypoints intact
-keep class com.ohmynotes.android.core.NativeCore { *; }
-keepclasseswithmembernames class * {
    native <methods>;
}

# Keep WebView @JavascriptInterface bridge methods and class
-keep class android.webkit.JavascriptInterface { *; }
-keepclassmembers class com.ohmynotes.android.bridge.WebBridge {
    @android.webkit.JavascriptInterface <methods>;
}
-keep class com.ohmynotes.android.bridge.WebBridge {
    @android.webkit.JavascriptInterface <methods>;
}
-keepclassmembers class * {
    @android.webkit.JavascriptInterface <methods>;
}

# Keep AndroidX WebKit asset loader reflection hooks
-keep class androidx.webkit.** { *; }
