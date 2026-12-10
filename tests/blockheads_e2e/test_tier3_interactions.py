"""Tier 3: Pairwise cross-feature interaction E2E tests for Blockheads Classic (v1.6.x)."""

from __future__ import annotations

from contextlib import ExitStack
import unittest

if __package__:
    from . import harness
else:
    import harness

_STACK: ExitStack | None = None
_BASE_URL: str = ""
_CONFIG: harness.E2EConfig | None = None
_BROWSER: harness.BrowserSession | None = None


def setUpModule() -> None:
    global _STACK, _BASE_URL, _CONFIG, _BROWSER
    _CONFIG = harness.E2EConfig.from_env()
    _STACK = ExitStack()
    _BASE_URL = _STACK.enter_context(harness.acquire_base_url(_CONFIG))
    _BROWSER = None


def tearDownModule() -> None:
    global _STACK, _BASE_URL, _CONFIG, _BROWSER
    if _BROWSER is not None:
        _BROWSER.close()
        _BROWSER = None
    if _STACK is not None:
        _STACK.close()
        _STACK = None
    _BASE_URL = ""
    _CONFIG = None


def _browser() -> harness.BrowserSession:
    global _BROWSER
    if _BROWSER is None:
        _BROWSER = harness.BrowserSession().start()
    return _BROWSER


def _boot_timeout_ms() -> int:
    assert _CONFIG is not None
    return _CONFIG.boot_timeout_ms


