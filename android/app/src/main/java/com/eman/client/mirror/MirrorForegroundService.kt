package com.eman.client.mirror

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.DisplayMetrics
import android.view.Surface
import android.view.WindowManager
import com.eman.client.net.TlsPinning
import com.eman.client.proto.EmanProto
import com.eman.client.store.PairedHostRecord
import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.atomic.AtomicBoolean
import javax.net.ssl.SSLSocket
import kotlin.concurrent.thread

object MirrorRuntimeState {
    private val mainHandler = Handler(Looper.getMainLooper())
    var onStateChanged: ((active: Boolean, hostName: String, fps: Int, rttMs: Long, status: String?) -> Unit)? = null

    fun publish(active: Boolean, hostName: String, fps: Int, rttMs: Long, status: String?) {
        mainHandler.post {
            onStateChanged?.invoke(active, hostName, fps, rttMs, status)
        }
    }
}

class MirrorForegroundService : Service() {
    companion object {
        private const val CHANNEL_ID = "eman_mirror_channel"
        private const val NOTIF_ID = 7421
        const val ACTION_START = "com.eman.client.action.START_MIRROR"
        const val ACTION_STOP = "com.eman.client.action.STOP_MIRROR"
        const val EXTRA_RESULT_CODE = "result_code"
        const val EXTRA_DATA = "data_intent"
        const val EXTRA_HOST_NAME = "host_name"
        const val EXTRA_HOST_ADDRS = "host_addrs"
        const val EXTRA_PORT = "port"
        const val EXTRA_CERT_SHA = "cert_sha"
        const val EXTRA_DEVICE_ID = "device_id"
        const val EXTRA_DEVICE_TOKEN = "device_token"
    }

