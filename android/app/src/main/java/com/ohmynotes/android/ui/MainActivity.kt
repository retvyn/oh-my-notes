package com.ohmynotes.android.ui

import android.annotation.SuppressLint
import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.graphics.Color
import android.net.Uri
import android.os.Bundle
import android.provider.OpenableColumns
import android.provider.Settings
import android.view.ViewGroup
import android.webkit.ConsoleMessage
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.webkit.WebViewAssetLoader
import com.ohmynotes.android.BuildConfig
import com.ohmynotes.android.OhMyNotesApp
import com.ohmynotes.android.bridge.AssetsSubdirHandler
import com.ohmynotes.android.bridge.LibraryAssetsHandler
import com.ohmynotes.android.bridge.SafePathUtils
import com.ohmynotes.android.bridge.WebBridge
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.util.UUID

class MainActivity : AppCompatActivity() {

    private lateinit var webView: WebView
    private lateinit var bridge: WebBridge
    private var pendingImageCallback: ((String?) -> Unit)? = null
    private var lastInsetsJs: String = ""

    private fun readStreamBounded(uri: Uri, maxBytes: Int): Pair<ByteArray?, Boolean> {
        val stream = contentResolver.openInputStream(uri) ?: return Pair(null, false)
        stream.use { input ->
            val out = ByteArrayOutputStream()
            val buf = ByteArray(16 * 1024)
            var total = 0
            while (true) {
                val n = input.read(buf)
                if (n < 0) break
                total += n
                if (total > maxBytes) {
                    return Pair(null, true)
                }
                out.write(buf, 0, n)
            }
            return Pair(out.toByteArray(), false)
        }
    }

    private fun ensureImageExtension(rawName: String?, fallbackExt: String): String {
        val base = rawName?.trim().orEmpty()
        if (base.isEmpty()) return "img-${UUID.randomUUID().toString().take(8)}.$fallbackExt"
        val lower = base.lowercase()
        val hasImageExt = lower.endsWith(".png") || lower.endsWith(".jpg") || lower.endsWith(".jpeg") ||
            lower.endsWith(".webp") || lower.endsWith(".gif") || lower.endsWith(".bmp") || lower.endsWith(".heic")
        return if (hasImageExt) base else "$base.$fallbackExt"
    }

    private val pickImageLauncher =
        registerForActivityResult(ActivityResultContracts.GetContent()) { uri: Uri? ->
            val cb = pendingImageCallback
            pendingImageCallback = null
            if (cb == null) return@registerForActivityResult
            if (uri == null) {
                cb(null)
                return@registerForActivityResult
            }
            Thread {
                if (isDestroyed || (::bridge.isInitialized && bridge.isDestroyed())) return@Thread
                val res = try {
                    val mime = contentResolver.getType(uri).orEmpty()
                    val ext = when {
                        mime.contains("png") -> "png"
                        mime.contains("webp") -> "webp"
                        mime.contains("gif") -> "gif"
                        else -> "jpg"
                    }
                    val displayName = ensureImageExtension(queryDisplayName(uri), ext)
                    val (bytes, tooLarge) = readStreamBounded(uri, MAX_PICK_IMAGE_BYTES)
                    if (tooLarge) {
                        WebBridge.errorEnvelope("too_large", "Image exceeds the 20 MB limit")
                    } else if (bytes == null || bytes.isEmpty()) {
                        WebBridge.errorEnvelope("io_error", "Unable to read selected image")
                    } else if (isDestroyed || bridge.isDestroyed()) {
                        return@Thread
                    } else {
                        bridge.savePickedImageBytes(displayName, bytes)
                    }
                } catch (t: Throwable) {
                    WebBridge.errorEnvelope("io_error", t.message ?: "Failed to import image")
                }
                cb(res)
            }.start()
        }

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        applySystemOrientationPolicy()

        WindowCompat.setDecorFitsSystemWindows(window, false)
        @Suppress("DEPRECATION")
        run {
            window.statusBarColor = Color.TRANSPARENT
            window.navigationBarColor = Color.TRANSPARENT
        }

