package dev.guzstudio.cac.data

import dev.guzstudio.cac.core.CacException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.cac_core.Conversation

class GroupWorkTest {
    private val down = CacException.Network("down")
    private val made = Conversation.Direct("g9")
    private val creating = GroupWork().create(1uL, "Viaje", mapOf("u5" to "Bea"))!!
    private val removing = GroupWork().change(1uL, "g1", GroupChange.REMOVE, "Bea")!!
    private val leaving = GroupWork().change(1uL, "g1", GroupChange.LEAVE, null)!!

    /** Catches: a second group out of a form that turned, or was closed and opened, while the first was on its way. */
    @Test
    fun oneGroupIsCreatedAtATime() {
        assertNull(creating.create(1uL, "Viaje", mapOf("u5" to "Bea")))
        assertEquals("Otro", creating.created(1uL, null, down).create(1uL, "Otro", emptyMap())?.creating?.name)
        assertEquals("Otro", creating.created(1uL, made, null).create(1uL, "Otro", emptyMap())?.creating?.name)
    }

    /** Catches: a group that failed with its form closed and nobody says it, or that loses what was written. */
    @Test
    fun aGroupThatFailedIsSaidAndKeepsWhatWasWritten() {
        val failed = creating.created(1uL, null, down)
        assertEquals(UnsaidGroup.Creating(NewGroup("Viaje", mapOf("u5" to "Bea"), error = down)), failed.unsaid(null))
        assertNull("the form says it", failed.copy(formOpen = true).unsaid(null))
        assertNull("still on its way", creating.unsaid(null))
        assertNull(creating.created(1uL, made, null).unsaid(null))
        assertNull(failed.forgetNew().unsaid(null))
    }

    /** Catches: a removal that failed with the sheet closed and nobody says it, or that is said twice. */
    @Test
    fun aChangeThatFailedIsSaidOnceWhereverOneIs() {
        val failed = removing.changed(1uL, "g1", down)
        val said = UnsaidGroup.Changing("g1", GroupTask(GroupChange.REMOVE, "Bea", error = down))
        assertEquals(said, failed.unsaid(null))
        assertEquals(said, failed.unsaid("g2"))
        assertNull("its conversation says it", failed.unsaid("g1"))
        assertNull(removing.unsaid(null))
        assertNull(removing.changed(1uL, "g1", null).unsaid(null))
        assertNull(failed.forget("g1").unsaid(null))
    }

    /** Catches: two changes at once in a group, or one that stops the others. */
    @Test
    fun aGroupChangesOneThingAtATime() {
        assertNull(removing.change(1uL, "g1", GroupChange.LEAVE, null))
        assertEquals(setOf("g1", "g2"), removing.change(1uL, "g2", GroupChange.LEAVE, null)?.changes?.keys)
        assertEquals(GroupChange.LEAVE, removing.changed(1uL, "g1", down).change(1uL, "g1", GroupChange.LEAVE, null)?.changes?.get("g1")?.change)
    }

    /** Catches: closing a sheet that forgets what is on its way, whose failure would be lost. */
    @Test
    fun whatIsOnItsWayIsNotForgotten() {
        assertEquals(removing, removing.forget("g1"))
        assertEquals(creating, creating.forgetNew())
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
        val next = removing.change(2uL, "g1", GroupChange.RENAME, null)!!
        assertEquals(GroupTask(GroupChange.RENAME), next.changes["g1"])
        assertEquals(next, next.changed(1uL, "g1", down))
        val other = creating.create(2uL, "Otro", emptyMap())!!
        assertEquals(other, other.created(1uL, made, null))
    }
}
