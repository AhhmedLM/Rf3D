package com.rf3d.app

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.OpenableColumns
import android.provider.Settings
import android.view.MotionEvent
import android.view.WindowManager
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.google.androidgamesdk.GameActivity
import java.io.File
import java.io.FileOutputStream

class Rf3dActivity : GameActivity() {

    companion object {
        init {
            System.loadLibrary("rf3d")
        }

        private const val REQ_OPEN_DOC = 1001
        private const val REQ_CREATE_DOC = 1002

        @JvmStatic
        external fun nativeOnMotionEvent(
            pointerId: Int,
            toolType: Int,
            action: Int,
            x: Float,
            y: Float,
            pressure: Float,
            touchMajor: Float,
            primaryBtn: Boolean,
            timestampMs: Long
        )

        @JvmStatic
        external fun nativeOnPickerResult(tag: String, pathsJoined: String)
    }

    private var pendingPickerTag: String = ""
    private var pendingCreateUri: Uri? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        hideSystemBars()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) {
            hideSystemBars()
        }
    }

    private fun hideSystemBars() {
        WindowCompat.setDecorFitsSystemWindows(window, false)
        val controller = WindowInsetsControllerCompat(window, window.decorView)
        controller.systemBarsBehavior =
            WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        controller.hide(WindowInsetsCompat.Type.statusBars() or WindowInsetsCompat.Type.navigationBars())
    }

    override fun dispatchTouchEvent(ev: MotionEvent): Boolean {
        forwardMotionEvent(ev)
        return super.dispatchTouchEvent(ev)
    }

    override fun onGenericMotionEvent(ev: MotionEvent): Boolean {
        if (ev.actionMasked == MotionEvent.ACTION_HOVER_MOVE ||
            ev.actionMasked == MotionEvent.ACTION_HOVER_ENTER ||
            ev.actionMasked == MotionEvent.ACTION_HOVER_EXIT
        ) {
            forwardMotionEvent(ev)
        }
        return super.onGenericMotionEvent(ev)
    }

    private fun forwardMotionEvent(ev: MotionEvent) {
        val masked = ev.actionMasked
        val actionIdx = ev.actionIndex
        val primaryBtn = (ev.buttonState and MotionEvent.BUTTON_STYLUS_PRIMARY) != 0
        val ts = ev.eventTime

        when (masked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                val i = actionIdx
                nativeOnMotionEvent(
                    ev.getPointerId(i),
                    ev.getToolType(i),
                    0, // Down
                    ev.getX(i),
                    ev.getY(i),
                    ev.getPressure(i),
                    ev.getTouchMajor(i),
                    primaryBtn,
                    ts
                )
            }
            MotionEvent.ACTION_MOVE -> {
                for (i in 0 until ev.pointerCount) {
                    nativeOnMotionEvent(
                        ev.getPointerId(i),
                        ev.getToolType(i),
                        1, // Move
                        ev.getX(i),
                        ev.getY(i),
                        ev.getPressure(i),
                        ev.getTouchMajor(i),
                        primaryBtn,
                        ts
                    )
                }
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                val i = actionIdx
                nativeOnMotionEvent(
                    ev.getPointerId(i),
                    ev.getToolType(i),
                    2, // Up
                    ev.getX(i),
                    ev.getY(i),
                    ev.getPressure(i),
                    ev.getTouchMajor(i),
                    primaryBtn,
                    ts
                )
            }
            MotionEvent.ACTION_CANCEL -> {
                for (i in 0 until ev.pointerCount) {
                    nativeOnMotionEvent(
                        ev.getPointerId(i),
                        ev.getToolType(i),
                        3, // Cancel
                        ev.getX(i),
                        ev.getY(i),
                        ev.getPressure(i),
                        ev.getTouchMajor(i),
                        primaryBtn,
                        ts
                    )
                }
            }
            MotionEvent.ACTION_HOVER_MOVE, MotionEvent.ACTION_HOVER_ENTER -> {
                for (i in 0 until ev.pointerCount) {
                    nativeOnMotionEvent(
                        ev.getPointerId(i),
                        ev.getToolType(i),
                        4, // Hover
                        ev.getX(i),
                        ev.getY(i),
                        ev.getPressure(i),
                        ev.getTouchMajor(i),
                        primaryBtn,
                        ts
                    )
                }
            }
        }
    }

    // --- Called from Rust via JNI ---

    @Suppress("unused")
    fun hasAllFilesAccess(): Boolean {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Environment.isExternalStorageManager()
        } else {
            true
        }
    }

    @Suppress("unused")
    fun requestAllFilesAccess() {
        runOnUiThread {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && !Environment.isExternalStorageManager()) {
                try {
                    val intent = Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION).apply {
                        data = Uri.parse("package:$packageName")
                    }
                    startActivity(intent)
                } catch (_: Exception) {
                    startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))
                }
            }
        }
    }

    @Suppress("unused")
    fun launchOpenDocument(tag: String, allowMultiple: Boolean) {
        pendingPickerTag = tag
        runOnUiThread {
            val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                addCategory(Intent.CATEGORY_OPENABLE)
                type = "*/*"
                putExtra(Intent.EXTRA_ALLOW_MULTIPLE, allowMultiple)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
            }
            startActivityForResult(intent, REQ_OPEN_DOC)
        }
    }

    @Suppress("unused")
    fun launchCreateDocument(tag: String, suggestedName: String, mimeType: String) {
        pendingPickerTag = tag
        runOnUiThread {
            val intent = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
                addCategory(Intent.CATEGORY_OPENABLE)
                type = mimeType
                putExtra(Intent.EXTRA_TITLE, suggestedName)
                addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
            }
            startActivityForResult(intent, REQ_CREATE_DOC)
        }
    }

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (resultCode != Activity.RESULT_OK || data == null) return

        val uris = mutableListOf<Uri>()
        data.data?.let { uris.add(it) }
        data.clipData?.let { clip ->
            for (i in 0 until clip.itemCount) {
                uris.add(clip.getItemAt(i).uri)
            }
        }
        if (uris.isEmpty()) return

        if (requestCode == REQ_OPEN_DOC) {
            val paths = mutableListOf<String>()
            for (uri in uris) {
                try {
                    contentResolver.takePersistableUriPermission(
                        uri,
                        Intent.FLAG_GRANT_READ_URI_PERMISSION
                    )
                } catch (_: Exception) {}
                copyUriToCache(uri)?.let { paths.add(it.absolutePath) }
            }
            if (paths.isNotEmpty()) {
                nativeOnPickerResult(pendingPickerTag, paths.joinToString("\n"))
            }
        } else if (requestCode == REQ_CREATE_DOC) {
            val uri = uris.first()
            try {
                contentResolver.takePersistableUriPermission(
                    uri,
                    Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                )
            } catch (_: Exception) {}
            pendingCreateUri = uri
            val name = queryDisplayName(uri) ?: "rf3d_export.glb"
            val outDir = getExternalFilesDir(Environment.DIRECTORY_DOCUMENTS) ?: filesDir
            val dest = File(outDir, name)
            nativeOnPickerResult(pendingPickerTag, dest.absolutePath)
        }
    }

    @Suppress("unused")
    fun commitSafOutput(srcPath: String) {
        val uri = pendingCreateUri ?: return
        pendingCreateUri = null
        try {
            val src = File(srcPath)
            if (!src.exists()) return
            contentResolver.openOutputStream(uri, "wt")?.use { output ->
                src.inputStream().use { input ->
                    input.copyTo(output)
                }
            }
        } catch (_: Exception) {}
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

    private fun copyUriToCache(uri: Uri): File? {
        return try {
            val name = queryDisplayName(uri) ?: "picked_${System.currentTimeMillis()}"
            val outFile = File(cacheDir, name)
            contentResolver.openInputStream(uri)?.use { input ->
                FileOutputStream(outFile).use { output ->
                    input.copyTo(output)
                }
            }
            outFile
        } catch (_: Exception) {
            null
        }
    }
}
