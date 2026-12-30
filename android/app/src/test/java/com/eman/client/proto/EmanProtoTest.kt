package com.eman.client.proto

import com.eman.client.net.PairingTrustManager
import com.eman.client.net.PinnedSha256TrustManager
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream
import java.math.BigInteger
import java.security.Principal
import java.security.PublicKey
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.util.Date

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
    fun testPairAndAuthAndPhase3WireFramingParity() {
        val preq = EmanProto.Packet.PairRequest("123456", "dev-uuid-1", "Pixel 8")
        assertEquals(preq, roundTrip(preq))

        val presp = EmanProto.Packet.PairResponse(
            ok = true,
            deviceToken = "a".repeat(64),
            hostId = "host-uuid-1",
            hostName = "DESKTOP-WIN10",
            error = null
        )
        assertEquals(presp, roundTrip(presp))

        val areq = EmanProto.Packet.AuthRequest("dev-uuid-1", "b".repeat(64))
        assertEquals(areq, roundTrip(areq))

        val aresp = EmanProto.Packet.AuthResponse(ok = false, error = "host_busy")
        assertFalse((roundTrip(aresp) as EmanProto.Packet.AuthResponse).ok)
        assertEquals(aresp, roundTrip(aresp))

        val info = EmanProto.Packet.ServerInfo(
            hostOs = "windows",
            hostName = "PC",
            monitors = listOf(EmanProto.Packet.MonitorInfo(0, 1920, 1080, true)),
            codec = "h264",
            activeMonitorId = 0
        )
        assertEquals(info, roundTrip(info))

        val sw = EmanProto.Packet.SwitchMonitor(1)
        assertEquals(sw, roundTrip(sw))

        val cb = EmanProto.Packet.ClipboardSync("hello clipboard")
        assertEquals(cb, roundTrip(cb))

        val helloRev = EmanProto.Packet.Hello("vivo V2521", 576, 1280, 60, mode = "mobile_to_pc")
        assertEquals(helloRev, roundTrip(helloRev))

        val minfo = EmanProto.Packet.MobileInfo(
            deviceName = "vivo V2521",
            width = 576,
            height = 1280,
            rotation = 0,
            codec = "h264",
            accessibilityReady = false
        )
        assertEquals(minfo, roundTrip(minfo))

        val touch = EmanProto.Packet.MobileTouchEvent(
            action = EmanProto.MobileTouchAction.MOVE,
            pointerId = 1,
            x = 0.25f,
            y = 0.75f,
            scrollDeltaY = -120,
            flags = 0
        )
        assertEquals(touch, roundTrip(touch))

        val nav = EmanProto.Packet.MobileNavAction(EmanProto.MobileNav.HOME)
        assertEquals(nav, roundTrip(nav))

        var threwCb = false
        try {
            EmanProto.encodeFrame(EmanProto.Packet.ClipboardSync("x".repeat(EmanProto.MAX_CLIPBOARD_LEN + 1)))
        } catch (_: Exception) {
            threwCb = true
        }
        assertTrue(threwCb)
    }

    @Test
    fun testQrPayloadValidation() {
        val validSha = "0123456789abcdef".repeat(4)
        val validJson = """
            {
              "v": 1,
              "host_id": "host-1",
              "host_name": "PC",
              "addrs": ["192.168.1.10", "100.64.0.1"],
              "port": 7420,
              "cert_sha256": "$validSha",
              "pin": "482910"
            }
        """.trimIndent()
        val parsed = EmanProto.parseQrPayload(validJson)
        assertEquals(7420, parsed.port)
        assertEquals(validSha, parsed.certSha256)
        assertEquals("482910", parsed.pin)
        assertEquals(2, parsed.addrs.size)

        var threw = false
        try {
            EmanProto.parseQrPayload("""{"v":1,"host_id":"h","host_name":"PC","addrs":[],"port":7420,"cert_sha256":"bad","pin":"123456"}""")
        } catch (_: Exception) {
            threw = true
        }
        assertTrue(threw)
    }

    @Test
    fun testDerSha256FingerprintPinning() {
        val fakeDer = byteArrayOf(0x30, 0x82.toByte(), 0x01, 0x22, 0x11, 0x22, 0x33)
        val expectedHash = EmanProto.sha256Hex(fakeDer)
        val fakeCert = object : X509Certificate() {
            override fun getEncoded(): ByteArray = fakeDer
            override fun verify(key: PublicKey?) {}
            override fun verify(key: PublicKey?, sigProvider: String?) {}
            override fun toString(): String = "FakeCert"
            override fun getPublicKey(): PublicKey = throw UnsupportedOperationException()
            override fun hasUnsupportedCriticalExtension(): Boolean = false
            override fun getCriticalExtensionOIDs(): MutableSet<String> = mutableSetOf()
            override fun getNonCriticalExtensionOIDs(): MutableSet<String> = mutableSetOf()
            override fun getExtensionValue(oid: String?): ByteArray? = null
            override fun checkValidity() {}
            override fun checkValidity(date: Date?) {}
            override fun getVersion(): Int = 3
            override fun getSerialNumber(): BigInteger = BigInteger.ONE
            override fun getIssuerDN(): Principal = Principal { "CN=eman" }
            override fun getSubjectDN(): Principal = Principal { "CN=eman" }
            override fun getNotBefore(): Date = Date(0)
            override fun getNotAfter(): Date = Date(Long.MAX_VALUE)
            override fun getTBSCertificate(): ByteArray = fakeDer
            override fun getSignature(): ByteArray = byteArrayOf()
            override fun getSigAlgName(): String = "SHA256withECDSA"
            override fun getSigAlgOID(): String = "1.2.840.10045.4.3.2"
            override fun getSigAlgParams(): ByteArray? = null
            override fun getIssuerUniqueID(): BooleanArray? = null
            override fun getSubjectUniqueID(): BooleanArray? = null
            override fun getKeyUsage(): BooleanArray? = null
            override fun getBasicConstraints(): Int = -1
        }

        PinnedSha256TrustManager(expectedHash).checkServerTrusted(arrayOf(fakeCert), "ECDHE_ECDSA")

        var rejected = false
        try {
            PinnedSha256TrustManager("f".repeat(64)).checkServerTrusted(arrayOf(fakeCert), "ECDHE_ECDSA")
        } catch (_: CertificateException) {
            rejected = true
        }
        assertTrue(rejected)

        // PairingTrustManager captures exact DER SHA-256 for USB TOFU pinning
        val ptm = PairingTrustManager()
        ptm.checkServerTrusted(arrayOf(fakeCert), "ECDHE_ECDSA")
        assertEquals(expectedHash, ptm.capturedCertSha256)

        // SafetyCode formatting XXXX-XX
        assertEquals("72CF-58", EmanProto.safetyCode("72cf587465dc4d4053bd59a506605298ac141627a715e537c2c342bb24b822b4"))
    }
}
