package com.eman.client.input

/**
 * Pure-Kotlin Pinch-to-Zoom + Letterbox Inverse Coordinate Mapper.
 * Zero Android UI dependencies so JVM unit tests verify 100% of math.
 */
class ViewportMapper(
    var viewWidth: Float = 1920f,
    var viewHeight: Float = 1080f,
    var videoWidth: Float = 1280f,
    var videoHeight: Float = 720f
) {
    var scale: Float = 1.0f
        private set
    var panX: Float = 0f
        private set
    var panY: Float = 0f
        private set

    fun updateSizes(vw: Float, vh: Float, vidW: Float, vidH: Float) {
        viewWidth = vw.coerceAtLeast(1f)
        viewHeight = vh.coerceAtLeast(1f)
        videoWidth = vidW.coerceAtLeast(1f)
        videoHeight = vidH.coerceAtLeast(1f)
        clampPan()
    }

    /** Base letterboxed rectangle inside the view at 1.0x zoom: (left, top, drawW, drawH). */
    fun baseVideoRect(): FloatArray {
        val viewAspect = viewWidth / viewHeight
        val videoAspect = videoWidth / videoHeight
        return if (viewAspect > videoAspect) {
            val drawH = viewHeight
            val drawW = drawH * videoAspect
            val left = (viewWidth - drawW) * 0.5f
            floatArrayOf(left, 0f, drawW, drawH)
        } else {
            val drawW = viewWidth
            val drawH = drawW / videoAspect
            val top = (viewHeight - drawH) * 0.5f
            floatArrayOf(0f, top, drawW, drawH)
        }
    }

    fun zoomBy(factor: Float, focusX: Float, focusY: Float) {
        val oldScale = scale
        val newScale = (oldScale * factor).coerceIn(1.0f, 4.0f)
        if (newScale == oldScale) return
        val ratio = newScale / oldScale
        // Anchor zoom around (focusX, focusY) relative to view center
        val cx = viewWidth * 0.5f
        val cy = viewHeight * 0.5f
        panX = (panX - (focusX - cx)) * ratio + (focusX - cx)
        panY = (panY - (focusY - cy)) * ratio + (focusY - cy)
        scale = newScale
        clampPan()
    }

    fun panBy(dx: Float, dy: Float) {
        panX += dx
        panY += dy
        clampPan()
    }

    fun reset() {
        scale = 1.0f
        panX = 0f
        panY = 0f
    }

    private fun clampPan() {
        if (scale <= 1.0f) {
            scale = 1.0f
            panX = 0f
            panY = 0f
            return
        }
        val maxPanX = (viewWidth * (scale - 1.0f)) * 0.5f
        val maxPanY = (viewHeight * (scale - 1.0f)) * 0.5f
        panX = panX.coerceIn(-maxPanX, maxPanX)
        panY = panY.coerceIn(-maxPanY, maxPanY)
    }

    /**
     * Converts a touch (screenX, screenY) on the TextureView into normalized
     * desktop coordinates (normX, normY) in 0.0f..1.0f, inverting zoom/pan and letterboxing.
     */
    fun screenToNormalized(screenX: Float, screenY: Float): Pair<Float, Float> {
        val cx = viewWidth * 0.5f
        val cy = viewHeight * 0.5f
        val unzoomedX = (screenX - cx - panX) / scale + cx
        val unzoomedY = (screenY - cy - panY) / scale + cy
        val rect = baseVideoRect()
        val normX = ((unzoomedX - rect[0]) / rect[2]).coerceIn(0f, 1f)
        val normY = ((unzoomedY - rect[1]) / rect[3]).coerceIn(0f, 1f)
        return normX to normY
    }

    /** Matrix parameters for TextureView.setTransform: (scale, panX, panY, pivotX, pivotY). */
    fun transformParams(): FloatArray =
        floatArrayOf(scale, panX, panY, viewWidth * 0.5f, viewHeight * 0.5f)
}