        val isDarkSystem = (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES
        applySystemBarAppearance(lightIcons = isDarkSystem)

        if (BuildConfig.DEBUG) {
            WebView.setWebContentsDebuggingEnabled(true)
        }

        val app = OhMyNotesApp.from(this)
        val assetLoader = WebViewAssetLoader.Builder()
            .setDomain("appassets.androidplatform.net")
            .addPathHandler("/web/", AssetsSubdirHandler(assets, "web"))
            .addPathHandler("/covers/", AssetsSubdirHandler(assets, "covers"))
            .addPathHandler("/canvases/", AssetsSubdirHandler(assets, "canvases"))
            .addPathHandler("/branding/", AssetsSubdirHandler(assets, "branding"))
            .addPathHandler("/illus/", AssetsSubdirHandler(assets, "illus"))
            .addPathHandler("/icons/", AssetsSubdirHandler(assets, "icons"))
            .addPathHandler("/library/", LibraryAssetsHandler(app.libraryDir))
            .build()

        webView = WebView(this).apply {
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
            )
            setBackgroundColor(if (isDarkSystem) Color.parseColor("#14161A") else Color.parseColor("#F7F5F0"))
            overScrollMode = WebView.OVER_SCROLL_NEVER
            isHorizontalScrollBarEnabled = false
            isVerticalScrollBarEnabled = false

            settings.apply {
                javaScriptEnabled = true
                domStorageEnabled = true
                allowFileAccess = false
                allowContentAccess = false
                mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
                mediaPlaybackRequiresUserGesture = false
                builtInZoomControls = false
                displayZoomControls = false
                setSupportZoom(false)
                useWideViewPort = true
                loadWithOverviewMode = true
                textZoom = 100
                cacheMode = WebSettings.LOAD_DEFAULT
            }

            webViewClient = object : WebViewClient() {
                override fun shouldInterceptRequest(
                    view: WebView,
                    request: WebResourceRequest
                ): WebResourceResponse? {
                    val uri = request.url
                    if (!uri.host.equals("appassets.androidplatform.net", ignoreCase = true) &&
                        (uri.scheme.equals("http", ignoreCase = true) || uri.scheme.equals("https", ignoreCase = true)) &&
                        ::bridge.isInitialized && !bridge.isRemoteImagesEnabled()
                    ) {
                        return WebResourceResponse(
                            "text/plain",
                            "UTF-8",
                            403,
                            "Blocked",
                            mapOf("Cache-Control" to "no-store"),
                            ByteArrayInputStream(ByteArray(0))
                        )
                    }
                    return assetLoader.shouldInterceptRequest(uri)
                }

                override fun shouldOverrideUrlLoading(
                    view: WebView,
                    request: WebResourceRequest
                ): Boolean {
                    val uri = request.url
                    return !SafePathUtils.isAllowedWebViewNavigation(uri.scheme, uri.host, uri.path)
                }

                override fun onPageFinished(view: WebView, url: String) {
                    super.onPageFinished(view, url)
                    if (lastInsetsJs.isNotEmpty()) {
                        view.evaluateJavascript(lastInsetsJs, null)
                    }
                    dispatchConfigSnapshot(resources.configuration)
                }
            }

            webChromeClient = object : WebChromeClient() {
                override fun onConsoleMessage(consoleMessage: ConsoleMessage): Boolean {
                    return super.onConsoleMessage(consoleMessage)
                }
            }
        }

        bridge = WebBridge(
            context = this,
            webView = webView,
            onSystemBarStyle = { lightIcons -> applySystemBarAppearance(lightIcons) },
            onRequestPickImage = { callback ->
                val previous = pendingImageCallback
                pendingImageCallback = callback
                previous?.invoke(null)
                try {
                    pickImageLauncher.launch("image/*")
                } catch (t: Throwable) {
                    pendingImageCallback = null
                    callback(WebBridge.errorEnvelope("unavailable", t.message ?: "No image picker available"))
                }
            }
        )
        webView.addJavascriptInterface(bridge, "OmnNative")

        setContentView(webView)
        installInsetsForwarder()
        installBackHandler()

