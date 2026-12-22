package dev.guzstudio.cac.ui

/**
 * The box of «Edit and approve»: what is in it, the draft it started from, and
 * what the person had written over an earlier one.
 */
internal data class EditBox(val text: String, val from: String, val aside: String)

/**
 * The box for the draft the request has now. An agent may have redone it since
 * the person opened it: what is approved must start from what is read, and
 * nothing they wrote is thrown away.
 */
internal fun rebased(box: EditBox, draft: String): EditBox {
    if (box.from == draft) return box
    val written = box.text.takeIf { it.isNotEmpty() && it != box.from && it != draft }.orEmpty()
    return EditBox(draft, draft, listOf(box.aside, written).filter(String::isNotEmpty).joinToString("\n\n"))
}
