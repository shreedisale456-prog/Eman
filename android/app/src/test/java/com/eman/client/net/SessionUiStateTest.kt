package com.eman.client.net

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SessionUiStateTest {
    @Test
    fun pairingToStreamingToDisconnectedTransitionsCleanly() {
        val s1 = SessionUiStateMachine.onPairingStarted("Pairing over pinned TLS 1.3...")
        assertEquals(SessionPhase.PAIRING, s1.phase)
        assertEquals("Pairing over pinned TLS 1.3...", s1.bannerMsg)
        assertFalse(s1.connected)

        val s2 = SessionUiStateMachine.onPairSuccess()
        assertEquals(SessionPhase.PAIRED, s2.phase)
        assertNull(s2.bannerMsg)
        assertFalse(s2.connected)

        val s3 = SessionUiStateMachine.onSessionConnected()
        assertEquals(SessionPhase.CONNECTED, s3.phase)
        assertNull(s3.bannerMsg)
        assertTrue(s3.connected)

        val s4 = SessionUiStateMachine.onFirstFrameRendered()
        assertEquals(SessionPhase.STREAMING, s4.phase)
        assertNull(s4.bannerMsg)
        assertTrue(s4.connected)

        val s5 = SessionUiStateMachine.onDisconnected("Disconnected by user")
        assertEquals(SessionPhase.DISCONNECTED, s5.phase)
        assertEquals("Disconnected by user", s5.bannerMsg)
        assertFalse(s5.connected)
    }
}
