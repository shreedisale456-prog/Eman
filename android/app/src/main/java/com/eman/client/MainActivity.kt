package com.eman.client

import android.Manifest
import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Matrix
import android.graphics.SurfaceTexture
import android.media.MediaCodec
import android.media.MediaFormat
import android.media.projection.MediaProjectionManager
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.view.MotionEvent
import android.view.Surface
import android.view.TextureView
import android.widget.Toast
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
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import com.eman.client.input.ModifierBarState
import com.eman.client.input.ModifierKey
import com.eman.client.input.StickyState
import com.eman.client.input.TrackpadAction
import com.eman.client.input.TrackpadEngine
import com.eman.client.input.ViewportMapper
import com.eman.client.mirror.EmanAccessibilityBridge
import com.eman.client.mirror.MirrorForegroundService
import com.eman.client.mirror.MirrorRuntimeState
import com.eman.client.net.DisconnectCause
import com.eman.client.net.PairingTrustManager
import com.eman.client.net.ReconnectDecision
import com.eman.client.net.ReconnectPolicy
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
import kotlin.math.roundToInt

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
        setContent { EmanApp() }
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
    var reconnectingText by remember { mutableStateOf<String?>(null) }
    var serverInfo by remember { mutableStateOf<EmanProto.Packet.ServerInfo?>(null) }
    var bannerMsg by remember { mutableStateOf<String?>(null) }
    var showQrScanner by remember { mutableStateOf(false) }
    var showUsbPairDialog by remember { mutableStateOf(false) }
    var showManualDialog by remember { mutableStateOf(false) }

    var fpsText by remember { mutableStateOf("0 fps") }
    var rttText by remember { mutableStateOf("-- ms") }
    var bitrateText by remember { mutableStateOf("0.0 Mbps") }
    var showKeyboardBar by remember { mutableStateOf(false) }
    var textInput by remember { mutableStateOf("") }

    // Phase 3 Ergonomics State
    var trackpadMode by remember { mutableStateOf(true) }
    var hudExpanded by remember { mutableStateOf(true) }
    var hudLastInteract by remember { mutableStateOf(System.currentTimeMillis()) }
    var hudOffsetX by remember { mutableStateOf(16f) }
    var hudOffsetY by remember { mutableStateOf(24f) }
    var zoomScaleState by remember { mutableStateOf(1.0f) }

    val viewportMapper = remember { ViewportMapper() }
    val trackpadEngine = remember { TrackpadEngine() }
    val modifierBar = remember(serverInfo?.hostOs) {
        ModifierBarState(serverInfo?.hostOs ?: "windows")
    }
    var modUiTick by remember { mutableStateOf(0) }

    val sessionHolder = remember { mutableStateOf<EmanSession?>(null) }

    // Auto-collapse/dim Floating Pill HUD after 4 seconds of inactivity
    LaunchedEffect(connected, hudExpanded, hudLastInteract) {
        if (connected && hudExpanded) {
            delay(4000)
            if (System.currentTimeMillis() - hudLastInteract >= 3900) {
                hudExpanded = false
            }
        }
    }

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

    // Bidirectional Android ClipboardManager listener while streaming
    DisposableEffect(connected) {
        val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        val listener = ClipboardManager.OnPrimaryClipChangedListener {
            if (connected) {
                val clipText = cm.primaryClip?.getItemAt(0)?.coerceToText(context)?.toString()
                if (!clipText.isNullOrEmpty() && modifierBar.shouldSendLocalClipboard(clipText)) {
                    sessionHolder.value?.sendClipboard(clipText)
                }
            }
        }
        if (connected) cm.addPrimaryClipChangedListener(listener)
        onDispose { cm.removePrimaryClipChangedListener(listener) }
    }

    // Real-time NsdManager (_eman._tcp.) LAN discovery
    val mainHandler = remember { Handler(Looper.getMainLooper()) }
    var isMirroring by remember { mutableStateOf(false) }
    var mirrorHostName by remember { mutableStateOf("PC") }
    var mirrorFps by remember { mutableIntStateOf(0) }
    var mirrorRttMs by remember { mutableLongStateOf(0L) }
    var a11yReady by remember { mutableStateOf(EmanAccessibilityBridge.isReady) }
    var pendingMirrorTarget by remember { mutableStateOf<Pair<PairedHostRecord, List<String>>?>(null) }

    DisposableEffect(Unit) {
        MirrorRuntimeState.onStateChanged = { active, host, fps, rtt, status ->
            isMirroring = active
            mirrorHostName = host
            if (fps >= 0) mirrorFps = fps
            if (rtt >= 0) mirrorRttMs = rtt
            if (status != null) bannerMsg = status
            a11yReady = EmanAccessibilityBridge.isReady
        }
        onDispose { MirrorRuntimeState.onStateChanged = null }
    }

    val mediaProjectionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.StartActivityForResult()
    ) { res ->
        val target = pendingMirrorTarget
        pendingMirrorTarget = null
        if (res.resultCode == Activity.RESULT_OK && res.data != null && target != null) {
            val (rec, addrs) = target
            val svcIntent = Intent(context, MirrorForegroundService::class.java).apply {
                action = MirrorForegroundService.ACTION_START
                putExtra(MirrorForegroundService.EXTRA_RESULT_CODE, res.resultCode)
                putExtra(MirrorForegroundService.EXTRA_DATA, res.data)
                putExtra(MirrorForegroundService.EXTRA_HOST_NAME, rec.hostName)
                putStringArrayListExtra(MirrorForegroundService.EXTRA_HOST_ADDRS, ArrayList(addrs))
                putExtra(MirrorForegroundService.EXTRA_PORT, rec.port)
                putExtra(MirrorForegroundService.EXTRA_CERT_SHA, rec.certSha256)
                putExtra(MirrorForegroundService.EXTRA_DEVICE_ID, store.getOrCreateDeviceId())
                putExtra(MirrorForegroundService.EXTRA_DEVICE_TOKEN, rec.deviceToken)
            }
            ContextCompat.startForegroundService(context, svcIntent)
        } else {
            bannerMsg = "Screen mirroring permission denied"
        }
    }

    fun startMirroringTo(rec: PairedHostRecord, addrs: List<String>) {
        pendingMirrorTarget = rec to addrs
        val mpm = context.getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        mediaProjectionLauncher.launch(mpm.createScreenCaptureIntent())
    }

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
                        mainHandler.post {
                            discoveredMap = discoveredMap + (hostId to DiscoveredHost(hostId, hostName, hostOs, ip, si.port))
                        }
                    }
                })
            }
            override fun onServiceLost(serviceInfo: NsdServiceInfo) {}
            override fun onDiscoveryStopped(serviceType: String?) {}
            override fun onStartDiscoveryFailed(serviceType: String?, errorCode: Int) {}
            override fun onStopDiscoveryFailed(serviceType: String?, errorCode: Int) {}
        }
        try { nsd.discoverServices("_eman._tcp.", NsdManager.PROTOCOL_DNS_SD, listener) } catch (_: Exception) {}
        onDispose { try { nsd.stopServiceDiscovery(listener) } catch (_: Exception) {} }
    }

    fun launchSession(rec: PairedHostRecord, addrs: List<String>) {
        val sess = EmanSession(
            record = rec,
            candidateAddrs = addrs,
            deviceId = store.getOrCreateDeviceId(),
            onConnected = { info ->
                mainHandler.post {
                    bannerMsg = null
                    reconnectingText = null
                    serverInfo = info
                    connected = true
                }
            },
            onReconnecting = { msg ->
                mainHandler.post {
                    modifierBar.releaseAll()
                    reconnectingText = msg
                }
            },
            onServerInfoUpdated = { info ->
                mainHandler.post {
                    serverInfo = info
                }
            },
            onClipboardFromPc = { text ->
                mainHandler.post {
                    modifierBar.recordRemoteClipboard(text)
                    val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                    cm.setPrimaryClip(ClipData.newPlainText("eman", text))
                    Toast.makeText(context, "Clipboard synced from PC", Toast.LENGTH_SHORT).show()
                }
            },
            onDisconnected = { reason ->
                mainHandler.post {
                    modifierBar.releaseAll()
                    reconnectingText = null
                    connected = false
                    sessionHolder.value = null
                    bannerMsg = reason
                }
            },
            onTelemetry = { fps, rtt, mbps ->
                mainHandler.post {
                    fpsText = "$fps fps"
                    rttText = "$rtt ms"
                    bitrateText = String.format("%.1f Mbps", mbps)
                }
            }
        )
        sessionHolder.value = sess
        sess.start()
    }

    fun startUsbPinPair(pin: String) {
        scope.launch {
            bannerMsg = "Pairing over USB Direct (TLS 1.3)..."
            val result = withContext(Dispatchers.IO) {
                pairUsbPinOnly(store, pin)
            }
            result.fold(
                onSuccess = { rec ->
                    pairedHosts = store.listHosts()
                    bannerMsg = null
                    launchSession(rec, listOf("127.0.0.1") + rec.addrs)
                },
                onFailure = { e -> bannerMsg = "USB Pairing failed: ${e.message}" }
            )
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
                    launchSession(rec, (if (usbReady) listOf("127.0.0.1") else emptyList()) + rec.addrs)
                },
                onFailure = { e -> bannerMsg = "Pairing failed: ${e.message}" }
            )
        }
    }

    val camPermLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { granted ->
        if (granted) showQrScanner = true else bannerMsg = "Camera permission required for QR scan"
    }

    Box(modifier = Modifier.fillMaxSize().background(BgDark)) {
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
                modifier = Modifier.fillMaxSize().padding(20.dp),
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
                        ) { Text("Manual Pair", color = Color.White, fontSize = 12.sp) }
                        Button(
                            onClick = {
                                if (ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) ==
                                    PackageManager.PERMISSION_GRANTED
                                ) showQrScanner = true else camPermLauncher.launch(Manifest.permission.CAMERA)
                            },
                            colors = ButtonDefaults.buttonColors(containerColor = ElectricBlue)
                        ) { Text("Scan QR", color = Color.White, fontSize = 12.sp) }
                    }
                }

                if (bannerMsg != null) {
                    Surface(
                        color = SurfaceCard,
                        shape = RoundedCornerShape(8.dp),
                        border = BorderStroke(1.dp, BorderSubtle),
                        modifier = Modifier.fillMaxWidth()
                    ) {
                        Text(bannerMsg!!, color = Color(0xFFFFD60A), fontSize = 13.sp, modifier = Modifier.padding(12.dp))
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
                                Text("USB Direct Ready • Ultra-Low Latency", color = Color.White, fontWeight = FontWeight.SemiBold, fontSize = 14.sp)
                                Text("127.0.0.1:7420 tunnel active", color = Color(0xFFB0D4FF), fontSize = 12.sp, fontFamily = FontFamily.Monospace)
                            }
                            val firstHost = pairedHosts.firstOrNull()
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                if (firstHost != null) {
                                    OutlinedButton(
                                        onClick = {
                                            startMirroringTo(firstHost, listOf("127.0.0.1") + firstHost.addrs)
                                        },
                                        border = BorderStroke(1.dp, ElectricBlue)
                                    ) { Text("Mirror Phone", color = Color.White, fontSize = 12.sp) }
                                }
                                Button(
                                    onClick = {
                                        if (firstHost != null) {
                                            launchSession(firstHost, listOf("127.0.0.1") + firstHost.addrs)
                                        } else {
                                            showUsbPairDialog = true
                                        }
                                    },
                                    colors = ButtonDefaults.buttonColors(containerColor = ElectricBlue)
                                ) { Text(if (firstHost != null) "Control PC" else "Pair USB", color = Color.White, fontSize = 12.sp) }
                            }
                        }
                    }
                }

                if (isMirroring) {
                    Surface(
                        color = SurfaceCard,
                        shape = RoundedCornerShape(10.dp),
                        border = BorderStroke(1.dp, ElectricBlue),
                        modifier = Modifier.fillMaxWidth()
                    ) {
                        Column(
                            modifier = Modifier.padding(14.dp),
                            verticalArrangement = Arrangement.spacedBy(10.dp)
                        ) {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Column(modifier = Modifier.weight(1f)) {
                                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                        Box(modifier = Modifier.size(8.dp).clip(CircleShape).background(ElectricBlue))
                                        Text("Mirroring to $mirrorHostName", color = Color.White, fontWeight = FontWeight.SemiBold, fontSize = 14.sp)
                                    }
                                    Text("$mirrorFps fps • $mirrorRttMs ms", color = Color(0xFFB0D4FF), fontSize = 12.sp, fontFamily = FontFamily.Monospace)
                                }
                                Button(
                                    onClick = {
                                        val stopIntent = Intent(context, MirrorForegroundService::class.java).apply {
                                            action = MirrorForegroundService.ACTION_STOP
                                        }
                                        context.startService(stopIntent)
                                    },
                                    colors = ButtonDefaults.buttonColors(containerColor = DisconnectRed)
                                ) { Text("Stop Mirroring", color = Color.White, fontSize = 12.sp) }
                            }
                            if (a11yReady) {
                                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    Box(modifier = Modifier.size(8.dp).clip(CircleShape).background(OnlineGreen))
                                    Text("Wireless Control Ready", color = OnlineGreen, fontSize = 12.sp, fontWeight = FontWeight.Medium)
                                }
                            } else {
                                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                    OutlinedButton(
                                        onClick = {
                                            context.startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS))
                                        },
                                        border = BorderStroke(1.dp, BorderSubtle)
                                    ) { Text("Enable Wireless Control", color = Color(0xFFE5E5E7), fontSize = 12.sp) }
                                    Text(
                                        "If blocked on Android 15, open App Info -> 3 dots -> Allow restricted settings",
                                        color = Color(0xFF8E8E93),
                                        fontSize = 10.sp
                                    )
                                }
                            }
                        }
                    }
                }

                Text("PAIRED DEVICES", color = Color(0xFF8E8E93), fontSize = 12.sp, fontFamily = FontFamily.Monospace)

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
                                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                            Box(modifier = Modifier.size(8.dp).clip(CircleShape).background(if (isOnline) OnlineGreen else Color(0xFF48484A)))
                                            Text(host.hostName, color = Color.White, fontWeight = FontWeight.SemiBold, fontSize = 15.sp)
                                            Text(host.hostOs.uppercase(), color = ElectricBlue, fontSize = 10.sp, fontFamily = FontFamily.Monospace)
                                        }
                                        val ipSummary = mdnsMatch?.ip ?: host.addrs.firstOrNull() ?: "127.0.0.1"
                                        Text("$ipSummary:${host.port}", color = Color(0xFF8E8E93), fontSize = 12.sp, fontFamily = FontFamily.Monospace)
                                    }
                                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                        TextButton(onClick = {
                                            store.removeHost(host.hostId)
                                            pairedHosts = store.listHosts()
                                        }) { Text("Unpair", color = DisconnectRed, fontSize = 11.sp) }
                                        OutlinedButton(
                                            onClick = {
                                                val ordered = buildList {
                                                    if (usbReady) add("127.0.0.1")
                                                    if (mdnsMatch != null) add(mdnsMatch.ip)
                                                    addAll(host.addrs)
                                                }.distinct()
                                                startMirroringTo(host, ordered)
                                            },
                                            border = BorderStroke(1.dp, BorderSubtle)
                                        ) { Text("Mirror Phone", color = Color.White, fontSize = 11.sp) }
                                        Button(
                                            onClick = {
                                                val ordered = buildList {
                                                    if (usbReady) add("127.0.0.1")
                                                    if (mdnsMatch != null) add(mdnsMatch.ip)
                                                    addAll(host.addrs)
                                                }.distinct()
                                                launchSession(host, ordered)
                                            },
                                            colors = ButtonDefaults.buttonColors(containerColor = ElectricBlue)
                                        ) { Text("Control PC", color = Color.White, fontSize = 11.sp) }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if (showUsbPairDialog) {
                UsbPinPairDialog(
                    onDismiss = { showUsbPairDialog = false },
                    onScanQr = {
                        showUsbPairDialog = false
                        if (ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) ==
                            PackageManager.PERMISSION_GRANTED
                        ) showQrScanner = true else camPermLauncher.launch(Manifest.permission.CAMERA)
                    },
                    onSubmitPin = { pin ->
                        showUsbPairDialog = false
                        startUsbPinPair(pin)
                    }
                )
            }

            if (showManualDialog) {
                ManualPairSafetyDialog(
                    onDismiss = { showManualDialog = false },
                    onPaired = { rec ->
                        showManualDialog = false
                        pairedHosts = store.listHosts()
                        bannerMsg = null
                        launchSession(rec, (if (usbReady) listOf("127.0.0.1") else emptyList()) + rec.addrs)
                    },
                    onError = { err ->
                        showManualDialog = false
                        bannerMsg = "Manual Pairing failed: $err"
                    },
                    store = store
                )
            }
        } else {
            val sess = sessionHolder.value
            val textureViewRef = remember { mutableStateOf<TextureView?>(null) }

            fun applyViewportTransform() {
                val tv = textureViewRef.value ?: return
                val params = viewportMapper.transformParams()
                val m = Matrix().apply {
                    setScale(params[0], params[0], params[3], params[4])
                    postTranslate(params[1], params[2])
                }
                tv.setTransform(m)
                zoomScaleState = viewportMapper.scale
            }

            AndroidView(
                factory = { ctx ->
                    TextureView(ctx).apply {
                        textureViewRef.value = this
                        surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                            override fun onSurfaceTextureAvailable(st: SurfaceTexture, width: Int, height: Int) {
                                viewportMapper.updateSizes(width.toFloat(), height.toFloat(), 1280f, 720f)
                                sess?.attachSurface(Surface(st))
                            }
                            override fun onSurfaceTextureSizeChanged(st: SurfaceTexture, width: Int, height: Int) {
                                viewportMapper.updateSizes(width.toFloat(), height.toFloat(), 1280f, 720f)
                                applyViewportTransform()
                            }
                            override fun onSurfaceTextureDestroyed(st: SurfaceTexture): Boolean {
                                sess?.detachSurface()
                                return true
                            }
                            override fun onSurfaceTextureUpdated(st: SurfaceTexture) {}
                        }
                        var directDownTime = 0L
                        var directMoved = false
                        var directLongPressed = false
                        var prevPinchSpan = 0f
                        setOnTouchListener { _, ev ->
                            if (trackpadMode) {
                                when (ev.actionMasked) {
                                    MotionEvent.ACTION_DOWN -> {
                                        trackpadEngine.onDown(ev.x, ev.y, ev.eventTime).forEach { act ->
                                            dispatchTrackpadAction(act, sess)
                                        }
                                    }
                                    MotionEvent.ACTION_POINTER_DOWN -> {
                                        if (ev.pointerCount >= 2) {
                                            trackpadEngine.onPointerDown(ev.getX(0), ev.getY(0), ev.getX(1), ev.getY(1))
                                        }
                                    }
                                    MotionEvent.ACTION_MOVE -> {
                                        val acts = if (ev.pointerCount >= 2) {
                                            trackpadEngine.onMove(ev.getX(0), ev.getY(0), ev.getX(1), ev.getY(1))
                                        } else {
                                            trackpadEngine.onMove(ev.x, ev.y)
                                        }
                                        acts.forEach { act ->
                                            if (act is TrackpadAction.PinchZoom) {
                                                viewportMapper.zoomBy(act.factor, act.focusX, act.focusY)
                                                applyViewportTransform()
                                            } else {
                                                dispatchTrackpadAction(act, sess)
                                            }
                                        }
                                    }
                                    MotionEvent.ACTION_UP -> {
                                        trackpadEngine.onUp(ev.eventTime).forEach { act ->
                                            dispatchTrackpadAction(act, sess)
                                        }
                                    }
                                }
                            } else {
                                // Direct Touch Mode
                                val (nx, ny) = viewportMapper.screenToNormalized(ev.x, ev.y)
                                when (ev.actionMasked) {
                                    MotionEvent.ACTION_DOWN -> {
                                        directDownTime = ev.eventTime
                                        directMoved = false
                                        directLongPressed = false
                                        sess?.sendMouse(EmanProto.MouseAction.DOWN, EmanProto.MouseButton.LEFT, nx, ny)
                                    }
                                    MotionEvent.ACTION_POINTER_DOWN -> {
                                        if (ev.pointerCount >= 2) {
                                            prevPinchSpan = kotlin.math.hypot(ev.getX(1) - ev.getX(0), ev.getY(1) - ev.getY(0)).coerceAtLeast(1f)
                                        }
                                    }
                                    MotionEvent.ACTION_MOVE -> {
                                        if (ev.pointerCount >= 2) {
                                            val span = kotlin.math.hypot(ev.getX(1) - ev.getX(0), ev.getY(1) - ev.getY(0)).coerceAtLeast(1f)
                                            val midX = (ev.getX(0) + ev.getX(1)) * 0.5f
                                            val midY = (ev.getY(0) + ev.getY(1)) * 0.5f
                                            viewportMapper.zoomBy(span / prevPinchSpan, midX, midY)
                                            prevPinchSpan = span
                                            applyViewportTransform()
                                        } else {
                                            directMoved = true
                                            if (!directLongPressed && (ev.eventTime - directDownTime) >= 450L) {
                                                directLongPressed = true
                                                sess?.sendMouse(EmanProto.MouseAction.UP, EmanProto.MouseButton.LEFT, nx, ny)
                                                sess?.sendMouse(EmanProto.MouseAction.DOWN, EmanProto.MouseButton.RIGHT, nx, ny)
                                                sess?.sendMouse(EmanProto.MouseAction.UP, EmanProto.MouseButton.RIGHT, nx, ny)
                                            } else {
                                                sess?.sendMouse(EmanProto.MouseAction.MOVE_ABS, EmanProto.MouseButton.NONE, nx, ny)
                                            }
                                        }
                                    }
                                    MotionEvent.ACTION_UP -> {
                                        if (!directLongPressed) {
                                            sess?.sendMouse(EmanProto.MouseAction.UP, EmanProto.MouseButton.LEFT, nx, ny)
                                        }
                                    }
                                }
                            }
                            true
                        }
                    }
                },
                modifier = Modifier.fillMaxSize()
            )

            // Floating Collapsible Pill HUD (draggable, 4s auto-dim)
            Surface(
                color = SurfaceCard.copy(alpha = if (hudExpanded) 0.94f else 0.55f),
                shape = RoundedCornerShape(20.dp),
                border = BorderStroke(1.dp, BorderSubtle),
                modifier = Modifier
                    .offset { IntOffset(hudOffsetX.roundToInt(), hudOffsetY.roundToInt()) }
                    .pointerInput(Unit) {
                        detectDragGestures { change, dragAmount ->
                            change.consume()
                            hudOffsetX += dragAmount.x
                            hudOffsetY += dragAmount.y
                            hudLastInteract = System.currentTimeMillis()
                        }
                    }
            ) {
                if (!hudExpanded) {
                    TextButton(
                        onClick = {
                            hudExpanded = true
                            hudLastInteract = System.currentTimeMillis()
                        },
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp)
                    ) {
                        Text("HUD • $fpsText", color = Color.White, fontSize = 11.sp, fontFamily = FontFamily.Monospace)
                    }
                } else {
                    Row(
                        modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp).horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Button(
                            onClick = {
                                trackpadMode = !trackpadMode
                                hudLastInteract = System.currentTimeMillis()
                            },
                            colors = ButtonDefaults.buttonColors(containerColor = if (trackpadMode) ElectricBlue else BorderSubtle),
                            contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp)
                        ) { Text(if (trackpadMode) "Trackpad" else "Touch", color = Color.White, fontSize = 11.sp) }

                        Button(
                            onClick = {
                                showKeyboardBar = !showKeyboardBar
                                hudLastInteract = System.currentTimeMillis()
                            },
                            colors = ButtonDefaults.buttonColors(containerColor = if (showKeyboardBar) ElectricBlue else BorderSubtle),
                            contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp)
                        ) { Text("Keys", color = Color.White, fontSize = 11.sp) }

                        val mons = serverInfo?.monitors ?: emptyList()
                        val curMon = serverInfo?.activeMonitorId ?: 0
                        Button(
                            onClick = {
                                val next = if (mons.isNotEmpty()) (curMon + 1) % mons.size else 0
                                sess?.sendSwitchMonitor(next)
                                hudLastInteract = System.currentTimeMillis()
                            },
                            colors = ButtonDefaults.buttonColors(containerColor = BorderSubtle),
                            contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp)
                        ) { Text("M${curMon + 1}", color = Color.White, fontSize = 11.sp, fontFamily = FontFamily.Monospace) }

                        Button(
                            onClick = {
                                viewportMapper.reset()
                                applyViewportTransform()
                                hudLastInteract = System.currentTimeMillis()
                            },
                            colors = ButtonDefaults.buttonColors(
                                containerColor = if (zoomScaleState > 1.05f) ElectricBlue else BorderSubtle
                            ),
                            contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp)
                        ) { Text("1x", color = Color.White, fontSize = 11.sp) }

                        Text(
                            text = "$fpsText • $rttText • $bitrateText",
                            color = Color(0xFFB0B0B0),
                            fontSize = 11.sp,
                            fontFamily = FontFamily.Monospace,
                            modifier = Modifier.padding(horizontal = 4.dp)
                        )

                        Button(
                            onClick = {
                                modifierBar.releaseAll().forEach { sess?.sendKeyEvent(it) }
                                sess?.close("Disconnected by user")
                            },
                            colors = ButtonDefaults.buttonColors(containerColor = DisconnectRed),
                            contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp)
                        ) { Text("Disconnect", color = Color.White, fontSize = 11.sp) }
                    }
                }
            }

            if (reconnectingText != null) {
                Surface(
                    color = SurfaceCard.copy(alpha = 0.92f),
                    shape = RoundedCornerShape(10.dp),
                    border = BorderStroke(1.dp, ElectricBlue),
                    modifier = Modifier.align(Alignment.Center)
                ) {
                    Text(
                        text = reconnectingText!!,
                        color = Color.White,
                        fontSize = 15.sp,
                        fontFamily = FontFamily.Monospace,
                        modifier = Modifier.padding(horizontal = 20.dp, vertical = 12.dp)
                    )
                }
            }

            if (showKeyboardBar) {
                Surface(
                    color = SurfaceCard,
                    border = BorderStroke(1.dp, BorderSubtle),
                    modifier = Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(8.dp),
                    shape = RoundedCornerShape(10.dp)
                ) {
                    Column(modifier = Modifier.padding(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        // Sticky Modifier + One-Tap Action Strip
                        Row(
                            modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            val modItems = listOf(
                                ModifierKey.CTRL to "Ctrl",
                                ModifierKey.ALT to "Alt",
                                ModifierKey.META to modifierBar.metaLabel(),
                                ModifierKey.SHIFT to "Shift"
                            )
                            val _tick = modUiTick
                            modItems.forEach { (mk, label) ->
                                val st = modifierBar.stateOf(mk)
                                Button(
                                    onClick = {
                                        modifierBar.tapModifier(mk).forEach { sess?.sendKeyEvent(it) }
                                        modUiTick++
                                    },
                                    colors = ButtonDefaults.buttonColors(
                                        containerColor = if (st != StickyState.OFF) ElectricBlue else BorderSubtle
                                    ),
                                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp)
                                ) {
                                    Text(if (st == StickyState.LOCKED) "$label*" else label, color = Color.White, fontSize = 11.sp)
                                }
                            }
                            val quickKeys = listOf(
                                "Esc" to 0x29, "Tab" to 0x2B, "←" to 0x50, "↑" to 0x52,
                                "↓" to 0x51, "→" to 0x4F, "Del" to 0x4C, "Home" to 0x4A, "End" to 0x4D
                            )
                            quickKeys.forEach { (lbl, hid) ->
                                OutlinedButton(
                                    onClick = {
                                        modifierBar.tapKey(hid).forEach { sess?.sendKeyEvent(it) }
                                        modUiTick++
                                    },
                                    border = BorderStroke(1.dp, BorderSubtle),
                                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp)
                                ) { Text(lbl, color = Color.White, fontSize = 11.sp) }
                            }
                            OutlinedButton(
                                onClick = {
                                    val metaKey = if ((serverInfo?.hostOs ?: "windows") == "macos") ModifierKey.META else ModifierKey.CTRL
                                    modifierBar.tapModifier(metaKey).forEach { sess?.sendKeyEvent(it) }
                                    modifierBar.tapKey(0x06).forEach { sess?.sendKeyEvent(it) } // C
                                    modUiTick++
                                },
                                border = BorderStroke(1.dp, BorderSubtle),
                                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp)
                            ) { Text("Copy", color = Color.White, fontSize = 11.sp) }
                            OutlinedButton(
                                onClick = {
                                    val metaKey = if ((serverInfo?.hostOs ?: "windows") == "macos") ModifierKey.META else ModifierKey.CTRL
                                    modifierBar.tapModifier(metaKey).forEach { sess?.sendKeyEvent(it) }
                                    modifierBar.tapKey(0x19).forEach { sess?.sendKeyEvent(it) } // V
                                    modUiTick++
                                },
                                border = BorderStroke(1.dp, BorderSubtle),
                                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp)
                            ) { Text("Paste", color = Color.White, fontSize = 11.sp) }
                            OutlinedButton(
                                onClick = {
                                    val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                                    val txt = cm.primaryClip?.getItemAt(0)?.coerceToText(context)?.toString()
                                    if (!txt.isNullOrEmpty()) sess?.sendClipboard(txt)
                                },
                                border = BorderStroke(1.dp, ElectricBlue),
                                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp)
                            ) { Text("Send Clipboard", color = ElectricBlue, fontSize = 11.sp) }
                        }

                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                            OutlinedTextField(
                                value = textInput,
                                onValueChange = { newVal ->
                                    if (newVal.length > textInput.length) {
                                        sess?.sendText(newVal.substring(textInput.length))
                                    } else if (newVal.length < textInput.length) {
                                        modifierBar.tapKey(0x2A).forEach { sess?.sendKeyEvent(it) }
                                    }
                                    textInput = newVal
                                },
                                placeholder = { Text("Type text...", color = Color.Gray) },
                                singleLine = true,
                                modifier = Modifier.weight(1f)
                            )
                            Button(
                                onClick = { modifierBar.tapKey(0x28).forEach { sess?.sendKeyEvent(it) } },
                                colors = ButtonDefaults.buttonColors(containerColor = ElectricBlue)
                            ) { Text("Enter", color = Color.White) }
                        }
                    }
                }
            }
        }
    }
}

