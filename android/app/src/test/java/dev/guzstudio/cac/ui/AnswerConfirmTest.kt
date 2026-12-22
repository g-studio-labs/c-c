package dev.guzstudio.cac.ui

import dev.guzstudio.cac.core.CacException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.cac_core.AnswerDraft

class AnswerConfirmTest {
    @Test
    fun whatOneTapWouldSendAsksFirst() {
        val oneTap = listOf(AnswerDraft.Approve(null, "x"), AnswerDraft.Works("", ""), AnswerDraft.Done("", ""))
        assertEquals(oneTap, oneTap.filter(::confirmsFirst))
        val twoAlready = listOf(AnswerDraft.Reject("why"), AnswerDraft.Fails("what", ""), AnswerDraft.Choose("a", ""))
        assertTrue(twoAlready.none(::confirmsFirst))
    }

    @Test
    fun onlyAFailureThatMayHaveArrivedIsInDoubt() {
        assertTrue(inDoubt(CacException.Network("timeout")))
        assertTrue(inDoubt(CacException.Server(502u, "bad-gateway", "")))
        assertFalse(inDoubt(CacException.Server(409u, "request-not-open", "")))
    }
}
