package com.eman.client.mirror

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.content.Context
import android.graphics.Path
import android.media.AudioManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.util.DisplayMetrics
import android.view.WindowManager
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import com.eman.client.proto.EmanProto
import java.lang.ref.WeakReference

object EmanAccessibilityBridge {
    private val mainHandler = Handler(Looper.getMainLooper())
    @Volatile
    private var serviceRef: WeakReference<EmanAccessibilityService>? = null
    @Volatile
    var isReady: Boolean = false
        private set
    var onAvailabilityChanged: ((Boolean) -> Unit)? = null

    internal fun attach(svc: EmanAccessibilityService) {
        serviceRef = WeakReference(svc)
        isReady = true
        mainHandler.post { onAvailabilityChanged?.invoke(true) }
    }

    internal fun detach(svc: EmanAccessibilityService) {
        if (serviceRef?.get() === svc) {
            serviceRef = null
            isReady = false
            mainHandler.post { onAvailabilityChanged?.invoke(false) }
        }
    }

    fun handleTouchEvent(ev: EmanProto.Packet.MobileTouchEvent) {
        serviceRef?.get()?.onRemoteTouch(ev)
    }

    fun handleNavAction(action: Byte) {
        serviceRef?.get()?.onRemoteNav(action)
    }

    fun handleTextEvent(text: String) {
        serviceRef?.get()?.onRemoteText(text)
    }

    fun handleKeyEvent(ev: EmanProto.Packet.KeyEvent) {
        serviceRef?.get()?.onRemoteKey(ev)
    }
}

class EmanAccessibilityService : AccessibilityService() {
    private val strokeBuilder = TouchStrokeBuilder()

    override fun onServiceConnected() {
        super.onServiceConnected()
        EmanAccessibilityBridge.attach(this)
    }

    override fun onUnbind(intent: android.content.Intent?): Boolean {
        EmanAccessibilityBridge.detach(this)
        return super.onUnbind(intent)
    }

    override fun onDestroy() {
        EmanAccessibilityBridge.detach(this)
        super.onDestroy()
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {}
    override fun onInterrupt() {}

    private fun screenDims(): Pair<Int, Int> {
        val wm = getSystemService(Context.WINDOW_SERVICE) as WindowManager
        val dm = DisplayMetrics()
        @Suppress("DEPRECATION")
        wm.defaultDisplay.getRealMetrics(dm)
        return dm.widthPixels.coerceAtLeast(360) to dm.heightPixels.coerceAtLeast(360)
    }

    fun onRemoteTouch(ev: EmanProto.Packet.MobileTouchEvent) {
        val (w, h) = screenDims()
        val now = System.currentTimeMillis()
        when (ev.action) {
            EmanProto.MobileTouchAction.DOWN -> {
                strokeBuilder.onDown(MobileInputEngine.clampToScreen(ev.x, ev.y, w, h), now)
            }
            EmanProto.MobileTouchAction.MOVE -> {
                strokeBuilder.onMove(MobileInputEngine.clampToScreen(ev.x, ev.y, w, h))
            }
            EmanProto.MobileTouchAction.UP -> {
                val g = strokeBuilder.onUp(MobileInputEngine.clampToScreen(ev.x, ev.y, w, h), now)
                if (g != null) dispatchBuiltGesture(g)
            }
            EmanProto.MobileTouchAction.CANCEL -> strokeBuilder.onCancel()
            EmanProto.MobileTouchAction.SCROLL -> {
                val g = MobileInputEngine.buildScrollGesture(ev.x, ev.y, ev.scrollDeltaY, w, h)
                if (g != null) dispatchBuiltGesture(g)
            }
        }
    }

    private fun dispatchBuiltGesture(g: DispatchedGesture) {
        val path = Path()
        val dur: Long
        when (g) {
            is DispatchedGesture.Tap -> {
                path.moveTo(g.x, g.y)
                dur = g.durationMs
            }
            is DispatchedGesture.LongPress -> {
                path.moveTo(g.x, g.y)
                dur = g.durationMs
            }
            is DispatchedGesture.Swipe -> {
                if (g.points.isEmpty()) return
                path.moveTo(g.points[0].x, g.points[0].y)
                for (i in 1 until g.points.size) {
                    path.lineTo(g.points[i].x, g.points[i].y)
                }
                dur = g.durationMs
            }
        }
        val stroke = GestureDescription.StrokeDescription(path, 0L, dur)
        val desc = GestureDescription.Builder().addStroke(stroke).build()
        dispatchGesture(desc, null, null)
    }

    fun onRemoteNav(action: Byte) {
        when (action) {
            EmanProto.MobileNav.BACK -> performGlobalAction(GLOBAL_ACTION_BACK)
            EmanProto.MobileNav.HOME -> performGlobalAction(GLOBAL_ACTION_HOME)
            EmanProto.MobileNav.RECENTS -> performGlobalAction(GLOBAL_ACTION_RECENTS)
            EmanProto.MobileNav.NOTIFICATIONS -> performGlobalAction(GLOBAL_ACTION_NOTIFICATIONS)
            EmanProto.MobileNav.WAKE_SCREEN -> {
                val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
                if (!pm.isInteractive) {
                    @Suppress("DEPRECATION")
                    val wl = pm.newWakeLock(
                        PowerManager.SCREEN_BRIGHT_WAKE_LOCK or PowerManager.ACQUIRE_CAUSES_WAKEUP,
                        "eman:wake"
                    )
                    wl.acquire(1500)
                }
            }
            EmanProto.MobileNav.VOLUME_UP -> {
                val am = getSystemService(Context.AUDIO_SERVICE) as AudioManager
                am.adjustStreamVolume(AudioManager.STREAM_MUSIC, AudioManager.ADJUST_RAISE, AudioManager.FLAG_SHOW_UI)
            }
            EmanProto.MobileNav.VOLUME_DOWN -> {
                val am = getSystemService(Context.AUDIO_SERVICE) as AudioManager
                am.adjustStreamVolume(AudioManager.STREAM_MUSIC, AudioManager.ADJUST_LOWER, AudioManager.FLAG_SHOW_UI)
            }
            EmanProto.MobileNav.LOCK_SCREEN -> {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                    performGlobalAction(GLOBAL_ACTION_LOCK_SCREEN)
                }
            }
        }
    }

