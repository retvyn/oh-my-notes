package com.ohmynotes.android.bridge

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test
import java.io.File
import java.nio.file.Files

class SafePathUtilsTest {
    @Test
    fun blocksPathTraversalAndEncodedEscapes() {
        assertNull(SafePathUtils.sanitizeRelativePath(""))
        assertNull(SafePathUtils.sanitizeRelativePath("/"))
        assertNull(SafePathUtils.sanitizeRelativePath("../secret.txt"))
        assertNull(SafePathUtils.sanitizeRelativePath(".assets/../../etc/passwd"))
        assertNull(SafePathUtils.sanitizeRelativePath("%2e%2e/secret.txt"))
        assertNull(SafePathUtils.sanitizeRelativePath("a\\b.png"))
        assertNull(SafePathUtils.sanitizeRelativePath("img.png\u0000.jpg"))
        assertEquals(".assets/guides/hero image.png", SafePathUtils.sanitizeRelativePath("/.assets/guides/hero%20image.png"))
    }

    @Test
    fun resolvesOnlyFilesInsideLibraryRoot() {
        val tempRoot = Files.createTempDirectory("omn-safe-path-test").toFile()
        try {
            val lib = File(tempRoot, "library").apply { mkdirs() }
            val assets = File(lib, ".assets").apply { mkdirs() }
            val inside = File(assets, "pic.png").apply { writeBytes(byteArrayOf(1, 2, 3)) }
            val outside = File(tempRoot, "outside.txt").apply { writeText("nope") }

            val resolved = SafePathUtils.resolveContainedFile(lib, ".assets/pic.png")
            assertNotNull(resolved)
            assertEquals(inside.canonicalFile, resolved)

            assertNull(SafePathUtils.resolveContainedFile(lib, "../outside.txt"))
            assertNull(SafePathUtils.resolveContainedFile(lib, "%2e%2e/outside.txt"))
            assertNull(SafePathUtils.resolveContainedFile(lib, ".assets/missing.png"))
            assertNotNull(outside)
        } finally {
            tempRoot.deleteRecursively()
        }
    }

    @Test
    fun infersCommonStudioMimeTypes() {
        assertEquals("text/html", SafePathUtils.inferMimeType("index.html"))
        assertEquals("application/javascript", SafePathUtils.inferMimeType("assets/app.js"))
        assertEquals("text/css", SafePathUtils.inferMimeType("style.css"))
        assertEquals("image/svg+xml", SafePathUtils.inferMimeType("icon.svg"))
        assertEquals("image/jpeg", SafePathUtils.inferMimeType("aurora-1.jpg"))
        assertEquals("font/woff2", SafePathUtils.inferMimeType("KaTeX.woff2"))
    }
}
