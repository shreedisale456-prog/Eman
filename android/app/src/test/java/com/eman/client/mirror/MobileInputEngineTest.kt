package com.eman.client.mirror

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MobileInputEngineTest {
    @Test
    fun clampsCoordinatesStrictlyInsideScreenBounds() {
        val p0 = MobileInputEngine.clampToScreen(-0.5f, -0.5f, 720, 1608)
        assertEquals(1f, p0.x, 0.01f)
        assertEquals(1f, p0.y, 0.01f)

        val p1 = MobileInputEngine.clampToScreen(1.5f, 2.0f, 720, 1608)
        assertEquals(718f, p1.x, 0.01f)
        assertEquals(1606f, p1.y, 0.01f)
    }

    @Test
    fun classifiesTapLongPressSwipeAndCancel() {
        val b = TouchStrokeBuilder()

        // Tap (<12px, <300ms)
        b.onDown(PxPoint(300f, 500f), 1000L)
        b.onMove(PxPoint(304f, 502f))
        val tap = b.onUp(PxPoint(305f, 503f), 1080L)
        assertTrue(tap is DispatchedGesture.Tap)

        // LongPress (<12px, >=300ms)
        b.onDown(PxPoint(300f, 500f), 2000L)
        val lp = b.onUp(PxPoint(302f, 501f), 2600L) as DispatchedGesture.LongPress
        assertEquals(600L, lp.durationMs)

        // Swipe (>=12px, downsampled <=20 points)
        b.onDown(PxPoint(100f, 1200f), 3000L)
        for (i in 1..40) {
            b.onMove(PxPoint(100f, 1200f - i * 20f))
        }
        val swipe = b.onUp(PxPoint(100f, 350f), 3220L) as DispatchedGesture.Swipe
        assertTrue(swipe.points.size <= 20)
        assertEquals(220L, swipe.durationMs)

        // Cancel discards stroke
        b.onDown(PxPoint(200f, 200f), 4000L)
        b.onCancel()
        assertNull(b.onUp(PxPoint(200f, 200f), 4050L))
    }

    @Test
    fun scrollWheelTranslatesToVerticalSwipe() {
        val up = MobileInputEngine.buildScrollGesture(0.5f, 0.5f, 120, 720, 1608)!!
        assertTrue(up.points.last().y > up.points.first().y) // positive wheel-up swipes finger down

        val down = MobileInputEngine.buildScrollGesture(0.5f, 0.5f, -120, 720, 1608)!!
        assertTrue(down.points.last().y < down.points.first().y) // negative wheel-down swipes finger up
    }

    @Test
    fun textEditHandlesEmptyBackspaceAndEmojiSurrogates() {
        assertEquals("", MobileInputEngine.applyTextEdit("", null, isBackspace = true))
        assertEquals("hi", MobileInputEngine.applyTextEdit("", "hi", isBackspace = false))
        assertEquals("h", MobileInputEngine.applyTextEdit("hi", null, isBackspace = true))
        assertEquals("hi ", MobileInputEngine.applyTextEdit("hi 🚀", null, isBackspace = true))
    }
}
