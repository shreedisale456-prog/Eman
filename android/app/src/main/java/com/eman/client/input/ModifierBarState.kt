package com.eman.client.input

import com.eman.client.proto.EmanProto

enum class ModifierKey(val hidCode: Int, val bitMask: Int) {
    CTRL(0xE0, 1),
    ALT(0xE2, 2),
    SHIFT(0xE1, 4),
    META(0xE3, 8)
}

enum class StickyState { OFF, ARMED, LOCKED }

/**
 * Pure-Kotlin Desktop Modifier Bar & Clipboard Anti-Echo State Machine.
 */
class ModifierBarState(private val hostOs: String = "windows") {
    private val states = mutableMapOf(
        ModifierKey.CTRL to StickyState.OFF,
        ModifierKey.ALT to StickyState.OFF,
        ModifierKey.SHIFT to StickyState.OFF,
        ModifierKey.META to StickyState.OFF
    )

    private var lastRemoteClipboardSha256: String? = null

    fun metaLabel(): String = if (hostOs.equals("macos", ignoreCase = true)) "Cmd ⌘" else "Win"

    fun stateOf(key: ModifierKey): StickyState = states[key] ?: StickyState.OFF

    fun activeBitmask(): Byte {
        var mask = 0
        states.forEach { (k, st) ->
            if (st != StickyState.OFF) mask = mask or k.bitMask
        }
        return mask.toByte()
    }

    /** Single tap: OFF -> ARMED (emits KeyDown), ARMED/LOCKED -> OFF (emits KeyUp). */
    fun tapModifier(key: ModifierKey): List<EmanProto.Packet.KeyEvent> {
        val cur = stateOf(key)
        return if (cur == StickyState.OFF) {
            states[key] = StickyState.ARMED
            listOf(EmanProto.Packet.KeyEvent(EmanProto.KeyAction.DOWN, key.hidCode, activeBitmask()))
        } else {
            states[key] = StickyState.OFF
            listOf(EmanProto.Packet.KeyEvent(EmanProto.KeyAction.UP, key.hidCode, activeBitmask()))
        }
    }

    /** Double tap: locks modifier (visual lock ring) until tapped again. */
    fun doubleTapModifier(key: ModifierKey): List<EmanProto.Packet.KeyEvent> {
        val wasOff = stateOf(key) == StickyState.OFF
        states[key] = StickyState.LOCKED
        return if (wasOff) {
            listOf(EmanProto.Packet.KeyEvent(EmanProto.KeyAction.DOWN, key.hidCode, activeBitmask()))
        } else {
            emptyList()
        }
    }

    /** Fires a non-modifier key tap and auto-releases any ARMED (but not LOCKED) modifiers. */
    fun tapKey(hidCode: Int): List<EmanProto.Packet.KeyEvent> {
        val out = mutableListOf<EmanProto.Packet.KeyEvent>()
        val mask = activeBitmask()
        out.add(EmanProto.Packet.KeyEvent(EmanProto.KeyAction.DOWN, hidCode, mask))
        out.add(EmanProto.Packet.KeyEvent(EmanProto.KeyAction.UP, hidCode, mask))
        ModifierKey.entries.forEach { k ->
            if (states[k] == StickyState.ARMED) {
                states[k] = StickyState.OFF
                out.add(EmanProto.Packet.KeyEvent(EmanProto.KeyAction.UP, k.hidCode, activeBitmask()))
            }
        }
        return out
    }

    /** Releases ALL armed & locked modifiers on disconnect or onPause. */
    fun releaseAll(): List<EmanProto.Packet.KeyEvent> {
        val out = mutableListOf<EmanProto.Packet.KeyEvent>()
        ModifierKey.entries.forEach { k ->
            if (states[k] != StickyState.OFF) {
                states[k] = StickyState.OFF
                out.add(EmanProto.Packet.KeyEvent(EmanProto.KeyAction.UP, k.hidCode, 0))
            }
        }
        return out
    }

    fun recordRemoteClipboard(text: String) {
        lastRemoteClipboardSha256 = EmanProto.sha256Hex(text.toByteArray(Charsets.UTF_8))
    }

    fun shouldSendLocalClipboard(text: String): Boolean {
        val bytes = text.toByteArray(Charsets.UTF_8)
        if (bytes.isEmpty() || bytes.size > EmanProto.MAX_CLIPBOARD_LEN) return false
        val h = EmanProto.sha256Hex(bytes)
        return h != lastRemoteClipboardSha256
    }
}
