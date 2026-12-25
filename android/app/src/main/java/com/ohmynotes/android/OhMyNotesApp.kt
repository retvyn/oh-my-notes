package com.ohmynotes.android

import android.app.Application
import android.content.Context
import java.io.File

class OhMyNotesApp : Application() {
    val libraryDir: File
        get() = File(filesDir, "library").apply { mkdirs() }

    val appDataDir: File
        get() = File(filesDir, "app_data").apply { mkdirs() }

    companion object {
        fun from(context: Context): OhMyNotesApp =
            context.applicationContext as OhMyNotesApp
    }
}
