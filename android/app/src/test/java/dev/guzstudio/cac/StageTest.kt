package dev.guzstudio.cac

import dev.guzstudio.cac.core.Workspace
import dev.guzstudio.cac.data.Stage
import dev.guzstudio.cac.data.stageOf
import dev.guzstudio.cac.data.stateKey
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.cac_core.Connection
import uniffi.cac_core.ConnectionState
import uniffi.cac_core.Gate
import uniffi.cac_core.MyWorkState
import uniffi.cac_core.Organization
import uniffi.cac_core.OrgsState
import uniffi.cac_core.Session
import uniffi.cac_core.TreeState
import uniffi.cac_core.WorkLens

class StageTest {
    private val bob = Session("u2", "bob", null, null, superadmin = false, mustChangePassword = false, scopes = emptyList(), locale = null)
    private val harbor = Organization("o2", "Harbor", "harbor", "member", 1, "2026-06-09T12:00:00Z", null, null, false, false, false, "")
    private val nothing = OrgsState(emptyList(), null, loading = false, error = null)

    private fun workspace(orgs: OrgsState, visit: ULong = 2u, session: Session? = bob, gate: Gate = Gate.OPEN) = Workspace(
        visit, gate, session, orgs,
        TreeState(emptyList(), null, false, null, emptyMap(), emptyMap()),
        MyWorkState(WorkLens.ASSIGNED, null, null, false, emptyList(), false, null, null, null),
        ConnectionState(Connection.OPEN, null, false, 0u, null),
    )

    /** Catches: a failed load shown as «you have no organizations», which is what the screen says of an empty one. */
    @Test
    fun organizationsThatFailedAreAFailureAndNotAnEmptyWorkspace() {
        val failed = nothing.copy(error = "Request failed")
        assertEquals(Stage.Failed(2u, bob), stageOf(workspace(failed), opened = 2u))
        assertEquals(Stage.Failed(2u, bob), stageOf(workspace(failed), opened = null))
    }

    /** Catches: «no organizations» for a moment before they arrive, also while trying again. */
    @Test
    fun nothingIsSaidOfAWorkspaceThatIsStillLoading() {
        assertEquals(Stage.Opening(2u, bob), stageOf(workspace(nothing), opened = null))
        assertEquals(Stage.Opening(2u, bob), stageOf(workspace(nothing), opened = 1u))
        assertEquals(Stage.Opening(2u, bob), stageOf(workspace(nothing.copy(loading = true)), opened = 2u))
        assertTrue(stageOf(workspace(nothing), opened = 2u) is Stage.Ready)
    }

    /** Catches: the name of the organization waiting for everything else, and a failed reload that empties the screen. */
    @Test
    fun organizationsAlreadyHereAreShown() {
        val loaded = OrgsState(listOf(harbor), "o2", loading = false, error = null)
        assertTrue(stageOf(workspace(loaded), opened = null) is Stage.Ready)
        assertTrue(stageOf(workspace(loaded.copy(error = "Request failed")), opened = 2u) is Stage.Ready)
    }

    /**
     * Catches: a key made of the visit alone. It starts again in every process, so
     * Ana's saved screens (and her text) would be handed to Bob.
     */
    @Test
    fun whatAScreenSavedIsOnlyHandedBackToTheSamePerson() {
        val ana = bob.copy(id = "u1", username = "ana")
        assertNotEquals(stateKey(Stage.Opening(1u, ana)), stateKey(Stage.Opening(1u, bob)))
        assertNotEquals(stateKey(Stage.Opening(1u, ana)), stateKey(Stage.Opening(2u, ana)))
        assertEquals(stateKey(Stage.Opening(1u, ana)), stateKey(Stage.Failed(1u, ana)))
    }

    /** Catches: a workspace painted for nobody, or for who still has someone else's password. */
    @Test
    fun onlySomeoneWhoIsInGetsAWorkspace() {
        val loaded = OrgsState(listOf(harbor), "o2", loading = false, error = null)
        assertEquals(Stage.SignIn, stageOf(workspace(loaded, session = null, gate = Gate.SIGN_IN), opened = 2u))
        assertEquals(Stage.NewPassword, stageOf(workspace(loaded, gate = Gate.NEW_PASSWORD), opened = 2u))
    }
}
