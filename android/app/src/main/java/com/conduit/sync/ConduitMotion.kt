package com.conduit.sync

import android.database.ContentObserver
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.VisibilityThreshold
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize

/** Finite, input-driven spring motion. Zero idle frame loops or background timers. */
internal val LocalConduitMotion = staticCompositionLocalOf { true }

internal object ConduitMotion {
    const val pageMillis = 260
    const val revealMillis = 230
    const val feedbackMillis = 160

    fun pageOffsetSpring() =
        spring(
            dampingRatio = Spring.DampingRatioNoBouncy,
            stiffness = 520f,
            visibilityThreshold = IntOffset.VisibilityThreshold,
        )

    fun revealSizeSpring() =
        spring(
            dampingRatio = Spring.DampingRatioNoBouncy,
            stiffness = 520f,
            visibilityThreshold = IntSize.VisibilityThreshold,
        )
}

@Composable
internal fun rememberSystemMotionEnabled(): Boolean {
    val resolver = LocalContext.current.contentResolver
    fun enabled() = Settings.Global.getFloat(resolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) > 0f
    var allowed by remember(resolver) { mutableStateOf(enabled()) }
    DisposableEffect(resolver) {
        val observer =
            object : ContentObserver(Handler(Looper.getMainLooper())) {
                override fun onChange(selfChange: Boolean) {
                    allowed = enabled()
                }
            }
        resolver.registerContentObserver(
            Settings.Global.getUriFor(Settings.Global.ANIMATOR_DURATION_SCALE),
            false,
            observer,
        )
        onDispose { resolver.unregisterContentObserver(observer) }
    }
    return allowed
}

/** Preserve each tab's saveable state and glide with spatial spring physics directly between chosen tabs. */
@Composable
internal fun MotionPageHost(
    index: Int,
    modifier: Modifier = Modifier,
    content: @Composable (Int) -> Unit,
) {
    val saved = rememberSaveableStateHolder()
    val enabled = LocalConduitMotion.current
    AnimatedContent(
        targetState = index,
        modifier = modifier.fillMaxSize().clipToBounds(),
        transitionSpec = {
            if (!enabled) {
                EnterTransition.None togetherWith ExitTransition.None
            } else {
                val direction = if (targetState > initialState) 1 else -1
                (
                    (
                        slideInHorizontally(ConduitMotion.pageOffsetSpring()) { it * direction / 6 } +
                            fadeIn(tween(180)) +
                            scaleIn(
                                spring(dampingRatio = Spring.DampingRatioNoBouncy, stiffness = 620f),
                                initialScale = 0.985f,
                            )
                        ) togetherWith
                        (
                            slideOutHorizontally(ConduitMotion.pageOffsetSpring()) { -it * direction / 9 } +
                                fadeOut(tween(135))
                            )
                    ).using(SizeTransform(clip = false))
            }
        },
        label = "Tab transition",
    ) { shown ->
        val active = shown == index
        Box(Modifier.fillMaxSize().testTag("route-page-$shown").motionInteraction(active)) {
            saved.SaveableStateProvider(shown) { content(shown) }
        }
    }
}

internal fun Modifier.motionInteraction(active: Boolean): Modifier =
    if (active) {
        this
    } else {
        clearAndSetSemantics { }.pointerInput(Unit) {
            awaitPointerEventScope {
                while (true) {
                    awaitPointerEvent(PointerEventPass.Initial).changes.forEach { it.consume() }
                }
            }
        }
    }

@Composable
internal fun MotionReveal(
    visible: Boolean,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    if (!LocalConduitMotion.current) {
        if (visible) Box(modifier) { content() }
        return
    }
    val state = remember { MutableTransitionState(visible) }
    state.targetState = visible
    AnimatedVisibility(
        visibleState = state,
        modifier = modifier,
        enter =
            expandVertically(
                animationSpec = ConduitMotion.revealSizeSpring(),
                expandFrom = Alignment.Top,
            ) + fadeIn(tween(170)),
        exit =
            shrinkVertically(
                animationSpec = ConduitMotion.revealSizeSpring(),
                shrinkTowards = Alignment.Top,
            ) + fadeOut(tween(130)),
    ) {
        Box(Modifier.motionInteraction(visible)) { content() }
    }
}