    private val running = AtomicBoolean(false)
    private var mediaProjection: MediaProjection? = null
    private var virtualDisplay: VirtualDisplay? = null
    private var encoder: MediaCodec? = null
    private var inputSurface: Surface? = null
    private var tlsSocket: SSLSocket? = null
    private val sendQueue = LinkedBlockingQueue<EmanProto.Packet>(8)
    private val packer = AnnexBKeyFramePacker()
    private val encoderLock = Any()
    private var curWidth = 576
    private var curHeight = 1280
    private var curDpi = 300
    private var targetHostName = "PC"

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent == null || intent.action == ACTION_STOP) {
            stopMirroring("Mirroring stopped")
            return START_NOT_STICKY
        }

        if (intent.action == ACTION_START) {
            val resultCode = intent.getIntExtra(EXTRA_RESULT_CODE, 0)
            @Suppress("DEPRECATION")
            val dataIntent: Intent? = intent.getParcelableExtra(EXTRA_DATA)
            val hostName = intent.getStringExtra(EXTRA_HOST_NAME) ?: "PC"
            val addrs = intent.getStringArrayListExtra(EXTRA_HOST_ADDRS) ?: arrayListOf("127.0.0.1")
            val port = intent.getIntExtra(EXTRA_PORT, EmanProto.DEFAULT_PORT)
            val certSha = intent.getStringExtra(EXTRA_CERT_SHA) ?: ""
            val deviceId = intent.getStringExtra(EXTRA_DEVICE_ID) ?: ""
            val deviceToken = intent.getStringExtra(EXTRA_DEVICE_TOKEN) ?: ""

            if (dataIntent == null || certSha.isEmpty()) {
                stopMirroring("Missing MediaProjection permission or host info")
                return START_NOT_STICKY
            }

            targetHostName = hostName
            ensureNotificationChannel()
            val notif = Notification.Builder(this, CHANNEL_ID)
                .setContentTitle("eman Mirroring Active")
                .setContentText("Mirroring screen to $hostName")
                .setSmallIcon(android.R.drawable.presence_video_online)
                .setOngoing(true)
                .build()

            // STRICT ANDROID 14/15 ORDER: startForeground BEFORE getMediaProjection
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                startForeground(
                    NOTIF_ID,
                    notif,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION
                )
            } else {
                startForeground(NOTIF_ID, notif)
            }

            val mpm = getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
            val mp = mpm.getMediaProjection(resultCode, dataIntent)
            if (mp == null) {
                stopMirroring("MediaProjection denied")
                return START_NOT_STICKY
            }
            mediaProjection = mp

            val (physW, physH, dpi) = queryDisplayMetrics()
            curDpi = dpi
            val (encW, encH) = MirrorResolutionCalc.calculate(physW, physH, 1280)
            curWidth = encW
            curHeight = encH

            // STRICT ANDROID 14/15 ORDER: registerCallback BEFORE createVirtualDisplay
            mp.registerCallback(object : MediaProjection.Callback() {
                override fun onStop() {
                    stopMirroring("Screen sharing ended")
                }

                override fun onCapturedContentResize(width: Int, height: Int) {
                    val (nw, nh) = MirrorResolutionCalc.calculate(width, height, 1280)
                    if (nw != curWidth || nh != curHeight) {
                        reconfigureVirtualDisplayAndEncoder(nw, nh)
                    }
                }
            }, Handler(Looper.getMainLooper()))

            startStreamingSession(addrs, port, certSha, deviceId, deviceToken, hostName)
        }
        return START_NOT_STICKY
    }

    private fun queryDisplayMetrics(): Triple<Int, Int, Int> {
        val wm = getSystemService(Context.WINDOW_SERVICE) as WindowManager
        val dm = DisplayMetrics()
        @Suppress("DEPRECATION")
        wm.defaultDisplay.getRealMetrics(dm)
        return Triple(dm.widthPixels.coerceAtLeast(360), dm.heightPixels.coerceAtLeast(360), dm.densityDpi.coerceAtLeast(160))
    }

    private fun ensureNotificationChannel() {
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        val ch = NotificationChannel(CHANNEL_ID, "eman Screen Mirroring", NotificationManager.IMPORTANCE_LOW)
        nm.createNotificationChannel(ch)
    }

    private fun startStreamingSession(
        addrs: List<String>,
        port: Int,
        certSha: String,
        deviceId: String,
        deviceToken: String,
        hostName: String
    ) {
        running.set(true)
        MirrorRuntimeState.publish(true, hostName, 0, 0, "Connecting to $hostName...")

        thread(name = "eman-reverse-net") {
            try {
                var sock: SSLSocket? = null
                for (addr in addrs) {
                    try {
                        sock = TlsPinning.connectPinnedTls(addr, port, certSha, 2500)
                        break
                    } catch (_: Exception) {}
                }
                val s = sock ?: throw IllegalStateException("Unreachable host")
                tlsSocket = s
                val din = BufferedInputStream(s.inputStream)
                val dout = BufferedOutputStream(s.outputStream)

                EmanProto.writePacket(dout, EmanProto.Packet.AuthRequest(deviceId, deviceToken))
                val authResp = EmanProto.readPacket(din) as? EmanProto.Packet.AuthResponse
                if (authResp == null || !authResp.ok) {
                    throw IllegalStateException("Auth rejected: ${authResp?.error ?: "unknown"}")
                }

                EmanProto.writePacket(
                    dout,
                    EmanProto.Packet.Hello(
                        clientName = Build.MODEL,
                        maxWidth = curWidth,
                        maxHeight = curHeight,
                        maxFps = 60,
                        mode = "mobile_to_pc"
                    )
                )
                EmanProto.writePacket(
                    dout,
                    EmanProto.Packet.MobileInfo(
                        deviceName = Build.MODEL,
                        width = curWidth,
                        height = curHeight,
                        rotation = 0,
                        codec = "h264",
                        accessibilityReady = EmanAccessibilityBridge.isReady
                    )
                )

                EmanAccessibilityBridge.onAvailabilityChanged = { ready ->
                    sendQueue.offer(
                        EmanProto.Packet.MobileInfo(
                            deviceName = Build.MODEL,
                            width = curWidth,
                            height = curHeight,
                            rotation = if (curWidth > curHeight) 90 else 0,
                            codec = "h264",
                            accessibilityReady = ready
                        )
                    )
                }

                var lastRemoteClipSha: String? = null
                val cm = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                val clipListener = ClipboardManager.OnPrimaryClipChangedListener {
                    val txt = cm.primaryClip?.getItemAt(0)?.coerceToText(this)?.toString()
                    if (!txt.isNullOrEmpty() && txt.toByteArray(Charsets.UTF_8).size <= EmanProto.MAX_CLIPBOARD_LEN) {
                        val sha = EmanProto.sha256Hex(txt.toByteArray(Charsets.UTF_8))
                        if (sha != lastRemoteClipSha) {
                            sendQueue.offer(EmanProto.Packet.ClipboardSync(txt))
                        }
                    }
                }
                Handler(Looper.getMainLooper()).post { cm.addPrimaryClipChangedListener(clipListener) }

                setupEncoderAndVirtualDisplay(curWidth, curHeight)
                MirrorRuntimeState.publish(true, hostName, 0, 0, null)

                val txThread = thread(name = "eman-reverse-tx") {
                    try {
                        while (running.get()) {
                            val pkt = sendQueue.poll(100, java.util.concurrent.TimeUnit.MILLISECONDS) ?: continue
                            EmanProto.writePacket(dout, pkt)
                        }
                    } catch (_: Exception) {
                        running.set(false)
                    }
                }

                val pingThread = thread(name = "eman-reverse-ping") {
                    while (running.get()) {
                        sendQueue.offer(EmanProto.Packet.Ping(System.nanoTime() / 1000L))
                        Thread.sleep(1000)
                    }
                }

                val encThread = thread(name = "eman-reverse-enc") {
                    drainEncoderLoop(hostName)
                }

                var lastRtt = 0L
                while (running.get()) {
                    when (val pkt = EmanProto.readPacket(din)) {
                        is EmanProto.Packet.RequestKeyframe -> requestSyncFrame()
                        is EmanProto.Packet.Pong -> {
                            val nowUs = System.nanoTime() / 1000L
                            lastRtt = ((nowUs - pkt.timestampUs) / 1000L).coerceAtLeast(0L)
                            MirrorRuntimeState.publish(true, hostName, -1, lastRtt, null)
                        }
                        is EmanProto.Packet.MobileTouchEvent -> EmanAccessibilityBridge.handleTouchEvent(pkt)
                        is EmanProto.Packet.MobileNavAction -> EmanAccessibilityBridge.handleNavAction(pkt.action)
                        is EmanProto.Packet.TextEvent -> EmanAccessibilityBridge.handleTextEvent(pkt.text)
                        is EmanProto.Packet.KeyEvent -> EmanAccessibilityBridge.handleKeyEvent(pkt)
                        is EmanProto.Packet.ClipboardSync -> {
                            lastRemoteClipSha = EmanProto.sha256Hex(pkt.text.toByteArray(Charsets.UTF_8))
                            Handler(Looper.getMainLooper()).post {
                                cm.setPrimaryClip(ClipData.newPlainText("eman", pkt.text))
                            }
                        }
                        else -> {}
                    }
                }
                EmanAccessibilityBridge.onAvailabilityChanged = null
                Handler(Looper.getMainLooper()).post {
                    try { cm.removePrimaryClipChangedListener(clipListener) } catch (_: Exception) {}
                }
                txThread.join(300)
                pingThread.join(300)
                encThread.join(300)
            } catch (e: Exception) {
                if (running.get()) {
                    stopMirroring("Mirror disconnected: ${e.message}")
                }
            }
        }
    }

    private fun setupEncoderAndVirtualDisplay(w: Int, h: Int) {
        synchronized(encoderLock) {
            val fmt = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, w, h).apply {
                setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
                setInteger(MediaFormat.KEY_BIT_RATE, 4_000_000)
                setInteger(MediaFormat.KEY_FRAME_RATE, 60)
                setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 2)
                setLong(MediaFormat.KEY_REPEAT_PREVIOUS_FRAME_AFTER, 100_000L)
                try { setInteger(MediaFormat.KEY_LATENCY, 0) } catch (_: Exception) {}
                try { setInteger(MediaFormat.KEY_PRIORITY, 0) } catch (_: Exception) {}
            }
            val mc = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
            mc.configure(fmt, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            val surf = mc.createInputSurface()
            mc.start()
            encoder = mc
            inputSurface = surf
            virtualDisplay = mediaProjection?.createVirtualDisplay(
                "eman-mirror",
                w,
                h,
                curDpi,
                DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR,
                surf,
                null,
                null
            )
        }
    }

    private fun reconfigureVirtualDisplayAndEncoder(nw: Int, nh: Int) {
        synchronized(encoderLock) {
            curWidth = nw
            curHeight = nh
            try { virtualDisplay?.release() } catch (_: Exception) {}
            try { encoder?.stop(); encoder?.release() } catch (_: Exception) {}
            try { inputSurface?.release() } catch (_: Exception) {}
            virtualDisplay = null
            encoder = null
            inputSurface = null
            setupEncoderAndVirtualDisplay(nw, nh)
            sendQueue.offer(
                EmanProto.Packet.MobileInfo(
                    deviceName = Build.MODEL,
                    width = nw,
                    height = nh,
                    rotation = if (nw > nh) 90 else 0,
                    codec = "h264",
                    accessibilityReady = EmanAccessibilityBridge.isReady
                )
            )
        }
    }

    private fun requestSyncFrame() {
        synchronized(encoderLock) {
            try {
                val b = Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0) }
                encoder?.setParameters(b)
            } catch (_: Exception) {}
        }
    }

    private fun drainEncoderLoop(hostName: String) {
        val info = MediaCodec.BufferInfo()
        var fpsCount = 0
        var lastTick = System.currentTimeMillis()
        while (running.get()) {
            val mc = synchronized(encoderLock) { encoder } ?: break
            val idx = try {
                mc.dequeueOutputBuffer(info, 10_000)
            } catch (_: Exception) {
                continue
            }
            if (idx >= 0) {
                val buf = mc.getOutputBuffer(idx)
                if (buf != null && info.size > 0) {
                    val bytes = ByteArray(info.size)
                    buf.position(info.offset)
                    buf.limit(info.offset + info.size)
                    buf.get(bytes)

                    if ((info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG) != 0) {
                        packer.onCodecConfig(bytes)
                    } else {
                        val isKey = (info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME) != 0
                        val payload = packer.packFrame(bytes, isKey)
                        // Drop-stale-frames queue: keep max 2 queued VideoFrames
                        if (sendQueue.size >= 2) {
                            sendQueue.poll()
                            requestSyncFrame()
                        }
                        sendQueue.offer(
                            EmanProto.Packet.VideoFrame(
                                timestampUs = info.presentationTimeUs,
                                isKeyframe = isKey,
                                nalData = payload
                            )
                        )
                        fpsCount++
                    }
                }
                mc.releaseOutputBuffer(idx, false)
            }
            val now = System.currentTimeMillis()
            if (now - lastTick >= 1000L) {
                MirrorRuntimeState.publish(true, hostName, fpsCount, -1, null)
                fpsCount = 0
                lastTick = now
            }
        }
    }

    private fun stopMirroring(reason: String?) {
        if (!running.getAndSet(false) && mediaProjection == null) {
            stopSelf()
            return
        }
        try { tlsSocket?.close() } catch (_: Exception) {}
        tlsSocket = null
        synchronized(encoderLock) {
            try { virtualDisplay?.release() } catch (_: Exception) {}
            try { encoder?.stop(); encoder?.release() } catch (_: Exception) {}
            try { inputSurface?.release() } catch (_: Exception) {}
            virtualDisplay = null
            encoder = null
            inputSurface = null
        }
        try { mediaProjection?.stop() } catch (_: Exception) {}
        mediaProjection = null
        MirrorRuntimeState.publish(false, targetHostName, 0, 0, reason)
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        stopMirroring(null)
        super.onDestroy()
    }
}
