package com.eman.client.proto

import org.json.JSONArray
import org.json.JSONObject
import java.io.DataInputStream
import java.io.InputStream
import java.io.OutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.MessageDigest

object EmanProto {
    const val MAGIC_0: Byte = 0x45 // 'E'
    const val MAGIC_1: Byte = 0x4D // 'M'
    const val VERSION: Byte = 1
    const val HEADER_LEN = 9
    const val MAX_PAYLOAD_LEN = 8 * 1024 * 1024
    const val MAX_CLIPBOARD_LEN = 65_536
    const val DEFAULT_PORT = 7420

    object MsgType {
        const val HELLO: Byte = 0x01
        const val SERVER_INFO: Byte = 0x02
        const val PAIR_REQUEST: Byte = 0x03
        const val PAIR_RESPONSE: Byte = 0x04
        const val AUTH_REQUEST: Byte = 0x05
        const val AUTH_RESPONSE: Byte = 0x06
        const val VIDEO_FRAME: Byte = 0x10
        const val REQUEST_KEYFRAME: Byte = 0x11
        const val SWITCH_MONITOR: Byte = 0x12
        const val MOUSE_EVENT: Byte = 0x20
        const val KEY_EVENT: Byte = 0x21
        const val TEXT_EVENT: Byte = 0x22
        const val CLIPBOARD_SYNC: Byte = 0x23
        const val PING: Byte = 0x30
        const val PONG: Byte = 0x31
        const val MOBILE_INFO: Byte = 0x40
        const val MOBILE_TOUCH_EVENT: Byte = 0x41
        const val MOBILE_NAV_ACTION: Byte = 0x42
    }

    object MobileTouchAction {
        const val DOWN: Byte = 0
        const val MOVE: Byte = 1
        const val UP: Byte = 2
        const val CANCEL: Byte = 3
        const val SCROLL: Byte = 4
    }

    object MobileNav {
        const val BACK: Byte = 0
        const val HOME: Byte = 1
        const val RECENTS: Byte = 2
        const val NOTIFICATIONS: Byte = 3
        const val WAKE_SCREEN: Byte = 4
        const val VOLUME_UP: Byte = 5
        const val VOLUME_DOWN: Byte = 6
        const val LOCK_SCREEN: Byte = 7
    }

    object MouseAction {
        const val MOVE_ABS: Byte = 0
        const val MOVE_REL: Byte = 1
        const val DOWN: Byte = 2
        const val UP: Byte = 3
        const val SCROLL: Byte = 4
    }

    object MouseButton {
        const val NONE: Byte = 0
        const val LEFT: Byte = 1
        const val RIGHT: Byte = 2
        const val MIDDLE: Byte = 3
    }

    object KeyAction {
        const val DOWN: Byte = 0
        const val UP: Byte = 1
    }

    data class QrPairingPayload(
        val v: Int,
        val hostId: String,
        val hostName: String,
        val addrs: List<String>,
        val port: Int,
        val certSha256: String,
        val pin: String
    )

    fun parseQrPayload(rawJson: String): QrPairingPayload {
        val j = JSONObject(rawJson)
        val v = j.getInt("v")
        require(v == 1) { "Unsupported QR version: $v" }
        val hostId = j.getString("host_id")
        val hostName = j.getString("host_name")
        val port = j.getInt("port")
        val certSha = j.getString("cert_sha256").lowercase()
        require(certSha.matches(Regex("^[0-9a-f]{64}$"))) {
            "Invalid cert_sha256 fingerprint"
        }
        val pin = j.getString("pin")
        require(pin.matches(Regex("^\\d{6}$"))) { "Invalid 6-digit PIN" }
        val arr = j.getJSONArray("addrs")
        val addrs = (0 until arr.length()).map { arr.getString(it) }
        return QrPairingPayload(v, hostId, hostName, addrs, port, certSha, pin)
    }

    fun sha256Hex(bytes: ByteArray): String {
        val digest = MessageDigest.getInstance("SHA-256").digest(bytes)
        return digest.joinToString("") { "%02x".format(it) }
    }