private fun dispatchTrackpadAction(act: TrackpadAction, sess: EmanSession?) {
    when (act) {
        is TrackpadAction.MoveRel -> sess?.sendMouse(EmanProto.MouseAction.MOVE_REL, EmanProto.MouseButton.NONE, act.dx, act.dy)
        is TrackpadAction.Click -> {
            sess?.sendMouse(EmanProto.MouseAction.DOWN, act.button, 0f, 0f)
            sess?.sendMouse(EmanProto.MouseAction.UP, act.button, 0f, 0f)
        }
        is TrackpadAction.MouseDown -> sess?.sendMouse(EmanProto.MouseAction.DOWN, act.button, 0f, 0f)
        is TrackpadAction.MouseUp -> sess?.sendMouse(EmanProto.MouseAction.UP, act.button, 0f, 0f)
        is TrackpadAction.Scroll -> sess?.sendScroll(act.scrollX, act.scrollY)
        is TrackpadAction.PinchZoom -> {}
    }
}

@Composable
fun UsbPinPairDialog(
    onDismiss: () -> Unit,
    onScanQr: () -> Unit,
    onSubmitPin: (String) -> Unit
) {
    var pin by remember { mutableStateOf("") }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = SurfaceCard,
        title = { Text("Pair via USB Direct", color = Color.White) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(
                    "Enter the 6-digit PIN shown on your PC screen. Your PC's TLS 1.3 fingerprint is pinned automatically over the USB cable.",
                    color = Color(0xFFB0B0B0),
                    fontSize = 13.sp
                )
                OutlinedTextField(
                    value = pin,
                    onValueChange = { if (it.length <= 6 && it.all { c -> c.isDigit() }) pin = it },
                    label = { Text("6-Digit PIN") },
                    singleLine = true,
                    keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(
                        keyboardType = androidx.compose.ui.text.input.KeyboardType.Number
                    )
                )
                TextButton(onClick = onScanQr) {
                    Text("Or Scan QR", color = ElectricBlue)
                }
            }
        },
        confirmButton = {
            Button(
                enabled = pin.length == 6,
                onClick = { onSubmitPin(pin) },
                colors = ButtonDefaults.buttonColors(containerColor = ElectricBlue)
            ) { Text("Pair & Connect", color = Color.White) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel", color = Color.Gray) } }
    )
}

