package dev.guzstudio.cac.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.withStyle
import dev.guzstudio.cac.core.CacCore
import dev.guzstudio.cac.core.ComposerChip

/** A mention or a file is stored as markdown and read as its name. */
internal class Chips(private val chips: List<ComposerChip>, private val tone: Color) : VisualTransformation {
    override fun filter(text: AnnotatedString): TransformedText {
        val valid = chips.filter { it.end.toInt() <= text.length }
        val shown = buildAnnotatedString {
            var at = 0
            for (chip in valid) {
                append(text.text.substring(at, chip.start.toInt()))
                withStyle(SpanStyle(color = tone, fontWeight = FontWeight.Medium)) { append(chip.label) }
                at = chip.end.toInt()
            }
            append(text.text.substring(at))
        }
        val mapping = object : OffsetMapping {
            override fun originalToTransformed(offset: Int): Int {
                var shift = 0
                for (chip in valid) {
                    val start = chip.start.toInt()
                    val end = chip.end.toInt()
                    if (offset <= start) break
                    if (offset < end) return start + shift + chip.label.length
                    shift += chip.label.length - (end - start)
                }
                return offset + shift
            }

            override fun transformedToOriginal(offset: Int): Int {
                var shift = 0
                for (chip in valid) {
                    val start = chip.start.toInt() + shift
                    if (offset <= start) break
                    if (offset < start + chip.label.length) return chip.end.toInt()
                    shift += chip.label.length - (chip.end.toInt() - chip.start.toInt())
                }
                return offset - shift
            }
        }
        return TransformedText(shown, mapping)
    }
}

/** What the field keeps after the keyboard turned [before] into [typed]: a chip is erased whole. */
internal fun CacCore.afterTyping(before: TextFieldValue, typed: TextFieldValue): TextFieldValue {
    if (typed.text == before.text) return typed
    val kept = composerChange(before.text, typed.text, typed.selection.start.toUInt())
    return if (kept.text == typed.text) typed else TextFieldValue(kept.text, TextRange(kept.cursor.toInt()))
}