    /** Formats first 6 uppercase hex characters of certSha256 as XXXX-XX (e.g. A7F2-9C). */
    fun safetyCode(certSha256: String): String {
        val hex = certSha256.filter { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' }
            .take(6)
            .uppercase()
        return if (hex.length >= 6) "${hex.substring(0, 4)}-${hex.substring(4, 6)}" else hex
    }

    sealed class Packet {
        data class Hello(
            val clientName: String,
            val maxWidth: Int,
            val maxHeight: Int,
            val maxFps: Int,
            val mode: String = "pc_to_mobile"
        ) : Packet()

        data class MonitorInfo(
            val id: Int,
            val width: Int,
            val height: Int,
            val primary: Boolean
        )

        data class ServerInfo(
            val hostOs: String,
            val hostName: String,
            val monitors: List<MonitorInfo>,
            val codec: String,
            val activeMonitorId: Int = 0
        ) : Packet()

        data class PairRequest(
            val pin: String,
            val deviceId: String,
            val deviceName: String
        ) : Packet()

        data class PairResponse(
            val ok: Boolean,
            val deviceToken: String?,
            val hostId: String?,
            val hostName: String?,
            val error: String?
        ) : Packet()

        data class AuthRequest(
            val deviceId: String,
            val deviceToken: String
        ) : Packet()

        data class AuthResponse(
            val ok: Boolean,
            val error: String?
        ) : Packet()

        data class VideoFrame(
            val timestampUs: Long,
            val isKeyframe: Boolean,
            val nalData: ByteArray
        ) : Packet()

        data object RequestKeyframe : Packet()
        data class SwitchMonitor(val monitorId: Int) : Packet()

        data class MouseEvent(
            val action: Byte,
            val button: Byte,
            val x: Float,
            val y: Float,
            val scrollX: Short = 0,
            val scrollY: Short = 0
        ) : Packet()

        data class KeyEvent(
            val action: Byte,
            val keyCode: Int,
            val modifiers: Byte = 0
        ) : Packet()

        data class TextEvent(val text: String) : Packet()
        data class ClipboardSync(val text: String) : Packet()
        data class Ping(val timestampUs: Long) : Packet()
        data class Pong(val timestampUs: Long) : Packet()

        data class MobileInfo(
            val deviceName: String,
            val width: Int,
            val height: Int,
            val rotation: Int = 0,
            val codec: String = "h264",
            val accessibilityReady: Boolean = false
        ) : Packet()

        data class MobileTouchEvent(
            val action: Byte,
            val pointerId: Byte,
            val x: Float,
            val y: Float,
            val scrollDeltaY: Short = 0,
            val flags: Byte = 0
        ) : Packet()

        data class MobileNavAction(val action: Byte) : Packet()
    }

    fun encodeFrame(packet: Packet): ByteArray {
        val (msgType, payload) = when (packet) {
            is Packet.Hello -> {
                val json = JSONObject().apply {
                    put("client_name", packet.clientName)
                    put("max_width", packet.maxWidth)
                    put("max_height", packet.maxHeight)
                    put("max_fps", packet.maxFps)
                    put("mode", packet.mode)
                }
                MsgType.HELLO to json.toString().toByteArray(Charsets.UTF_8)
            }
            is Packet.ServerInfo -> {
                val arr = JSONArray()
                packet.monitors.forEach { m ->
                    arr.put(JSONObject().apply {
                        put("id", m.id)
                        put("width", m.width)
                        put("height", m.height)
                        put("primary", m.primary)
                    })
                }
                val json = JSONObject().apply {
                    put("host_os", packet.hostOs)
                    put("host_name", packet.hostName)
                    put("monitors", arr)
                    put("active_monitor_id", packet.activeMonitorId)
                    put("codec", packet.codec)
                }
                MsgType.SERVER_INFO to json.toString().toByteArray(Charsets.UTF_8)
            }
            is Packet.PairRequest -> {
                val json = JSONObject().apply {
                    put("pin", packet.pin)
                    put("device_id", packet.deviceId)
                    put("device_name", packet.deviceName)
                }
                MsgType.PAIR_REQUEST to json.toString().toByteArray(Charsets.UTF_8)
            }
            is Packet.PairResponse -> {
                val json = JSONObject().apply {
                    put("ok", packet.ok)
                    put("device_token", packet.deviceToken ?: JSONObject.NULL)
                    put("host_id", packet.hostId ?: JSONObject.NULL)
                    put("host_name", packet.hostName ?: JSONObject.NULL)
                    put("error", packet.error ?: JSONObject.NULL)
                }
                MsgType.PAIR_RESPONSE to json.toString().toByteArray(Charsets.UTF_8)
            }
            is Packet.AuthRequest -> {
                val json = JSONObject().apply {
                    put("device_id", packet.deviceId)
                    put("device_token", packet.deviceToken)
                }
                MsgType.AUTH_REQUEST to json.toString().toByteArray(Charsets.UTF_8)
            }
            is Packet.AuthResponse -> {
                val json = JSONObject().apply {
                    put("ok", packet.ok)
                    put("error", packet.error ?: JSONObject.NULL)
                }
                MsgType.AUTH_RESPONSE to json.toString().toByteArray(Charsets.UTF_8)
            }
            is Packet.VideoFrame -> {
                val buf = ByteBuffer.allocate(9 + packet.nalData.size).order(ByteOrder.BIG_ENDIAN)
                buf.putLong(packet.timestampUs)
                buf.put(if (packet.isKeyframe) 1.toByte() else 0.toByte())
                buf.put(packet.nalData)
                MsgType.VIDEO_FRAME to buf.array()
            }
            is Packet.RequestKeyframe -> MsgType.REQUEST_KEYFRAME to ByteArray(0)
            is Packet.SwitchMonitor -> {
                val buf = ByteBuffer.allocate(4).order(ByteOrder.BIG_ENDIAN).putInt(packet.monitorId)
                MsgType.SWITCH_MONITOR to buf.array()
            }
            is Packet.MouseEvent -> {
                val buf = ByteBuffer.allocate(14).order(ByteOrder.BIG_ENDIAN)
                buf.put(packet.action)
                buf.put(packet.button)
                buf.putFloat(packet.x)
                buf.putFloat(packet.y)
                buf.putShort(packet.scrollX)
                buf.putShort(packet.scrollY)
                MsgType.MOUSE_EVENT to buf.array()
            }
            is Packet.KeyEvent -> {
                val buf = ByteBuffer.allocate(4).order(ByteOrder.BIG_ENDIAN)
                buf.put(packet.action)
                buf.putShort(packet.keyCode.toShort())
                buf.put(packet.modifiers)
                MsgType.KEY_EVENT to buf.array()
            }
            is Packet.TextEvent -> MsgType.TEXT_EVENT to packet.text.toByteArray(Charsets.UTF_8)
            is Packet.ClipboardSync -> {
                val bytes = packet.text.toByteArray(Charsets.UTF_8)
                require(bytes.size <= MAX_CLIPBOARD_LEN) { "ClipboardSync exceeds 64 KB cap" }
                MsgType.CLIPBOARD_SYNC to bytes
            }
            is Packet.Ping -> {
                val buf = ByteBuffer.allocate(8).order(ByteOrder.BIG_ENDIAN).putLong(packet.timestampUs)
                MsgType.PING to buf.array()
            }
            is Packet.Pong -> {
                val buf = ByteBuffer.allocate(8).order(ByteOrder.BIG_ENDIAN).putLong(packet.timestampUs)
                MsgType.PONG to buf.array()
            }
            is Packet.MobileInfo -> {
                val json = JSONObject().apply {
                    put("device_name", packet.deviceName)
                    put("width", packet.width)
                    put("height", packet.height)
                    put("rotation", packet.rotation)
                    put("codec", packet.codec)
                    put("accessibility_ready", packet.accessibilityReady)
                }
                MsgType.MOBILE_INFO to json.toString().toByteArray(Charsets.UTF_8)
            }
            is Packet.MobileTouchEvent -> {
                val buf = ByteBuffer.allocate(13).order(ByteOrder.BIG_ENDIAN)
                buf.put(packet.action)
                buf.put(packet.pointerId)
                buf.putFloat(packet.x)
                buf.putFloat(packet.y)
                buf.putShort(packet.scrollDeltaY)
                buf.put(packet.flags)
                MsgType.MOBILE_TOUCH_EVENT to buf.array()
            }
            is Packet.MobileNavAction -> MsgType.MOBILE_NAV_ACTION to byteArrayOf(packet.action)
        }

        require(payload.size <= MAX_PAYLOAD_LEN) { "Payload exceeds 8 MB limit" }
        val frame = ByteBuffer.allocate(HEADER_LEN + payload.size).order(ByteOrder.BIG_ENDIAN)
        frame.put(MAGIC_0)
        frame.put(MAGIC_1)
        frame.put(VERSION)
        frame.put(msgType)
        frame.put(0)
        frame.putInt(payload.size)
        frame.put(payload)
        return frame.array()
    }

    fun writePacket(out: OutputStream, packet: Packet) {
        out.write(encodeFrame(packet))
        out.flush()
    }

    fun readPacket(input: InputStream): Packet {
        val din = DataInputStream(input)
        val hdr = ByteArray(HEADER_LEN)
        din.readFully(hdr)
        require(hdr[0] == MAGIC_0 && hdr[1] == MAGIC_1) { "Invalid magic bytes" }
        require(hdr[2] == VERSION) { "Unsupported protocol version: ${hdr[2]}" }
        val msgType = hdr[3]
        val payloadLen = ByteBuffer.wrap(hdr, 5, 4).order(ByteOrder.BIG_ENDIAN).int
        require(payloadLen in 0..MAX_PAYLOAD_LEN) { "Payload length out of bounds: $payloadLen" }
        val payload = ByteArray(payloadLen)
        if (payloadLen > 0) {
            din.readFully(payload)
        }
        return decodePayload(msgType, payload)
    }

    private fun JSONObject.optStringOrNull(key: String): String? =
        if (isNull(key)) null else optString(key)

    fun decodePayload(msgType: Byte, payload: ByteArray): Packet {
        return when (msgType) {
            MsgType.HELLO -> {
                val j = JSONObject(String(payload, Charsets.UTF_8))
                Packet.Hello(
                    clientName = j.getString("client_name"),
                    maxWidth = j.getInt("max_width"),
                    maxHeight = j.getInt("max_height"),
                    maxFps = j.getInt("max_fps"),
                    mode = j.optString("mode", "pc_to_mobile").ifEmpty { "pc_to_mobile" }
                )
            }
            MsgType.SERVER_INFO -> {
                val j = JSONObject(String(payload, Charsets.UTF_8))
                val arr = j.getJSONArray("monitors")
                val mons = (0 until arr.length()).map { i ->
                    val m = arr.getJSONObject(i)
                    Packet.MonitorInfo(
                        id = m.getInt("id"),
                        width = m.getInt("width"),
                        height = m.getInt("height"),
                        primary = m.getBoolean("primary")
                    )
                }
                Packet.ServerInfo(
                    hostOs = j.getString("host_os"),
                    hostName = j.getString("host_name"),
                    monitors = mons,
                    codec = j.getString("codec"),
                    activeMonitorId = j.optInt("active_monitor_id", 0)
                )
            }
            MsgType.PAIR_REQUEST -> {
                val j = JSONObject(String(payload, Charsets.UTF_8))
                Packet.PairRequest(
                    pin = j.getString("pin"),
                    deviceId = j.getString("device_id"),
                    deviceName = j.getString("device_name")
                )
            }
            MsgType.PAIR_RESPONSE -> {
                val j = JSONObject(String(payload, Charsets.UTF_8))
                Packet.PairResponse(
                    ok = j.getBoolean("ok"),
                    deviceToken = j.optStringOrNull("device_token"),
                    hostId = j.optStringOrNull("host_id"),
                    hostName = j.optStringOrNull("host_name"),
                    error = j.optStringOrNull("error")
                )
            }
            MsgType.AUTH_REQUEST -> {
                val j = JSONObject(String(payload, Charsets.UTF_8))
                Packet.AuthRequest(
                    deviceId = j.getString("device_id"),
                    deviceToken = j.getString("device_token")
                )
            }
            MsgType.AUTH_RESPONSE -> {
                val j = JSONObject(String(payload, Charsets.UTF_8))
                Packet.AuthResponse(
                    ok = j.getBoolean("ok"),
                    error = j.optStringOrNull("error")
                )
            }
            MsgType.VIDEO_FRAME -> {
                require(payload.size >= 9) { "VideoFrame payload too short" }
                val bb = ByteBuffer.wrap(payload).order(ByteOrder.BIG_ENDIAN)
                val ts = bb.long
                val flags = bb.get().toInt()
                val nal = ByteArray(payload.size - 9)
                bb.get(nal)
                Packet.VideoFrame(ts, (flags and 0x01) != 0, nal)
            }
            MsgType.REQUEST_KEYFRAME -> Packet.RequestKeyframe
            MsgType.SWITCH_MONITOR -> {
                require(payload.size == 4) { "SwitchMonitor must be 4 bytes" }
                Packet.SwitchMonitor(ByteBuffer.wrap(payload).order(ByteOrder.BIG_ENDIAN).int)
            }
            MsgType.MOUSE_EVENT -> {
                require(payload.size == 14) { "MouseEvent must be 14 bytes" }
                val bb = ByteBuffer.wrap(payload).order(ByteOrder.BIG_ENDIAN)
                Packet.MouseEvent(
                    action = bb.get(),
                    button = bb.get(),
                    x = bb.float,
                    y = bb.float,
                    scrollX = bb.short,
                    scrollY = bb.short
                )
            }
            MsgType.KEY_EVENT -> {
                require(payload.size == 4) { "KeyEvent must be 4 bytes" }
                val bb = ByteBuffer.wrap(payload).order(ByteOrder.BIG_ENDIAN)
                Packet.KeyEvent(
                    action = bb.get(),
                    keyCode = bb.short.toInt() and 0xFFFF,
                    modifiers = bb.get()
                )
            }
            MsgType.TEXT_EVENT -> Packet.TextEvent(String(payload, Charsets.UTF_8))
            MsgType.CLIPBOARD_SYNC -> {
                require(payload.size <= MAX_CLIPBOARD_LEN) { "ClipboardSync exceeds 64 KB cap" }
                Packet.ClipboardSync(String(payload, Charsets.UTF_8))
            }
            MsgType.PING -> {
                require(payload.size == 8) { "Ping must be 8 bytes" }
                Packet.Ping(ByteBuffer.wrap(payload).order(ByteOrder.BIG_ENDIAN).long)
            }
            MsgType.PONG -> {
                require(payload.size == 8) { "Pong must be 8 bytes" }
                Packet.Pong(ByteBuffer.wrap(payload).order(ByteOrder.BIG_ENDIAN).long)
            }
            MsgType.MOBILE_INFO -> {
                val j = JSONObject(String(payload, Charsets.UTF_8))
                Packet.MobileInfo(
                    deviceName = j.getString("device_name"),
                    width = j.getInt("width"),
                    height = j.getInt("height"),
                    rotation = j.optInt("rotation", 0),
                    codec = j.optString("codec", "h264"),
                    accessibilityReady = j.optBoolean("accessibility_ready", false)
                )
            }
            MsgType.MOBILE_TOUCH_EVENT -> {
                require(payload.size == 13) { "MobileTouchEvent must be 13 bytes" }
                val bb = ByteBuffer.wrap(payload).order(ByteOrder.BIG_ENDIAN)
                Packet.MobileTouchEvent(
                    action = bb.get(),
                    pointerId = bb.get(),
                    x = bb.float,
                    y = bb.float,
                    scrollDeltaY = bb.short,
                    flags = bb.get()
                )
            }
            MsgType.MOBILE_NAV_ACTION -> {
                require(payload.size == 1) { "MobileNavAction must be 1 byte" }
                Packet.MobileNavAction(payload[0])
            }
            else -> throw IllegalArgumentException("Unknown MsgType: $msgType")
        }
    }
}
