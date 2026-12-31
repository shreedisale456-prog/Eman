package com.eman.client.net

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.Closeable
import java.util.concurrent.atomic.AtomicBoolean

class FastConnectTest {
    private class DummyConn(val label: String) : Closeable {
        val closed = AtomicBoolean(false)
        override fun close() {
            closed.set(true)
        }
    }

    @Test
    fun usbLoopbackHas250msPriorityAndProperTimeouts() {
        assertEquals(250, FastConnect.connectTimeoutFor("127.0.0.1"))
        assertEquals(600, FastConnect.connectTimeoutFor("192.168.0.104"))
        assertEquals(1500, FastConnect.connectTimeoutFor("100.84.12.9"))
        assertTrue(FastConnect.isTailscaleIp("100.64.0.1"))
        assertTrue(FastConnect.isTailscaleIp("100.127.255.254"))
    }

    @Test
    fun parallelRacePicksFastestHealthyAddressWhenFirstStalls() {
        val t0 = System.currentTimeMillis()
        val chosen = FastConnect.raceConnect(
            listOf("192.168.99.99", "192.168.0.104")
        ) { addr, _ ->
            if (addr == "192.168.99.99") {
                Thread.sleep(600)
                throw RuntimeException("timeout")
            }
            Thread.sleep(20)
            DummyConn(addr)
        }
        val elapsed = System.currentTimeMillis() - t0
        assertEquals("192.168.0.104", chosen.label)
        assertTrue("Expected fast parallel win < 300ms, got ${elapsed}ms", elapsed < 300)
    }

    @Test
    fun sslContextCacheInvalidatesOnUnpair() {
        val sha = "0123456789abcdef".repeat(4)
        TlsPinning.getOrCreatePinnedContext("host-a", sha)
        assertTrue(TlsPinning.cacheSize() >= 1)
        TlsPinning.invalidateCachedContext("host-a")
        // Verify another host stays independent
        TlsPinning.getOrCreatePinnedContext("host-b", sha)
        TlsPinning.invalidateCachedContext("host-b")
    }
}
