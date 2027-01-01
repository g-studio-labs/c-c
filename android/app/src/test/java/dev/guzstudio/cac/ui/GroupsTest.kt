package dev.guzstudio.cac.ui

import dev.guzstudio.cac.core.CacException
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
}
