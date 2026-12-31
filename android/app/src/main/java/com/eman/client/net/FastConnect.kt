package com.eman.client.net

import java.io.Closeable
import java.util.concurrent.Callable
import java.util.concurrent.Executors
import java.util.concurrent.Future

object FastConnect {
    const val USB_TIMEOUT_MS = 250
    const val LAN_TIMEOUT_MS = 600
    const val TAILSCALE_TIMEOUT_MS = 1500
    const val TAILSCALE_STAGGER_MS = 150L

    fun isLoopback(addr: String): Boolean =
        addr == "127.0.0.1" || addr == "::1" || addr.equals("localhost", ignoreCase = true)

    fun isTailscaleIp(addr: String): Boolean {
        val parts = addr.split(".")
        if (parts.size != 4) return false
        val first = parts[0].toIntOrNull() ?: return false
        val second = parts[1].toIntOrNull() ?: return false
        return first == 100 && second in 64..127
    }

    fun connectTimeoutFor(addr: String): Int = when {
        isLoopback(addr) -> USB_TIMEOUT_MS
        isTailscaleIp(addr) -> TAILSCALE_TIMEOUT_MS
        else -> LAN_TIMEOUT_MS
    }

    /**
     * Tier 0: Try USB loopback (`127.0.0.1`) first with 250ms timeout.
     * Tier 1: Race remaining LAN (600ms) + staggered Tailscale (150ms stagger, 1500ms) in parallel,
     * adopting the first healthy connection and closing all losing sockets immediately.
     */
    fun <T : Closeable> raceConnect(
        addrs: List<String>,
        connector: (addr: String, timeoutMs: Int) -> T
    ): T {
        val distinct = addrs.map { it.trim() }.filter { it.isNotEmpty() }.distinct()
        require(distinct.isNotEmpty()) { "No candidate addresses" }

        var lastErr: Exception? = null
        val usb = distinct.filter { isLoopback(it) }
        for (u in usb) {
            try {
                return connector(u, USB_TIMEOUT_MS)
            } catch (e: Exception) {
                lastErr = e
            }
        }

        val wireless = distinct.filterNot { isLoopback(it) }
        if (wireless.isEmpty()) throw (lastErr ?: IllegalStateException("USB connect failed"))
        if (wireless.size == 1) {
            val single = wireless[0]
            return connector(single, connectTimeoutFor(single))
        }

        val pool = Executors.newFixedThreadPool(wireless.size.coerceAtMost(6))
        val completion = java.util.concurrent.ExecutorCompletionService<T>(pool)
        val futures = mutableListOf<Future<T>>()
        var winner: T? = null
        try {
            for (addr in wireless) {
                val f = completion.submit(Callable {
                    if (isTailscaleIp(addr)) Thread.sleep(TAILSCALE_STAGGER_MS)
                    connector(addr, connectTimeoutFor(addr))
                })
                futures.add(f)
            }
            for (i in wireless.indices) {
                try {
                    val res = completion.take().get()
                    winner = res
                    break
                } catch (e: Exception) {
                    lastErr = e
                }
            }
            if (winner != null) {
                futures.forEach { it.cancel(true) }
                return winner
            }
            throw (lastErr ?: IllegalStateException("All addresses failed"))
        } finally {
            pool.shutdownNow()
        }
    }
}
