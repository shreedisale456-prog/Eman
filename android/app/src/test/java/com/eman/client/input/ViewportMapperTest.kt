package com.eman.client.input

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ViewportMapperTest {
    @Test
    fun testLetterboxed1xCoordinates() {
        // 2400x1080 phone screen displaying 1280x720 (16:9) video -> drawH=1080, drawW=1920, left=240
        val mapper = ViewportMapper(2400f, 1080f, 1280f, 720f)
        val rect = mapper.baseVideoRect()
        assertEquals(240f, rect[0], 0.5f)
        assertEquals(1920f, rect[2], 0.5f)

        val (nx0, ny0) = mapper.screenToNormalized(240f, 0f)
        assertEquals(0.0f, nx0, 0.001f)
        assertEquals(0.0f, ny0, 0.001f)

        val (nxMid, nyMid) = mapper.screenToNormalized(1200f, 540f)
        assertEquals(0.5f, nxMid, 0.001f)
        assertEquals(0.5f, nyMid, 0.001f)
    }

    @Test
    fun testZoomedAndPannedInverseCoordinatesAndClamping() {
        val mapper = ViewportMapper(1920f, 1080f, 1280f, 720f)
        mapper.zoomBy(2.5f, 960f, 540f)
        assertEquals(2.5f, mapper.scale, 0.001f)

        // At center focus, screen center still maps to (0.5, 0.5)
        val (cx, cy) = mapper.screenToNormalized(960f, 540f)
        assertEquals(0.5f, cx, 0.001f)
        assertEquals(0.5f, cy, 0.001f)

        // Panning far past edge clamps cleanly so video cannot drift off-screen
        mapper.panBy(99999f, -99999f)
        val maxPanX = (1920f * (2.5f - 1f)) * 0.5f
        val maxPanY = (1080f * (2.5f - 1f)) * 0.5f
        assertEquals(maxPanX, mapper.panX, 0.5f)
        assertEquals(-maxPanY, mapper.panY, 0.5f)

        // Zoom cap at 4.0x
        mapper.zoomBy(10.0f, 960f, 540f)
        assertTrue(mapper.scale <= 4.0f)
    }
}