    fun onRemoteText(text: String) {
        val node = findFocus(AccessibilityNodeInfo.FOCUS_INPUT) ?: return
        try {
            val cur = node.text?.toString() ?: ""
            val updated = MobileInputEngine.applyTextEdit(cur, text, isBackspace = false)
            val args = Bundle().apply {
                putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, updated)
            }
            node.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, args)
        } finally {
            @Suppress("DEPRECATION")
            node.recycle()
        }
    }

    fun onRemoteKey(ev: EmanProto.Packet.KeyEvent) {
        if (ev.action != EmanProto.KeyAction.DOWN) return
        val ctrl = (ev.modifiers.toInt() and 1) != 0
        if (ev.keyCode == 0x29) { // Esc
            performGlobalAction(GLOBAL_ACTION_BACK)
            return
        }
        val node = findFocus(AccessibilityNodeInfo.FOCUS_INPUT) ?: return
        try {
            when {
                ev.keyCode == 0x2A -> { // Backspace
                    val cur = node.text?.toString() ?: ""
                    val updated = MobileInputEngine.applyTextEdit(cur, null, isBackspace = true)
                    val args = Bundle().apply {
                        putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, updated)
                    }
                    node.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, args)
                }
                ev.keyCode == 0x28 -> { // Enter
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                        node.performAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_IME_ENTER.id)
                    } else {
                        val cur = node.text?.toString() ?: ""
                        val args = Bundle().apply {
                            putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, "$cur\n")
                        }
                        node.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, args)
                    }
                }
                ctrl && ev.keyCode == 0x04 -> { // Ctrl+A
                    val len = node.text?.length ?: 0
                    val args = Bundle().apply {
                        putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, 0)
                        putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, len)
                    }
                    node.performAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, args)
                }
                ctrl && ev.keyCode == 0x06 -> node.performAction(AccessibilityNodeInfo.ACTION_COPY)
                ctrl && ev.keyCode == 0x19 -> node.performAction(AccessibilityNodeInfo.ACTION_PASTE)
                ctrl && ev.keyCode == 0x1B -> node.performAction(AccessibilityNodeInfo.ACTION_CUT)
            }
        } finally {
            @Suppress("DEPRECATION")
            node.recycle()
        }
    }
}