@Composable
fun ManualPairSafetyDialog(
    store: PairedHostStore,
    onDismiss: () -> Unit,
    onPaired: (PairedHostRecord) -> Unit,
    onError: (String) -> Unit
) {
    val scope = rememberCoroutineScope()
    var ip by remember { mutableStateOf("") }
    var port by remember { mutableStateOf("7420") }
    var pin by remember { mutableStateOf("") }
    var pendingSock by remember { mutableStateOf<Pair<SSLSocket, String>?>(null) }
    var busy by remember { mutableStateOf(false) }

    AlertDialog(
        onDismissRequest = {
            try { pendingSock?.first?.close() } catch (_: Exception) {}
            onDismiss()
        },
        containerColor = SurfaceCard,
        title = { Text("Manual Pair (Wi-Fi / Tailscale)", color = Color.White) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                val p = pendingSock
                if (p == null) {
                    OutlinedTextField(value = ip, onValueChange = { ip = it }, label = { Text("Host IP (LAN or Tailscale 100.x)") }, singleLine = true)
                    OutlinedTextField(value = port, onValueChange = { port = it }, label = { Text("Port") }, singleLine = true)
                    OutlinedTextField(
                        value = pin,
                        onValueChange = { if (it.length <= 6 && it.all { c -> c.isDigit() }) pin = it },
                        label = { Text("6-Digit PIN") },
                        singleLine = true,
                        keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(
                            keyboardType = androidx.compose.ui.text.input.KeyboardType.Number
                        )
                    )
                } else {
                    val code = EmanProto.safetyCode(p.second)
                    Text("Confirm Safety Code matches your PC screen:", color = Color(0xFFB0B0B0), fontSize = 13.sp)
                    Text(code, color = OnlineGreen, fontSize = 26.sp, fontWeight = FontWeight.Bold, fontFamily = FontFamily.Monospace)
                }
            }
        },
        confirmButton = {
            val p = pendingSock
            if (p == null) {
                Button(
                    enabled = !busy && ip.isNotBlank() && pin.length == 6,
                    onClick = {
                        busy = true
                        scope.launch {
                            val res = withContext(Dispatchers.IO) {
                                runCatching { TlsPinning.connectForPairing(ip.trim(), port.toIntOrNull() ?: 7420, 3000) }
                            }
                            busy = false
                            res.fold(
                                onSuccess = { pendingSock = it },
                                onFailure = { onError(it.message ?: "TLS connect failed") }
                            )
                        }
                    },
                    colors = ButtonDefaults.buttonColors(containerColor = ElectricBlue)
                ) { Text(if (busy) "Connecting..." else "Next", color = Color.White) }
            } else {
                Button(
                    enabled = !busy,
                    onClick = {
                        busy = true
                        scope.launch {
                            val res = withContext(Dispatchers.IO) {
                                completePairOnSocket(store, p.first, p.second, listOf(ip.trim()), port.toIntOrNull() ?: 7420, pin)
                            }
                            busy = false
                            res.fold(
                                onSuccess = { onPaired(it) },
                                onFailure = { onError(it.message ?: "Pairing rejected") }
                            )
                        }
                    },
                    colors = ButtonDefaults.buttonColors(containerColor = OnlineGreen)
                ) { Text("Confirm & Pair", color = Color.Black) }
            }
        },
        dismissButton = {
            TextButton(onClick = {
                try { pendingSock?.first?.close() } catch (_: Exception) {}
                onDismiss()
            }) { Text("Cancel", color = Color.Gray) }
        }
    )
}

