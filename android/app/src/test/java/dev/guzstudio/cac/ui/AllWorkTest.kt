package dev.guzstudio.cac.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.cac_core.OutlineRow
import uniffi.cac_core.WorkSection

class AllWorkTest {
    /** Only how many there are is read. */
    private class Rows(override val size: Int) : AbstractList<OutlineRow>() {
        override fun get(index: Int): OutlineRow = error("not read")
    }

    private fun space(id: String, tasks: Int, open: Boolean = false, folded: Boolean = false) =
        WorkSection(id, id, tasks.toLong(), open, folded, true, Rows(tasks), Rows(minOf(tasks, 3)), maxOf(tasks - 3, 0).toLong())

    /** Would break if: a folded, a short or an open space before it were counted wrong, and the list went to another one. */
    @Test
    fun aLongSpaceShownLessGoesBackToItsName() {
        // a: name + 3 + «more» = 0..4; b folded = 5; c: name + 2 = 6..8; d open: name + 9 + «less» = 9..19
        val sections = listOf(space("a", 21), space("b", 8, folded = true), space("c", 2), space("d", 9, open = true), space("e", 12, open = true))
        assertEquals(9, headerToReturnTo(sections, "d", 17))
        assertEquals(20, headerToReturnTo(sections, "e", 30))
    }

    /** Would break if: the list moved with the name in sight, or when showing more. */
    @Test
    fun nothingMovesWhenTheNameIsInSightOrMoreIsShown() {
        val sections = listOf(space("a", 21), space("d", 9, open = true))
        assertNull(headerToReturnTo(sections, "d", 5))
        assertNull(headerToReturnTo(sections, "d", 2))
        assertNull(headerToReturnTo(sections, "a", 3))
        assertNull(headerToReturnTo(sections, "gone", 30))
    }
}
