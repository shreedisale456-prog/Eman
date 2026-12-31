package com.eman.client.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

object EmanTokens {
    val Canvas = Color(0xFF0B0B0B)
    val Card = Color(0xFF141414)
    val Control = Color(0xFF1E1E1E)
    val ControlInner = Color(0xFF1A1A1A)
    val UsbCardBg = Color(0xFF0E1929)
    val GlassHeavy = Color(0xEB141414)
    val GlassPill = Color(0xD1181818)
    val Scrim = Color(0x94000000)

    val Hairline = Color(0xFF242424)
    val HairlineControl = Color(0xFF2A2A2A)
    val GlassSpecular = Color(0x1FFFFFFF)
    val Grabber = Color(0xFF3A3A3C)

    val TextPrimary = Color(0xFFF5F5F7)
    val TextSecondary = Color(0xFF8E8E93)
    val TextMuted = Color(0xFF5A5A60)

    val Blue = Color(0xFF0A84FF)
    val BlueSoft = Color(0x290A84FF)
    val BlueBorder = Color(0x730A84FF)

    val Green = Color(0xFF30D158)
    val GreenSoft = Color(0x2930D158)
    val GreenBorder = Color(0x6630D158)

    val Red = Color(0xFFFF3B30)
    val RedSoft = Color(0x29FF3B30)

    val CardRadius = 20.dp
    val SheetRadius = 28.dp
    val ControlRadius = 12.dp
    val OuterMargin = 16.dp
    val CardGap = 12.dp
}

object EmanType {
    val ScreenTitle = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontSize = 28.sp,
        fontWeight = FontWeight.Bold,
        lineHeight = 32.sp,
        letterSpacing = (-0.7).sp,
        color = EmanTokens.TextPrimary
    )
    val SheetTitle = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontSize = 18.sp,
        fontWeight = FontWeight.SemiBold,
        lineHeight = 22.sp,
        letterSpacing = (-0.25).sp,
        color = EmanTokens.TextPrimary
    )
    val SectionOverline = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontSize = 12.sp,
        fontWeight = FontWeight.SemiBold,
        lineHeight = 16.sp,
        letterSpacing = 0.5.sp,
        color = EmanTokens.TextSecondary
    )
    val PrimaryLabel = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontSize = 15.sp,
        fontWeight = FontWeight.SemiBold,
        lineHeight = 20.sp,
        letterSpacing = (-0.08).sp,
        color = EmanTokens.TextPrimary
    )
    val Body = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontSize = 14.sp,
        fontWeight = FontWeight.Normal,
        lineHeight = 20.sp,
        color = EmanTokens.TextSecondary
    )
    val PinCode = TextStyle(
        fontFamily = FontFamily.Monospace,
        fontSize = 28.sp,
        fontWeight = FontWeight.Bold,
        lineHeight = 34.sp,
        letterSpacing = 4.sp,
        color = EmanTokens.TextPrimary
    )
    val Telemetry = TextStyle(
        fontFamily = FontFamily.Monospace,
        fontSize = 11.sp,
        fontWeight = FontWeight.Medium,
        lineHeight = 14.sp,
        letterSpacing = 0.2.sp,
        fontFeatureSettings = "tnum",
        color = EmanTokens.TextPrimary
    )
}
