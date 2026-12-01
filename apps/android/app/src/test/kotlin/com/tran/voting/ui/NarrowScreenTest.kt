// Verifies: REQ-NAT-013 REQ-ACC-004 REQ-PRV-007 REQ-PSH-008 REQ-VER-009
package com.tran.voting.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.height
import androidx.compose.ui.unit.width
import com.tran.voting.NavigationCoordinator
import com.tran.voting.generated.ScreenContract
import com.tran.voting.generated.TranStrings
import com.tran.voting.generated.TranTheme
import com.tran.voting.generated.labelRes
import com.tran.voting.parity.VoteEligibilityParityTest
import com.tran.voting.permissions.StagedPermissionGateway
import com.tran.voting.push.stagedPushGateway
import com.tran.voting.testing.ConfigFixtures
import com.tran.voting.testing.FakeApis
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.BeforeClass
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import uniffi.tran_uniffi.TranPermissionId
import uniffi.tran_uniffi.TranPermissionStatus

/**
 * The narrowest phone the app supports (320 × 640 dp, also the default CI emulator): every control
 * keeps its full size inside the screen, and no label breaks inside a word.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "w320dp-h640dp-mdpi")
// Real font metrics: the legacy mode measures text too small and hides overflow.
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NarrowScreenTest {
    @get:Rule
    val compose = createComposeRule()

    private fun text(res: Int): String = RuntimeEnvironment.getApplication().getString(res)

    private fun assertWhollyOnScreen(node: SemanticsNodeInteraction, name: String) {
        val bounds = node.getUnclippedBoundsInRoot()
        val screen = compose.onRoot().getUnclippedBoundsInRoot()
        assertTrue("$name is ${bounds.width} wide, under the 48 dp touch floor", bounds.width >= 48.dp)
        assertTrue("$name starts at ${bounds.left}, before the screen", bounds.left >= 0.dp)
        assertTrue("$name ends at ${bounds.right}, past the ${screen.right} screen", bounds.right <= screen.right)
    }

    /** At the contract's largest font scale (REQ-NAT-004). */
    private fun largestText(content: @Composable () -> Unit) {
        compose.setContent {
            val density = LocalDensity.current
            CompositionLocalProvider(LocalDensity provides Density(density.density, ScreenContract.Minimums.largestFontScale)) {
                content()
            }
        }
    }

    /** Sign-out and delete account both whole, on screen and apart (REQ-ACC-004). */
    private fun assertAccountControls(signOut: String, deleteAccount: String) {
        compose.waitUntil(5_000) { compose.onAllNodes(hasTestTag(deleteAccount)).fetchSemanticsNodes().isNotEmpty() }
        val signOutNode = compose.onNodeWithTag(signOut)
        val deleteNode = compose.onNodeWithTag(deleteAccount)
        assertWhollyOnScreen(signOutNode, "sign out")
        assertWhollyOnScreen(deleteNode, "delete account")
        // Material draws a 40 dp button and pads its touch target to 48 dp (REQ-NAT-005).
        val touch = deleteNode.fetchSemanticsNode().touchBoundsInRoot
        val density = RuntimeEnvironment.getApplication().resources.displayMetrics.density
        assertTrue("delete account's touch target is ${touch.height / density} dp tall", touch.height / density >= 48f)
        val above = signOutNode.getUnclippedBoundsInRoot()
        val below = deleteNode.getUnclippedBoundsInRoot()
        assertTrue("delete account (${below.top}) overlaps sign out (${above.bottom})", below.top >= above.bottom)
    }

    @Test
    fun `REQ-NAT-013 the voter can reach sign out and every theme on a 320 dp screen`() {
        compose.setContent { NavigationCoordinator(api = FakeApis.healthy()) }
        compose.waitUntil(5_000) { compose.onAllNodes(hasTestTag(ScreenContract.Eligibility.signOutButton)).fetchSemanticsNodes().isNotEmpty() }

        assertWhollyOnScreen(compose.onNodeWithTag(ScreenContract.Eligibility.signOutButton), "sign out")
        val chips = TranTheme.entries.map { mode -> mode to compose.onNodeWithText(text(mode.labelRes)) }
        chips.forEach { (mode, chip) -> assertWhollyOnScreen(chip, "theme $mode") }
        // A label broken inside a word ("Se/pi/a") makes its chip taller than the others.
        val heights = chips.map { (_, chip) -> chip.getUnclippedBoundsInRoot().height }.toSet()
        assertEquals("theme chips differ in height: $heights", 1, heights.size)
    }

    @Test
    fun `REQ-NAT-013 the auditor can reach sign out on a 320 dp screen`() {
        compose.setContent { AuditorScreen(onSignOut = {}) }
        assertWhollyOnScreen(compose.onNodeWithTag(ScreenContract.Eligibility.signOutButton), "sign out")
    }

    @Test
    fun `REQ-ACC-004 the voter can reach sign out and delete account at the largest text scale`() {
        largestText { NavigationCoordinator(api = FakeApis.healthy()) }
        assertAccountControls(ScreenContract.Eligibility.signOutButton, ScreenContract.Eligibility.deleteAccountButton)
    }

    @Test
    fun `REQ-ACC-004 the auditor can reach sign out and delete account at the largest text scale`() {
        largestText { AuditorScreen(onSignOut = {}, onDeleteAccount = {}) }
        assertAccountControls(ScreenContract.Auditor.signOutButton, ScreenContract.Auditor.deleteAccountButton)
    }

    @Test
    fun `REQ-ACC-004 both account controls fit a 320 dp screen at the default text scale`() {
        compose.setContent { AuditorScreen(onSignOut = {}, onDeleteAccount = {}) }
        assertAccountControls(ScreenContract.Auditor.signOutButton, ScreenContract.Auditor.deleteAccountButton)
    }

    /** The blocking update screen: its title, body and one action, whole and on screen (spec 028). */
    @Test
    fun `REQ-VER-009 the update screen fits a 320 dp screen at the largest text scale`() {
        largestText { UpdateRequiredScreen(onUpdate = {}) }
        val button = ScreenContract.Eligibility.updateButton
        compose.waitUntil(5_000) { compose.onAllNodes(hasTestTag(button)).fetchSemanticsNodes().isNotEmpty() }
        val body = compose.onNodeWithText(text(TranStrings.Errors.updateRequiredBody))
        val screen = compose.onRoot().getUnclippedBoundsInRoot()
        assertTrue("the body ends past the screen", body.getUnclippedBoundsInRoot().right <= screen.right)
        assertWhollyOnScreen(compose.onNodeWithText(text(TranStrings.Errors.updateRequired)), "the title")
        val node = compose.onNodeWithTag(button).performScrollTo()
        assertWhollyOnScreen(node, "update")
        val bounds = node.getUnclippedBoundsInRoot()
        assertTrue("update is ${bounds.height} tall", bounds.height >= ScreenContract.Minimums.primaryAction.dp)
        assertTrue("update ends below the screen at ${bounds.bottom}", bounds.bottom <= screen.bottom)
    }

    /** "Use my location", its Settings note and "Open Settings", whole and on screen (spec 026). */
    @Test
    fun `REQ-PRV-007 the location control and its Settings note fit at the largest text scale`() {
        largestText {
            NavigationCoordinator(
                api = FakeApis.healthy(),
                permissions = StagedPermissionGateway(TranPermissionStatus.DENIED_PERMANENTLY),
            )
        }
        val button = ScreenContract.Eligibility.useLocationButton
        compose.waitUntil(5_000) { compose.onAllNodes(hasTestTag(button)).fetchSemanticsNodes().isNotEmpty() }
        compose.onNodeWithTag(button).performScrollTo()
        assertWhollyOnScreen(compose.onNodeWithTag(button), "use my location")
        compose.onNodeWithTag(button).performClick()
        val settings = ScreenContract.Eligibility.locationOpenSettings
        compose.waitUntil(5_000) { compose.onAllNodes(hasTestTag(settings)).fetchSemanticsNodes().isNotEmpty() }
        val note = compose.onNodeWithTag(ScreenContract.Eligibility.locationSettingsNote).performScrollTo()
        val noteBounds = note.getUnclippedBoundsInRoot()
        val screen = compose.onRoot().getUnclippedBoundsInRoot()
        assertTrue("the note ends at ${noteBounds.right}, past the ${screen.right} screen", noteBounds.right <= screen.right)
        assertWhollyOnScreen(compose.onNodeWithTag(settings).performScrollTo(), "open settings")
    }

    /** "Notify me when I can vote", its Settings note and "Open Settings", whole and on screen (spec 027). */
    @Test
    fun `REQ-PSH-008 the notify control and its Settings note fit at the largest text scale`() {
        largestText {
            val api = remember { FakeApis.healthy() }
            NavigationCoordinator(
                api = api,
                permissions = StagedPermissionGateway(TranPermissionStatus.DENIED_PERMANENTLY),
                push = stagedPushGateway(TranPermissionId.NOTIFICATIONS),
                // The reminder ships dark: switched on here (REQ-CFG-007).
                config = remember { ConfigFixtures.store(api) },
            )
        }
        compose.waitUntil(5_000) { compose.onAllNodes(hasTestTag(ScreenContract.Eligibility.checkButton)).fetchSemanticsNodes().isNotEmpty() }
        compose.onNodeWithTag(ScreenContract.Eligibility.ageField).performTextReplacement("17")
        compose.onNodeWithTag(ScreenContract.Eligibility.countryField).performTextReplacement("US")
        compose.onNodeWithTag(ScreenContract.Eligibility.checkButton).performScrollTo().performClick()
        val button = ScreenContract.Eligibility.notifyMeButton
        compose.waitUntil(5_000) { compose.onAllNodes(hasTestTag(button)).fetchSemanticsNodes().isNotEmpty() }
        // The server check's toast sits over the foot of the screen: dismiss it, as a person would.
        compose.waitUntil(5_000) { compose.onAllNodes(hasTestTag(ScreenContract.Eligibility.toastDismiss)).fetchSemanticsNodes().isNotEmpty() }
        compose.onNodeWithTag(ScreenContract.Eligibility.toastDismiss).performClick()
        assertWhollyOnScreen(compose.onNodeWithTag(button).performScrollTo(), "notify me")
        compose.onNodeWithTag(button).performClick()
        val settings = ScreenContract.Eligibility.notifyOpenSettings
        compose.waitUntil(5_000) { compose.onAllNodes(hasTestTag(settings)).fetchSemanticsNodes().isNotEmpty() }
        val note = compose.onNodeWithTag(ScreenContract.Eligibility.notifySettingsNote).performScrollTo()
        val noteBounds = note.getUnclippedBoundsInRoot()
        val screen = compose.onRoot().getUnclippedBoundsInRoot()
        assertTrue("the note ends at ${noteBounds.right}, past the ${screen.right} screen", noteBounds.right <= screen.right)
        assertWhollyOnScreen(compose.onNodeWithTag(settings).performScrollTo(), "open settings")
    }

    companion object {
        @BeforeClass
        @JvmStatic
        fun loadNativeLibrary() = VoteEligibilityParityTest.loadNativeLibrary()
    }
}
