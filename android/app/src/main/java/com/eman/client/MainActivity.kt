package com.eman.client

import android.graphics.SurfaceTexture
import android.media.MediaCodec
import android.media.MediaFormat
import android.os.Build
import android.os.Bundle
import android.view.MotionEvent
import android.view.Surface
import android.view.TextureView
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import com.eman.client.proto.EmanProto
import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.net.InetSocketAddress
import java.net.Socket
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread

private val BgDark = Color(0xFF0B0B0B)
private val SurfaceCard = Color(0xFF141414)
private val BorderSubtle = Color(0xFF242424)
private val ElectricBlue = Color(0xFF0A84FF)
private val DisconnectRed = Color(0xFFFF3B30)

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            EmanApp()
        }
    }
}

@Composable
fun EmanApp() {
    var connected by remember { mutableStateOf(false) }
    var statusText by remember { mutableStateOf("Ready for USB Direct (adb reverse tcp:7420)") }
    var fpsText by remember { mutableStateOf("0 fps") }
    var rttText by remember { mutableStateOf("-- ms") }
    var bitrateText by remember { mutableStateOf("0.0 Mbps") }
    var showKeyboardBar by remember { mutableStateOf(false) }
    var textInput by remember { mutableStateOf("") }

    val sessionHolder = remember { mutableStateOf<EmanSession?>(null) }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(BgDark)
    ) {
        if (!connected) {
            Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Surface(
                    color = SurfaceCard,
                    shape = RoundedCornerShape(12.dp),
                    border = BorderStroke(1.dp, BorderSubtle),
                    modifier = Modifier
                        .padding(24.dp)
                        .widthIn(max = 420.dp)
                        .fillMaxWidth()
                ) {
                    Column(
                        modifier = Modifier.padding(24.dp),
                        verticalArrangement = Arrangement.spacedBy(16.dp)
                    ) {
                        Text(
                            text = "EMAN",
                            color = Color.White,
                            fontSize = 22.sp,
                            fontWeight = FontWeight.Bold,
                            fontFamily = FontFamily.Monospace
                        )
                        Text(
                            text = "USB Direct (127.0.0.1:7420)",
                            color = Color(0xFFB0B0B0),
                            fontSize = 14.sp,
                            fontFamily = FontFamily.Monospace
                        )
                        Text(
                            text = statusText,
                            color = Color(0xFF8E8E93),
                            fontSize = 13.sp
                        )
                        Button(
                            onClick = {
                                statusText = "Connecting to 127.0.0.1:7420..."
                                val sess = EmanSession(
                                    onConnected = { info ->
                                        connected = true
                                        statusText = "Connected to ${info.hostName}"
                                    },
                                    onDisconnected = { reason ->
                                        connected = false
                                        sessionHolder.value = null
                                        statusText = reason
                                    },
                                    onTelemetry = { fps, rtt, mbps ->
                                        fpsText = "$fps fps"
                                        rttText = "$rtt ms"
                                        bitrateText = String.format("%.1f Mbps", mbps)
                                    }
                                )
                                sessionHolder.value = sess
                                sess.start()
                            },
                            colors = ButtonDefaults.buttonColors(containerColor = ElectricBlue),
                            shape = RoundedCornerShape(8.dp),
                            modifier = Modifier.fillMaxWidth()
                        ) {
                            Text("Connect", color = Color.White, fontWeight = FontWeight.SemiBold)
                        }
                    }
                }
            }
        } else {
            val sess = sessionHolder.value
            AndroidView(
                factory = { ctx ->
                    TextureView(ctx).apply {
                        surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                            override fun onSurfaceTextureAvailable(
                                st: SurfaceTexture,
                                width: Int,
                                height: Int
                            ) {
                                sess?.attachSurface(Surface(st), width, height)
                            }

                            override fun onSurfaceTextureSizeChanged(
                                st: SurfaceTexture,
                                width: Int,
                                height: Int
                            ) {
                            }

                            override fun onSurfaceTextureDestroyed(st: SurfaceTexture): Boolean {
                                sess?.detachSurface()
                                return true
                            }

                            override fun onSurfaceTextureUpdated(st: SurfaceTexture) {}
                        }
                        var twoFingerDown = false
                        var downX = 0f
                        var downY = 0f
                        var moved = false
                        setOnTouchListener { v, ev ->
                            val nx = (ev.x / v.width.coerceAtLeast(1)).coerceIn(0f, 1f)
                            val ny = (ev.y / v.height.coerceAtLeast(1)).coerceIn(0f, 1f)
                            when (ev.actionMasked) {
                                MotionEvent.ACTION_DOWN -> {
                                    twoFingerDown = false
                                    moved = false
                                    downX = ev.x
                                    downY = ev.y
                                    sess?.sendMouse(
                                        EmanProto.MouseAction.MOVE_ABS,
                                        EmanProto.MouseButton.NONE,
                                        nx,
                                        ny
                                    )
                                }
                                MotionEvent.ACTION_POINTER_DOWN -> {
                                    if (ev.pointerCount == 2) {
                                        twoFingerDown = true
                                    }
                                }
                                MotionEvent.ACTION_MOVE -> {
                                    if (ev.pointerCount == 1 && !twoFingerDown) {
                                        if (kotlin.math.abs(ev.x - downX) > 6f || kotlin.math.abs(ev.y - downY) > 6f) {
                                            moved = true
                                        }
                                        sess?.sendMouse(
                                            EmanProto.MouseAction.MOVE_ABS,
                                            EmanProto.MouseButton.NONE,
                                            nx,
                                            ny
                                        )
                                    }
                                }
                                MotionEvent.ACTION_UP -> {
                                    if (twoFingerDown) {
                                        sess?.sendMouse(EmanProto.MouseAction.DOWN, EmanProto.MouseButton.RIGHT, nx, ny)
                                        sess?.sendMouse(EmanProto.MouseAction.UP, EmanProto.MouseButton.RIGHT, nx, ny)
                                    } else if (!moved) {
                                        sess?.sendMouse(EmanProto.MouseAction.DOWN, EmanProto.MouseButton.LEFT, nx, ny)
                                        sess?.sendMouse(EmanProto.MouseAction.UP, EmanProto.MouseButton.LEFT, nx, ny)
                                    }
                                }
                            }
                            true
                        }
                    }
                },
                modifier = Modifier.fillMaxSize()
            )

            // Corner telemetry pill + Keyboard & Disconnect buttons
            Row(
                modifier = Modifier
                    .align(Alignment.TopEnd)
                    .padding(12.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Surface(
                    color = SurfaceCard.copy(alpha = 0.88f),
                    shape = RoundedCornerShape(8.dp),
                    border = BorderStroke(1.dp, BorderSubtle)
                ) {
                    Text(
                        text = "$fpsText • $rttText • $bitrateText",
                        color = Color.White,
                        fontSize = 12.sp,
                        fontFamily = FontFamily.Monospace,
                        modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp)
                    )
                }
                Button(
                    onClick = { showKeyboardBar = !showKeyboardBar },
                    colors = ButtonDefaults.buttonColors(containerColor = SurfaceCard),
                    border = BorderStroke(1.dp, BorderSubtle),
                    contentPadding = PaddingValues(horizontal = 10.dp, vertical = 6.dp)
                ) {
                    Text("Keyboard", color = Color.White, fontSize = 12.sp)
                }
                Button(
                    onClick = { sess?.close("Disconnected") },
                    colors = ButtonDefaults.buttonColors(containerColor = DisconnectRed),
                    contentPadding = PaddingValues(horizontal = 10.dp, vertical = 6.dp)
                ) {
                    Text("Disconnect", color = Color.White, fontSize = 12.sp)
                }
            }

            if (showKeyboardBar) {
                Surface(
                    color = SurfaceCard,
                    border = BorderStroke(1.dp, BorderSubtle),
                    modifier = Modifier
                        .align(Alignment.BottomCenter)
                        .fillMaxWidth()
                        .padding(8.dp),
                    shape = RoundedCornerShape(8.dp)
                ) {
                    Row(
                        modifier = Modifier.padding(8.dp),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        OutlinedTextField(
                            value = textInput,
                            onValueChange = { newVal ->
                                if (newVal.length > textInput.length) {
                                    val added = newVal.substring(textInput.length)
                                    sess?.sendText(added)
                                } else if (newVal.length < textInput.length) {
                                    sess?.sendKeyTap(0x2A) // HID Backspace
                                }
                                textInput = newVal
                            },
                            placeholder = { Text("Type text...", color = Color.Gray) },
                            singleLine = true,
                            modifier = Modifier.weight(1f)
                        )
                        Button(
                            onClick = { sess?.sendKeyTap(0x28) }, // HID Enter
                            colors = ButtonDefaults.buttonColors(containerColor = ElectricBlue)
                        ) {
                            Text("Enter", color = Color.White)
                        }
                        Button(
                            onClick = { sess?.sendKeyTap(0x2A) }, // HID Backspace
                            colors = ButtonDefaults.buttonColors(containerColor = BorderSubtle)
                        ) {
                            Text("Bksp", color = Color.White)
                        }
                    }
                }
            }
        }
    }
}

