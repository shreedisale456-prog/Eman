package com.eman.client.ui

import org.junit.Assert.assertTrue
import org.junit.Test

class FluidMotionMathTest {
    @Test
    fun momentumProjectionAdvancesInVelocityDirection() {
        val projectedDown = FluidMotion.project(100f, 1200f)
        assertTrue(projectedDown > 500f)

        val projectedUp = FluidMotion.project(500f, -1200f)
        assertTrue(projectedUp < 100f)
    }

    @Test
    fun rubberbandDampsOvershootProgressively() {
        val small = FluidMotion.rubberband(40f, 800f)
        val large = FluidMotion.rubberband(400f, 800f)
        assertTrue(small > 0f && small < 40f)
        assertTrue(large > small && large < 400f)
    }
}
