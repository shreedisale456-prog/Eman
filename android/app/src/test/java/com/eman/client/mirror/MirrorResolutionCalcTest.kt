package com.eman.client.mirror

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class MirrorResolutionCalcTest {
    @Test
    fun portrait1080x2400AlignsTo576x1280() {
        val (w, h) = MirrorResolutionCalc.calculate(1080, 2400, 1280)
        assertEquals(576, w)
        assertEquals(1280, h)
        assertEquals(0, w % 16)
        assertEquals(0, h % 16)
    }

    @Test
    fun landscape2400x1080AlignsTo1280x576() {
        val (w, h) = MirrorResolutionCalc.calculate(2400, 1080, 1280)
        assertEquals(1280, w)
        assertEquals(576, h)
        assertEquals(0, w % 16)
        assertEquals(0, h % 16)
    }

    @Test
    fun vivo720x1608AlignsTo16Multiples() {
        val (w, h) = MirrorResolutionCalc.calculate(720, 1608, 1280)
        assertEquals(0, w % 16)
        assertEquals(0, h % 16)
        assertTrue(w < h)
        assertTrue(h <= 1280)
    }
}
