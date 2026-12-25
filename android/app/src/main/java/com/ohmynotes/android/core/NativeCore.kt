package com.ohmynotes.android.core

object NativeCore {
    init {
        System.loadLibrary("oh_my_notes_android")
    }

    external fun call(method: String, argsJson: String): String
}
