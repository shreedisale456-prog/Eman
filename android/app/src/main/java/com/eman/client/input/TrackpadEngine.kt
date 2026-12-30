package com.eman.client.input

import com.eman.client.proto.EmanProto
import kotlin.math.abs
import kotlin.math.hypot

sealed class TrackpadAction {
    data class MoveRel(val dx: Float, val dy: Float) : TrackpadAction()
    data class Click(val button: Byte) : TrackpadAction()
    data class MouseDown(val button: Byte) : TrackpadAction()
    data class MouseUp(val button: Byte) : TrackpadAction()
    data class Scroll(val scrollX: Short, val scrollY: Short) : TrackpadAction()
    data class PinchZoom(val factor: Float, val focusX: Float, val focusY: Float) : TrackpadAction()
}

/**
 * Pure-Kotlin Precision Trackpad State Machine.
 * Supports 1-finger acceleration, 1-finger tap left-click, 2-finger tap right-click,
 * 2-finger parallel scroll, 2-finger pinch-to-zoom separation, and double-tap drag-lock.
 */
class TrackpadEngine(
    private val tapSlopPx: Float = 10f,
    private val doubleTapWindowMs: Long = 280L,
    private val pinchThresholdRatio: Float = 0.08f
) {
    private var pointerCount = 0
    private var downTimeMs = 0L
    private var lastTapUpTimeMs = 0L
    private var lastX = 0f
    private var lastY = 0f
    private var downX = 0f
    private var downY = 0f
    private var moved = false
    private var twoFingerSaw = false
    private var dragLocked = false

    private var prevMidX = 0f
    private var prevMidY = 0f
    private var initialSpan = 0f
    private var prevSpan = 0f
    private var pinchMode = false

    fun onDown(x: Float, y: Float, timeMs: Long): List<TrackpadAction> {
        pointerCount = 1
        downTimeMs = timeMs
        downX = x
        downY = y
        lastX = x
        lastY = y
        moved = false
        twoFingerSaw = false
        pinchMode = false

        if (timeMs - lastTapUpTimeMs <= doubleTapWindowMs) {
            dragLocked = true
            return listOf(TrackpadAction.MouseDown(EmanProto.MouseButton.LEFT))
        }
        return emptyList()
    }

    fun onPointerDown(x0: Float, y0: Float, x1: Float, y1: Float): List<TrackpadAction> {
        pointerCount = 2
        twoFingerSaw = true
        pinchMode = false
        prevMidX = (x0 + x1) * 0.5f
        prevMidY = (y0 + y1) * 0.5f
        initialSpan = hypot(x1 - x0, y1 - y0).coerceAtLeast(1f)
        prevSpan = initialSpan
        return emptyList()
    }

    fun onMove(
        x0: Float,
        y0: Float,
        x1: Float? = null,
        y1: Float? = null
    ): List<TrackpadAction> {
        if (pointerCount >= 2 && x1 != null && y1 != null) {
            moved = true
            val midX = (x0 + x1) * 0.5f
            val midY = (y0 + y1) * 0.5f
            val span = hypot(x1 - x0, y1 - y0).coerceAtLeast(1f)

            val spanDeltaRatio = abs(span - initialSpan) / initialSpan
            if (spanDeltaRatio >= pinchThresholdRatio) {
                pinchMode = true
            }

            return if (pinchMode) {
                val factor = span / prevSpan
                prevSpan = span
                prevMidX = midX
                prevMidY = midY
                listOf(TrackpadAction.PinchZoom(factor, midX, midY))
            } else {
                val dx = midX - prevMidX
                val dy = midY - prevMidY
                prevMidX = midX
                prevMidY = midY
                val sx = (dx * 4f).toInt().coerceIn(-600, 600).toShort()
                val sy = (dy * 4f).toInt().coerceIn(-600, 600).toShort()
                if (sx.toInt() != 0 || sy.toInt() != 0) {
                    listOf(TrackpadAction.Scroll(sx, sy))
                } else {
                    emptyList()
                }
            }
        }

        val rawDx = x0 - lastX
        val rawDy = y0 - lastY
        lastX = x0
        lastY = y0
        if (hypot(x0 - downX, y0 - downY) > tapSlopPx) {
            moved = true
        }
        if (rawDx == 0f && rawDy == 0f) return emptyList()

        // Smooth pointer acceleration curve: slow slide = 1:1 sub-pixel precision; fast flick = amplified
        val speed = hypot(rawDx, rawDy)
        val gain = when {
            speed < 2.5f -> 1.0f
            speed < 12f -> 1.45f
            else -> 2.35f
        }
        return listOf(TrackpadAction.MoveRel(rawDx * gain, rawDy * gain))
    }

    fun onUp(timeMs: Long): List<TrackpadAction> {
        val out = mutableListOf<TrackpadAction>()
        if (dragLocked) {
            dragLocked = false
            out.add(TrackpadAction.MouseUp(EmanProto.MouseButton.LEFT))
        } else if (twoFingerSaw && !moved) {
            out.add(TrackpadAction.Click(EmanProto.MouseButton.RIGHT))
        } else if (!twoFingerSaw && !moved && (timeMs - downTimeMs) < 350L) {
            lastTapUpTimeMs = timeMs
            out.add(TrackpadAction.Click(EmanProto.MouseButton.LEFT))
        }
        pointerCount = 0
        return out
    }
}
