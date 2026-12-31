package com.ohmynotes.android.bridge

import android.content.res.AssetManager
import android.webkit.WebResourceResponse
import androidx.webkit.WebViewAssetLoader
import java.io.ByteArrayInputStream
import java.io.File
import java.io.FileInputStream
import java.io.IOException

object SafePathUtils {
    private fun percentDecode(raw: String): String {
        val out = java.io.ByteArrayOutputStream(raw.length)
        var i = 0
        while (i < raw.length) {
            val ch = raw[i]
            if (ch == '%' && i + 2 < raw.length) {
                val hi = Character.digit(raw[i + 1], 16)
                val lo = Character.digit(raw[i + 2], 16)
                if (hi >= 0 && lo >= 0) {
                    out.write((hi shl 4) or lo)
                    i += 3
                    continue
                }
            }
            val bytes = ch.toString().toByteArray(Charsets.UTF_8)
            out.write(bytes)
            i++
        }
        return String(out.toByteArray(), Charsets.UTF_8)
    }

    fun sanitizeDecodedPath(rawPath: String): String? {
        if (rawPath.contains('\u0000')) return null
        val trimmed = rawPath.trimStart('/')
        if (trimmed.isEmpty()) return null
        val parts = trimmed.split('/')
        for (part in parts) {
            if (part.isEmpty() || part == "." || part == ".." || part.contains('\\')) {
                return null
            }
        }
        return parts.joinToString("/")
    }

    fun sanitizeRelativePath(rawPath: String): String? {
        return sanitizeDecodedPath(percentDecode(rawPath))
    }

    fun resolveContainedFile(baseDir: File, rawPath: String): File? {
        val safeRel = sanitizeRelativePath(rawPath) ?: return null
        return resolveContainedSanitized(baseDir, safeRel)
    }

    fun resolveContainedDecodedFile(baseDir: File, rawPath: String): File? {
        val safeRel = sanitizeDecodedPath(rawPath) ?: return null
        return resolveContainedSanitized(baseDir, safeRel)
    }

    private fun resolveContainedSanitized(baseDir: File, safeRel: String): File? {
        return try {
            val baseCanon = baseDir.canonicalFile
            val target = File(baseCanon, safeRel).canonicalFile
            val prefix = baseCanon.path.trimEnd(File.separatorChar) + File.separatorChar
            if (!target.path.startsWith(prefix)) return null
            if (!target.isFile || !target.canRead()) return null
            target
        } catch (_: IOException) {
            null
        }
    }

    fun inferMimeType(path: String): String {
        val lower = path.lowercase()
        return when {
            lower.endsWith(".html") || lower.endsWith(".htm") -> "text/html"
            lower.endsWith(".js") || lower.endsWith(".mjs") -> "application/javascript"
            lower.endsWith(".css") -> "text/css"
            lower.endsWith(".json") -> "application/json"
            lower.endsWith(".svg") -> "image/svg+xml"
            lower.endsWith(".png") -> "image/png"
            lower.endsWith(".jpg") || lower.endsWith(".jpeg") -> "image/jpeg"
            lower.endsWith(".webp") -> "image/webp"
            lower.endsWith(".gif") -> "image/gif"
            lower.endsWith(".woff2") -> "font/woff2"
            lower.endsWith(".woff") -> "font/woff"
            lower.endsWith(".ttf") -> "font/ttf"
            lower.endsWith(".pdf") -> "application/pdf"
            lower.endsWith(".mp4") -> "video/mp4"
            lower.endsWith(".mp3") -> "audio/mpeg"
            lower.endsWith(".txt") || lower.endsWith(".md") -> "text/plain"
            else -> "application/octet-stream"
        }
    }

    fun inferLibraryMimeType(path: String): String {
        val mime = inferMimeType(path)
        return when (mime) {
            "text/html", "application/javascript" -> "application/octet-stream"
            else -> mime
        }
    }

    fun isAllowedWebViewNavigation(scheme: String?, host: String?, path: String?): Boolean {
        if (!scheme.equals("https", ignoreCase = true)) return false
        if (!host.equals("appassets.androidplatform.net", ignoreCase = true)) return false
        val p = path ?: return false
        return p == "/web" || p == "/web/" || p == "/web/index.html"
    }
}

class AssetsSubdirHandler(
    private val assets: AssetManager,
    private val subdir: String
) : WebViewAssetLoader.PathHandler {
    override fun handle(path: String): WebResourceResponse? {
        val targetRel = if (path.isEmpty() || path == "/") "index.html" else path
        val safeRel = SafePathUtils.sanitizeDecodedPath(targetRel) ?: return notFound()
        val assetPath = if (subdir.isEmpty()) safeRel else "$subdir/$safeRel"
        return try {
            val stream = assets.open(assetPath)
            val mime = SafePathUtils.inferMimeType(assetPath)
            val encoding = if (mime.startsWith("text/") || mime == "application/javascript" || mime == "application/json" || mime == "image/svg+xml") "UTF-8" else null
            val headers = mutableMapOf(
                "Cache-Control" to "no-cache",
                "X-Content-Type-Options" to "nosniff",
                "Access-Control-Allow-Origin" to "https://appassets.androidplatform.net"
            )
            if (subdir == "web" && safeRel == "index.html") {
                headers["Content-Security-Policy"] =
                    "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https: http:; font-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
            }
            WebResourceResponse(mime, encoding, 200, "OK", headers, stream)
        } catch (_: IOException) {
            notFound()
        }
    }

    private fun notFound(): WebResourceResponse = WebResourceResponse(
        "text/plain",
        "UTF-8",
        404,
        "Not Found",
        mapOf("Cache-Control" to "no-store"),
        ByteArrayInputStream(ByteArray(0))
    )
}

class LibraryAssetsHandler(
    private val libraryDir: File
) : WebViewAssetLoader.PathHandler {
    override fun handle(path: String): WebResourceResponse {
        val file = SafePathUtils.resolveContainedDecodedFile(libraryDir, path)
            ?: return WebResourceResponse(
                "text/plain",
                "UTF-8",
                404,
                "Not Found",
                mapOf("Cache-Control" to "no-store"),
                ByteArrayInputStream(ByteArray(0))
            )
        val mime = SafePathUtils.inferLibraryMimeType(file.name)
        val encoding = if (mime.startsWith("text/") || mime == "image/svg+xml") "UTF-8" else null
        return try {
            val headers = mapOf(
                "Cache-Control" to "no-cache",
                "X-Content-Type-Options" to "nosniff",
                "Content-Security-Policy" to "default-src 'none'; style-src 'unsafe-inline'; sandbox",
                "Access-Control-Allow-Origin" to "https://appassets.androidplatform.net"
            )
            WebResourceResponse(mime, encoding, 200, "OK", headers, FileInputStream(file))
        } catch (_: IOException) {
            WebResourceResponse(
                "text/plain",
                "UTF-8",
                500,
                "Error",
                mapOf("Cache-Control" to "no-store"),
                ByteArrayInputStream(ByteArray(0))
            )
        }
    }
}
