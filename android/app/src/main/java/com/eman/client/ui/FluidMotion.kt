package com.eman.client.ui

import android.view.HapticFeedbackConstants
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalView
import kotlin.math.abs

object FluidMotion {
    /** Apple default critically damped spring (damping 1.0, response 0.4s -> stiffness ~247). */
    fun <T> defaultSpring() = spring<T>(dampingRatio = 1.0f, stiffness = 247f)

    /** Apple momentum sheet spring (damping 0.8, response 0.3s -> stiffness ~438). */
    fun <T> momentumSpring() = spring<T>(dampingRatio = 0.8f, stiffness = 438f)

    /** Apple viewport reset spring (damping 0.85, response 0.4s). */
    fun <T> viewportSpring() = spring<T>(dampingRatio = 0.85f, stiffness = 247f)

    /** Apple exponential momentum projection (decelerationRate = 0.998). */
    fun project(current: Float, velocityPxPerSec: Float, decelerationRate: Float = 0.998f): Float {
        val proj = (velocityPxPerSec / 1000f) * decelerationRate / (1f - decelerationRate)
        return current + proj
    }

    /** Apple rubber-band progressive resistance past boundaries. */
    fun rubberband(overshoot: Float, dimension: Float, constant: Float = 0.55f): Float {
        val dim = dimension.coerceAtLeast(1f)
        return (overshoot * dim * constant) / (dim + constant * abs(overshoot))
    }
}

fun Modifier.fluidPress(
    interactionSource: MutableInteractionSource? = null,
    hapticOnPress: Boolean = false
): Modifier = composed {
    val src = interactionSource ?: remember { MutableInteractionSource() }
    val pressed by src.collectIsPressedAsState()
    val view = LocalView.current
    LaunchedEffect(pressed) {
        if (pressed && hapticOnPress) {
            view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
        }
    }
    val scale by animateFloatAsState(
        targetValue = if (pressed) 0.97f else 1.0f,
        animationSpec = tween(durationMillis = 90),
        label = "fluidPressScale"
    )
    this.graphicsLayer {
        scaleX = scale
        scaleY = scale
    }
}
