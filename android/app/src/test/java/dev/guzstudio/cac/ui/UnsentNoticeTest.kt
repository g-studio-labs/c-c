package dev.guzstudio.cac.ui

import dev.guzstudio.cac.core.LinkTarget
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.cac_core.Conversation
import uniffi.cac_core.ThreadLink

class UnsentNoticeTest {
    private val direct = Conversation.Direct("c3")
    private val followed = mutableListOf<String>()

    private fun reached(conversation: Conversation, here: Boolean, link: ThreadLink) = runBlocking {
        reach(conversation, { it == conversation && here }) { followed += it; LinkTarget(link, null) }
    }

    /** Catches: opening a message of another organization without changing to it, or saying it got there when it did not. */
    @Test
    fun aMessageOfAnotherOrganizationIsFollowedToIt() {
        assertEquals(true, reached(direct, here = false, ThreadLink.Place))
        assertEquals(true, reached(Conversation.Channel("s3"), here = false, ThreadLink.Place))
        assertEquals(listOf("/dm?c=c3", "/chat?space=s3"), followed)
        assertEquals(false, reached(direct, here = false, ThreadLink.Unknown))
    }

    /** Catches: needing the network to open one that is already here. */
    @Test
    fun aMessageOfThisOrganizationOpensWithoutAsking() {
        assertEquals(true, reached(direct, here = true, ThreadLink.Unknown))
        assertEquals(emptyList<String>(), followed)
    }
}
