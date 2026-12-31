package com.eman.client.ui

import android.content.Intent
import android.provider.Settings
import android.view.HapticFeedbackConstants
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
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
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.eman.client.DiscoveredHost
import com.eman.client.completePairOnSocket
import com.eman.client.net.TlsPinning
import com.eman.client.proto.EmanProto
import com.eman.client.store.PairedHostRecord
import com.eman.client.store.PairedHostStore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import javax.net.ssl.SSLSocket

@Composable
fun EmanHomeScreen(
    pairedHosts: List<PairedHostRecord>,
    discoveredMap: Map<String, DiscoveredHost>,
    usbReady: Boolean,
    isMirroring: Boolean,
    mirrorHostName: String,
    mirrorFps: Int,
    mirrorRttMs: Long,
    a11yReady: Boolean,
    bannerMsg: String?,
    sheetOpen: Boolean,
    onDismissBanner: () -> Unit,
    onUsbConnectOrPair: () -> Unit,
    onStopMirroring: () -> Unit,
    onControlHost: (PairedHostRecord, List<String>) -> Unit,
    onMirrorHost: (PairedHostRecord, List<String>) -> Unit,
    onUnpairHost: (PairedHostRecord) -> Unit,
    onScanQr: () -> Unit,
    onManualPair: () -> Unit
) {
    val context = LocalContext.current
    val bgScale by androidx.compose.animation.core.animateFloatAsState(
        targetValue = if (sheetOpen) 0.96f else 1.0f,
        animationSpec = FluidMotion.defaultSpring(),
        label = "homeBgScale"
    )

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(EmanTokens.Canvas)
            .graphicsLayer {
                scaleX = bgScale
                scaleY = bgScale
            }
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .statusBarsPadding()
                .padding(horizontal = EmanTokens.OuterMargin)
                .padding(top = 12.dp, bottom = 92.dp),
            verticalArrangement = Arrangement.spacedBy(EmanTokens.CardGap)
        ) {
            // 1. Top Header Bar
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Text("eman", style = EmanType.ScreenTitle)
                    Surface(
                        color = EmanTokens.Control,
                        shape = RoundedCornerShape(999.dp),
                        border = BorderStroke(1.dp, EmanTokens.Hairline)
                    ) {
                        Text(
                            "v2.0",
                            color = EmanTokens.TextSecondary,
                            fontSize = 11.sp,
                            fontWeight = FontWeight.Medium,
                            modifier = Modifier.padding(horizontal = 8.dp, vertical = 3.dp)
                        )
                    }
                }
                Surface(
                    color = EmanTokens.Control,
                    shape = CircleShape,
                    border = BorderStroke(1.dp, EmanTokens.Hairline),
                    modifier = Modifier
                        .size(38.dp)
                        .fluidPress(hapticOnPress = true)
                        .clickable { onManualPair() }
                ) {
                    Box(contentAlignment = Alignment.Center) {
                        Text("+", color = EmanTokens.TextPrimary, fontSize = 18.sp, fontWeight = FontWeight.Medium)
                    }
                }
            }

            if (bannerMsg != null) {
                Surface(
                    color = EmanTokens.Card,
                    shape = RoundedCornerShape(14.dp),
                    border = BorderStroke(1.dp, EmanTokens.HairlineControl),
                    modifier = Modifier
                        .fillMaxWidth()
                        .clickable { onDismissBanner() }
                ) {
                    Text(
                        text = bannerMsg,
                        color = Color(0xFFFFD60A),
                        fontSize = 13.sp,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(horizontal = 14.dp, vertical = 10.dp)
                    )
                }
            }

            // 2. USB Direct Quick-Connect Banner Card
            if (usbReady) {
                val firstHost = pairedHosts.firstOrNull()
                Surface(
                    color = EmanTokens.UsbCardBg,
                    shape = RoundedCornerShape(EmanTokens.CardRadius),
                    border = BorderStroke(1.dp, EmanTokens.BlueBorder),
                    modifier = Modifier.fillMaxWidth()
                ) {
                    Row(
                        modifier = Modifier.padding(16.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Row(
                            modifier = Modifier.weight(1f),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(12.dp)
                        ) {
                            Surface(
                                color = EmanTokens.BlueSoft,
                                shape = RoundedCornerShape(10.dp),
                                modifier = Modifier.size(38.dp)
                            ) {
                                Box(contentAlignment = Alignment.Center) {
                                    Text("USB", color = EmanTokens.Blue, fontSize = 11.sp, fontWeight = FontWeight.Bold, fontFamily = FontFamily.Monospace)
                                }
                            }
                            Column {
                                Text("USB Direct Ready", style = EmanType.PrimaryLabel)
                                Text(
                                    text = if (firstHost != null) "Ultra-low latency • ${firstHost.hostName}" else "127.0.0.1:7420 tunnel active",
                                    color = EmanTokens.TextSecondary,
                                    fontSize = 12.sp,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis
                                )
                            }
                        }
                        Spacer(Modifier.width(8.dp))
                        val usbBtnSrc = remember { MutableInteractionSource() }
                        Button(
                            onClick = onUsbConnectOrPair,
                            interactionSource = usbBtnSrc,
                            colors = ButtonDefaults.buttonColors(containerColor = EmanTokens.Blue),
                            shape = RoundedCornerShape(999.dp),
                            contentPadding = PaddingValues(horizontal = 16.dp, vertical = 10.dp),
                            modifier = Modifier.fluidPress(usbBtnSrc, hapticOnPress = true)
                        ) {
                            Text(
                                if (firstHost != null) "Connect" else "Pair USB",
                                color = EmanTokens.TextPrimary,
                                fontSize = 14.sp,
                                fontWeight = FontWeight.SemiBold,
                                maxLines = 1
                            )
                        }
                    }
                }
            }

            // 3. Active Mirroring Status Card
            AnimatedVisibility(
                visible = isMirroring,
                enter = fadeIn() + slideInVertically { -it / 4 },
                exit = fadeOut() + slideOutVertically { -it / 4 }
            ) {
                Surface(
                    color = EmanTokens.Card,
                    shape = RoundedCornerShape(EmanTokens.CardRadius),
                    border = BorderStroke(1.dp, EmanTokens.GreenBorder),
                    modifier = Modifier.fillMaxWidth()
                ) {
                    Column(
                        modifier = Modifier.padding(16.dp),
                        verticalArrangement = Arrangement.spacedBy(12.dp)
                    ) {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Row(
                                modifier = Modifier.weight(1f),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(8.dp)
                            ) {
                                Box(Modifier.size(8.dp).clip(CircleShape).background(EmanTokens.Green))
                                Text(
                                    "Mirroring to $mirrorHostName",
                                    style = EmanType.PrimaryLabel,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis
                                )
                            }
                            Surface(
                                color = EmanTokens.Control,
                                shape = RoundedCornerShape(999.dp),
                                border = BorderStroke(1.dp, EmanTokens.Hairline)
                            ) {
                                Text(
                                    "$mirrorFps FPS • $mirrorRttMs ms",
                                    style = EmanType.Telemetry,
                                    modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp)
                                )
                            }
                        }

                        Surface(
                            color = EmanTokens.ControlInner,
                            shape = RoundedCornerShape(12.dp),
                            border = BorderStroke(1.dp, EmanTokens.Hairline),
                            modifier = Modifier
                                .fillMaxWidth()
                                .clickable {
                                    context.startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS))
                                }
                        ) {
                            Column(modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp)) {
                                Row(
                                    modifier = Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    verticalAlignment = Alignment.CenterVertically
                                ) {
                                    Row(
                                        verticalAlignment = Alignment.CenterVertically,
                                        horizontalArrangement = Arrangement.spacedBy(8.dp)
                                    ) {
                                        Box(
                                            Modifier
                                                .size(8.dp)
                                                .clip(CircleShape)
                                                .background(if (a11yReady) EmanTokens.Green else EmanTokens.TextSecondary)
                                        )
                                        Text(
                                            if (a11yReady) "Wireless Control Ready" else "Enable Wireless Control",
                                            color = if (a11yReady) EmanTokens.Green else EmanTokens.TextPrimary,
                                            fontSize = 13.sp,
                                            fontWeight = FontWeight.Medium
                                        )
                                    }
                                    Text(">", color = EmanTokens.TextSecondary, fontSize = 13.sp)
                                }
                                if (!a11yReady) {
                                    Spacer(Modifier.height(4.dp))
                                    Text(
                                        "If blocked on Android 15, open App Info -> 3 dots -> Allow restricted settings",
                                        color = EmanTokens.TextSecondary,
                                        fontSize = 11.sp
                                    )
                                }
                            }
                        }

                        val stopSrc = remember { MutableInteractionSource() }
                        Button(
                            onClick = onStopMirroring,
                            interactionSource = stopSrc,
                            colors = ButtonDefaults.buttonColors(containerColor = EmanTokens.RedSoft),
                            shape = RoundedCornerShape(999.dp),
                            modifier = Modifier
                                .fillMaxWidth()
                                .height(44.dp)
                                .fluidPress(stopSrc, hapticOnPress = true)
                        ) {
                            Text("Stop Mirroring", color = EmanTokens.Red, fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
                        }
                    }
                }
            }

            // 4. Section Overline
            Text("PAIRED DEVICES", style = EmanType.SectionOverline)

            // 5. Paired Device Cards
            if (pairedHosts.isEmpty()) {
                Surface(
                    color = EmanTokens.Card,
                    shape = RoundedCornerShape(EmanTokens.CardRadius),
                    border = BorderStroke(1.dp, EmanTokens.Hairline),
                    modifier = Modifier.fillMaxWidth()
                ) {
                    Text(
                        text = "No paired PCs yet. On your PC tray icon click 'Pair New Device (QR + PIN)...' and tap Scan QR.",
                        style = EmanType.Body,
                        modifier = Modifier.padding(18.dp)
                    )
                }
            } else {
                LazyColumn(
                    verticalArrangement = Arrangement.spacedBy(EmanTokens.CardGap),
                    modifier = Modifier.weight(1f)
                ) {
                    items(pairedHosts, key = { it.hostId }) { host ->
                        val mdnsMatch = discoveredMap[host.hostId]
                        val isOnline = mdnsMatch != null || usbReady
                        val orderedAddrs = buildList {
                            if (usbReady) add("127.0.0.1")
                            if (mdnsMatch != null) add(mdnsMatch.ip)
                            addAll(host.addrs)
                        }.distinct()
                        val isMac = host.hostOs.equals("macos", ignoreCase = true)
                        val ipSummary = mdnsMatch?.ip ?: host.addrs.firstOrNull() ?: "127.0.0.1"

                        Surface(
                            color = EmanTokens.Card,
                            shape = RoundedCornerShape(EmanTokens.CardRadius),
                            border = BorderStroke(1.dp, EmanTokens.Hairline),
                            modifier = Modifier.fillMaxWidth()
                        ) {
                            Column(
                                modifier = Modifier.padding(16.dp),
                                verticalArrangement = Arrangement.spacedBy(14.dp)
                            ) {
                                Row(
                                    modifier = Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    verticalAlignment = Alignment.CenterVertically
                                ) {
                                    Row(
                                        modifier = Modifier.weight(1f),
                                        verticalAlignment = Alignment.CenterVertically,
                                        horizontalArrangement = Arrangement.spacedBy(12.dp)
                                    ) {
                                        Surface(
                                            color = EmanTokens.Control,
                                            shape = RoundedCornerShape(10.dp),
                                            border = BorderStroke(1.dp, EmanTokens.Hairline),
                                            modifier = Modifier.size(38.dp)
                                        ) {
                                            Box(contentAlignment = Alignment.Center) {
                                                Text(
                                                    if (isMac) "MAC" else "PC",
                                                    color = EmanTokens.TextPrimary,
                                                    fontSize = 11.sp,
                                                    fontWeight = FontWeight.Bold,
                                                    fontFamily = FontFamily.Monospace
                                                )
                                            }
                                        }
                                        Column {
                                            Text(
                                                host.hostName,
                                                style = EmanType.SheetTitle,
                                                maxLines = 1,
                                                overflow = TextOverflow.Ellipsis
                                            )
                                            Row(
                                                verticalAlignment = Alignment.CenterVertically,
                                                horizontalArrangement = Arrangement.spacedBy(6.dp)
                                            ) {
                                                Box(
                                                    Modifier
                                                        .size(7.dp)
                                                        .clip(CircleShape)
                                                        .background(if (isOnline) EmanTokens.Green else EmanTokens.TextMuted)
                                                )
                                                Text(
                                                    text = if (usbReady) "USB Ready • $ipSummary" else if (isOnline) "Online • $ipSummary" else "Saved • $ipSummary",
                                                    color = EmanTokens.TextSecondary,
                                                    fontSize = 12.sp,
                                                    maxLines = 1,
                                                    overflow = TextOverflow.Ellipsis
                                                )
                                            }
                                        }
                                    }
                                    TextButton(
                                        onClick = { onUnpairHost(host) },
                                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp)
                                    ) {
                                        Text("Unpair", color = EmanTokens.Red, fontSize = 12.sp, fontWeight = FontWeight.Medium)
                                    }
                                }

                                Row(
                                    modifier = Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.spacedBy(10.dp)
                                ) {
                                    val ctrlSrc = remember { MutableInteractionSource() }
                                    Button(
                                        onClick = { onControlHost(host, orderedAddrs) },
                                        interactionSource = ctrlSrc,
                                        colors = ButtonDefaults.buttonColors(containerColor = EmanTokens.Blue),
                                        shape = RoundedCornerShape(999.dp),
                                        modifier = Modifier
                                            .weight(1f)
                                            .height(46.dp)
                                            .fluidPress(ctrlSrc, hapticOnPress = true)
                                    ) {
                                        Text(
                                            if (isMac) "Control Mac" else "Control PC",
                                            color = EmanTokens.TextPrimary,
                                            fontSize = 14.sp,
                                            fontWeight = FontWeight.SemiBold,
                                            maxLines = 1
                                        )
                                    }

                                    val mirSrc = remember { MutableInteractionSource() }
                                    OutlinedButton(
                                        onClick = { onMirrorHost(host, orderedAddrs) },
                                        interactionSource = mirSrc,
                                        border = BorderStroke(1.dp, EmanTokens.HairlineControl),
                                        colors = ButtonDefaults.outlinedButtonColors(containerColor = EmanTokens.Control),
                                        shape = RoundedCornerShape(999.dp),
                                        modifier = Modifier
                                            .weight(1f)
                                            .height(46.dp)
                                            .fluidPress(mirSrc, hapticOnPress = true)
                                    ) {
                                        Text(
                                            "Mirror Phone",
                                            color = EmanTokens.TextPrimary,
                                            fontSize = 14.sp,
                                            fontWeight = FontWeight.SemiBold,
                                            maxLines = 1
                                        )
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // 7. Floating Translucent Bottom Dock
        Surface(
            color = EmanTokens.GlassPill,
            shape = RoundedCornerShape(24.dp),
            border = BorderStroke(1.dp, EmanTokens.GlassSpecular),
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .navigationBarsPadding()
                .padding(horizontal = EmanTokens.OuterMargin, vertical = 12.dp)
                .fillMaxWidth()
        ) {
            Row(
                modifier = Modifier.padding(10.dp),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                val qrSrc = remember { MutableInteractionSource() }
                Button(
                    onClick = onScanQr,
                    interactionSource = qrSrc,
                    colors = ButtonDefaults.buttonColors(containerColor = EmanTokens.Blue),
                    shape = RoundedCornerShape(16.dp),
                    modifier = Modifier
                        .weight(1.4f)
                        .height(46.dp)
                        .fluidPress(qrSrc, hapticOnPress = true)
                ) {
                    Text("Scan QR to Pair", color = EmanTokens.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, maxLines = 1)
                }

                val manSrc = remember { MutableInteractionSource() }
                OutlinedButton(
                    onClick = onManualPair,
                    interactionSource = manSrc,
                    border = BorderStroke(1.dp, EmanTokens.HairlineControl),
                    colors = ButtonDefaults.outlinedButtonColors(containerColor = EmanTokens.Control),
                    shape = RoundedCornerShape(16.dp),
                    modifier = Modifier
                        .weight(1f)
                        .height(46.dp)
                        .fluidPress(manSrc, hapticOnPress = true)
                ) {
                    Text("Manual IP", color = EmanTokens.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.Medium, maxLines = 1)
                }
            }
        }
    }
}

@Composable
fun UsbPinPairSheet(
    onDismiss: () -> Unit,
    onScanQr: () -> Unit,
    onSubmitPin: (String) -> Unit
) {
    val view = LocalView.current
    var pin by remember { mutableStateOf("") }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(EmanTokens.Scrim)
            .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) { onDismiss() },
        contentAlignment = Alignment.BottomCenter
    ) {
        Surface(
            color = EmanTokens.GlassHeavy,
            shape = RoundedCornerShape(topStart = EmanTokens.SheetRadius, topEnd = EmanTokens.SheetRadius),
            border = BorderStroke(1.dp, EmanTokens.GlassSpecular),
            modifier = Modifier
                .fillMaxWidth()
                .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) {}
        ) {
            Column(
                modifier = Modifier
                    .navigationBarsPadding()
                    .padding(horizontal = 20.dp, vertical = 14.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(14.dp)
            ) {
                Box(Modifier.size(36.dp, 4.dp).clip(RoundedCornerShape(999.dp)).background(EmanTokens.Grabber))

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.Top
                ) {
                    Row(
                        modifier = Modifier.weight(1f),
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Surface(color = EmanTokens.BlueSoft, shape = RoundedCornerShape(10.dp), modifier = Modifier.size(38.dp)) {
                            Box(contentAlignment = Alignment.Center) {
                                Text("USB", color = EmanTokens.Blue, fontSize = 11.sp, fontWeight = FontWeight.Bold, fontFamily = FontFamily.Monospace)
                            }
                        }
                        Column {
                            Text("Pair via USB Direct", style = EmanType.SheetTitle)
                            Text(
                                "Enter the 6-digit PIN shown on your PC. TLS fingerprint locks automatically.",
                                color = EmanTokens.TextSecondary,
                                fontSize = 12.sp
                            )
                        }
                    }
                    Surface(
                        color = EmanTokens.Control,
                        shape = CircleShape,
                        modifier = Modifier.size(32.dp).clickable { onDismiss() }
                    ) {
                        Box(contentAlignment = Alignment.Center) { Text("X", color = EmanTokens.TextPrimary, fontSize = 13.sp) }
                    }
                }

                // Segmented 6-Digit PIN Boxes
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally)
                ) {
                    for (i in 0 until 6) {
                        val isActive = i == pin.length && pin.length < 6
                        val digit = pin.getOrNull(i)?.toString() ?: ""
                        Surface(
                            color = EmanTokens.ControlInner,
                            shape = RoundedCornerShape(14.dp),
                            border = BorderStroke(
                                if (isActive) 1.5.dp else 1.dp,
                                if (isActive) EmanTokens.Blue else EmanTokens.HairlineControl
                            ),
                            modifier = Modifier.size(width = 46.dp, height = 54.dp)
                        ) {
                            Box(contentAlignment = Alignment.Center) {
                                Text(
                                    text = if (digit.isNotEmpty()) digit else if (isActive) "|" else "",
                                    color = if (digit.isNotEmpty()) EmanTokens.TextPrimary else EmanTokens.Blue,
                                    fontSize = 24.sp,
                                    fontWeight = FontWeight.Bold,
                                    fontFamily = FontFamily.Monospace
                                )
                            }
                        }
                    }
                }

                Surface(
                    color = EmanTokens.Card,
                    shape = RoundedCornerShape(999.dp),
                    border = BorderStroke(1.dp, EmanTokens.Hairline)
                ) {
                    Row(
                        modifier = Modifier.padding(horizontal = 14.dp, vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp)
                    ) {
                        Box(Modifier.size(7.dp).clip(CircleShape).background(EmanTokens.Green))
                        Text("TLS 1.3 Auto-Pinning Active • 127.0.0.1", color = EmanTokens.TextSecondary, fontSize = 12.sp)
                    }
                }

                Button(
                    enabled = pin.length == 6,
                    onClick = {
                        view.performHapticFeedback(HapticFeedbackConstants.CONFIRM)
                        onSubmitPin(pin)
                    },
                    colors = ButtonDefaults.buttonColors(
                        containerColor = EmanTokens.Blue,
                        disabledContainerColor = EmanTokens.Control
                    ),
                    shape = RoundedCornerShape(999.dp),
                    modifier = Modifier.fillMaxWidth().height(50.dp)
                ) {
                    Text("Pair & Connect", color = EmanTokens.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
                }

                Text(
                    "Or Scan QR Code instead",
                    color = EmanTokens.Blue,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                    modifier = Modifier.clickable { onScanQr() }.padding(vertical = 2.dp)
                )

                // Clean Tactile Numeric Keypad
                val rows = listOf(
                    listOf("1", "2", "3"),
                    listOf("4", "5", "6"),
                    listOf("7", "8", "9"),
                    listOf("", "0", "DEL")
                )
                Column(verticalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                    rows.forEach { row ->
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                            row.forEach { key ->
                                if (key.isEmpty()) {
                                    Spacer(Modifier.weight(1f).height(46.dp))
                                } else {
                                    Surface(
                                        color = EmanTokens.Control,
                                        shape = RoundedCornerShape(12.dp),
                                        modifier = Modifier
                                            .weight(1f)
                                            .height(46.dp)
                                            .fluidPress(hapticOnPress = true)
                                            .clickable {
                                                if (key == "DEL") {
                                                    if (pin.isNotEmpty()) pin = pin.dropLast(1)
                                                } else if (pin.length < 6) {
                                                    pin += key
                                                }
                                            }
                                    ) {
                                        Box(contentAlignment = Alignment.Center) {
                                            Text(
                                                if (key == "DEL") "⌫" else key,
                                                color = EmanTokens.TextPrimary,
                                                fontSize = 18.sp,
                                                fontWeight = FontWeight.Medium
                                            )
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun ManualPairSafetySheet(
    store: PairedHostStore,
    onDismiss: () -> Unit,
    onPaired: (Pair<PairedHostRecord, SSLSocket>) -> Unit,
    onError: (String) -> Unit
) {
    val scope = rememberCoroutineScope()
    var ip by remember { mutableStateOf("") }
    var port by remember { mutableStateOf("7420") }
    var pin by remember { mutableStateOf("") }
    var pendingSock by remember { mutableStateOf<Pair<SSLSocket, String>?>(null) }
    var busy by remember { mutableStateOf(false) }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(EmanTokens.Scrim)
            .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) {
                try { pendingSock?.first?.close() } catch (_: Exception) {}
                onDismiss()
            },
        contentAlignment = Alignment.BottomCenter
    ) {
        Surface(
            color = EmanTokens.GlassHeavy,
            shape = RoundedCornerShape(topStart = EmanTokens.SheetRadius, topEnd = EmanTokens.SheetRadius),
            border = BorderStroke(1.dp, EmanTokens.GlassSpecular),
            modifier = Modifier
                .fillMaxWidth()
                .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) {}
        ) {
            Column(
                modifier = Modifier
                    .navigationBarsPadding()
                    .padding(horizontal = 20.dp, vertical = 14.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(14.dp)
            ) {
                Box(Modifier.size(36.dp, 4.dp).clip(RoundedCornerShape(999.dp)).background(EmanTokens.Grabber))

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(
                        if (pendingSock == null) "Manual IP Pair" else "Verify Host Safety Code",
                        style = EmanType.SheetTitle
                    )
                    Surface(
                        color = EmanTokens.Control,
                        shape = CircleShape,
                        modifier = Modifier.size(32.dp).clickable {
                            try { pendingSock?.first?.close() } catch (_: Exception) {}
                            onDismiss()
                        }
                    ) {
                        Box(contentAlignment = Alignment.Center) { Text("X", color = EmanTokens.TextPrimary, fontSize = 13.sp) }
                    }
                }

                val p = pendingSock
                if (p == null) {
                    OutlinedTextField(
                        value = ip,
                        onValueChange = { ip = it },
                        label = { Text("Host IP (LAN or Tailscale 100.x)") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.fillMaxWidth()) {
                        OutlinedTextField(
                            value = port,
                            onValueChange = { port = it },
                            label = { Text("Port") },
                            singleLine = true,
                            modifier = Modifier.weight(0.9f)
                        )
                        OutlinedTextField(
                            value = pin,
                            onValueChange = { if (it.length <= 6 && it.all { c -> c.isDigit() }) pin = it },
                            label = { Text("6-Digit PIN") },
                            singleLine = true,
                            keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(
                                keyboardType = androidx.compose.ui.text.input.KeyboardType.Number
                            ),
                            modifier = Modifier.weight(1.3f)
                        )
                    }

                    Button(
                        enabled = !busy && ip.isNotBlank() && pin.length == 6,
                        onClick = {
                            busy = true
                            scope.launch {
                                val portNum = port.toIntOrNull() ?: EmanProto.DEFAULT_PORT
                                val res = withContext(Dispatchers.IO) {
                                    runCatching { TlsPinning.connectForPairing(ip.trim(), portNum, 1500) }
                                }
                                busy = false
                                res.fold(
                                    onSuccess = { pendingSock = it },
                                    onFailure = { onError(it.message ?: "Connect failed") }
                                )
                            }
                        },
                        colors = ButtonDefaults.buttonColors(containerColor = EmanTokens.Blue),
                        shape = RoundedCornerShape(999.dp),
                        modifier = Modifier.fillMaxWidth().height(50.dp)
                    ) {
                        Text(if (busy) "Connecting..." else "Connect & Verify", color = EmanTokens.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
                    }
                } else {
                    // Compact Input Summary Strip
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Surface(color = EmanTokens.ControlInner, shape = RoundedCornerShape(999.dp), border = BorderStroke(1.dp, EmanTokens.Hairline)) {
                                Text("Host: ${ip.trim()}", color = EmanTokens.TextPrimary, fontSize = 12.sp, modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp))
                            }
                            Surface(color = EmanTokens.ControlInner, shape = RoundedCornerShape(999.dp), border = BorderStroke(1.dp, EmanTokens.Hairline)) {
                                Text("PIN: ••••••", color = EmanTokens.TextPrimary, fontSize = 12.sp, modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp))
                            }
                        }
                        Text(
                            "Edit",
                            color = EmanTokens.Blue,
                            fontSize = 13.sp,
                            fontWeight = FontWeight.Medium,
                            modifier = Modifier.clickable {
                                try { p.first.close() } catch (_: Exception) {}
                                pendingSock = null
                            }
                        )
                    }

                    // Hero Safety Code Verification Card
                    Surface(
                        color = EmanTokens.Card,
                        shape = RoundedCornerShape(EmanTokens.CardRadius),
                        border = BorderStroke(1.dp, EmanTokens.BlueBorder),
                        modifier = Modifier.fillMaxWidth()
                    ) {
                        Column(
                            modifier = Modifier.padding(20.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.spacedBy(10.dp)
                        ) {
                            Text("MATCH THIS CODE ON YOUR PC SCREEN", style = EmanType.SectionOverline)
                            Text(
                                EmanProto.safetyCode(p.second),
                                style = EmanType.PinCode.copy(fontSize = 34.sp)
                            )
                            Surface(
                                color = EmanTokens.ControlInner,
                                shape = RoundedCornerShape(12.dp),
                                border = BorderStroke(1.dp, EmanTokens.Hairline)
                            ) {
                                Row(
                                    modifier = Modifier.padding(horizontal = 12.dp, vertical = 8.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                                ) {
                                    Box(Modifier.size(8.dp).clip(CircleShape).background(EmanTokens.Green))
                                    Text(
                                        "Confirming locks this PC's full TLS 1.3 fingerprint permanently.",
                                        color = EmanTokens.TextSecondary,
                                        fontSize = 12.sp
                                    )
                                }
                            }
                        }
                    }

                    Button(
                        enabled = !busy,
                        onClick = {
                            busy = true
                            scope.launch {
                                val portNum = port.toIntOrNull() ?: EmanProto.DEFAULT_PORT
                                val res = withContext(Dispatchers.IO) {
                                    completePairOnSocket(store, p.first, p.second, listOf(ip.trim()), portNum, pin)
                                }
                                busy = false
                                res.fold(onSuccess = onPaired, onFailure = { onError(it.message ?: "Pair failed") })
                            }
                        },
                        colors = ButtonDefaults.buttonColors(containerColor = EmanTokens.Blue),
                        shape = RoundedCornerShape(999.dp),
                        modifier = Modifier.fillMaxWidth().height(50.dp)
                    ) {
                        Text(if (busy) "Pairing..." else "Confirm & Pair", color = EmanTokens.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
                    }

                    OutlinedButton(
                        onClick = {
                            try { p.first.close() } catch (_: Exception) {}
                            onDismiss()
                        },
                        border = BorderStroke(1.dp, EmanTokens.HairlineControl),
                        colors = ButtonDefaults.outlinedButtonColors(containerColor = EmanTokens.Control),
                        shape = RoundedCornerShape(999.dp),
                        modifier = Modifier.fillMaxWidth().height(46.dp)
                    ) {
                        Text("Cancel — Codes Don't Match", color = EmanTokens.TextPrimary, fontSize = 14.sp)
                    }
                }
            }
        }
    }
}
