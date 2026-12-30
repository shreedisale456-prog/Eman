package com.eman.client.proto

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream

class EmanProtoTest {
    private fun roundTrip(pkt: EmanProto.Packet): EmanProto.Packet {
        val bytes = EmanProto.encodeFrame(pkt)
        return EmanProto.readPacket(ByteArrayInputStream(bytes))
    }

    @Test
    fun testVideoFrameParity() {
        val nal = byteArrayOf(0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0x00, 0x1E)
        val pkt = EmanProto.Packet.VideoFrame(123_456_789L, true, nal)
        val decoded = roundTrip(pkt) as EmanProto.Packet.VideoFrame
        assertEquals(123_456_789L, decoded.timestampUs)
        assertTrue(decoded.isKeyframe)
        assertArrayEquals(nal, decoded.nalData)
    }

    @Test
    fun testMouseAndKeyAndPingParity() {
        val mouse = EmanProto.Packet.MouseEvent(
            action = EmanProto.MouseAction.MOVE_ABS,
            button = EmanProto.MouseButton.LEFT,
            x = 0.5f,
            y = 0.25f,
            scrollX = -120,
            scrollY = 240
        )
        assertEquals(mouse, roundTrip(mouse))

        val key = EmanProto.Packet.KeyEvent(
            action = EmanProto.KeyAction.DOWN,
            keyCode = 0x28,
            modifiers = 0x05
        )
        assertEquals(key, roundTrip(key))

        val text = EmanProto.Packet.TextEvent("Hello eman")
        assertEquals(text, roundTrip(text))

        val ping = EmanProto.Packet.Ping(999_001L)
        assertEquals(ping, roundTrip(ping))
        assertEquals(EmanProto.Packet.RequestKeyframe, roundTrip(EmanProto.Packet.RequestKeyframe))
    }
}
