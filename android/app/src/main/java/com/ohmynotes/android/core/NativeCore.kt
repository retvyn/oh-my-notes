package com.ohmynotes.android.core

object NativeCore {
    init {
        System.loadLibrary("oh_my_notes_android")
    }

    external fun call(method: String, argsJson: String): String

    external fun initLibrary(
        libraryDir: String,
        appDataDir: String,
        deviceName: String,
        seedIfEmpty: Boolean
    ): String

    external fun listEntries(folderId: String?, query: String?): String

    external fun listTrash(): String

    external fun loadDocument(id: String): String

    external fun saveDocument(id: String, title: String, markdownBody: String): String

    external fun toggleTodo(id: String, blockIndex: Int, done: Boolean): String

    external fun createDocument(
        title: String,
        parentId: String?,
        markdown: Boolean,
        initialMarkdown: String?
    ): String

    external fun createFolder(title: String, parentId: String?): String

    external fun renameEntry(id: String, newTitle: String): String

    external fun setPinned(id: String, pinned: Boolean): String

    external fun duplicateEntry(id: String, newTitle: String?): String

    external fun duplicateAsMarkdown(id: String, newTitle: String?): String

    external fun trashEntry(id: String): String

    external fun restoreTrash(id: String): String

    external fun purgeTrash(id: String): String

    external fun searchDocuments(query: String): String

    external fun getDocumentStats(id: String): String

    external fun importGuides(chinese: Boolean): String

    external fun getLibraryInfo(): String
}
