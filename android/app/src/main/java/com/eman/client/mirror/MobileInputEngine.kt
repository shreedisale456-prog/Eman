package com.eman.client.mirror

import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.roundToInt

data class PxPoint(val x: Float, val y: Float)

sealed class DispatchedGesture {
    data class Tap(val x: Float, val y: Float, val durationMs: Long = 50L) : DispatchedGesture()
    data class LongPress(val x: Float, val y: Float, val durationMs: Long) : DispatchedGesture()
    data class Swipe(val points: List<PxPoint>, val durationMs: Long) : DispatchedGesture()
}

object MobileInputEngine {
    fun clampToScreen(normX: Float, normY: Float, physW: Int, physH: Int): PxPoint {
        val maxX = max(2f, physW.toFloat() - 2f)
        val maxY = max(2f, physH.toFloat() - 2f)
        val px = (normX.coerceIn(0f, 1f) * physW.toFloat()).coerceIn(1f, maxX)
        val py = (normY.coerceIn(0f, 1f) * physH.toFloat()).coerceIn(1f, maxY)
        return PxPoint(px, py)
    }

    fun buildScrollGesture(
        normX: Float,
        normY: Float,
        scrollDeltaY: Short,
        physW: Int,
        physH: Int,
    ): DispatchedGesture.Swipe? {
        if (scrollDeltaY == 0.toShort()) return null
        val center = clampToScreen(normX, normY, physW, physH)
        val notches = (scrollDeltaY.toFloat() / 120f).coerceIn(-3f, 3f)
        val span = (physH.toFloat() * 0.22f * kotlin.math.abs(notches).coerceAtLeast(0.8f))
            .coerceIn(physH * 0.12f, physH * 0.35f)
        val half = span / 2f
        val maxY = max(2f, physH.toFloat() - 2f)
        // Positive wheel-up -> swipe finger DOWNWARD (scroll page up)
        val (startY, endY) = if (scrollDeltaY > 0) {
            (center.y - half).coerceIn(1f, maxY) to (center.y + half).coerceIn(1f, maxY)
        } else {
            (center.y + half).coerceIn(1f, maxY) to (center.y - half).coerceIn(1f, maxY)
        }
        return DispatchedGesture.Swipe(
            points = listOf(PxPoint(center.x, startY), PxPoint(center.x, endY)),
            durationMs = 160L
        )
    }

    fun applyTextEdit(current: String, insertText: String?, isBackspace: Boolean): String {
        var out = current
        if (isBackspace && out.isNotEmpty()) {
            val lastIdx = out.length - 1
            val removeCount = if (lastIdx > 0 && Character.isLowSurrogate(out[lastIdx]) && Character.isHighSurrogate(out[lastIdx - 1])) {
                2
            } else {
                1
            }
            out = out.substring(0, out.length - removeCount)
        }
        if (!insertText.isNullOrEmpty()) {
            out += insertText
        }
        return out
    }
}

class TouchStrokeBuilder {
    private val points = mutableListOf<PxPoint>()
    private var downTimeMs: Long = 0L
    private var active = false

    fun onDown(pt: PxPoint, nowMs: Long) {
        points.clear()
        points.add(pt)
        downTimeMs = nowMs
        active = true
    }

    fun onMove(pt: PxPoint) {
        if (!active) return
        val last = points.lastOrNull()
        if (last == null || hypot((pt.x - last.x).toDouble(), (pt.y - last.y).toDouble()) >= 1.5) {
            points.add(pt)
        }
    }

    fun onCancel() {
        points.clear()
        active = false
    }

    fun onUp(pt: PxPoint, nowMs: Long): DispatchedGesture? {
        if (!active) return null
        active = false
        points.add(pt)
        val first = points.first()
        var maxDist = 0.0
        for (p in points) {
            val d = hypot((p.x - first.x).toDouble(), (p.y - first.y).toDouble())
            if (d > maxDist) maxDist = d
        }
        val elapsed = (nowMs - downTimeMs).coerceAtLeast(10L)
        if (maxDist < 12.0) {
            return if (elapsed < 300L) {
                DispatchedGesture.Tap(first.x, first.y, 50L)
            } else {
                DispatchedGesture.LongPress(first.x, first.y, elapsed.coerceIn(450L, 1200L))
            }
        }
        val downsampled = downsample(points, 20)
        return DispatchedGesture.Swipe(downsampled, elapsed.coerceIn(100L, 650L))
    }

    private fun downsample(src: List<PxPoint>, maxPts: Int): List<PxPoint> {
        if (src.size <= maxPts) return src.toList()
        val out = ArrayList<PxPoint>(maxPts)
        val step = (src.size - 1).toDouble() / (maxPts - 1).toDouble()
        for (i in 0 until maxPts - 1) {
            out.add(src[(i * step).roundToInt()])
        }
        out.add(src.last())
        return out
    }
}