class Tier3InteractionTests(unittest.TestCase):
    """6 pairwise interaction tests spanning canvas queue, sound+reduced-motion, minimap, craft persistence, multi-BH, and Custom Rules."""

    # ------------------------------------------------------------------
    # EXPECTED_PASS_NOW (2 baseline tests)
    # ------------------------------------------------------------------

    def test_t3_1_canvas_tap_executes_action_queue_with_pixel_delta(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            page = session.page
            canvas = harness.seam(page, "bh-canvas", "#bhCanvas")
            box = canvas.bounding_box()
            self.assertIsNotNone(box)
            assert box is not None

            img_before = harness.capture_canvas_image(page)

            # Tap to the right of spawn near surface level to queue a walk/mine action.
            page.mouse.click(box["x"] + box["width"] * 0.68, box["y"] + box["height"] * 0.54)
            page.wait_for_timeout(450)
            page.mouse.click(box["x"] + box["width"] * 0.72, box["y"] + box["height"] * 0.56)
            page.wait_for_timeout(450)
            harness.wait_frames(page, 4)

            img_after = harness.capture_canvas_image(page)
            diff = harness.compute_mean_abs_pixel_diff(img_before, img_after)
            self.assertGreaterEqual(
                diff,
                0.5,
                f"tapping canvas to execute action queue produced no visible pixel delta (diff={diff:.3f})",
            )
            session.assert_clean_runtime(self)

    def test_t3_6_sound_toggle_with_reduced_motion_and_canvas_gameplay(self) -> None:
        with _browser().open_page(viewport=(1280, 720), reduced_motion="reduce") as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            page = session.page
            sound_btn = harness.seam(page, "bh-sound-btn", "#bhSoundBtn")
            self.assertTrue(
                harness.is_visible_within(sound_btn, timeout_ms=2000),
                "sound toggle button must be visible",
            )
            self.assertEqual(sound_btn.get_attribute("aria-pressed"), "true")

            sound_btn.click()
            harness.wait_frames(page, 2)
            self.assertEqual(sound_btn.get_attribute("aria-pressed"), "false")
            self.assertIn("OFF", (sound_btn.text_content() or ""))

            canvas = harness.seam(page, "bh-canvas", "#bhCanvas")
            box = canvas.bounding_box()
            self.assertIsNotNone(box)
            assert box is not None
            page.mouse.click(box["x"] + box["width"] * 0.55, box["y"] + box["height"] * 0.55)
            harness.wait_frames(page, 3)

            sound_btn.click()
            harness.wait_frames(page, 2)
            self.assertEqual(sound_btn.get_attribute("aria-pressed"), "true")
            self.assertIn("ON", (sound_btn.text_content() or ""))

            img = harness.capture_canvas_image(page)
            self.assertGreaterEqual(harness.count_unique_rgba(img), 100)
            session.assert_clean_runtime(self)

    # ------------------------------------------------------------------
    # EXPECTED_CLEAN_ASSERTION_FAIL_PRE_M5 (4 v1.6.x tests)
    # ------------------------------------------------------------------

    def test_t3_2_drag_pan_circular_minimap_jump_and_snap_back(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            page = session.page

            minimap_btn = harness.seam(page, "bh-minimap-btn")
            bh0_btn = harness.seam(page, "bh-bh-btn-0")
            self.assertTrue(
                harness.is_visible_within(minimap_btn, timeout_ms=1000),
                "M5 circular minimap trigger [data-testid='bh-minimap-btn'] must be visible",
            )
            self.assertTrue(
                harness.is_visible_within(bh0_btn, timeout_ms=1000),
                "M5 Blockhead focus seam [data-testid='bh-bh-btn-0'] must be visible",
            )

            img_home = harness.capture_canvas_image(page)
            minimap_btn.click()
            minimap_canvas = harness.seam(page, "bh-minimap-canvas")
            self.assertTrue(
                harness.is_visible_within(minimap_canvas, timeout_ms=1500),
                "minimap canvas must appear when minimap modal opens",
            )
            mbox = minimap_canvas.bounding_box()
            self.assertIsNotNone(mbox)
            assert mbox is not None
            page.mouse.click(mbox["x"] + mbox["width"] * 0.78, mbox["y"] + mbox["height"] * 0.5)
            page.keyboard.press("Escape")
            harness.wait_frames(page, 4)

            img_jumped = harness.capture_canvas_image(page)
            self.assertGreaterEqual(
                harness.compute_mean_abs_pixel_diff(img_home, img_jumped),
                2.0,
                "clicking circular minimap must jump the camera to another longitude",
            )

            bh0_btn.click()
            harness.wait_frames(page, 4)
            img_snapped = harness.capture_canvas_image(page)
            self.assertLessEqual(
                harness.compute_mean_abs_pixel_diff(img_home, img_snapped),
                4.0,
                "clicking active Blockhead portrait must snap camera back to active Blockhead",
            )
            session.assert_clean_runtime(self)

    def test_t3_3_crafting_inventory_increment_and_reload_persistence(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            page = session.page

            drawer = harness.seam(page, "bh-craft-drawer")
            inv = harness.seam(page, "bh-inventory")
            self.assertTrue(
                harness.is_attached_within(drawer, timeout_ms=1000),
                "M5 crafting drawer [data-testid='bh-craft-drawer'] must exist",
            )
            self.assertTrue(
                harness.is_visible_within(inv, timeout_ms=1000),
                "M5 inventory panel [data-testid='bh-inventory'] must be visible",
            )

            # Tap spawn portal near canvas center to open crafting drawer.
            canvas = harness.seam(page, "bh-canvas", "#bhCanvas")
            box = canvas.bounding_box()
            self.assertIsNotNone(box)
            assert box is not None
            page.mouse.click(box["x"] + box["width"] * 0.5, box["y"] + box["height"] * 0.5)
            self.assertTrue(
                harness.is_visible_within(drawer, timeout_ms=2000),
                "tapping Spawn Portal must open [data-testid='bh-craft-drawer']",
            )

            craft_btn = drawer.locator("button:not([disabled])").filter(has_text="제작").first
            self.assertTrue(
                harness.is_visible_within(craft_btn, timeout_ms=1500),
                "expected at least one craftable recipe button in craft drawer",
            )
            inv_before = inv.inner_text()
            craft_btn.click()
            page.wait_for_timeout(400)
            harness.wait_frames(page, 3)
            inv_after = inv.inner_text()
            self.assertNotEqual(inv_before, inv_after, "crafting must update inventory contents")

            harness.reload_blockheads(session, timeout_ms=_boot_timeout_ms())
            inv_reloaded = harness.seam(session.page, "bh-inventory").inner_text()
            self.assertEqual(
                inv_reloaded,
                inv_after,
                "crafted inventory state must persist across reload via storage.js",
            )
            session.assert_clean_runtime(self)

    def test_t3_4_multi_blockhead_switch_independent_queue_and_hud(self) -> None:
        def _is_portrait_active(btn: harness.Locator) -> bool:
            return bool(
                btn.evaluate(
                    """(el) => (
                        el.getAttribute('aria-pressed') === 'true'
                        || el.getAttribute('aria-current') === 'true'
                        || el.getAttribute('data-active') === 'true'
                        || el.classList.contains('active')
                    )"""
                )
            )

        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            page = session.page

            switcher = harness.seam(page, "bh-bh-switcher")
            warp_btn = harness.seam(page, "bh-warp-btn")
            self.assertTrue(
                harness.is_visible_within(switcher, timeout_ms=1000),
                "M5 multi-Blockhead switcher [data-testid='bh-bh-switcher'] must be visible",
            )
            self.assertTrue(
                harness.is_visible_within(warp_btn, timeout_ms=1000),
                "M5 Portal Warp button [data-testid='bh-warp-btn'] must be visible",
            )

            warp_btn.click()
            bh1_btn = harness.seam(page, "bh-bh-btn-1")
            self.assertTrue(
                harness.is_visible_within(bh1_btn, timeout_ms=2000),
                "warping at Spawn Portal must reveal second Blockhead seam [data-testid='bh-bh-btn-1']",
            )

            # Queue actions on BH 0 and confirm BH 0's queue actually increments before switching.
            bh0_btn = harness.seam(page, "bh-bh-btn-0")
            bh0_btn.click()
            harness.wait_frames(page, 2)
            self.assertTrue(_is_portrait_active(bh0_btn), "clicking bh-bh-btn-0 must mark BH 0 active")
            q_bh0_before = harness.read_queue_count(page)

            canvas = harness.seam(page, "bh-canvas", "#bhCanvas")
            box = canvas.bounding_box()
            self.assertIsNotNone(box)
            assert box is not None
            page.mouse.click(box["x"] + box["width"] * 0.80, box["y"] + box["height"] * 0.55)
            page.mouse.click(box["x"] + box["width"] * 0.84, box["y"] + box["height"] * 0.55)
            harness.wait_frames(page, 2)

            q_bh0_after = harness.read_queue_count(page)
            self.assertGreaterEqual(
                q_bh0_after,
                max(1, q_bh0_before + 1),
                f"tapping canvas on BH 0 must increment BH 0 queue before switch (before={q_bh0_before}, after={q_bh0_after})",
            )

            # Switch to BH 1 and verify independent empty queue and active indicator.
            bh1_btn.click()
            harness.wait_frames(page, 2)
            self.assertTrue(_is_portrait_active(bh1_btn), "clicking bh-bh-btn-1 must mark BH 1 active")
            bh1_queue = harness.read_queue_count(page)
            self.assertEqual(
                bh1_queue,
                0,
                f"BH 1 must maintain an independent empty queue, observed {bh1_queue}",
            )

            # Switch back to BH 0 and confirm BH 0 regains active status cleanly.
            bh0_btn.click()
            harness.wait_frames(page, 2)
            self.assertTrue(_is_portrait_active(bh0_btn), "switching back to bh-bh-btn-0 must restore BH 0 active status")
            self.assertFalse(_is_portrait_active(bh1_btn), "BH 1 must not remain active after switching back to BH 0")
            session.assert_clean_runtime(self)

    def test_t3_5_custom_rules_creation_blocks_ranked_leaderboard(self) -> None:
        with _browser().open_page(viewport=(1280, 720)) as session:
            harness.boot_blockheads(session, _BASE_URL, seed=42, timeout_ms=_boot_timeout_ms())
            page = session.page

            rules_btn = harness.seam(page, "bh-custom-rules-btn")
            self.assertTrue(
                harness.is_visible_within(rules_btn, timeout_ms=1000),
                "M5 Custom Rules trigger [data-testid='bh-custom-rules-btn'] must be visible",
            )
            rules_btn.click()
            modal = harness.seam(page, "bh-custom-rules-modal")
            self.assertTrue(
                harness.is_visible_within(modal, timeout_ms=1500),
                "clicking bh-custom-rules-btn must open [data-testid='bh-custom-rules-modal']",
            )

            toggle = modal.locator('input[type="checkbox"]').first
            self.assertTrue(
                harness.is_visible_within(toggle, timeout_ms=1000),
                "Custom Rules modal must expose rule toggles",
            )
            toggle.click()
            apply_btn = modal.locator('button[type="submit"], button.primary').first
            self.assertTrue(
                harness.is_visible_within(apply_btn, timeout_ms=1000),
                "Custom Rules modal must expose an apply/create button",
            )
            apply_btn.click()
            harness.wait_frames(page, 3)

            submit_btn = harness.seam(page, "bh-score-submit", "#bhSubmitBtn")
            self.assertTrue(
                submit_btn.is_disabled(),
                "ranked score submission must be disabled when Custom Rules mode is active",
            )
            session.assert_clean_runtime(self)


if __name__ == "__main__":
    unittest.main()
