package com.ohmynotes.android.bridge

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.net.Uri
import android.os.Build
import android.util.Base64
import android.view.HapticFeedbackConstants
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.appcompat.app.AppCompatDelegate
import androidx.core.content.FileProvider
import androidx.core.os.LocaleListCompat
import com.ohmynotes.android.BuildConfig
import com.ohmynotes.android.OhMyNotesApp
import com.ohmynotes.android.core.NativeCore
import org.json.JSONObject
import java.io.File
import java.util.Locale
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference

class WebBridge(
    private val context: Context,
    private val webView: WebView,
    private val onSystemBarStyle: (Boolean) -> Unit,
    private val onRequestPickImage: ((String?) -> Unit) -> Unit
) {
    private val app = OhMyNotesApp.from(context)
    private val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
    private val executor = Executors.newSingleThreadExecutor { r ->
        Thread(r, "omn-bridge-io").apply { isDaemon = true }
    }
    private val syncThreadIdx = AtomicInteger(1)
    private val syncExecutor = Executors.newFixedThreadPool(2) { r ->
        Thread(r, "omn-sync-net-${syncThreadIdx.getAndIncrement()}").apply { isDaemon = true }
    }
    private val uiDestroyed = AtomicBoolean(false)
    @Volatile
    private var remoteImagesEnabled: Boolean = readSavedRemoteImages()

    private fun readSavedRemoteImages(): Boolean {
        val raw = prefs.getString(KEY_STUDIO_PREFS, null) ?: return true
        return try {
            JSONObject(raw).optBoolean("remoteImages", true)
        } catch (_: Exception) {
            true
        }
    }

    fun isRemoteImagesEnabled(): Boolean = remoteImagesEnabled

    @JavascriptInterface
    fun invoke(callId: String, method: String, argsJson: String) {
        if (uiDestroyed.get()) return
        if (method == "native.pickImage") {
            webView.post {
                if (uiDestroyed.get()) return@post
                onRequestPickImage { savedJson ->
                    val payload = savedJson ?: errorEnvelope("cancelled", "Image selection cancelled")
                    deliverResult(callId, payload)
                }
            }
            return
        }

        val targetExecutor = if (isNetworkOrBackupMethod(method)) syncExecutor else executor
        val mustFinishOnExit = isFlushCriticalMethod(method)
        try {
            targetExecutor.execute {
                if (uiDestroyed.get() && !mustFinishOnExit) return@execute
                val resultJson = try {
                    when {
                        method.startsWith("native.") -> handleNativeMethod(method, argsJson)
                        else -> NativeCore.call(method, argsJson)
                    }
                } catch (t: Throwable) {
                    errorEnvelope("bridge_error", t.message ?: "Unexpected native bridge error")
                }
                deliverResult(callId, resultJson)
            }
        } catch (_: RejectedExecutionException) {
        }
    }

    private fun isFlushCriticalMethod(method: String): Boolean {
        return method == "saveRichDocument" ||
            method == "saveDocument" ||
            method == "saveBoard" ||
            method == "mutateDatabase" ||
            method == "updateDocumentMeta" ||
            method == "native.savePrefs"
    }

    private fun isNetworkOrBackupMethod(method: String): Boolean {
        return method == "syncRunNow" ||
            method == "syncTestProfile" ||
            method == "cloudConnect" ||
            method == "cloudSyncNow" ||
            method == "cloudUnlockE2ee" ||
            method == "cloudSignOut" ||
            method == "backupCreate" ||
            method == "backupRestore" ||
            method == "listVersions" ||
            method == "getVersionDiff" ||
            method == "restoreVersion"
    }

    private fun handleNativeMethod(method: String, argsJson: String): String {
        val args = try {
            if (argsJson.isBlank()) JSONObject() else JSONObject(argsJson)
        } catch (_: Exception) {
            JSONObject()
        }
        return when (method) {
            "native.getEnv" -> {
                val cfg = context.resources.configuration
                val isDarkSystem = (cfg.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES
                val orientation = if (cfg.orientation == Configuration.ORIENTATION_LANDSCAPE) "landscape" else "portrait"
                val savedPrefs = prefs.getString(KEY_STUDIO_PREFS, null)
                val deviceName = buildString {
                    val mfg = Build.MANUFACTURER?.trim().orEmpty()
                    val model = Build.MODEL?.trim().orEmpty()
                    if (mfg.isNotEmpty() && !model.startsWith(mfg, ignoreCase = true)) {
                        append(mfg).append(' ')
                    }
                    append(model.ifEmpty { "Android" })
                }
                val data = JSONObject().apply {
                    put("platform", "android")
                    put("versionName", BuildConfig.VERSION_NAME)
                    put("deviceName", deviceName)
                    put("sdkInt", Build.VERSION.SDK_INT)
                    put("locale", Locale.getDefault().toLanguageTag())
                    put("isDarkSystem", isDarkSystem)
                    put("orientation", orientation)
                    put("widthDp", cfg.screenWidthDp)
                    put("heightDp", cfg.screenHeightDp)
                    put("libraryDir", app.libraryDir.absolutePath)
                    put("appDataDir", app.appDataDir.absolutePath)
                    val parsedPrefs: Any = if (savedPrefs != null) {
                        try {
                            JSONObject(savedPrefs)
                        } catch (_: Exception) {
                            JSONObject.NULL
                        }
                    } else {
                        JSONObject.NULL
                    }
                    put("prefs", parsedPrefs)
                }
                okEnvelope(data)
            }

            "native.savePrefs" -> {
                val prefsObj = args.optJSONObject("prefs") ?: args
                remoteImagesEnabled = prefsObj.optBoolean("remoteImages", true)
                prefs.edit().putString(KEY_STUDIO_PREFS, prefsObj.toString()).commit()
                val lang = prefsObj.optString("language", "system")
                webView.post {
                    if (uiDestroyed.get()) return@post
                    val locales = when (lang) {
                        "zh" -> LocaleListCompat.forLanguageTags("zh-CN")
                        "en" -> LocaleListCompat.forLanguageTags("en")
                        else -> LocaleListCompat.getEmptyLocaleList()
                    }
                    if (AppCompatDelegate.getApplicationLocales() != locales) {
                        AppCompatDelegate.setApplicationLocales(locales)
                    }
                }
                okEnvelope(JSONObject().put("saved", true))
            }

            "native.setSystemBars" -> {
                val lightIcons = args.optBoolean("lightIcons", false)
                webView.post {
                    if (!uiDestroyed.get()) onSystemBarStyle(lightIcons)
                }
                okEnvelope(JSONObject().put("lightIcons", lightIcons))
            }

            "native.haptic" -> {
                val kind = args.optString("kind", "light")
                webView.post {
                    if (uiDestroyed.get()) return@post
                    val flag = when (kind) {
                        "heavy", "confirm" -> HapticFeedbackConstants.LONG_PRESS
                        "medium" -> HapticFeedbackConstants.CONTEXT_CLICK
                        "tick" -> HapticFeedbackConstants.CLOCK_TICK
                        else -> HapticFeedbackConstants.KEYBOARD_TAP
                    }
                    webView.performHapticFeedback(flag)
                }
                okEnvelope(JSONObject().put("triggered", true))
            }

            "native.copyText" -> {
                val text = args.optString("text", "")
                webView.post {
                    if (uiDestroyed.get()) return@post
                    val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                    clipboard?.setPrimaryClip(ClipData.newPlainText("Oh My Notes", text))
                }
                okEnvelope(JSONObject().put("copied", true))
            }

            "native.readClipboard" -> {
                val clipRef = AtomicReference("")
                val latch = CountDownLatch(1)
                webView.post {
                    try {
                        if (!uiDestroyed.get()) {
                            val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                            val item = clipboard?.primaryClip?.getItemAt(0)
                            clipRef.set(item?.coerceToText(context)?.toString().orEmpty())
                        }
                    } catch (_: Exception) {
                    } finally {
                        latch.countDown()
                    }
                }
                latch.await(1, TimeUnit.SECONDS)
                okEnvelope(JSONObject().put("text", clipRef.get()))
            }

            "native.shareText" -> {
                val title = args.optString("title", "Oh My Notes")
                val text = args.optString("text", "")
                val errRef = AtomicReference<String?>(null)
                val latch = CountDownLatch(1)
                webView.post {
                    try {
                        if (!uiDestroyed.get()) {
                            val intent = Intent(Intent.ACTION_SEND).apply {
                                type = "text/plain"
                                putExtra(Intent.EXTRA_SUBJECT, title)
                                putExtra(Intent.EXTRA_TEXT, text)
                                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                            }
                            context.startActivity(Intent.createChooser(intent, title).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                        }
                    } catch (t: Throwable) {
                        errRef.set(t.message ?: "No app available to share text")
                    } finally {
                        latch.countDown()
                    }
                }
                latch.await(2, TimeUnit.SECONDS)
                errRef.get()?.let { return errorEnvelope("unavailable", it) }
                okEnvelope(JSONObject().put("shared", true))
            }

            "native.shareFile" -> {
                val filePath = args.optString("path", "").trim()
                val mimeType = args.optString("mimeType", "application/zip")
                val title = args.optString("title", "Oh My Notes Backup")
                val file = File(filePath)
                if (filePath.isEmpty() || !file.isFile) {
                    return errorEnvelope("not_found", "Backup file not found")
                }
                val allowedRootA = File(app.appDataDir, "backups").canonicalFile
                val allowedRootB = File(context.cacheDir, "backups").canonicalFile
                val canonFile = file.canonicalFile
                val insideAllowed = canonFile.path.startsWith(allowedRootA.path + File.separator) ||
                    canonFile.path.startsWith(allowedRootB.path + File.separator)
                if (!insideAllowed) {
                    return errorEnvelope("invalid_arg", "File outside backup directory")
                }
                val uri = FileProvider.getUriForFile(context, "${BuildConfig.APPLICATION_ID}.fileprovider", canonFile)
                val errRef = AtomicReference<String?>(null)
                val latch = CountDownLatch(1)
                webView.post {
                    try {
                        if (!uiDestroyed.get()) {
                            val intent = Intent(Intent.ACTION_SEND).apply {
                                type = mimeType
                                putExtra(Intent.EXTRA_SUBJECT, title)
                                putExtra(Intent.EXTRA_STREAM, uri)
                                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                            }
                            context.startActivity(Intent.createChooser(intent, title).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                        }
                    } catch (t: Throwable) {
                        errRef.set(t.message ?: "No app available to share file")
                    } finally {
                        latch.countDown()
                    }
                }
                latch.await(2, TimeUnit.SECONDS)
                errRef.get()?.let { return errorEnvelope("unavailable", it) }
                okEnvelope(JSONObject().put("shared", true))
            }

            "native.openExternalUrl" -> {
                val url = args.optString("url", "").trim()
                val lower = url.lowercase(Locale.ROOT)
                if (!(lower.startsWith("https://") || lower.startsWith("http://") || lower.startsWith("mailto:"))) {
                    return errorEnvelope("invalid_arg", "Only http, https, and mailto links are supported")
                }
                val errRef = AtomicReference<String?>(null)
                val latch = CountDownLatch(1)
                webView.post {
                    try {
                        if (!uiDestroyed.get()) {
                            val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                            context.startActivity(intent)
                        }
                    } catch (t: Throwable) {
                        errRef.set(t.message ?: "No app available to open link")
                    } finally {
                        latch.countDown()
                    }
                }
                latch.await(2, TimeUnit.SECONDS)
                errRef.get()?.let { return errorEnvelope("unavailable", it) }
                okEnvelope(JSONObject().put("opened", true))
            }

            "native.importPresetCover" -> {
                val name = args.optString("name", "").filter { it.isLetterOrDigit() || it == '-' || it == '_' }
                if (name.isEmpty()) {
                    return errorEnvelope("invalid_arg", "Invalid preset cover name")
                }
                val isStudio = name.startsWith("studio-")
                val ext = if (isStudio) "webp" else "jpg"
                val assetPath = if (isStudio) "canvases/$name.$ext" else "covers/$name.$ext"
                val bytes = context.assets.open(assetPath).use { it.readBytes() }
                val assetsDir = File(app.libraryDir, ".assets").apply { mkdirs() }
                val dest = File(assetsDir, "cover-$name.$ext")
                if (!dest.exists()) {
                    val tmp = File(assetsDir, ".cover-$name-${UUID.randomUUID().toString().take(8)}.tmp")
                    try {
                        tmp.writeBytes(bytes)
                        if (!tmp.renameTo(dest)) {
                            if (!dest.exists()) {
                                tmp.copyTo(dest, overwrite = true)
                            }
                            tmp.delete()
                        }
                    } catch (t: Throwable) {
                        tmp.delete()
                        throw t
                    }
                }
                val relPath = ".assets/cover-$name.$ext"
                val data = JSONObject().apply {
                    put("relPath", relPath)
                    put("url", "/library/$relPath")
                }
                okEnvelope(data)
            }

            else -> errorEnvelope("invalid_arg", "Unknown native method: $method")
        }
    }

    fun savePickedImageBytes(fileName: String, bytes: ByteArray): String {
        val b64 = Base64.encodeToString(bytes, Base64.NO_WRAP)
        val args = JSONObject().apply {
            put("fileName", fileName)
            put("base64", b64)
        }
        return NativeCore.call("saveAsset", args.toString())
    }

    private fun deliverResult(callId: String, resultJson: String) {
        if (uiDestroyed.get()) return
        val quotedId = JSONObject.quote(callId)
        val quotedPayload = JSONObject.quote(resultJson)
            .replace("\u2028", "\\u2028")
            .replace("\u2029", "\\u2029")
        val js = "window.__OMN_RESOLVE__ && window.__OMN_RESOLVE__($quotedId, $quotedPayload);"
        webView.post {
            if (!uiDestroyed.get()) {
                webView.evaluateJavascript(js, null)
            }
        }
    }

    fun isDestroyed(): Boolean = uiDestroyed.get()

    fun shutdown() {
        uiDestroyed.set(true)
        executor.shutdown()
        syncExecutor.shutdown()
        try {
            executor.awaitTermination(1500, TimeUnit.MILLISECONDS)
        } catch (_: InterruptedException) {
            Thread.currentThread().interrupt()
        }
    }

    companion object {
        private const val PREFS_NAME = "omn_studio_prefs"
        private const val KEY_STUDIO_PREFS = "studio_prefs_json"

        fun okEnvelope(data: JSONObject): String =
            JSONObject().put("ok", true).put("data", data).toString()

        fun errorEnvelope(code: String, message: String): String =
            JSONObject()
                .put("ok", false)
                .put("error", JSONObject().put("code", code).put("message", message))
                .toString()
    }
}
