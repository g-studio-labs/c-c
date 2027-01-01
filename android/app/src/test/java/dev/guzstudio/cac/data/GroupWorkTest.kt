package dev.guzstudio.cac.data

import dev.guzstudio.cac.core.CacException
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.cac_core.Conversation

class GroupWorkTest {
    private val down = CacException.Network("down")
    private val made = Conversation.Direct("g9")
    private val creating = GroupWork().create(1uL, "o1", "Viaje", mapOf("u5" to "Bea"))!!
    private val removing = GroupWork().change(1uL, "o1", "g1", GroupChange.REMOVE, "Bea")!!
    private val leaving = GroupWork().change(1uL, "o1", "g1", GroupChange.LEAVE, null)!!

    /** Catches: a second group out of a form that turned, or was closed and opened, while the first was on its way. */
    @Test
    fun oneGroupIsCreatedAtATime() {
        assertNull(creating.create(1uL, "o1", "Viaje", mapOf("u5" to "Bea")))
        assertEquals("Otro", creating.created(1uL, "o1", null, down).create(1uL, "o1", "Otro", emptyMap())?.creating?.get("o1")?.name)
        assertEquals("Otro", creating.created(1uL, "o1", made, null).create(1uL, "o1", "Otro", emptyMap())?.creating?.get("o1")?.name)
    }

    /** Catches: a group that failed with its form closed and nobody says it, or that loses what was written. */
    @Test
    fun aGroupThatFailedIsSaidAndKeepsWhatWasWritten() {
        val failed = creating.created(1uL, "o1", null, down)
        assertEquals(UnsaidGroup.Creating(NewGroup("Viaje", mapOf("u5" to "Bea"), error = down)), failed.unsaid("o1", null))
        assertNull("the form says it", failed.copy(formOpen = "o1").unsaid("o1", null))
        assertNull("still on its way", creating.unsaid("o1", null))
        assertNull(creating.created(1uL, "o1", made, null).unsaid("o1", null))
        assertNull(failed.forgetNew("o1").unsaid("o1", null))
    }

    /** Catches: a removal that failed with the sheet closed and nobody says it, or that is said twice. */
    @Test
    fun aChangeThatFailedIsSaidOnceWhereverOneIs() {
        val failed = removing.changed(1uL, "g1", down)
        val said = UnsaidGroup.Changing("g1", GroupTask("o1", GroupChange.REMOVE, "Bea", error = down))
        assertEquals(said, failed.unsaid("o1", null))
        assertEquals(said, failed.unsaid("o1", "g2"))
        assertNull("its conversation says it", failed.unsaid("o1", "g1"))
        assertNull(removing.unsaid("o1", null))
        assertNull(removing.changed(1uL, "g1", null).unsaid("o1", null))
        assertNull(failed.forget("g1").unsaid("o1", null))
    }

    /** Catches: two changes at once in a group, or one that stops the others. */
    @Test
    fun aGroupChangesOneThingAtATime() {
        assertNull(removing.change(1uL, "o1", "g1", GroupChange.LEAVE, null))
        assertEquals(setOf("g1", "g2"), removing.change(1uL, "o1", "g2", GroupChange.LEAVE, null)?.changes?.keys)
        assertEquals(GroupChange.LEAVE, removing.changed(1uL, "g1", down).change(1uL, "o1", "g1", GroupChange.LEAVE, null)?.changes?.get("g1")?.change)
    }

    /** Catches: closing a sheet that forgets what is on its way, whose failure would be lost. */
    @Test
    fun whatIsOnItsWayIsNotForgotten() {
        assertEquals(removing, removing.forget("g1"))
        assertEquals(creating, creating.forgetNew("o1"))
    }

