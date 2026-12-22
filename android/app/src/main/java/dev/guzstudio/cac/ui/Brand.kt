package dev.guzstudio.cac.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp

/** The one colour of the mark that does not follow the theme. */
private val Telemetry = Color(0xFFDC2921)

/** The same drawing as `app/public/brand/cac-mark.svg`, in its coordinates. */
private val Racks = Path().apply {
    // Even-odd turns the vents into holes, so the surface behind shows through.
    fillType = PathFillType.EvenOdd
    fun bar(x: Float, y: Float, width: Float, height: Float, radius: Float) =
        addRoundRect(RoundRect(Rect(Offset(x, y), Size(width, height)), CornerRadius(radius)))
    for ((x, top) in listOf(202f to 420f, 427f to 320f, 652f to 220f)) {
        bar(x, top, 170f, 780f - top, 24f)
        for (y in listOf(top + 44f, top + 100f, 652f, 708f)) bar(x + 32f, y, 106f, 28f, 14f)
    }
}

@Composable
private fun BrandMark(modifier: Modifier) {
    val ink = MaterialTheme.colorScheme.onSurface
    Canvas(modifier) {
        val ratio = size.height / 560f
        scale(ratio, pivot = Offset.Zero) {
            translate(-202f, -220f) {
                drawPath(Racks, ink)
                drawRect(Telemetry, Offset(230f, 575f), Size(564f, 30f))
                for (x in listOf(247f, 472f, 697f)) drawRect(Telemetry, Offset(x, 550f), Size(80f, 80f))
            }
        }
    }
}

/** The mark with the name beside it, as the web and the desktop app sign in with. */
@Composable
fun Brand(modifier: Modifier = Modifier) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    Row(
        modifier.clearAndSetSemantics { contentDescription = "Command and Control" },
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        BrandMark(Modifier.size(width = 42.dp, height = 38.dp))
        Column(verticalArrangement = Arrangement.spacedBy(5.dp)) {
            Text("COMMAND", style = TextStyle(fontFamily = Inter, fontWeight = FontWeight.ExtraBold, fontSize = 21.sp, lineHeight = 21.sp, letterSpacing = (-0.02).em))
            Text(
                buildAnnotatedString {
                    withStyle(SpanStyle(quiet.copy(alpha = 0.55f))) { append("AND") }
                    append(" CONTROL")
                },
                style = TextStyle(color = quiet, fontFamily = Inter, fontWeight = FontWeight.Medium, fontSize = 10.sp, lineHeight = 10.sp, letterSpacing = 0.28.em),
            )
        }
    }
}