class EmanSession(
    private val onConnected: (EmanProto.Packet.ServerInfo) -> Unit,
    private val onDisconnected: (String) -> Unit,
    private val onTelemetry: (Int, Long, Double) -> Unit
) {
    private val running = AtomicBoolean(true)
    private val sendQueue = LinkedBlockingQueue<EmanProto.Packet>()
    private var socket: Socket? = null
    private var codec: MediaCodec? = null
    private var surface: Surface? = null

    fun start() {
        thread(name = "eman-net") {
            try {
                val sock = Socket()
                sock.connect(InetSocketAddress("127.0.0.1", EmanProto.DEFAULT_PORT), 3000)
                sock.tcpNoDelay = true
                socket = sock

                val out = BufferedOutputStream(sock.getOutputStream())
                val inp = BufferedInputStream(sock.getInputStream())

                EmanProto.writePacket(
                    out,
                    EmanProto.Packet.Hello(
                        clientName = Build.MODEL ?: "Android",
                        maxWidth = 1280,
                        maxHeight = 720,
                        maxFps = 60
                    )
                )

                val info = EmanProto.readPacket(inp) as? EmanProto.Packet.ServerInfo
                    ?: throw IllegalStateException("Expected ServerInfo")
                onConnected(info)
                sendQueue.offer(EmanProto.Packet.RequestKeyframe)

                // Writer + 1s Ping thread
                thread(name = "eman-tx") {
                    var lastPingMs = 0L
                    while (running.get()) {
                        val now = System.currentTimeMillis()
                        if (now - lastPingMs >= 1000L) {
                            lastPingMs = now
                            sendQueue.offer(EmanProto.Packet.Ping(System.nanoTime() / 1000L))
                        }
                        val pkt = sendQueue.poll(100, java.util.concurrent.TimeUnit.MILLISECONDS)
                        if (pkt != null) {
                            EmanProto.writePacket(out, pkt)
                        }
                    }
                }

                var frameCount = 0
                var bytesCount = 0L
                var lastRttMs = 0L
                var lastStatTime = System.currentTimeMillis()

                while (running.get()) {
                    when (val pkt = EmanProto.readPacket(inp)) {
                        is EmanProto.Packet.VideoFrame -> {
                            frameCount++
                            bytesCount += pkt.nalData.size
                            decodeVideoFrame(pkt)
                        }
                        is EmanProto.Packet.Pong -> {
                            val nowUs = System.nanoTime() / 1000L
                            lastRttMs = ((nowUs - pkt.timestampUs) / 1000L).coerceAtLeast(0L)
                        }
                        else -> {}
                    }
                    val now = System.currentTimeMillis()
                    if (now - lastStatTime >= 1000L) {
                        val mbps = (bytesCount * 8.0) / 1_000_000.0
                        onTelemetry(frameCount, lastRttMs, mbps)
                        frameCount = 0
                        bytesCount = 0L
                        lastStatTime = now
                    }
                }
            } catch (e: Exception) {
                if (running.get()) {
                    close("Disconnected: ${e.message ?: "connection error"}")
                }
            }
        }
    }

    @Synchronized
    fun attachSurface(s: Surface, w: Int, h: Int) {
        surface = s
        try {
            val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, 1280, 720).apply {
                if (Build.VERSION.SDK_INT >= 30) {
                    setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                }
                setInteger(MediaFormat.KEY_OPERATING_RATE, Short.MAX_VALUE.toInt())
            }
            val mc = MediaCodec.createDecoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
            mc.configure(format, s, null, 0)
            mc.start()
            codec = mc
            sendQueue.offer(EmanProto.Packet.RequestKeyframe)
        } catch (_: Exception) {
        }
    }

    @Synchronized
    fun detachSurface() {
        try {
            codec?.stop()
            codec?.release()
        } catch (_: Exception) {
        }
        codec = null
        surface?.release()
        surface = null
    }

    @Synchronized
    private fun decodeVideoFrame(pkt: EmanProto.Packet.VideoFrame) {
        val mc = codec ?: return
        try {
            val inIdx = mc.dequeueInputBuffer(5000)
            if (inIdx >= 0) {
                val buf = mc.getInputBuffer(inIdx)
                buf?.clear()
                buf?.put(pkt.nalData)
                val flags = if (pkt.isKeyframe) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0
                mc.queueInputBuffer(inIdx, 0, pkt.nalData.size, pkt.timestampUs, flags)
            }
            val info = MediaCodec.BufferInfo()
            var outIdx = mc.dequeueOutputBuffer(info, 0)
            while (outIdx >= 0) {
                mc.releaseOutputBuffer(outIdx, true)
                outIdx = mc.dequeueOutputBuffer(info, 0)
            }
        } catch (_: Exception) {
        }
    }

    fun sendMouse(action: Byte, button: Byte, x: Float, y: Float) {
        sendQueue.offer(EmanProto.Packet.MouseEvent(action, button, x, y))
    }

    fun sendText(text: String) {
        sendQueue.offer(EmanProto.Packet.TextEvent(text))
    }

    fun sendKeyTap(hidCode: Int) {
        sendQueue.offer(EmanProto.Packet.KeyEvent(EmanProto.KeyAction.DOWN, hidCode))
        sendQueue.offer(EmanProto.Packet.KeyEvent(EmanProto.KeyAction.UP, hidCode))
    }

    fun close(reason: String) {
        if (running.getAndSet(false)) {
            try {
                socket?.close()
            } catch (_: Exception) {
            }
            detachSurface()
            onDisconnected(reason)
        }
    }
}
