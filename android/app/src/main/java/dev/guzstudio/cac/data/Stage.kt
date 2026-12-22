package dev.guzstudio.cac.data

import uniffi.cac_core.Gate
import uniffi.cac_core.MyWorkState
import uniffi.cac_core.OrgsState
import uniffi.cac_core.Session
import uniffi.cac_core.TreeState
import dev.guzstudio.cac.core.Workspace as CoreWorkspace

/**
 * What there is to paint. It is the only way a screen gets at the core's
 * state, and only [Ready] carries any: a new screen that takes a [Ready]
 * cannot show another person's, nor show a failed load as an empty one.
 */
sealed interface Stage {
    /** The core is starting. */
    data object Starting : Stage

    /** The saved session could not be read: nobody to paint, and nothing deleted. */
    data object Locked : Stage

    data object SignIn : Stage

    data object NewPassword : Stage

    /** Someone is in, for one [visit]: whatever a screen keeps on its own goes away with it. */
    sealed interface Inside : Stage {
        val visit: ULong
        val session: Session
    }

    data class Opening(override val visit: ULong, override val session: Session) : Inside

    /** Their organizations could not be loaded, and there are none from before. */
    data class Failed(override val visit: ULong, override val session: Session) : Inside

    data class Ready(
        override val visit: ULong,
        override val session: Session,
        val orgs: OrgsState,
        val tree: TreeState,
        val myWork: MyWorkState,
    ) : Inside
}

/** [opened] is the last visit whose workspace finished loading, well or badly. */
fun stageOf(now: CoreWorkspace, opened: ULong?): Stage {
    val session = now.session
    return when {
        now.gate == Gate.NEW_PASSWORD -> Stage.NewPassword
        now.gate == Gate.SIGN_IN || session == null -> Stage.SignIn
        // A failed reload keeps what this same person already had.
        now.orgs.orgs.isNotEmpty() -> ready(now, session)
        now.orgs.error != null -> Stage.Failed(now.visit, session)
        now.orgs.loading || opened != now.visit -> Stage.Opening(now.visit, session)
        else -> ready(now, session)
    }
}

/**
 * What the screens remember, saved state included, is kept under this: the
 * person, so Android hands it back to them after killing the app and to nobody
 * else. Not the visit, which counts from 0 again in every process. Leaving
 * drops the screens anyway.
 */
fun stateKey(stage: Stage.Inside): String = stage.session.id

private fun ready(now: CoreWorkspace, session: Session) = Stage.Ready(now.visit, session, now.orgs, now.tree, now.myWork)
