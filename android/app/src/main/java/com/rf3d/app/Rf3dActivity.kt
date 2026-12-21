package com.rf3d.app

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.OpenableColumns
import android.provider.Settings
import android.util.Log
import android.view.MotionEvent
import android.view.View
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

        private const val TAG = "Rf3D"
        private const val REQ_OPEN_DOC = 1001
        private const val REQ_CREATE_DOC = 1002

        @Volatile
        private var pendingPickerTag: String = ""

        @Volatile
        private var pendingCreateUri: Uri? = null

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

    private val contentLoc = IntArray(2)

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
        // Align Activity window coords with GameActivity contentView (winit surface) coords
        var offX = 0f
        var offY = 0f
        try {
            val contentView = findViewById<View>(android.R.id.content)
            if (contentView != null) {
                contentView.getLocationInWindow(contentLoc)
                offX = contentLoc[0].toFloat()
                offY = contentLoc[1].toFloat()
            }
        } catch (_: Exception) {}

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
                    ev.getX(i) - offX,
                    ev.getY(i) - offY,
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
                        ev.getX(i) - offX,
                        ev.getY(i) - offY,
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
                    ev.getX(i) - offX,
                    ev.getY(i) - offY,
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
                        ev.getX(i) - offX,
                        ev.getY(i) - offY,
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
                        ev.getX(i) - offX,
                        ev.getY(i) - offY,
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
            try {
                Environment.isExternalStorageManager()
            } catch (_: Exception) {
                false
            }
        } else {
            true
        }
    }

    @Suppress("unused")
    fun requestAllFilesAccess() {
        runOnUiThread {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && !hasAllFilesAccess()) {
                try {
                    val intent = Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION).apply {
                        data = Uri.parse("package:$packageName")
                    }
                    startActivity(intent)
                } catch (_: Exception) {
                    try {
                        startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))
                    } catch (e: Exception) {
                        Log.e(TAG, "Cannot launch all files access settings", e)
                    }
                }
            }
        }
    }

    @Suppress("unused")
    fun launchOpenDocument(tag: String, allowMultiple: Boolean) {
        pendingPickerTag = tag
        runOnUiThread {
            try {
                val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = "*/*"
                    putExtra(Intent.EXTRA_ALLOW_MULTIPLE, allowMultiple)
                    addFlags(
                        Intent.FLAG_GRANT_READ_URI_PERMISSION or
                            Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION
                    )
                }
                startActivityForResult(intent, REQ_OPEN_DOC)
            } catch (e: Exception) {
                Log.w(TAG, "OPEN_DOCUMENT failed, falling back to GET_CONTENT", e)
                try {
                    val fb = Intent(Intent.ACTION_GET_CONTENT).apply {
                        addCategory(Intent.CATEGORY_OPENABLE)
                        type = "*/*"
                        putExtra(Intent.EXTRA_ALLOW_MULTIPLE, allowMultiple)
                    }
                    startActivityForResult(fb, REQ_OPEN_DOC)
                } catch (e2: Exception) {
                    Log.e(TAG, "No file picker available", e2)
                }
            }
        }
    }

    @Suppress("unused")
    fun launchCreateDocument(tag: String, suggestedName: String, mimeType: String) {
        pendingPickerTag = tag
        runOnUiThread {
            try {
                val intent = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = mimeType
                    putExtra(Intent.EXTRA_TITLE, suggestedName)
                    addFlags(
                        Intent.FLAG_GRANT_WRITE_URI_PERMISSION or
                            Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION
                    )
                }
                startActivityForResult(intent, REQ_CREATE_DOC)
            } catch (e: Exception) {
                Log.e(TAG, "CREATE_DOCUMENT failed", e)
            }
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

        val tagSnapshot = pendingPickerTag
        if (requestCode == REQ_OPEN_DOC) {
            // Take persistable permissions immediately on main thread
            for (uri in uris) {
                try {
                    contentResolver.takePersistableUriPermission(
                        uri,
                        Intent.FLAG_GRANT_READ_URI_PERMISSION
                    )
                } catch (_: Exception) {}
            }
            // Copy potentially huge 3D assets off the UI thread to prevent ANR / crashes
            Thread {
                val paths = mutableListOf<String>()
                for (uri in uris) {
                    copyUriToCache(uri, tagSnapshot)?.let { paths.add(it.absolutePath) }
                }
                if (paths.isNotEmpty()) {
                    try {
                        nativeOnPickerResult(tagSnapshot, paths.joinToString("\n"))
                    } catch (e: Exception) {
                        Log.e(TAG, "nativeOnPickerResult failed", e)
                    }
                }
            }.start()
        } else if (requestCode == REQ_CREATE_DOC) {
            val uri = uris.first()
            try {
                contentResolver.takePersistableUriPermission(
                    uri,
                    Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                )
            } catch (_: Exception) {}
            pendingCreateUri = uri
            val name = sanitizeName(queryDisplayName(uri) ?: "rf3d_export.glb")
            val outDir = getExternalFilesDir(Environment.DIRECTORY_DOCUMENTS) ?: filesDir
            if (!outDir.exists()) outDir.mkdirs()
            val dest = File(outDir, name)
            try {
                nativeOnPickerResult(tagSnapshot, dest.absolutePath)
            } catch (e: Exception) {
                Log.e(TAG, "nativeOnPickerResult create failed", e)
            }
        }
    }

    @Suppress("unused")
    fun commitSafOutput(srcPath: String) {
        val uri = pendingCreateUri ?: return
        pendingCreateUri = null
        Thread {
            try {
                val src = File(srcPath)
                if (!src.exists()) return@Thread
                contentResolver.openOutputStream(uri, "wt")?.use { output ->
                    src.inputStream().use { input ->
                        input.copyTo(output)
                    }
                }
            } catch (e: Exception) {
                Log.e(TAG, "commitSafOutput failed", e)
            }
        }.start()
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

    private fun sanitizeName(raw: String): String {
        val cleaned = raw.replace(Regex("[/\\\\:*?\"<>|]"), "_").trim()
        return if (cleaned.isEmpty()) "asset_${System.currentTimeMillis()}" else cleaned
    }

    private fun sniffExtension(file: File, tag: String): String {
        return try {
            val header = ByteArray(16)
            val n = file.inputStream().use { it.read(header) }
            if (n >= 4) {
                if (header[0] == 'g'.code.toByte() && header[1] == 'l'.code.toByte() &&
                    header[2] == 'T'.code.toByte() && header[3] == 'F'.code.toByte()
                ) return ".glb"
                if (header[0] == 'R'.code.toByte() && header[1] == 'F'.code.toByte() &&
                    header[2] == '3'.code.toByte() && header[3] == 'D'.code.toByte()
                ) return ".rf3d"
                if (header[0] == 0x89.toByte() && header[1] == 'P'.code.toByte() &&
                    header[2] == 'N'.code.toByte() && header[3] == 'G'.code.toByte()
                ) return ".png"
                if (header[0] == 0xFF.toByte() && header[1] == 0xD8.toByte()) return ".jpg"
            }
            val text = String(header, 0, n.coerceAtLeast(0), Charsets.UTF_8).trimStart()
            if (text.startsWith("{")) return ".gltf"
            if (text.startsWith("#") || text.startsWith("v ") || text.startsWith("o ") || text.startsWith("mtllib")) {
                return ".obj"
            }
            when {
                tag == "open_project" -> ".rf3d"
                tag.startsWith("tex:") -> ".png"
                else -> ".glb"
            }
        } catch (_: Exception) {
            when {
                tag == "open_project" -> ".rf3d"
                tag.startsWith("tex:") -> ".png"
                else -> ".glb"
            }
        }
    }

    private fun copyUriToCache(uri: Uri, tag: String): File? {
        return try {
            val rawName = sanitizeName(queryDisplayName(uri) ?: "picked_${System.currentTimeMillis()}")
            val importDir = File(cacheDir, "imports")
            if (!importDir.exists()) importDir.mkdirs()
            val tmpFile = File(importDir, rawName)
            contentResolver.openInputStream(uri)?.use { input ->
                FileOutputStream(tmpFile).use { output ->
                    input.copyTo(output)
                }
            } ?: return null
            if (!tmpFile.name.contains('.')) {
                val ext = sniffExtension(tmpFile, tag)
                val renamed = File(importDir, tmpFile.name + ext)
                if (tmpFile.renameTo(renamed)) renamed else tmpFile
            } else {
                tmpFile
            }
        } catch (e: Exception) {
            Log.e(TAG, "copyUriToCache failed for $uri", e)
            null
        }
    }
}
