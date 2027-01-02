package dev.guzstudio.cac.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.markdown
import uniffi.cac_core.MarkdownBlock
import uniffi.cac_core.MarkdownKind
import uniffi.cac_core.MarkdownSpan

/**
 * cac's markdown the way the web shows it, from the blocks of the core: the one
 * reader for descriptions, comments, messages and pages. [onLink] gets every
 * address as written. A picture of cac needs the session, so whoever has it
 * passes [image]; without it a picture is a link to it. Not [selectable] where
 * holding the text means something else, as on a message.
 */
@Composable
fun Prose(source: String, onLink: (String) -> Unit, modifier: Modifier = Modifier, selectable: Boolean = true, image: (@Composable (url: String, alt: String) -> Unit)? = null) {
    val blocks = remember(source) { markdown(source) }
    val body = @Composable { at: Modifier ->
        Column(at.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
            for (block in blocks) Piece(block, onLink, image)
        }
    }
    if (selectable) SelectionContainer(modifier) { body(Modifier) } else body(modifier)
}

@Composable
private fun Piece(block: MarkdownBlock, onLink: (String) -> Unit, image: (@Composable (String, String) -> Unit)?) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val line = MaterialTheme.colorScheme.outline
    val quotes = block.quote.toInt()
    val depth = block.depth.toInt()
    var at = Modifier.fillMaxWidth()
    if (quotes > 0) at = at.drawBehind { repeat(quotes) { drawRect(line, Offset(it * 14.dp.toPx(), 0f), Size(2.dp.toPx(), size.height)) } }.padding(start = (quotes * 14).dp)
    if (depth > 0) at = at.padding(start = ((depth - 1) * 20).dp)
    Row(at) {
        if (depth > 0) {
            Box(Modifier.width(24.dp)) {
                when (block.checked) {
                    // Read-only, as on the web: the description is edited as text.
                    true -> Icon(painterResource(R.drawable.ic_square_check), "✓", Modifier.padding(top = 2.dp).size(16.dp), MaterialTheme.colorScheme.primary)
                    false -> Icon(painterResource(R.drawable.ic_square), "☐", Modifier.padding(top = 2.dp).size(16.dp), quiet)
                    null -> block.marker?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = quiet) }
                }
            }
        }
        Box(Modifier.weight(1f)) {
            val colour = if (quotes > 0) quiet else Color.Unspecified
            when (block.kind) {
                MarkdownKind.PARAGRAPH -> Text(styled(block.spans, onLink), color = colour, style = MaterialTheme.typography.bodyMedium.copy(lineHeight = 22.sp))
                MarkdownKind.HEADING -> Heading(block.level.toInt(), styled(block.spans, onLink))
                MarkdownKind.CODE -> Code(block.code)
                MarkdownKind.TABLE -> Table(block, onLink)
                MarkdownKind.IMAGE -> if (image != null) image(block.url, block.alt)
                else Text(styled(listOf(MarkdownSpan(block.alt.ifEmpty { block.url }, false, false, false, false, block.url)), onLink), style = MaterialTheme.typography.bodyMedium)
                MarkdownKind.RULE -> HorizontalDivider(Modifier.padding(vertical = 8.dp))
            }
        }
    }
}

@Composable
private fun Heading(level: Int, text: AnnotatedString) {
    val type = MaterialTheme.typography
    // `###` arrives as the sixth level, already in capitals: a section label.
    val style: TextStyle = when (level) {
        1 -> type.titleMedium.copy(fontSize = 18.sp)
        2 -> type.titleMedium
        6 -> type.labelLarge.copy(fontWeight = FontWeight.SemiBold, letterSpacing = 0.4.sp)
        else -> type.titleSmall
    }
    Text(text, Modifier.padding(top = 6.dp).semantics { heading() }, if (level == 6) MaterialTheme.colorScheme.onSurfaceVariant else Color.Unspecified, style = style)
}

@Composable
private fun Code(code: String) {
    Box(Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceVariant, ControlShape).horizontalScroll(rememberScrollState())) {
        Text(code, Modifier.padding(12.dp), style = MaterialTheme.typography.bodySmall.copy(fontFamily = Mono, fontSize = 13.sp, lineHeight = 19.sp), softWrap = false)
    }
}

/** A wide table scrolls sideways; a long cell wraps. */
@Composable
private fun Table(block: MarkdownBlock, onLink: (String) -> Unit) {
    val columns = block.rows.maxOfOrNull { it.cells.size } ?: return
    val line = MaterialTheme.colorScheme.outlineVariant
    val head = MaterialTheme.colorScheme.surfaceVariant
    val cells: @Composable () -> Unit = {
        block.rows.forEachIndexed { row, content ->
            repeat(columns) { column ->
                Box(Modifier.background(if (row == 0) head.copy(alpha = 0.5f) else Color.Transparent).border(0.5.dp, line).padding(horizontal = 10.dp, vertical = 6.dp)) {
                    Text(styled(content.cells.getOrNull(column)?.spans.orEmpty(), onLink), style = MaterialTheme.typography.bodySmall, fontWeight = if (row == 0) FontWeight.Medium else null)
                }
            }
        }
    }
    Box(Modifier.horizontalScroll(rememberScrollState())) {
        Layout(cells) { measurables, _ ->
            val widest = 220.dp.roundToPx()
            val widths = IntArray(columns)
            measurables.forEachIndexed { index, cell ->
                widths[index % columns] = maxOf(widths[index % columns], minOf(cell.maxIntrinsicWidth(Constraints.Infinity), widest))
            }
            val heights = IntArray(measurables.size / columns)
            measurables.forEachIndexed { index, cell ->
                heights[index / columns] = maxOf(heights[index / columns], cell.minIntrinsicHeight(widths[index % columns]))
            }
            val placed = measurables.mapIndexed { index, cell -> cell.measure(Constraints.fixed(widths[index % columns], heights[index / columns])) }
            layout(widths.sum(), heights.sum()) {
                var y = 0
                for (row in heights.indices) {
                    var x = 0
                    for (column in 0 until columns) {
                        placed[row * columns + column].place(x, y)
                        x += widths[column]
                    }
                    y += heights[row]
                }
            }
        }
    }
}

@Composable
private fun styled(spans: List<MarkdownSpan>, onLink: (String) -> Unit): AnnotatedString {
    val primary = MaterialTheme.colorScheme.primary
    val code = SpanStyle(fontFamily = Mono, background = MaterialTheme.colorScheme.surfaceVariant)
    val open = rememberUpdatedState(onLink)
    return remember(spans, primary, code) {
        buildAnnotatedString {
            for (span in spans) {
                val style = SpanStyle(
                    fontWeight = if (span.bold) FontWeight.SemiBold else null,
                    fontStyle = if (span.italic) FontStyle.Italic else null,
                    textDecoration = if (span.strike) TextDecoration.LineThrough else null,
                ).let { if (span.code) it.merge(code) else it }
                val link = span.link
                when {
                    link == null -> withStyle(style) { append(span.text) }
                    // A mention names someone: there is nowhere to go.
                    link.startsWith("cac:user/") -> withStyle(style.merge(SpanStyle(primary, fontWeight = FontWeight.Medium))) { append(span.text) }
                    else -> withLink(LinkAnnotation.Clickable(link, TextLinkStyles(SpanStyle(primary, textDecoration = TextDecoration.Underline))) { open.value(link) }) {
                        withStyle(style) { append(span.text) }
                    }
                }
            }
        }
    }
}
