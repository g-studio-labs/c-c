package dev.guzstudio.cac.ui

import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp

/** `--radius` of `app/src/index.css`, and its `xl` for cards. */
internal val ControlShape = RoundedCornerShape(10.dp)
internal val CardShape = RoundedCornerShape(14.dp)

/** A text with the cursor after it, to go on writing it. */
internal fun atEnd(text: String) = TextFieldValue(text, TextRange(text.length))

/** A field like the web's, with its label above; without one, [placeholder] says what goes in it. */
@Composable
internal fun Field(
    value: String,
    onChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    label: String? = null,
    placeholder: String? = null,
    icon: Int? = null,
    enabled: Boolean = true,
    hidden: Boolean = false,
    keyboard: KeyboardOptions = KeyboardOptions.Default,
    actions: KeyboardActions = KeyboardActions.Default,
    trailing: (@Composable () -> Unit)? = null,
) = Framed(value.isEmpty(), label, placeholder, icon, trailing) { focus, source, decoration ->
    BasicTextField(
        value = value,
        onValueChange = onChange,
        enabled = enabled,
        singleLine = true,
        textStyle = fieldText(enabled),
        cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
        keyboardOptions = keyboard,
        keyboardActions = actions,
        visualTransformation = if (hidden) PasswordVisualTransformation() else VisualTransformation.None,
        interactionSource = source,
        modifier = modifier.fillMaxWidth().then(focus),
        decorationBox = decoration,
    )
}

/** The same, for whoever decides where the cursor is. */
@Composable
internal fun Field(
    value: TextFieldValue,
    onChange: (TextFieldValue) -> Unit,
    modifier: Modifier = Modifier,
    placeholder: String? = null,
    enabled: Boolean = true,
) = Framed(value.text.isEmpty(), null, placeholder, null, null) { focus, source, decoration ->
    BasicTextField(
        value = value,
        onValueChange = onChange,
        enabled = enabled,
        singleLine = true,
        textStyle = fieldText(enabled),
        cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
        interactionSource = source,
        modifier = modifier.fillMaxWidth().then(focus),
        decorationBox = decoration,
    )
}

@Composable
private fun fieldText(enabled: Boolean) = MaterialTheme.typography.bodyLarge.copy(color = MaterialTheme.colorScheme.onSurface.copy(alpha = if (enabled) 1f else 0.5f))

@Composable
private fun Framed(
    empty: Boolean,
    label: String?,
    placeholder: String?,
    icon: Int?,
    trailing: (@Composable () -> Unit)?,
    input: @Composable (Modifier, MutableInteractionSource, @Composable (@Composable () -> Unit) -> Unit) -> Unit,
) {
    val colours = MaterialTheme.colorScheme
    val source = remember { MutableInteractionSource() }
    val focus = remember { FocusRequester() }
    val focused by source.collectIsFocusedAsState()
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        label?.let {
            // Tapping it goes to the field, as on the web; the field already says it aloud.
            Text(it, Modifier.pointerInput(Unit) { detectTapGestures { focus.requestFocus() } }.clearAndSetSemantics {}, style = MaterialTheme.typography.labelLarge)
        }
        input(Modifier.focusRequester(focus).semantics { (label ?: placeholder)?.let { contentDescription = it } }, source) { field ->
            Row(
                Modifier.heightIn(min = 48.dp).border(if (focused) 2.dp else 1.dp, if (focused) colours.primary else colours.outline, ControlShape)
                    .padding(start = 12.dp, end = if (trailing == null) 12.dp else 0.dp),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                icon?.let { Icon(painterResource(it), null, Modifier.size(18.dp), colours.onSurfaceVariant) }
                Box(Modifier.weight(1f), Alignment.CenterStart) {
                    if (empty && placeholder != null) Text(placeholder, style = MaterialTheme.typography.bodyLarge, color = colours.onSurfaceVariant, maxLines = 1)
                    field()
                }
                trailing?.invoke()
            }
        }
    }
}

@Composable
internal fun PrimaryButton(text: String, modifier: Modifier = Modifier, enabled: Boolean = true, onClick: () -> Unit) {
    Button(onClick, modifier.fillMaxWidth().heightIn(min = 48.dp), enabled, ControlShape) { Text(text) }
}
