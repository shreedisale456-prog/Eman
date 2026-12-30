package com.eman.client.input

import com.eman.client.proto.EmanProto
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class TrackpadEngineTest {
    @Test
    fun testMoveAccelerationAndClicks() {
        val eng = TrackpadEngine()
        // 1-finger tap -> Left Click
        eng.onDown(100f, 100f, 1000L)
        val tapUp = eng.onUp(1080L)
        assertEquals(listOf(TrackpadAction.Click(EmanProto.MouseButton.LEFT)), tapUp)

        // 2-finger tap -> Right Click
        eng.onDown(100f, 100f, 2000L)
        eng.onPointerDown(100f, 100f, 200f, 100f)
        val twoTapUp = eng.onUp(2090L)
        assertEquals(listOf(TrackpadAction.Click(EmanProto.MouseButton.RIGHT)), twoTapUp)

        // 1-finger slow vs fast acceleration
        eng.onDown(100f, 100f, 3000L)
        val slow = eng.onMove(101f, 100f).first() as TrackpadAction.MoveRel
        val fast = eng.onMove(151f, 100f).first() as TrackpadAction.MoveRel
        assertEquals(1.0f, slow.dx, 0.01f)
        assertTrue(fast.dx > 50f)
        eng.onUp(3200L)
    }

    @Test
    fun testTwoFingerScrollVsPinchAndDragLock() {
        val eng = TrackpadEngine()
        // Steady 2-finger spread -> Scroll
        eng.onDown(100f, 100f, 1000L)
        eng.onPointerDown(100f, 100f, 200f, 100f)
        val scrollActs = eng.onMove(100f, 130f, 200f, 130f)
        assertTrue(scrollActs.first() is TrackpadAction.Scroll)
        eng.onUp(1200L)

        // Changing 2-finger spread -> PinchZoom (no scroll/click)
        eng.onDown(100f, 100f, 2000L)
        eng.onPointerDown(100f, 100f, 200f, 100f)
        val pinchActs = eng.onMove(50f, 100f, 250f, 100f)
        assertTrue(pinchActs.first() is TrackpadAction.PinchZoom)
        eng.onUp(2200L)

        // Double-tap & hold -> Drag-Lock -> MouseUp on lift
        eng.onDown(100f, 100f, 3000L)
        eng.onUp(3060L)
        val lockDown = eng.onDown(100f, 100f, 3150L)
        assertEquals(listOf(TrackpadAction.MouseDown(EmanProto.MouseButton.LEFT)), lockDown)
        val lockUp = eng.onUp(3400L)
        assertEquals(listOf(TrackpadAction.MouseUp(EmanProto.MouseButton.LEFT)), lockUp)
    }
}
