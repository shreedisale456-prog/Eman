package com.eman.client.net

import com.eman.client.input.ModifierBarState
import com.eman.client.input.ModifierKey
import com.eman.client.input.StickyState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ReconnectPolicyTest {
    @Test
    fun testAbruptDropTriggersThreeRetriesWithBackoff() {
        val policy = ReconnectPolicy()
        val r1 = policy.onDisconnected(DisconnectCause.ABRUPT_DROP) as ReconnectDecision.Retry
        assertEquals(1, r1.attempt)
        assertEquals(750L, r1.delayMs)

        val r2 = policy.onDisconnected(DisconnectCause.ABRUPT_DROP) as ReconnectDecision.Retry
        assertEquals(2, r2.attempt)
        assertEquals(1500L, r2.delayMs)

        val r3 = policy.onDisconnected(DisconnectCause.ABRUPT_DROP) as ReconnectDecision.Retry
        assertEquals(3, r3.attempt)
        assertEquals(3000L, r3.delayMs)

        val r4 = policy.onDisconnected(DisconnectCause.ABRUPT_DROP)
        assertTrue(r4 is ReconnectDecision.ReturnHome)
    }

    @Test
    fun testKillSwitchAndRevocationSuppressAutoReconnect() {
        val p1 = ReconnectPolicy()
        val ks = p1.onDisconnected(DisconnectCause.HOST_KILL_SWITCH) as ReconnectDecision.ReturnHome
        assertEquals("Disconnected by Host", ks.banner)

        val p2 = ReconnectPolicy()
        val rev = p2.onDisconnected(DisconnectCause.AUTH_REVOKED) as ReconnectDecision.ReturnHome
        assertEquals("Device Revoked", rev.banner)
    }

    @Test
    fun testHeldModifiersClearOnUnexpectedDrop() {
        val modBar = ModifierBarState("windows")
        modBar.tapModifier(ModifierKey.CTRL)
        modBar.doubleTapModifier(ModifierKey.SHIFT)
        assertEquals(StickyState.ARMED, modBar.stateOf(ModifierKey.CTRL))
        assertEquals(StickyState.LOCKED, modBar.stateOf(ModifierKey.SHIFT))

        val releaseEvents = modBar.releaseAll()
        assertEquals(2, releaseEvents.size)
        assertEquals(StickyState.OFF, modBar.stateOf(ModifierKey.CTRL))
        assertEquals(StickyState.OFF, modBar.stateOf(ModifierKey.SHIFT))
    }
}
