package com.eman.client.input

import com.eman.client.proto.EmanProto
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ModifierBarStateTest {
    @Test
    fun testArmAutoReleaseLockAndOsLabel() {
        val winBar = ModifierBarState("windows")
        assertEquals("Win", winBar.metaLabel())
        val macBar = ModifierBarState("macos")
        assertEquals("Cmd ⌘", macBar.metaLabel())

        // Arm Ctrl -> tap 'C' (0x06) -> auto-releases Ctrl
        val downEvs = winBar.tapModifier(ModifierKey.CTRL)
        assertEquals(StickyState.ARMED, winBar.stateOf(ModifierKey.CTRL))
        assertEquals(1, downEvs.size)

        val keyEvs = winBar.tapKey(0x06)
        assertEquals(3, keyEvs.size) // KeyDown C, KeyUp C, KeyUp Ctrl
        assertEquals(StickyState.OFF, winBar.stateOf(ModifierKey.CTRL))

        // Double-tap Shift locks it until releaseAll on disconnect
        winBar.doubleTapModifier(ModifierKey.SHIFT)
        assertEquals(StickyState.LOCKED, winBar.stateOf(ModifierKey.SHIFT))
        winBar.tapKey(0x04)
        assertEquals(StickyState.LOCKED, winBar.stateOf(ModifierKey.SHIFT))

        val rel = winBar.releaseAll()
        assertEquals(1, rel.size)
        assertEquals(EmanProto.KeyAction.UP, rel[0].action)
        assertEquals(StickyState.OFF, winBar.stateOf(ModifierKey.SHIFT))
    }

    @Test
    fun testClipboardAntiEchoGuard() {
        val bar = ModifierBarState("windows")
        assertTrue(bar.shouldSendLocalClipboard("hello"))
        bar.recordRemoteClipboard("from_pc")
        assertFalse(bar.shouldSendLocalClipboard("from_pc"))
        assertTrue(bar.shouldSendLocalClipboard("copied_on_phone"))
        assertFalse(bar.shouldSendLocalClipboard("x".repeat(EmanProto.MAX_CLIPBOARD_LEN + 1)))
    }
}