    /** Catches: a conversation closed before the server lets one go, after it refused, or by another change. */
    @Test
    fun onlyAGroupAlreadyLeftIsClosed() {
        assertEquals(emptyList<String>(), leaving.left)
        assertEquals(emptyList<String>(), leaving.changed(1uL, "g1", down).left)
        assertEquals(emptyList<String>(), removing.changed(1uL, "g1", null).left)
        val left = leaving.changed(1uL, "g1", null)
        assertEquals(listOf("g1"), left.left)
        assertEquals("the sheet going away does not keep its screen open", listOf("g1"), left.forget("g1").left)
        assertEquals(emptyList<String>(), left.closed("g1").left)
    }

    /** Catches: telling whoever leaves that they are no longer in the group, or not telling it after failing to leave. */
    @Test
    fun whoeverIsLeavingKnows() {
        assertEquals(true, leaving.leaving("g1"))
        assertEquals(true, leaving.changed(1uL, "g1", null).leaving("g1"))
        assertEquals(false, leaving.changed(1uL, "g1", down).leaving("g1"))
        assertEquals(false, leaving.leaving("g2"))
        assertEquals(false, removing.leaving("g1"))
    }

    /** Catches: showing one person what another asked for, or an answer that arrives after they left. */
    @Test
    fun eachVisitHasItsOwn() {
        assertEquals(GroupWork(2uL), removing.of(2uL))
        val next = removing.change(2uL, "o1", "g1", GroupChange.RENAME, null)!!
        assertEquals(GroupTask("o1", GroupChange.RENAME), next.changes["g1"])
        assertEquals(next, next.changed(1uL, "g1", down))
        val other = creating.create(2uL, "o1", "Otro", emptyMap())!!
        assertEquals(other, other.created(1uL, "o1", made, null))
    }

    /** Catches: the group written in one organization filling, blocking or opening in the form of another. */
    @Test
    fun aNewGroupStaysInItsOrganization() {
        assertNull(creating.creating["o2"])
        val both = creating.create(1uL, "o2", "Puerto", mapOf("u11" to "Nora"))!!
        assertEquals("one on its way does not stop the other", listOf("Viaje", "Puerto"), listOf("o1", "o2").map { both.creating[it]?.name })
        val done = both.created(1uL, "o1", made, null)
        assertEquals(made, done.creating["o1"]?.made)
        assertEquals(both.creating["o2"], done.creating["o2"])
        assertEquals("forgetting one keeps the other", setOf("o2"), done.forgetNew("o1").creating.keys)
    }

    /** Catches: a failure of one organization said in another, or lost on the way back to its own. */
    @Test
    fun aFailureWaitsInItsOrganization() {
        val group = creating.created(1uL, "o1", null, down)
        assertNull(group.unsaid("o2", null))
        assertEquals(UnsaidGroup.Creating(NewGroup("Viaje", mapOf("u5" to "Bea"), error = down)), group.unsaid("o1", null))
        assertEquals("the form of another does not say it", group.unsaid("o1", null), group.copy(formOpen = "o2").unsaid("o1", null))

        val failed = removing.changed(1uL, "g1", down)
        assertNull(failed.unsaid("o2", null))
        val here = failed.change(1uL, "o2", "g3", GroupChange.RENAME, null)!!.changed(1uL, "g3", down)
        assertEquals(UnsaidGroup.Changing("g3", GroupTask("o2", GroupChange.RENAME, error = down)), here.unsaid("o2", null))
        assertEquals(UnsaidGroup.Changing("g1", GroupTask("o1", GroupChange.REMOVE, "Bea", error = down)), here.unsaid("o1", null))
    }

    /** Catches: a group created in whichever organization is in front when its turn comes. */
    @Test
    fun aGroupIsOnlyAskedForWhereItWasWritten() = runBlocking {
        var asked = 0
        val ask: suspend () -> Conversation = { asked++; made }
        for (front in listOf("o2", null)) {
            val refused = runCatching { createIn("o1", { front }, ask) }.exceptionOrNull()
            assertEquals("another-organization", (refused as? CacException.Server)?.code)
        }
        assertEquals(0, asked)
        assertEquals(made, createIn("o1", { "o1" }, ask))
        assertEquals(1, asked)
    }
}
