package com.eman.client

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.SurfaceTexture
import android.media.MediaCodec
import android.media.MediaFormat
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import android.os.Bundle
import android.view.MotionEvent
import android.view.Surface
import android.view.TextureView
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import com.eman.client.net.TlsPinning
import com.eman.client.proto.EmanProto
import com.eman.client.store.PairedHostRecord
import com.eman.client.store.PairedHostStore
import com.google.zxing.BinaryBitmap
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.BufferedInputStream
import java.io.BufferedOutputStream
import java.net.InetSocketAddress
import java.net.Socket
import java.util.concurrent.Executors
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.atomic.AtomicBoolean
import javax.net.ssl.SSLSocket
import kotlin.concurrent.thread

private val BgDark = Color(0xFF0B0B0B)
private val SurfaceCard = Color(0xFF141414)
private val BorderSubtle = Color(0xFF242424)
private val ElectricBlue = Color(0xFF0A84FF)
private val DisconnectRed = Color(0xFFFF3B30)
private val OnlineGreen = Color(0xFF30D158)

data class DiscoveredHost(
    val hostId: String,
    val hostName: String,
    val hostOs: String,
    val ip: String,
    val port: Int
)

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
    val context = LocalContext.current
    val store = remember { PairedHostStore(context) }
    val scope = rememberCoroutineScope()

    var pairedHosts by remember { mutableStateOf(store.listHosts()) }
    var discoveredMap by remember { mutableStateOf<Map<String, DiscoveredHost>>(emptyMap()) }
    var usbReady by remember { mutableStateOf(false) }

    var connected by remember { mutableStateOf(false) }
    var bannerMsg by remember { mutableStateOf<String?>(null) }
    var showQrScanner by remember { mutableStateOf(false) }
    var showManualDialog by remember { mutableStateOf(false) }

    var fpsText by remember { mutableStateOf("0 fps") }
    var rttText by remember { mutableStateOf("-- ms") }
    var bitrateText by remember { mutableStateOf("0.0 Mbps") }
    var showKeyboardBar by remember { mutableStateOf(false) }
    var textInput by remember { mutableStateOf("") }

    val sessionHolder = remember { mutableStateOf<EmanSession?>(null) }

    // Periodic USB 127.0.0.1:7420 probe while on Home
    LaunchedEffect(connected) {
        while (!connected) {
            usbReady = withContext(Dispatchers.IO) {
                try {
                    Socket().use { s ->
                        s.connect(InetSocketAddress("127.0.0.1", EmanProto.DEFAULT_PORT), 250)
                        true
                    }
                } catch (_: Exception) {
                    false
                }
            }
            delay(2000)
        }
    }

    // Real-time NsdManager (_eman._tcp.) LAN discovery
    DisposableEffect(Unit) {
        val nsd = context.getSystemService(Context.NSD_SERVICE) as NsdManager
        val listener = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(regType: String?) {}
            override fun onServiceFound(serviceInfo: NsdServiceInfo) {
                nsd.resolveService(serviceInfo, object : NsdManager.ResolveListener {
                    override fun onResolveFailed(si: NsdServiceInfo?, err: Int) {}
                    override fun onServiceResolved(si: NsdServiceInfo) {
                        val ip = si.host?.hostAddress ?: return
                        val attrs = si.attributes
                        val hostId = attrs["host_id"]?.toString(Charsets.UTF_8) ?: si.serviceName
                        val hostName = attrs["host_name"]?.toString(Charsets.UTF_8) ?: si.serviceName
                        val hostOs = attrs["host_os"]?.toString(Charsets.UTF_8) ?: "windows"
                        discoveredMap = discoveredMap + (hostId to DiscoveredHost(hostId, hostName, hostOs, ip, si.port))
                    }
                })
            }
            override fun onServiceLost(serviceInfo: NsdServiceInfo) {}
            override fun onDiscoveryStopped(serviceType: String?) {}
            override fun onStartDiscoveryFailed(serviceType: String?, errorCode: Int) {}
            override fun onStopDiscoveryFailed(serviceType: String?, errorCode: Int) {}
        }
        try {
            nsd.discoverServices("_eman._tcp.", NsdManager.PROTOCOL_DNS_SD, listener)
        } catch (_: Exception) {
        }
        onDispose {
            try {
                nsd.stopServiceDiscovery(listener)
            } catch (_: Exception) {
            }
        }
    }

    fun startPairAndConnect(addrs: List<String>, port: Int, certSha256: String, pin: String) {
        scope.launch {
            bannerMsg = "Pairing over pinned TLS 1.3..."
            val result = withContext(Dispatchers.IO) {
                pairOverTls(store, addrs, port, certSha256, pin)
            }
            result.fold(
                onSuccess = { rec ->
                    pairedHosts = store.listHosts()
                    bannerMsg = null
                    val sess = EmanSession(
                        record = rec,
                        candidateAddrs = (if (usbReady) listOf("127.0.0.1") else emptyList()) + rec.addrs,
                        deviceId = store.getOrCreateDeviceId(),
                        onConnected = { connected = true },
                        onDisconnected = { reason ->
                            connected = false
                            sessionHolder.value = null
                            bannerMsg = reason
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
                onFailure = { e ->
                    bannerMsg = "Pairing failed: ${e.message}"
                }
            )
        }
    }

    val camPermLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { granted ->
        if (granted) showQrScanner = true else bannerMsg = "Camera permission required for QR scan"
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(BgDark)
    ) {
        if (showQrScanner) {
            QrScannerOverlay(
                onScanned = { raw ->
                    showQrScanner = false
                    try {
                        val qr = EmanProto.parseQrPayload(raw)
                        val addrs = (if (usbReady) listOf("127.0.0.1") else emptyList()) + qr.addrs
                        startPairAndConnect(addrs, qr.port, qr.certSha256, qr.pin)
                    } catch (e: Exception) {
                        bannerMsg = "Invalid QR: ${e.message}"
                    }
                },
                onCancel = { showQrScanner = false }
            )
        } else if (!connected) {
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(20.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp)
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(
                        text = "EMAN",
                        color = Color.White,
                        fontSize = 24.sp,
                        fontWeight = FontWeight.Bold,
                        fontFamily = FontFamily.Monospace
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedButton(
                            onClick = { showManualDialog = true },
                            border = BorderStroke(1.dp, BorderSubtle)
                        ) {
                            Text("Manual Pair", color = Color.White, fontSize = 12.sp)
                        }
                        Button(
                            onClick = {
                                if (ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) ==
                                    PackageManager.PERMISSION_GRANTED
                                ) {
                                    showQrScanner = true
                                } else {
                                    camPermLauncher.launch(Manifest.permission.CAMERA)
                                }
                            },
                            colors = ButtonDefaults.buttonColors(containerColor = ElectricBlue)
                        ) {
                            Text("Scan QR", color = Color.White, fontSize = 12.sp)
                        }
                    }
                }

                if (bannerMsg != null) {
                    Surface(
                        color = SurfaceCard,
                        shape = RoundedCornerShape(8.dp),
                        border = BorderStroke(1.dp, BorderSubtle),
                        modifier = Modifier.fillMaxWidth()
                    ) {
                        Text(
                            text = bannerMsg!!,
                            color = Color(0xFFFFD60A),
                            fontSize = 13.sp,
                            modifier = Modifier.padding(12.dp)
                        )
                    }
                }

                if (usbReady) {
                    Surface(
                        color = ElectricBlue.copy(alpha = 0.16f),
                        shape = RoundedCornerShape(10.dp),
                        border = BorderStroke(1.dp, ElectricBlue),
                        modifier = Modifier.fillMaxWidth()
                    ) {
                        Row(
                            modifier = Modifier.padding(14.dp),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Column {
                                Text(
                                    text = "USB Direct Ready • Ultra-Low Latency",
                                    color = Color.White,
                                    fontWeight = FontWeight.SemiBold,
                                    fontSize = 14.sp
                                )
                                Text(
                                    text = "127.0.0.1:7420 tunnel active",
                                    color = Color(0xFFB0D4FF),
                                    fontSize = 12.sp,
                                    fontFamily = FontFamily.Monospace
                                )
                            }
                            val firstHost = pairedHosts.firstOrNull()
                            Button(
                                onClick = {
                                    if (firstHost != null) {
                                        val sess = EmanSession(
                                            record = firstHost,
                                            candidateAddrs = listOf("127.0.0.1") + firstHost.addrs,
                                            deviceId = store.getOrCreateDeviceId(),
                                            onConnected = { connected = true },
                                            onDisconnected = { reason ->
                                                connected = false
                                                sessionHolder.value = null
                                                bannerMsg = reason
                                            },
                                            onTelemetry = { fps, rtt, mbps ->
                                                fpsText = "$fps fps"
                                                rttText = "$rtt ms"
                                                bitrateText = String.format("%.1f Mbps", mbps)
                                            }
                                        )
                                        sessionHolder.value = sess
                                        sess.start()
                                    } else {
                                        showManualDialog = true
                                    }
                                },
                                colors = ButtonDefaults.buttonColors(containerColor = ElectricBlue)
                            ) {
                                Text(if (firstHost != null) "Connect USB" else "Pair USB", color = Color.White)
                            }
                        }
                    }
                }

                Text(
                    text = "PAIRED DEVICES",
                    color = Color(0xFF8E8E93),
                    fontSize = 12.sp,
                    fontFamily = FontFamily.Monospace
                )

                if (pairedHosts.isEmpty()) {
                    Surface(
                        color = SurfaceCard,
                        shape = RoundedCornerShape(10.dp),
                        border = BorderStroke(1.dp, BorderSubtle),
                        modifier = Modifier.fillMaxWidth()
                    ) {
                        Text(
                            text = "No paired PCs yet. On your PC tray icon click 'Pair New Device (QR + PIN)...' and tap Scan QR.",
                            color = Color(0xFF8E8E93),
                            fontSize = 13.sp,
                            modifier = Modifier.padding(16.dp)
                        )
                    }
                } else {
                    LazyColumn(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        items(pairedHosts, key = { it.hostId }) { host ->
                            val mdnsMatch = discoveredMap[host.hostId]
                            val isOnline = mdnsMatch != null || usbReady
                            Surface(
                                color = SurfaceCard,
                                shape = RoundedCornerShape(10.dp),
                                border = BorderStroke(1.dp, BorderSubtle),
                                modifier = Modifier.fillMaxWidth()
                            ) {
                                Row(
                                    modifier = Modifier.padding(14.dp),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    verticalAlignment = Alignment.CenterVertically
                                ) {
                                    Column(modifier = Modifier.weight(1f)) {
                                        Row(
                                            verticalAlignment = Alignment.CenterVertically,
                                            horizontalArrangement = Arrangement.spacedBy(8.dp)
                                        ) {
                                            Box(
                                                modifier = Modifier
                                                    .size(8.dp)
                                                    .clip(CircleShape)
                                                    .background(if (isOnline) OnlineGreen else Color(0xFF48484A))
                                            )
                                            Text(
                                                text = host.hostName,
                                                color = Color.White,
                                                fontWeight = FontWeight.SemiBold,
                                                fontSize = 15.sp
                                            )
                                            Text(
                                                text = host.hostOs.uppercase(),
                                                color = ElectricBlue,
                                                fontSize = 10.sp,
                                                fontFamily = FontFamily.Monospace
                                            )
                                        }
                                        val ipSummary = mdnsMatch?.ip ?: host.addrs.firstOrNull() ?: "127.0.0.1"
                                        Text(
                                            text = "$ipSummary:${host.port}",
                                            color = Color(0xFF8E8E93),
                                            fontSize = 12.sp,
                                            fontFamily = FontFamily.Monospace
                                        )
                                    }
                                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                        TextButton(onClick = {
                                            store.removeHost(host.hostId)
                                            pairedHosts = store.listHosts()
                                        }) {
                                            Text("Unpair", color = DisconnectRed, fontSize = 12.sp)
                                        }
                                        Button(
                                            onClick = {
                                                val ordered = buildList {
                                                    if (usbReady) add("127.0.0.1")
                                                    if (mdnsMatch != null) add(mdnsMatch.ip)
                                                    addAll(host.addrs)
                                                }.distinct()
                                                val sess = EmanSession(
                                                    record = host,
                                                    candidateAddrs = ordered,
                                                    deviceId = store.getOrCreateDeviceId(),
                                                    onConnected = { connected = true },
                                                    onDisconnected = { reason ->
                                                        connected = false
                                                        sessionHolder.value = null
                                                        bannerMsg = reason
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
                                            colors = ButtonDefaults.buttonColors(containerColor = ElectricBlue)
                                        ) {
                                            Text("Connect", color = Color.White, fontSize = 12.sp)
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if (showManualDialog) {
                ManualPairDialog(
                    defaultIp = if (usbReady) "127.0.0.1" else "",
                    onDismiss = { showManualDialog = false },
                    onSubmit = { ip, port, fp, pin ->
                        showManualDialog = false
                        startPairAndConnect(listOf(ip), port, fp, pin)
                    }
                )
            }
        } else {
            val sess = sessionHolder.value
            AndroidView(
                factory = { ctx ->
                    TextureView(ctx).apply {
                        surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                            override fun onSurfaceTextureAvailable(st: SurfaceTexture, width: Int, height: Int) {
                                sess?.attachSurface(Surface(st))
                            }
                            override fun onSurfaceTextureSizeChanged(st: SurfaceTexture, width: Int, height: Int) {}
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
                                    sess?.sendMouse(EmanProto.MouseAction.MOVE_ABS, EmanProto.MouseButton.NONE, nx, ny)
                                }
                                MotionEvent.ACTION_POINTER_DOWN -> {
                                    if (ev.pointerCount == 2) twoFingerDown = true
                                }
                                MotionEvent.ACTION_MOVE -> {
                                    if (ev.pointerCount == 1 && !twoFingerDown) {
                                        if (kotlin.math.abs(ev.x - downX) > 6f || kotlin.math.abs(ev.y - downY) > 6f) moved = true
                                        sess?.sendMouse(EmanProto.MouseAction.MOVE_ABS, EmanProto.MouseButton.NONE, nx, ny)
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
                    onClick = { sess?.close("Disconnected by user") },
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
                                    sess?.sendText(newVal.substring(textInput.length))
                                } else if (newVal.length < textInput.length) {
                                    sess?.sendKeyTap(0x2A)
                                }
                                textInput = newVal
                            },
                            placeholder = { Text("Type text...", color = Color.Gray) },
                            singleLine = true,
                            modifier = Modifier.weight(1f)
                        )
                        Button(
                            onClick = { sess?.sendKeyTap(0x28) },
                            colors = ButtonDefaults.buttonColors(containerColor = ElectricBlue)
                        ) {
                            Text("Enter", color = Color.White)
                        }
                        Button(
                            onClick = { sess?.sendKeyTap(0x2A) },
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

@Composable
fun ManualPairDialog(
    defaultIp: String,
    onDismiss: () -> Unit,
    onSubmit: (String, Int, String, String) -> Unit
) {
    var ip by remember { mutableStateOf(defaultIp) }
    var port by remember { mutableStateOf("7420") }
    var fp by remember { mutableStateOf("") }
    var pin by remember { mutableStateOf("") }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = SurfaceCard,
        title = { Text("Manual Pair (TLS 1.3)", color = Color.White) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(value = ip, onValueChange = { ip = it }, label = { Text("IP (LAN / Tailscale / 127.0.0.1)") }, singleLine = true)
                OutlinedTextField(value = port, onValueChange = { port = it }, label = { Text("Port") }, singleLine = true)
                OutlinedTextField(value = fp, onValueChange = { fp = it }, label = { Text("Cert SHA-256 (64 hex)") }, singleLine = true)
                OutlinedTextField(value = pin, onValueChange = { pin = it }, label = { Text("6-Digit PIN") }, singleLine = true)
            }
        },
        confirmButton = {
            Button(
                onClick = { onSubmit(ip.trim(), port.toIntOrNull() ?: 7420, fp.trim().lowercase(), pin.trim()) },
                colors = ButtonDefaults.buttonColors(containerColor = ElectricBlue)
            ) { Text("Pair", color = Color.White) }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel", color = Color.Gray) }
        }
    )
}

@Composable
fun QrScannerOverlay(onScanned: (String) -> Unit, onCancel: () -> Unit) {
    val context = LocalContext.current
    val lifecycleOwner = androidx.lifecycle.compose.LocalLifecycleOwner.current
    val handled = remember { AtomicBoolean(false) }

    Box(modifier = Modifier.fillMaxSize().background(Color.Black)) {
        AndroidView(
            factory = { ctx ->
                val pv = PreviewView(ctx)
                val future = ProcessCameraProvider.getInstance(ctx)
                val exec = Executors.newSingleThreadExecutor()
                val reader = QRCodeReader()
                future.addListener({
                    val provider = future.get()
                    val preview = Preview.Builder().build().also { it.surfaceProvider = pv.surfaceProvider }
                    val analysis = ImageAnalysis.Builder()
                        .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                        .build()
                    analysis.setAnalyzer(exec) { img ->
                        try {
                            val plane = img.planes[0]
                            val bytes = ByteArray(plane.buffer.remaining())
                            plane.buffer.get(bytes)
                            val src = PlanarYUVLuminanceSource(
                                bytes, img.width, img.height, 0, 0, img.width, img.height, false
                            )
                            val res = reader.decode(BinaryBitmap(HybridBinarizer(src)))
                            if (handled.compareAndSet(false, true)) {
                                ContextCompat.getMainExecutor(ctx).execute { onScanned(res.text) }
                            }
                        } catch (_: Exception) {
                        } finally {
                            img.close()
                        }
                    }
                    provider.unbindAll()
                    provider.bindToLifecycle(lifecycleOwner, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis)
                }, ContextCompat.getMainExecutor(ctx))
                pv
            },
            modifier = Modifier.fillMaxSize()
        )
        Button(
            onClick = onCancel,
            colors = ButtonDefaults.buttonColors(containerColor = DisconnectRed),
            modifier = Modifier.align(Alignment.BottomCenter).padding(24.dp)
        ) {
            Text("Cancel Scan", color = Color.White)
        }
    }
}

private fun pairOverTls(
    store: PairedHostStore,
    addrs: List<String>,
    port: Int,
    certSha256: String,
    pin: String
): Result<PairedHostRecord> {
    var lastErr: Exception? = null
    for (addr in addrs) {
        try {
            val sock = TlsPinning.connectPinnedTls(addr, port, certSha256, 3000)
            sock.use { s ->
                val out = BufferedOutputStream(s.outputStream)
                val inp = BufferedInputStream(s.inputStream)
                val devId = store.getOrCreateDeviceId()
                EmanProto.writePacket(
                    out,
                    EmanProto.Packet.PairRequest(pin, devId, Build.MODEL ?: "Android")
                )
                val resp = EmanProto.readPacket(inp) as? EmanProto.Packet.PairResponse
                    ?: error("Unexpected response")
                if (!resp.ok || resp.deviceToken == null || resp.hostId == null) {
                    error(resp.error ?: "Pairing rejected")
                }
                val rec = PairedHostRecord(
                    hostId = resp.hostId,
                    hostName = resp.hostName ?: "eman-host",
                    hostOs = "windows",
                    addrs = addrs.filterNot { it == "127.0.0.1" },
                    port = port,
                    certSha256 = certSha256,
                    deviceToken = resp.deviceToken
                )
                store.saveHost(rec)
                return Result.success(rec)
            }
        } catch (e: Exception) {
            lastErr = e
        }
    }
    return Result.failure(lastErr ?: IllegalStateException("No reachable address"))
}

class EmanSession(
    private val record: PairedHostRecord,
    private val candidateAddrs: List<String>,
    private val deviceId: String,
    private val onConnected: (EmanProto.Packet.ServerInfo) -> Unit,
    private val onDisconnected: (String) -> Unit,
    private val onTelemetry: (Int, Long, Double) -> Unit
) {
    private val running = AtomicBoolean(true)
    private val sendQueue = LinkedBlockingQueue<EmanProto.Packet>()
    private var socket: SSLSocket? = null
    private var codec: MediaCodec? = null
    private var surface: Surface? = null

    fun start() {
        thread(name = "eman-tls-net") {
            try {
                var connectedSock: SSLSocket? = null
                var lastErr: Exception? = null
                for (addr in candidateAddrs) {
                    try {
                        connectedSock = TlsPinning.connectPinnedTls(addr, record.port, record.certSha256, 2500)
                        break
                    } catch (e: Exception) {
                        lastErr = e
                    }
                }
                val sock = connectedSock ?: throw (lastErr ?: IllegalStateException("Unreachable"))
                socket = sock

                val out = BufferedOutputStream(sock.outputStream)
                val inp = BufferedInputStream(sock.inputStream)

                EmanProto.writePacket(out, EmanProto.Packet.AuthRequest(deviceId, record.deviceToken))
                val authResp = EmanProto.readPacket(inp) as? EmanProto.Packet.AuthResponse
                    ?: throw IllegalStateException("Expected AuthResponse")
                if (!authResp.ok) {
                    throw IllegalStateException(authResp.error ?: "Auth rejected")
                }

                EmanProto.writePacket(
                    out,
                    EmanProto.Packet.Hello(Build.MODEL ?: "Android", 1280, 720, 60)
                )
                val info = EmanProto.readPacket(inp) as? EmanProto.Packet.ServerInfo
                    ?: throw IllegalStateException("Expected ServerInfo")
                onConnected(info)
                sendQueue.offer(EmanProto.Packet.RequestKeyframe)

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
                        onTelemetry(frameCount, lastRttMs, (bytesCount * 8.0) / 1_000_000.0)
                        frameCount = 0
                        bytesCount = 0L
                        lastStatTime = now
                    }
                }
            } catch (e: Exception) {
                if (running.get()) {
                    close("Session closed (Kill-Switch or disconnect): ${e.message ?: "disconnected"}")
                }
            }
        }
    }

    @Synchronized
    fun attachSurface(s: Surface) {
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
