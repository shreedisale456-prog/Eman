package com.eman.client.net

enum class DisconnectCause {
    ABRUPT_DROP,
    USER_DISCONNECT,
    HOST_KILL_SWITCH,
    AUTH_REVOKED
}

sealed class ReconnectDecision {
    data class Retry(val attempt: Int, val maxAttempts: Int, val delayMs: Long) : ReconnectDecision()
    data class ReturnHome(val banner: String) : ReconnectDecision()
}

/**
 * Pure-Kotlin Graceful Auto-Reconnect State Machine.
 * - Up to 3 retries on abrupt socket drop with 750ms, 1500ms, 3000ms backoff.
 * - Immediately suppresses auto-reconnect on User Disconnect, Host Kill-Switch, or Auth Revocation.
 */
class ReconnectPolicy(
    private val backoffMs: List<Long> = listOf(750L, 1500L, 3000L)
) {
    var attemptsUsed: Int = 0
        private set

    fun onDisconnected(cause: DisconnectCause): ReconnectDecision {
        return when (cause) {
            DisconnectCause.USER_DISCONNECT -> ReconnectDecision.ReturnHome("Disconnected by user")
            DisconnectCause.HOST_KILL_SWITCH -> ReconnectDecision.ReturnHome("Disconnected by Host")
            DisconnectCause.AUTH_REVOKED -> ReconnectDecision.ReturnHome("Device Revoked")
            DisconnectCause.ABRUPT_DROP -> {
                if (attemptsUsed < backoffMs.size) {
                    val delay = backoffMs[attemptsUsed]
                    attemptsUsed++
                    ReconnectDecision.Retry(attemptsUsed, backoffMs.size, delay)
                } else {
                    ReconnectDecision.ReturnHome("Connection lost after ${backoffMs.size} retries")
                }
            }
        }
    }

    fun onReconnected() {
        attemptsUsed = 0
    }

    companion object {
        fun classifyError(message: String?): DisconnectCause {
            val m = message?.lowercase() ?: ""
            return when {
                m.contains("unauthorized") || m.contains("auth rejected") || m.contains("revoked") ->
                    DisconnectCause.AUTH_REVOKED
                m.contains("host_busy") || m.contains("kill-switch") || m.contains("disconnected by host") ->
                    DisconnectCause.HOST_KILL_SWITCH
                else -> DisconnectCause.ABRUPT_DROP
            }
        }
    }
}
