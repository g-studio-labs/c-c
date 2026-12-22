package dev.guzstudio.cac.ui

import dev.guzstudio.cac.core.CacException
import uniffi.cac_core.AnswerDraft

/** An answer waiting for its second tap, with the version of the request the person read. */
internal data class Asked(val draft: AnswerDraft, val version: Long, val label: String)

/**
 * One tap would send these and nothing takes them back. The others already ask
 * for two: a reason or a note to write, or an option to mark.
 */
internal fun confirmsFirst(draft: AnswerDraft) = draft is AnswerDraft.Approve || draft is AnswerDraft.Works || draft is AnswerDraft.Done

/** The server may have it even though no answer came back. */
internal fun inDoubt(error: Throwable) = when (error) {
    is CacException.Network, is CacException.SessionExpired -> true
    is CacException.Server -> error.status.toInt() >= 500 || error.status.toInt() == 408
    else -> false
}
