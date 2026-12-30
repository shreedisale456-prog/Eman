package com.eman.client.mirror

import kotlin.math.max
import kotlin.math.roundToInt

object MirrorResolutionCalc {
    /**
     * Computes 16-aligned `(encW, encH)` preserving aspect ratio within `maxLongEdge`.
     * Prevents Qualcomm `c2.qti.avc.encoder` stride/alignment rejections.
     */
    fun calculate(physW: Int, physH: Int, maxLongEdge: Int = 1280): Pair<Int, Int> {
        val w = max(16, physW)
        val h = max(16, physH)
        val longEdge = max(w, h)
        val scale = if (longEdge > maxLongEdge) maxLongEdge.toDouble() / longEdge.toDouble() else 1.0
        val rawW = (w * scale).roundToInt()
        val rawH = (h * scale).roundToInt()
        val alignedW = max(16, ((rawW + 8) / 16) * 16)
        val alignedH = max(16, ((rawH + 8) / 16) * 16)
        return alignedW to alignedH
    }
}

class AnnexBKeyFramePacker {
    private var cachedSpsPps: ByteArray? = null

    fun onCodecConfig(configBytes: ByteArray) {
        if (configBytes.isNotEmpty()) {
            cachedSpsPps = configBytes.copyOf()
        }
    }

    fun hasCodecConfig(): Boolean = cachedSpsPps != null

    fun packFrame(frameBytes: ByteArray, isKeyframe: Boolean): ByteArray {
        if (!isKeyframe) return frameBytes
        val cfg = cachedSpsPps ?: return frameBytes
        if (containsSpsNal(frameBytes)) return frameBytes
        val out = ByteArray(cfg.size + frameBytes.size)
        System.arraycopy(cfg, 0, out, 0, cfg.size)
        System.arraycopy(frameBytes, 0, out, cfg.size, frameBytes.size)
        return out
    }

    private fun containsSpsNal(data: ByteArray): Boolean {
        var i = 0
        while (i + 4 < data.size) {
            if (data[i] == 0.toByte() && data[i + 1] == 0.toByte()) {
                val scLen = when {
                    data[i + 2] == 1.toByte() -> 3
                    data[i + 2] == 0.toByte() && data[i + 3] == 1.toByte() -> 4
                    else -> 0
                }
                if (scLen > 0 && i + scLen < data.size) {
                    val nalType = data[i + scLen].toInt() and 0x1F
                    if (nalType == 7) return true
                    i += scLen + 1
                    continue
                }
            }
            i++
        }
        return false
    }
}
