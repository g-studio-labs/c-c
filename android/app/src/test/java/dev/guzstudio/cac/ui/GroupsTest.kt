package dev.guzstudio.cac.ui

import androidx.compose.ui.text.TextRange
import dev.guzstudio.cac.core.CacException
import dev.guzstudio.cac.data.GroupChange
import org.junit.Assert.assertEquals
import org.junit.Test

class GroupsTest {
    /** Catches: asking who will see a group that the server would not take, and not saying what is missing. */
    @Test
    fun onlyAGroupTheServerCouldTakeIsAskedAbout() {
        assertEquals(true, groupIsAskable("  Viaje  ", 1, 80))
        assertEquals(false, groupIsAskable("   ", 1, 80))
        assertEquals(false, groupIsAskable("Viaje", 0, 80))
        assertEquals(true, groupIsAskable("Viaje", 100, 80))
        assertEquals(false, groupIsAskable("Viaje", 101, 80))
        // Counted in characters, as the core does: an emoji is two in Kotlin.
        assertEquals(true, groupIsAskable("🎉".repeat(80), 1, 80))
        assertEquals(false, groupIsAskable("a".repeat(81), 1, 80))
    }

    /** Catches: a failed network told as having been taken out of the group. */
    @Test
    fun onlyTheServerSaysThatOneIsNotInAGroup() {
        assertEquals(true, saysNotInGroup(CacException.Server(404.toUShort(), "not-found", "")))
        assertEquals(true, saysNotInGroup(CacException.Server(0.toUShort(), "not-in-group", "")))
        // A server from before the groups, or a proxy.
        assertEquals(false, saysNotInGroup(CacException.Server(404.toUShort(), "", "")))
        assertEquals(false, saysNotInGroup(CacException.Server(404.toUShort(), "member-not-found", "")))
        assertEquals(false, saysNotInGroup(CacException.Server(500.toUShort(), "internal", "")))
        assertEquals(false, saysNotInGroup(CacException.Network("down")))
    }

    /** Catches: any failed picture told as not available, or the refusal not recognised. */
    @Test
    fun onlyARefusedFileIsNotAvailable() {
        assertEquals(true, isUnavailable(CacException.Server(404.toUShort(), "attachment-unavailable", "")))
        assertEquals(false, isUnavailable(CacException.Server(404.toUShort(), "not-found", "")))
        assertEquals(false, isUnavailable(CacException.Network("down")))
        assertEquals(false, isUnavailable(null))
    }

    /** Catches: a group one was taken out of told as «open it on the web», and anything else told as having been taken out. */
    @Test
    fun whatBecameOfAConversationThatIsNotInTheList() {
        fun server(status: Int, code: String) = missing(CacException.Server(status.toUShort(), code, ""))
        assertEquals(Missing.CLOSED, server(404, "not-found"))
        assertEquals(Missing.CLOSED, server(0, "not-in-group"))
        assertEquals(Missing.ELSEWHERE, server(400, "not-a-group"))
        assertEquals(Missing.ELSEWHERE, server(404, ""))
        assertEquals(Missing.UNREACHED, server(500, "internal"))
        assertEquals(Missing.UNREACHED, missing(CacException.Network("down")))
        assertEquals(Missing.THERE, missing(null))
    }

    /** Catches: a notice of a group not recognised, or one of something else asked about as if it were. */
    @Test
    fun onlyTheLinkOfADirectNamesOne() {
        assertEquals("5f0c-1", directOf("/dm?c=5f0c-1"))
        assertEquals("g1", directOf("/dm?m=3&c=g1&x=2"))
        assertEquals(null, directOf("/chat?space=s1&c=g1"))
        assertEquals(null, directOf("/dm?abc=g1"))
        assertEquals(null, directOf("/dm?c="))
        assertEquals(null, directOf("/tasks?next=/dm?c=g1"))
    }

    /** Catches: the same failure said twice, or one that nobody says. */
    @Test
    fun thePeopleOfAGroupSayEachFailureOnce() {
        assertEquals(PeopleProblems(null, "load"), peopleProblems("load", null, hasPeople = false, renaming = false))
        assertEquals(PeopleProblems("load", null), peopleProblems("load", null, hasPeople = true, renaming = false))
        assertEquals(PeopleProblems("change", null), peopleProblems(null, "change", hasPeople = true, renaming = false))
        assertEquals(PeopleProblems(null, null), peopleProblems(null, "change", hasPeople = true, renaming = true))
        assertEquals(PeopleProblems("change", "load"), peopleProblems("load", "change", hasPeople = false, renaming = false))
    }

    /** Catches: «there is nobody else» said of a list that did not load, or while it loads. */
    @Test
    fun peopleThatDidNotLoadAreNotNobody() {
        assertEquals(NoPeople.FAILED, noPeople(shown = false, loaded = false, anybody = false))
        assertEquals(NoPeople.NOBODY, noPeople(shown = false, loaded = true, anybody = false))
        assertEquals(NoPeople.LOADING, noPeople(shown = false, loaded = null, anybody = false))
    }

    /** Catches: the people read before hidden by a failure, or a search without matches told as one. */
    @Test
    fun peopleReadBeforeStayAlthoughReadingThemAgainFails() {
        for (loaded in listOf(null, true, false)) assertEquals(null, noPeople(shown = true, loaded = loaded, anybody = true))
        assertEquals(NoPeople.NO_MATCH, noPeople(shown = false, loaded = false, anybody = true))
        assertEquals(NoPeople.NO_MATCH, noPeople(shown = false, loaded = true, anybody = true))
        assertEquals(NoPeople.LOADING, noPeople(shown = false, loaded = null, anybody = true))
    }

    /** Catches: a name to change that is written from its beginning. */
    @Test
    fun aNameToChangeIsGoneOnWritingFromItsEnd() {
        assertEquals(TextRange(5), atEnd("Viaje").selection)
        assertEquals("Viaje", atEnd("Viaje").text)
        // Counted as the field does: an emoji is two.
        assertEquals(TextRange(4), atEnd("🎉 a").selection)
    }

    /** Catches: a failed removal told as another change. */
    @Test
    fun aFailureSaysWhatWasBeingDone() {
        val said = mapOf(
            GroupChange.ADD to "chat:groupAddPeople",
            GroupChange.REMOVE to "chat:groupRemove",
            GroupChange.RENAME to "chat:groupRename",
            GroupChange.LEAVE to "chat:groupLeave",
        )
        assertEquals(said, GroupChange.entries.associateWith(::changeKey))
    }

    /** Catches: «you are out» still over a group one was added back to, and a channel that says it. */
    @Test
    fun whatSaysOneIsOutOfAGroupGoesWhenItIsInFrontAgain() {
        val out = "Ya no estás en este grupo."
        assertEquals(out, goneSaying(null, closed = out, wasGroup = true, inFront = false))
        // Nothing new is known yet, or the screen was turned: it stays.
        assertEquals(out, goneSaying(out, closed = null, wasGroup = true, inFront = false))
        assertEquals(null, goneSaying(out, closed = null, wasGroup = true, inFront = true))
        // Out again, while what is drawn is still the group.
        assertEquals(out, goneSaying(null, closed = out, wasGroup = true, inFront = true))
        assertEquals(null, goneSaying(null, closed = out, wasGroup = false, inFront = false))
    }
}
