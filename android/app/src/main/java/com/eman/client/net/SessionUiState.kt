package com.eman.client.net

enum class SessionPhase {
    IDLE,
    PAIRING,
    PAIRED,
    CONNECTED,
    STREAMING,
    DISCONNECTED,
}

data class SessionUiSnapshot(
    val phase: SessionPhase = SessionPhase.IDLE,
    val bannerMsg: String? = null,
    val connected: Boolean = false,
)

object SessionUiStateMachine {
    fun onPairingStarted(banner: String): SessionUiSnapshot =
        SessionUiSnapshot(phase = SessionPhase.PAIRING, bannerMsg = banner, connected = false)

    fun onPairSuccess(): SessionUiSnapshot =
        SessionUiSnapshot(phase = SessionPhase.PAIRED, bannerMsg = null, connected = false)

    fun onSessionConnected(): SessionUiSnapshot =
        SessionUiSnapshot(phase = SessionPhase.CONNECTED, bannerMsg = null, connected = true)

    fun onFirstFrameRendered(): SessionUiSnapshot =
        SessionUiSnapshot(phase = SessionPhase.STREAMING, bannerMsg = null, connected = true)

    fun onDisconnected(reason: String?): SessionUiSnapshot =
        SessionUiSnapshot(phase = SessionPhase.DISCONNECTED, bannerMsg = reason, connected = false)
}