        webView.loadUrl("https://appassets.androidplatform.net/web/index.html")
    }

    private fun applySystemOrientationPolicy() {
        val accelOn = try {
            Settings.System.getInt(contentResolver, Settings.System.ACCELEROMETER_ROTATION, 0) == 1
        } catch (_: Exception) {
            false
        }
        val isTablet = resources.configuration.smallestScreenWidthDp >= 600
        val target = when {
            accelOn -> ActivityInfo.SCREEN_ORIENTATION_FULL_USER
            isTablet -> ActivityInfo.SCREEN_ORIENTATION_BEHIND
            else -> ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        }
        if (requestedOrientation != target) {
            requestedOrientation = target
        }
    }

    private fun dispatchConfigSnapshot(cfg: Configuration) {
        if (!::webView.isInitialized) return
        val isDark = (cfg.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES
        val orient = if (cfg.orientation == Configuration.ORIENTATION_LANDSCAPE) "landscape" else "portrait"
        val widthDp = cfg.screenWidthDp
        val heightDp = cfg.screenHeightDp
        val js = """
            (function() {
              window.dispatchEvent(new CustomEvent('omn-config', {
                detail: { isDarkSystem: $isDark, orientation: '$orient', widthDp: $widthDp, heightDp: $heightDp }
              }));
              window.dispatchEvent(new Event('resize'));
            })();
        """.trimIndent()
        webView.evaluateJavascript(js, null)
    }

    private fun installInsetsForwarder() {
        ViewCompat.setOnApplyWindowInsetsListener(webView) { view, insets ->
            val sysBars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
            val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
            val density = resources.displayMetrics.density.coerceAtLeast(1f)
            val topDp = sysBars.top / density
            val bottomDp = sysBars.bottom / density
            val leftDp = sysBars.left / density
            val rightDp = sysBars.right / density
            val imeDp = (ime.bottom - sysBars.bottom).coerceAtLeast(0) / density

            val js = """
                (function() {
                  var r = document.documentElement;
                  if (!r) return;
                  r.style.setProperty('--safe-top', '${topDp}px');
                  r.style.setProperty('--safe-bottom', '${bottomDp}px');
                  r.style.setProperty('--safe-left', '${leftDp}px');
                  r.style.setProperty('--safe-right', '${rightDp}px');
                  r.style.setProperty('--ime-height', '${imeDp}px');
                  window.dispatchEvent(new CustomEvent('omn-insets', {
                    detail: { top: $topDp, bottom: $bottomDp, left: $leftDp, right: $rightDp, ime: $imeDp }
                  }));
                })();
            """.trimIndent()
            lastInsetsJs = js
            view.post {
                if (::webView.isInitialized) {
                    webView.evaluateJavascript(js, null)
                }
            }
            insets
        }
        ViewCompat.requestApplyInsets(webView)
    }

    private fun installBackHandler() {
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                if (isFinishing || isDestroyed || !::webView.isInitialized) {
                    isEnabled = false
                    onBackPressedDispatcher.onBackPressed()
                    return
                }
                webView.evaluateJavascript(
                    "(window.__OMN_ON_BACK__ && window.__OMN_ON_BACK__()) ? 'handled' : 'exit'"
                ) { result ->
                    if (isFinishing || isDestroyed) return@evaluateJavascript
                    val handled = result?.contains("handled") == true
                    if (!handled) {
                        isEnabled = false
                        onBackPressedDispatcher.onBackPressed()
                        isEnabled = true
                    }
                }
            }
        })
    }

    private fun applySystemBarAppearance(lightIcons: Boolean) {
        val controller = WindowInsetsControllerCompat(window, window.decorView)
        controller.isAppearanceLightStatusBars = !lightIcons
        controller.isAppearanceLightNavigationBars = !lightIcons
    }

    private fun queryDisplayName(uri: Uri): String? {
        return try {
            contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) c.getString(0) else null
            }
        } catch (_: Exception) {
            null
        }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        if (::webView.isInitialized) {
            dispatchConfigSnapshot(newConfig)
            ViewCompat.requestApplyInsets(webView)
            webView.postDelayed({
                if (::webView.isInitialized) {
                    dispatchConfigSnapshot(resources.configuration)
                    ViewCompat.requestApplyInsets(webView)
                }
            }, 120L)
        }
    }

    override fun onResume() {
        super.onResume()
        applySystemOrientationPolicy()
    }

    override fun onPause() {
        if (::webView.isInitialized) {
            webView.evaluateJavascript("window.__OMN_FLUSH__ && window.__OMN_FLUSH__();", null)
        }
        super.onPause()
    }

    override fun onDestroy() {
        pendingImageCallback = null
        if (::bridge.isInitialized) {
            bridge.shutdown()
        }
        if (::webView.isInitialized) {
            webView.removeJavascriptInterface("OmnNative")
            webView.destroy()
        }
        super.onDestroy()
    }

    companion object {
        private const val MAX_PICK_IMAGE_BYTES = 20 * 1024 * 1024
    }
}
