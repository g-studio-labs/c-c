package dev.guzstudio.cac.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class EditBoxTest {
    @Test
    fun aRedoneDraftIsWhatTheBoxStartsFrom() {
        val opened = rebased(EditBox("", "", ""), "first")
        assertEquals(EditBox("first", "first", ""), opened)
        // Untouched, it follows; written over, it is kept aside and not lost.
        assertEquals(EditBox("second", "second", ""), rebased(opened, "second"))
        val mine = opened.copy(text = "my words")
        assertEquals(mine, rebased(mine, "first"))
        val redone = rebased(mine, "second")
        assertEquals(EditBox("second", "second", "my words"), redone)
        assertEquals("my words\n\nmore words", rebased(redone.copy(text = "more words"), "third").aside)
        assertEquals("my words", rebased(redone, "third").aside)
    }
}