@Composable
fun QrScannerOverlay(onScanned: (String) -> Unit, onCancel: () -> Unit) {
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
                            val src = PlanarYUVLuminanceSource(bytes, img.width, img.height, 0, 0, img.width, img.height, false)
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
        ) { Text("Cancel Scan", color = Color.White) }
    }
}

private fun pairUsbPinOnly(store: PairedHostStore, pin: String): Result<PairedHostRecord> {
    return runCatching {
        val (sock, capturedSha) = TlsPinning.connectForPairing("127.0.0.1", EmanProto.DEFAULT_PORT, 3000)
        completePairOnSocket(store, sock, capturedSha, emptyList(), EmanProto.DEFAULT_PORT, pin).getOrThrow()
    }
}

private fun completePairOnSocket(
    store: PairedHostStore,
    sock: SSLSocket,
    certSha256: String,
    addrs: List<String>,
    port: Int,
    pin: String
): Result<PairedHostRecord> {
    return runCatching {
        sock.use { s ->
            val out = BufferedOutputStream(s.outputStream)
            val inp = BufferedInputStream(s.inputStream)
            val devId = store.getOrCreateDeviceId()
            EmanProto.writePacket(out, EmanProto.Packet.PairRequest(pin, devId, Build.MODEL ?: "Android"))
            val resp = EmanProto.readPacket(inp) as? EmanProto.Packet.PairResponse ?: error("Unexpected response")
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
            rec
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
                EmanProto.writePacket(out, EmanProto.Packet.PairRequest(pin, devId, Build.MODEL ?: "Android"))
                val resp = EmanProto.readPacket(inp) as? EmanProto.Packet.PairResponse ?: error("Unexpected response")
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
    private val onReconnecting: (String) -> Unit,
    private val onServerInfoUpdated: (EmanProto.Packet.ServerInfo) -> Unit,
    private val onClipboardFromPc: (String) -> Unit,
    private val onDisconnected: (String) -> Unit,
    private val onTelemetry: (Int, Long, Double) -> Unit
) {
    private val running = AtomicBoolean(true)
    private val userClosed = AtomicBoolean(false)
    private val policy = ReconnectPolicy()
    private val sendQueue = LinkedBlockingQueue<EmanProto.Packet>()
    private var socket: SSLSocket? = null
    private var codec: MediaCodec? = null
    private var surface: Surface? = null

    fun start() {
        thread(name = "eman-tls-net") {
            while (running.get() && !userClosed.get()) {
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
                    if (!authResp.ok) throw IllegalStateException(authResp.error ?: "Auth rejected")

                    EmanProto.writePacket(out, EmanProto.Packet.Hello(Build.MODEL ?: "Android", 1280, 720, 60))
                    val info = EmanProto.readPacket(inp) as? EmanProto.Packet.ServerInfo
                        ?: throw IllegalStateException("Expected ServerInfo")
                    policy.onReconnected()
                    onConnected(info)
                    sendQueue.offer(EmanProto.Packet.RequestKeyframe)

                    val txRunning = AtomicBoolean(true)
                    val txThread = thread(name = "eman-tx") {
                        var lastPingMs = 0L
                        while (running.get() && txRunning.get()) {
                            try {
                                val now = System.currentTimeMillis()
                                if (now - lastPingMs >= 1000L) {
                                    lastPingMs = now
                                    sendQueue.offer(EmanProto.Packet.Ping(System.nanoTime() / 1000L))
                                }
                                val pkt = sendQueue.poll(100, java.util.concurrent.TimeUnit.MILLISECONDS)
                                if (pkt != null) EmanProto.writePacket(out, pkt)
                            } catch (_: Exception) {
                                break
                            }
                        }
                    }

                    var frameCount = 0
                    var bytesCount = 0L
                    var lastRttMs = 0L
                    var lastStatTime = System.currentTimeMillis()

                    while (running.get() && !userClosed.get()) {
                        when (val pkt = EmanProto.readPacket(inp)) {
                            is EmanProto.Packet.VideoFrame -> {
                                frameCount++
                                bytesCount += pkt.nalData.size
                                decodeVideoFrame(pkt)
                            }
                            is EmanProto.Packet.ServerInfo -> onServerInfoUpdated(pkt)
                            is EmanProto.Packet.ClipboardSync -> onClipboardFromPc(pkt.text)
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
                    txRunning.set(false)
                    txThread.join(300)
                } catch (e: Exception) {
                    if (userClosed.get() || !running.get()) break
                    try { socket?.close() } catch (_: Exception) {}
                    val cause = ReconnectPolicy.classifyError(e.message)
                    when (val dec = policy.onDisconnected(cause)) {
                        is ReconnectDecision.Retry -> {
                            onReconnecting("Reconnecting (${dec.attempt}/${dec.maxAttempts})...")
                            Thread.sleep(dec.delayMs)
                        }
                        is ReconnectDecision.ReturnHome -> {
                            forceTeardown(dec.banner)
                            break
                        }
                    }
                }
            }
        }
    }

    @Synchronized
    fun attachSurface(s: Surface) {
        surface = s
        try {
            val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, 1280, 720).apply {
                if (Build.VERSION.SDK_INT >= 30) setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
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
        try { codec?.stop(); codec?.release() } catch (_: Exception) {}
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

    fun sendScroll(scrollX: Short, scrollY: Short) {
        sendQueue.offer(EmanProto.Packet.MouseEvent(EmanProto.MouseAction.SCROLL, EmanProto.MouseButton.NONE, 0f, 0f, scrollX, scrollY))
    }

    fun sendKeyEvent(ev: EmanProto.Packet.KeyEvent) {
        sendQueue.offer(ev)
    }

    fun sendText(text: String) {
        sendQueue.offer(EmanProto.Packet.TextEvent(text))
    }

    fun sendSwitchMonitor(monitorId: Int) {
        sendQueue.offer(EmanProto.Packet.SwitchMonitor(monitorId))
    }

    fun sendClipboard(text: String) {
        if (text.toByteArray(Charsets.UTF_8).size <= EmanProto.MAX_CLIPBOARD_LEN) {
            sendQueue.offer(EmanProto.Packet.ClipboardSync(text))
        }
    }

    fun close(reason: String) {
        userClosed.set(true)
        forceTeardown(reason)
    }

    private fun forceTeardown(reason: String) {
        if (running.getAndSet(false)) {
            try { socket?.close() } catch (_: Exception) {}
            detachSurface()
            onDisconnected(reason)
        }
    }
}
